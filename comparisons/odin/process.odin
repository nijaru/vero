package comparison

import "core:slice"

Row :: struct {
	value:   u8,
	payload: []u8,
}

own :: proc(record: Record) -> Row {
	// The selected payload's deliberate ownership copy, never a borrowed slice
	// into the reusable scratch allocation.
	payload := slice.clone(record.payload) or_else panic("row allocation failed")
	return {record.value, payload}
}

rows_destroy :: proc(store: ^Store(Row)) {
	for row in store.items {
		delete(row.payload)
	}
	delete(store.items)
	store.items = nil
}

Stats :: struct {
	accepted, sum: int,
}

Phase :: enum {
	Before,
	Accepted,
}

Audit :: struct {
	calls: int,
}

account :: proc(audit: ^Audit, stats: ^Stats, phase: Phase, value: u8) {
	audit.calls += 1
	if phase == .Accepted {
		stats.accepted += 1
		stats.sum += int(value)
	}
}

Report :: struct {
	stats:    Stats,
	checksum: int,
}

process_item :: proc(
	source: Source($I),
	item: ^I,
	stats: ^Stats,
	accounting: proc(^$A, ^Stats, Phase, u8),
	audit: ^A,
	store: ^Store(Row),
	output: ^Buffered,
) -> (int, Refusal(Row), Error) {
	defer source.release(item)
	record, err := source.decode(item)
	if err != .None {
		return 0, {}, err
	}
	accounting(audit, stats, .Before, record.value)
	row := own(record)
	refusal, accepted := store_insert(store, row)
	if !accepted {
		return 0, refusal, refusal.cause
	}
	progress := write_all(buffer_writer(output), []u8{record.value})
	if progress.error != .None {
		return 0, {}, progress.error
	}
	accounting(audit, stats, .Accepted, record.value)
	checksum := 0
	for b in record.payload {
		checksum += int(b)
	}
	return checksum, {}, .None
}

process :: proc(
	source: Source($I),
	stats: ^Stats,
	accounting: proc(^$A, ^Stats, Phase, u8),
	audit: ^A,
	select: proc(^$C, Record) -> bool,
	config: ^C,
	store: ^Store(Row),
	output: ^Buffered,
) -> (Report, Refusal(Row), Error) {
	checksum := 0
	for {
		item, ok, err := next_selected(source, select, config)
		if err != .None {
			return {}, {}, err
		}
		if !ok {
			return {stats^, checksum}, {}, .None
		}
		n, refusal, item_err := process_item(source, &item, stats, accounting, audit, store, output)
		if item_err != .None {
			return {}, refusal, item_err
		}
		checksum += n
	}
}

forward_process :: proc(
	source: Source($I),
	stats: ^Stats,
	accounting: proc(^$A, ^Stats, Phase, u8),
	audit: ^A,
	select: proc(^$C, Record) -> bool,
	config: ^C,
	store: ^Store(Row),
	output: ^Buffered,
) -> (Report, Refusal(Row), Error) {
	return process(source, stats, accounting, audit, select, config, store, output)
}

Processor :: struct {
	source:  Source(Frame),
	stats:   Stats,
	audit:   Audit,
	config:  Selection,
	store:   ^Store(Row),
	refusal: Refusal(Row),
}

processor_body :: proc(p: ^Processor, output: ^Buffered) -> (Report, Error) {
	report, refusal, err := forward_process(
		p.source, &p.stats, account, &p.audit, select_record, &p.config, p.store, output,
	)
	p.refusal = refusal
	return report, err
}

report_dispose :: proc(_: ^Processor, _: Report) {}

Guard :: struct {
	live: bool,
}

Guard_Context :: struct {
	guard:     Guard,
	destroyed: int,
}

guard_body :: proc(c: ^Guard_Context, output: ^Buffered) -> (^Guard, Error) {
	progress := write_all(buffer_writer(output), []u8{9})
	if progress.error != .None {
		guard_dispose(c, &c.guard)
		return nil, progress.error
	}
	return &c.guard, .None
}

guard_dispose :: proc(c: ^Guard_Context, guard: ^Guard) {
	assert(guard.live && guard == &c.guard)
	guard.live = false
	c.destroyed += 1
}
