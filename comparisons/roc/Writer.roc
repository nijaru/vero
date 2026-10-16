Writer := [].{

	# Pure state threading makes all accepted-prefix and failure state explicit.
	memory = |allowance, flush_failures, prefix_error| {
		output: [],
		allowance,
		flush_failures,
		prefix_error,
		flushes: 0.U64,
	}
	buffered = |sink| { sink, pending: [] }

	some = |sink, input| {
		zero : U64
		zero = 0
		one : U64
		one = 1
		if input.is_empty() {
			return { sink, accepted: zero, failed: False }
		}
		if sink.allowance == 0 {
			return { sink: { ..sink, allowance: -1 }, accepted: zero, failed: True }
		}
		byte = match input.first() {
			Ok(first) => first
			Err(ListWasEmpty) => crash "empty write passed the length check"
		}
		next = { ..sink, output: sink.output.append(byte), prefix_error: False, allowance: if sink.allowance > 0 sink.allowance - 1 else sink.allowance }
		{ sink: next, accepted: one, failed: sink.prefix_error }
	}

	all_sink = |sink, input| {
		var $sink = sink
		var $accepted = 0
		for _ in input {
			result = some($sink, input.drop_first($accepted))
			$sink = result.sink
			$accepted = $accepted + result.accepted
			if result.failed {
				return { sink: $sink, accepted: $accepted, failed: True }
			}
		}
		{ sink: $sink, accepted: $accepted, failed: False }
	}

	drain = |buffer| {
		result = all_sink(buffer.sink, buffer.pending)
		{ buffer: { sink: result.sink, pending: buffer.pending.drop_first(result.accepted) }, failed: result.failed }
	}

	write = |buffer, input| {
		if input.is_empty() {
			return { buffer, accepted: 0, failed: False }
		}
		ready = if buffer.pending.len() == 2 drain(buffer) else { buffer, failed: False }
		if ready.failed {
			return { buffer: ready.buffer, accepted: 0, failed: True }
		}
		count = U64.min(2 - ready.buffer.pending.len(), input.len())
		{ buffer: { ..ready.buffer, pending: ready.buffer.pending.concat(input.take_first(count)) }, accepted: count, failed: False }
	}

	write_all = |buffer, input| {
		var $buffer = buffer
		var $accepted = 0
		while $accepted < input.len() {
			result = write($buffer, input.drop_first($accepted))
			$buffer = result.buffer
			$accepted = $accepted + result.accepted
			if result.failed {
				return { buffer: $buffer, accepted: $accepted, failed: True }
			}
		}
		{ buffer: $buffer, accepted: $accepted, failed: False }
	}

	finish = |buffer| {
		result = drain(buffer)
		if result.failed {
			return result
		}
		sink = result.buffer.sink
		failed = sink.flush_failures > 0
		{ buffer: { ..result.buffer, sink: { ..sink, flushes: sink.flushes + 1, flush_failures: if failed sink.flush_failures - 1 else 0 } }, failed }
	}

}

expect {
	first = Writer.write_all(Writer.buffered(Writer.memory(1, 0, False)), [10, 20])
	failed = Writer.finish(first.buffer)
	retried = Writer.finish(failed.buffer)
	failed.failed and failed.buffer.pending == [20] and retried.buffer.sink.output == [10, 20]
}
