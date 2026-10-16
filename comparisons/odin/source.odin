package comparison

Pool :: struct($T: typeid) {
	item:       T,
	available:  bool,
	closed:     bool,
	generation: u64,
	checkouts:  int,
	returns:    int,
}

Lease :: struct($T: typeid) {
	pool:       ^Pool(T),
	generation: u64,
	live:       bool,
}

checkout :: proc(pool: ^Pool($T)) -> (Lease(T), Error) {
	if pool.closed || !pool.available {
		return {}, .No_Buffer
	}
	pool.available = false
	pool.generation += 1
	pool.checkouts += 1
	return Lease(T){pool, pool.generation, true}, .None
}

lease_valid :: proc(lease: ^Lease($T)) -> bool {
	return lease.live && !lease.pool.available && !lease.pool.closed &&
	       lease.generation == lease.pool.generation
}

lease_get :: proc(lease: ^Lease($T)) -> T {
	assert(lease_valid(lease), "stale lease")
	return lease.pool.item
}

release :: proc(lease: ^Lease($T)) {
	_ = lease_get(lease)
	lease.pool.available = true
	lease.pool.returns += 1
	lease.live = false
}

close_pool :: proc(pool: ^Pool($T)) {
	assert(pool.available && !pool.closed)
	pool.item = {}
	pool.closed = true
	pool.available = false
}

Record :: struct {
	kind, value: u8,
	payload:     []u8,
}

Frame :: struct {
	lease:  Lease([]u8),
	length: int,
}

frame_decode :: proc(frame: ^Frame) -> (Record, Error) {
	bytes := lease_get(&frame.lease)
	if frame.length != 2 {
		return {}, .Wrong_Length
	}
	return Record{bytes[0], bytes[1], bytes[:frame.length]}, .None
}

frame_release :: proc(frame: ^Frame) {
	release(&frame.lease)
}

// Explicit callback dictionaries allow a selected item to be returned through a
// generic library. The rawptr state always points at a live caller-owned value.
Source :: struct($I: typeid) {
	state:   rawptr,
	next:    proc(rawptr) -> (I, bool, Error),
	decode:  proc(^I) -> (Record, Error),
	release: proc(^I),
}

Framed :: struct {
	input:  []u8,
	pool:   ^Pool([]u8),
	cursor: int,
	frames: int,
}

framed_next :: proc(state: rawptr) -> (Frame, bool, Error) {
	s := cast(^Framed)state
	if s.cursor == len(s.input) {
		return {}, false, .None
	}
	length := int(s.input[s.cursor])
	s.cursor += 1
	lease, err := checkout(s.pool)
	if err != .None {
		return {}, false, err
	}
	transferred := false
	defer if !transferred {
		release(&lease)
	}
	bytes := lease_get(&lease)
	if length > len(bytes) {
		return {}, false, .Too_Long
	}
	if length > len(s.input) - s.cursor {
		return {}, false, .Truncated
	}
	copy(bytes[:length], s.input[s.cursor:s.cursor + length])
	s.cursor += length
	s.frames += 1
	transferred = true
	return Frame{lease, length}, true, .None
}

framed_source :: proc(state: ^Framed) -> Source(Frame) {
	return Source(Frame){state, framed_next, frame_decode, frame_release}
}

Selection :: struct {
	minimum: u8,
}

select_record :: proc(config: ^Selection, record: Record) -> bool {
	return record.kind == 1 && record.value >= config.minimum
}

next_selected :: proc(source: Source($I), select: proc(^$C, Record) -> bool, config: ^C) -> (I, bool, Error) {
	for {
		item, ok, err := source.next(source.state)
		if err != .None || !ok {
			return {}, false, err
		}
		record, decode_err := source.decode(&item)
		if decode_err != .None {
			source.release(&item)
			return {}, false, decode_err
		}
		if select(config, record) {
			return item, true, .None
		}
		source.release(&item)
	}
}

Refusal :: struct($T: typeid) {
	item:  T,
	cause: Error,
}

Store :: struct($T: typeid) {
	items: [dynamic]T,
	limit: int,
}

store_insert :: proc(store: ^Store($T), item: T) -> (Refusal(T), bool) {
	if len(store.items) >= store.limit {
		return Refusal(T){item, .Policy}, false
	}
	if _, allocation_err := append(&store.items, item); allocation_err != .None {
		panic("store allocation failed")
	}
	return {}, true
}
