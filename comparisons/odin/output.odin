package comparison

Progress :: struct {
	accepted: int,
	error:    Error,
}

// This permits short successful writes, unlike stricter standard writer APIs.
Writer :: struct {
	state: rawptr,
	write: proc(rawptr, []u8) -> Progress,
	flush: proc(rawptr) -> Error,
}

write_all :: proc(writer: Writer, input: []u8) -> Progress {
	done := 0
	for done < len(input) {
		step := writer.write(writer.state, input[done:])
		assert(step.accepted >= 0 && step.accepted <= len(input) - done)
		done += step.accepted
		if step.error != .None {
			return {done, step.error}
		}
		if step.accepted == 0 {
			return {done, .No_Progress}
		}
	}
	return {done, .None}
}

Memory :: struct {
	storage:        [8]u8,
	written:        int,
	allowance:      int,
	flush_failures: int,
	flushes:        int,
}

memory_write :: proc(state: rawptr, input: []u8) -> Progress {
	m := cast(^Memory)state
	if len(input) == 0 {
		return {0, .None}
	}
	if m.allowance == 0 {
		m.allowance = -1
		return {0, .Refused}
	}
	n := min(len(input), len(m.storage) - m.written)
	if m.allowance > 0 {
		n = min(n, m.allowance)
	}
	if n == 0 {
		return {0, .No_Space}
	}
	copy(m.storage[m.written:], input[:n])
	m.written += n
	if m.allowance > 0 {
		m.allowance -= n
	}
	return {n, .None}
}

memory_flush :: proc(state: rawptr) -> Error {
	m := cast(^Memory)state
	m.flushes += 1
	if m.flush_failures > 0 {
		m.flush_failures -= 1
		return .Downstream
	}
	return .None
}

memory_writer :: proc(m: ^Memory) -> Writer {
	return {m, memory_write, memory_flush}
}

Prefix_Error :: struct {
	writer: Writer,
	armed:  bool,
}

prefix_write :: proc(state: rawptr, input: []u8) -> Progress {
	p := cast(^Prefix_Error)state
	if p.armed && len(input) > 0 {
		p.armed = false
		step := p.writer.write(p.writer.state, input[:1])
		if step.error == .None {
			step.error = .Refused
		}
		return step
	}
	return p.writer.write(p.writer.state, input)
}

prefix_flush :: proc(state: rawptr) -> Error {
	p := cast(^Prefix_Error)state
	return p.writer.flush(p.writer.state)
}

Buffered :: struct {
	sink:    Writer,
	bytes:   [2]u8,
	pending: int,
	live:    bool,
}

new_buffered :: proc(sink: Writer) -> Buffered {
	return {sink = sink, live = true}
}

drain :: proc(b: ^Buffered) -> Progress {
	assert(b.live)
	progress := write_all(b.sink, b.bytes[:b.pending])
	copy(b.bytes[:], b.bytes[progress.accepted:b.pending])
	b.pending -= progress.accepted
	return progress
}

buffer_write :: proc(state: rawptr, input: []u8) -> Progress {
	b := cast(^Buffered)state
	assert(b.live)
	if len(input) == 0 {
		return {0, .None}
	}
	if b.pending == len(b.bytes) {
		progress := drain(b)
		if progress.error != .None {
			// The prefix belongs to OLD pending bytes, not to this call's input.
			return {0, progress.error}
		}
	}
	n := copy(b.bytes[b.pending:], input)
	b.pending += n
	return {n, .None}
}

buffer_flush :: proc(state: rawptr) -> Error {
	b := cast(^Buffered)state
	progress := drain(b)
	if progress.error != .None {
		return progress.error
	}
	// An empty buffer still owes downstream flush on every completion retry.
	return b.sink.flush(b.sink.state)
}

buffer_writer :: proc(b: ^Buffered) -> Writer {
	return {b, buffer_write, buffer_flush}
}

Finish_Error :: struct {
	output: ^Buffered,
	cause:  Error,
}

into_flushed :: proc(b: ^Buffered) -> (Writer, Finish_Error, bool) {
	err := buffer_flush(b)
	if err != .None {
		return {}, {b, err}, false
	}
	sink := b.sink
	b.live = false
	b.sink = {}
	return sink, {}, true
}

Completion :: struct($T: typeid) {
	value:       T,
	sink:        Writer,
	failed:      Finish_Error,
	error:       Error,
	body_failed: bool,
}

with_buffer :: proc(
	output: ^Buffered,
	state: ^$C,
	body: proc(^C, ^Buffered) -> ($T, Error),
	dispose: proc(^C, T),
) -> Completion(T) {
	value, err := body(state, output)
	if err != .None {
		output.pending = 0
		output.live = false
		output.sink = {}
		return {error = err, body_failed = true}
	}
	sink, failure, ok := into_flushed(output)
	if !ok {
		dispose(state, value)
		return {failed = failure, error = failure.cause}
	}
	return {value = value, sink = sink}
}
