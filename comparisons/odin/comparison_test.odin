package comparison

import "core:mem"
import "core:slice"
import "core:testing"

@(test)
lease_identity_and_live_stale_view :: proc(t: ^testing.T) {
	backing: [4]u8
	pool := Pool([]u8){item = backing[:], available = true}
	input := []u8{2, 0, 3, 2, 1, 10, 2, 1, 20}
	framed := Framed{input = input, pool = &pool}
	source := framed_source(&framed)
	config := Selection{10}
	first, ok, err := next_selected(source, select_record, &config)
	testing.expect(t, ok && err == .None)
	testing.expect_value(t, pool.checkouts, 2)
	testing.expect_value(t, pool.returns, 1)
	record, decode_err := source.decode(&first)
	testing.expect_value(t, decode_err, .None)
	testing.expect(t, raw_data(record.payload) == raw_data(backing[:]))
	_, busy_err := checkout(&pool)
	testing.expect_value(t, busy_err, .No_Buffer)
	copied_header := first.lease
	source.release(&first)
	testing.expect(t, !lease_valid(&copied_header))
	second, second_ok, second_err := next_selected(source, select_record, &config)
	defer source.release(&second)
	testing.expect(t, second_ok && second_err == .None)
	testing.expect(t, !lease_valid(&copied_header))
	// Raw slices do not have a lifetime check. Every byte of backing is still live.
	testing.expect_value(t, record.payload[1], u8(20))

	bytes := [6]u8{'a', '=', 'o', 'l', 'd', '\n'}
	index, parse_err := parse(bytes[:])
	testing.expect_value(t, parse_err.reason, "")
	stale, found := find_value(&index, "a")
	testing.expect(t, found)
	owner := recover(&index)
	testing.expect(t, raw_data(owner) == raw_data(bytes[:]) && len(index.rows) == 0)
	owner[2] = 'n'
	testing.expect_value(t, string(stale), "nld")
}

Step :: struct {
	count: int,
	error: Error,
}

Scripted :: struct {
	writer: Writer,
	steps:  []Step,
	cursor: int,
}

scripted_write :: proc(state: rawptr, input: []u8) -> Progress {
	s := cast(^Scripted)state
	if s.cursor == len(s.steps) {
		return s.writer.write(s.writer.state, input)
	}
	step := s.steps[s.cursor]
	s.cursor += 1
	progress := s.writer.write(s.writer.state, input[:step.count])
	if progress.error == .None {
		progress.error = step.error
	}
	return progress
}

scripted_flush :: proc(state: rawptr) -> Error {
	s := cast(^Scripted)state
	return s.writer.flush(s.writer.state)
}

@(test)
cumulative_prefix_and_zero_progress :: proc(t: ^testing.T) {
	for zero_progress in ([]bool{false, true}) {
		memory := Memory{allowance = -1}
		steps := [2]Step{{1, .None}, {1, .Refused}}
		expected_count := 2
		expected_error := Error.Refused
		if zero_progress {
			steps[1] = {0, .None}
			expected_count = 1
			expected_error = .No_Progress
		}
		script := Scripted{writer = memory_writer(&memory), steps = steps[:]}
		output := new_buffered(Writer{&script, scripted_write, scripted_flush})
		written := write_all(buffer_writer(&output), []u8{10, 20})
		testing.expect_value(t, written.error, .None)
		// First test the independent cumulative drain contract.
		progress := drain(&output)
		testing.expect_value(t, progress.accepted, expected_count)
		testing.expect_value(t, progress.error, expected_error)
		testing.expect_value(t, output.pending, 2 - expected_count)
		if output.pending > 0 {
			testing.expect_value(t, output.bytes[0], u8(20))
		}
		_, _, ok := into_flushed(&output)
		testing.expect(t, ok)
		testing.expect(t, slice.equal(memory.storage[:memory.written], []u8{10, 20}))
		testing.expect_value(t, memory.flushes, 1)
	}
}

@(test)
failed_drain_preserves_owner_and_accepts_no_new_input :: proc(t: ^testing.T) {
	memory := Memory{allowance = 1}
	output := new_buffered(memory_writer(&memory))
	first := write_all(buffer_writer(&output), []u8{10, 20})
	testing.expect_value(t, first.error, .None)
	new_input := write_all(buffer_writer(&output), []u8{30})
	testing.expect_value(t, new_input.accepted, 0)
	testing.expect_value(t, new_input.error, .Refused)
	testing.expect(t, output.pending == 1 && output.bytes[0] == 20)
	resubmitted := write_all(buffer_writer(&output), []u8{30})
	testing.expect_value(t, resubmitted.error, .None)
	_, _, ok := into_flushed(&output)
	testing.expect(t, ok)
	testing.expect(t, slice.equal(memory.storage[:memory.written], []u8{10, 20, 30}))

	prefix_memory := Memory{allowance = 1}
	prefix_output := new_buffered(memory_writer(&prefix_memory))
	_ = write_all(buffer_writer(&prefix_output), []u8{10, 20})
	_, failure, finish_ok := into_flushed(&prefix_output)
	testing.expect(t, !finish_ok && failure.output == &prefix_output && failure.output.live)
	testing.expect(t, failure.output.pending == 1 && failure.output.bytes[0] == 20)
	_, _, retry_ok := into_flushed(failure.output)
	testing.expect(t, retry_ok)
	testing.expect(t, slice.equal(prefix_memory.storage[:prefix_memory.written], []u8{10, 20}))
}

Lifetime_Sink :: struct {
	writer: Writer,
	guard:  ^Guard,
}

lifetime_write :: proc(state: rawptr, input: []u8) -> Progress {
	s := cast(^Lifetime_Sink)state
	return s.writer.write(s.writer.state, input)
}

lifetime_flush :: proc(state: rawptr) -> Error {
	s := cast(^Lifetime_Sink)state
	assert(s.guard.live, "held success destroyed before downstream completion")
	return s.writer.flush(s.writer.state)
}

@(test)
completion_success_and_failure_lifetime :: proc(t: ^testing.T) {
	for fail_completion in ([]bool{false, true}) {
		state := Guard_Context{guard = {live = true}}
		memory := Memory{allowance = -1}
		if fail_completion {
			memory.flush_failures = 1
		}
		sink := Lifetime_Sink{memory_writer(&memory), &state.guard}
		output := new_buffered(Writer{&sink, lifetime_write, lifetime_flush})
		result := with_buffer(&output, &state, guard_body, guard_dispose)
		if fail_completion {
			testing.expect_value(t, result.error, .Downstream)
			testing.expect(t, result.failed.output == &output && output.live && output.pending == 0)
			testing.expect(t, !state.guard.live && state.destroyed == 1)
		} else {
			testing.expect_value(t, result.error, .None)
			testing.expect(t, result.value == &state.guard && state.guard.live && state.destroyed == 0)
			testing.expect(t, result.sink.state == &sink && !output.live)
			guard_dispose(&state, result.value)
		}
	}
}

body_failure :: proc(_: ^Guard_Context, output: ^Buffered) -> (^Guard, Error) {
	progress := write_all(buffer_writer(output), []u8{10, 20, 30})
	assert(progress.error == .None)
	return nil, .Refused
}

@(test)
body_failure_never_flushes_or_disposes_nonexistent_success :: proc(t: ^testing.T) {
	state := Guard_Context{}
	memory := Memory{allowance = -1}
	output := new_buffered(memory_writer(&memory))
	result := with_buffer(&output, &state, body_failure, guard_dispose)
	testing.expect(t, result.body_failed && result.error == .Refused)
	testing.expect(t, memory.flushes == 0 && state.destroyed == 0 && output.pending == 0 && !output.live)
	testing.expect(t, slice.equal(memory.storage[:memory.written], []u8{10, 20}))
}

@(test)
manual_allocation_cleanup :: proc(t: ^testing.T) {
	tracker: mem.Tracking_Allocator
	mem.tracking_allocator_init(&tracker, context.allocator)
	defer mem.tracking_allocator_destroy(&tracker)
	context.allocator = mem.tracking_allocator(&tracker)
	input := []u8{2, 1, 10, 2, 0, 3, 2, 1, 20}
	for name in ([]string{"success", "threshold", "refused_item", "borrowed_refusal",
	                     "partial_write_retry", "error_with_prefix_retry", "empty_buffer_retries_flush",
	                     "completion_failure_destroys_success"}) {
		bytes, err := run_pipeline(name, input)
		testing.expect_value(t, err, .None)
		delete(bytes)
	}
	for malformed in ([][]u8{{1, 1}, {5}, {2, 1}}) {
		bytes, err := pipeline_records("parse_error_returns_buffer", malformed)
		testing.expect_value(t, err, .None)
		delete(bytes)
	}
	testing.expect_value(t, len(tracker.allocation_map), 0)
	testing.expect_value(t, len(tracker.bad_free_array), 0)
}
