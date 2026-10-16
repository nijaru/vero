package comparison

import "core:encoding/json"
import "core:slice"

encode :: proc(value: $T) -> ([]u8, Error) {
	bytes, err := json.marshal(value)
	if err != nil {
		return bytes, .IO
	}
	return bytes, .None
}

pool_reusable :: proc(pool: ^Pool($T)) -> bool {
	lease, err := checkout(pool)
	if err != .None {
		return false
	}
	defer release(&lease)
	return true
}

set_sentinel :: proc(pool: ^Pool([]u8)) -> Error {
	lease, err := checkout(pool)
	if err != .None {
		return err
	}
	defer release(&lease)
	lease_get(&lease)[3] = 99
	return .None
}

check_sentinel :: proc(pool: ^Pool([]u8)) -> bool {
	lease, err := checkout(pool)
	if err != .None {
		return false
	}
	defer release(&lease)
	return lease_get(&lease)[3] == 99
}

Success_Observation :: struct {
	accepted:    int,
	sum:         int,
	checksum:    int,
	audit_calls: int,
	frames:      int,
	rows:        []Row,
	output:      []u8,
	flushes:     int,
	reused:      bool,
	backing:     u8,
	checkouts:   int,
	returns:     int,
}

Refusal_Observation :: struct {
	error:         string,
	refused:       Row,
	rows:          []Row,
	accepted:      int,
	sum:           int,
	audit_calls:   int,
	output:        []u8,
	pool_reusable: bool,
}

Read_Observation :: struct {
	error:         string,
	cursor:        int,
	rows:          []Row,
	output:        []u8,
	pool_reusable: bool,
}

pipeline_records :: proc(name: string, input: []u8) -> ([]u8, Error) {
	backing: [4]u8
	pool := Pool([]u8){item = backing[:], available = true}
	source := Framed{input = input, pool = &pool}
	rows := Store(Row){limit = 8}
	defer rows_destroy(&rows)
	if name == "refused_item" {
		rows.limit = 1
	}
	processor := Processor{source = framed_source(&source), store = &rows, config = {10}}
	defer if processor.refusal.cause != .None {
		delete(processor.refusal.item.payload)
	}
	if name == "threshold" {
		processor.config.minimum = 20
	}
	sink := Memory{allowance = -1}
	output := new_buffered(memory_writer(&sink))
	result := with_buffer(&output, &processor, processor_body, report_dispose)
	if name == "success" || name == "threshold" {
		if result.error != .None {
			return nil, result.error
		}
		if err := set_sentinel(&pool); err != .None {
			return nil, err
		}
		reused := check_sentinel(&pool)
		close_pool(&pool)
		r := result.value
		return encode(Success_Observation{
			r.stats.accepted, r.stats.sum, r.checksum, processor.audit.calls, source.frames,
			rows.items[:], sink.storage[:sink.written], sink.flushes, reused,
			backing[3], pool.checkouts, pool.returns,
		})
	}
	if name == "refused_item" {
		if result.error != .Policy || processor.refusal.cause != .Policy {
			return nil, .IO
		}
		return encode(Refusal_Observation{
			error_name(processor.refusal.cause), processor.refusal.item, rows.items[:],
			processor.stats.accepted, processor.stats.sum, processor.audit.calls,
			sink.storage[:sink.written], pool_reusable(&pool),
		})
	}
	if result.error == .None || !result.body_failed {
		return nil, .IO
	}
	return encode(Read_Observation{
		error_name(result.error), source.cursor, rows.items[:], sink.storage[:sink.written],
		pool_reusable(&pool),
	})
}

Borrowed_Observation :: struct {
	refused_identity: bool,
	reused:           bool,
	value:            u8,
}

mutate_refused :: proc(pool: ^Pool([]u8)) -> (bool, [^]u8, Error) {
	lease, err := checkout(pool)
	if err != .None {
		return false, nil, err
	}
	defer release(&lease)
	target := Store(^Lease([]u8)){limit = 0}
	defer delete(target.items)
	refusal, ok := store_insert(&target, &lease)
	if ok {
		return false, nil, .IO
	}
	actual := refusal.item
	bytes := lease_get(actual)
	bytes[0] = 7
	return actual == &lease, raw_data(bytes), .None
}

borrowed_refusal :: proc() -> ([]u8, Error) {
	backing: [4]u8
	pool := Pool([]u8){item = backing[:], available = true}
	identity, address, err := mutate_refused(&pool)
	if err != .None {
		return nil, err
	}
	lease, checkout_err := checkout(&pool)
	if checkout_err != .None {
		return nil, checkout_err
	}
	bytes := lease_get(&lease)
	observation := Borrowed_Observation{identity, raw_data(bytes) == address, bytes[0]}
	release(&lease)
	close_pool(&pool)
	return encode(observation)
}

Retry_Observation :: struct {
	accepted_before_retry: int,
	pending_before_retry:  []u8,
	output:                []u8,
	flushes:               int,
}

retry_output :: proc(name: string) -> ([]u8, Error) {
	memory := Memory{allowance = -1}
	if name == "partial_write_retry" {
		memory.allowance = 1
	}
	if name == "empty_buffer_retries_flush" {
		memory.flush_failures = 1
	}
	writer := memory_writer(&memory)
	prefix := Prefix_Error{writer = writer, armed = true}
	if name == "error_with_prefix_retry" {
		writer = {&prefix, prefix_write, prefix_flush}
	}
	output := new_buffered(writer)
	progress := write_all(buffer_writer(&output), []u8{10, 20})
	if progress.error != .None {
		return nil, progress.error
	}
	_, failure, ok := into_flushed(&output)
	if ok {
		return nil, .IO
	}
	held := failure.output
	before := memory.written
	// Observation snapshot only; processing never clones borrowed frame payloads.
	pending := slice.clone(held.bytes[:held.pending]) or_else panic("snapshot allocation failed")
	defer delete(pending)
	_, retry_failure, retry_ok := into_flushed(held)
	if !retry_ok {
		return nil, retry_failure.cause
	}
	return encode(Retry_Observation{before, pending, memory.storage[:memory.written], memory.flushes})
}

Completion_Observation :: struct {
	output:    []u8,
	destroyed: int,
	flushes:   int,
	pending:   []u8,
}

completion_failure :: proc() -> ([]u8, Error) {
	state := Guard_Context{guard = {live = true}}
	memory := Memory{allowance = -1, flush_failures = 1}
	output := new_buffered(memory_writer(&memory))
	result := with_buffer(&output, &state, guard_body, guard_dispose)
	if result.error == .None || result.failed.output == nil {
		return nil, .IO
	}
	held := result.failed.output
	return encode(Completion_Observation{
		memory.storage[:memory.written], state.destroyed, memory.flushes, held.bytes[:held.pending],
	})
}

run_pipeline :: proc(name: string, input: []u8) -> ([]u8, Error) {
	switch name {
	case "success", "threshold", "refused_item", "parse_error_returns_buffer",
	     "too_long_returns_buffer", "truncated_returns_buffer":
		return pipeline_records(name, input)
	case "borrowed_refusal":
		return borrowed_refusal()
	case "partial_write_retry", "error_with_prefix_retry", "empty_buffer_retries_flush":
		return retry_output(name)
	case "completion_failure_destroys_success":
		return completion_failure()
	case:
		return nil, .IO
	}
}
