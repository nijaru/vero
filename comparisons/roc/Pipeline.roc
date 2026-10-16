import pf.Host
import Source
import Store
import Writer

Pipeline := [].{
	account = |stats, accepted, value| { calls: stats.calls + 1, accepted: stats.accepted + (if accepted 1 else 0), sum: stats.sum + (if accepted value.to_u64() else 0) }

	factory = |minimum| |record| record.kind == 1 and record.value >= minimum

	process = |input, minimum, limit| {
		var $source = Source.create(input)
		var $stats = { calls: 0.U64, accepted: 0.U64, sum: 0.U64 }
		var $rows = []
		var $buffer = Writer.buffered(Writer.memory(-1, 0, False))
		var $checksum = 0.U64
		var $error = ""
		var $refused = { value: 0, payload: [] }
		var $done = False
		select = factory(minimum)
		while !$done {
			(source, selected) = Source.selected($source, select)
			$source = source
			match selected {
				Err(error) => {
					$error = error
					$done = True
				}
				Ok(End) => {
					$done = True
				}
				Ok(Item(item)) => {
					record = match Source.decode($source, item) {
						Ok(decoded) => decoded
						Err(_) => crash "selected item failed decoding"
					}
					$stats = account($stats, False, record.value)
					# Explicit row ownership copy; iteration appends into a new
					# list rather than retaining the reusable scratch list.
					var $payload = []
					for byte in $source.scratch.take_first(record.len) {
						$payload = $payload.append(byte)
					}
					row = { value: record.value, payload: $payload }
					match Store.insert($rows, limit, row) {
						Err(refusal) => {
							$error = refusal.cause
							$refused = refusal.item
							$done = True
						}
						Ok(rows) => {
							$rows = rows
							written = Writer.write_all($buffer, [record.value])
							$buffer = written.buffer
							if written.failed {
								$error = "Write"
								$done = True
							} else {
								$stats = account($stats, True, record.value)
								for byte in $source.scratch.take_first(record.len) {
									$checksum = $checksum + byte.to_u64()
								}
							}
						}
					}
					$source = Source.release($source, item)
				}
			}
		}
		if $error == "" {
			finished = Writer.finish($buffer)
			$buffer = finished.buffer
			if finished.failed {
				$error = "Finish"
			}
		}
		{ source: $source, stats: $stats, rows: $rows, buffer: $buffer, checksum: $checksum, error: $error, refused: $refused }
	}

	finish_held! = |buffer, success, destroy!| {
		finished = Writer.finish(buffer)
		if finished.failed {
			closed = destroy!(success)
			Err({ buffer: finished.buffer, destroyed: if closed 1.U64 else 0.U64 })
		} else {
			Ok({ buffer: finished.buffer, success })
		}
	}

	run! = |name, input| {
		if name == "completion_failure_destroys_success" {
			held = Host.duplicate!(0)
			if held < 0 {
				return Err(Io)
			}
			written = Writer.write_all(Writer.buffered(Writer.memory(-1, 1, False)), [9.U8])
			completion = finish_held!(written.buffer, held, |fd| Host.close!(fd) == 0)
			match completion {
				Err(failure) => {
					if failure.destroyed != 1 {
						return Err(Io)
					}
					return Ok(Json.to_str({ output: failure.buffer.sink.output, destroyed: failure.destroyed, flushes: failure.buffer.sink.flushes, pending: failure.buffer.pending }))
				}
				Ok(success) => {
					_ = Host.close!(success.success)
					return Err(Io)
				}
			}
		}
		Ok(run(name, input))
	}

	run = |name, input| {
		if name == "borrowed_refusal" {
			source = Source.checkout(Source.create(input))
			item = { token: source.checkouts, len: 4 }
			refused = match Store.insert([], 0, item) {
				Err(failure) => failure.item
				Ok(_) => crash "expected refusal"
			}
			changed = { ..source, scratch: Source.put(source.scratch, 0, 7) }
			returned = Source.release(changed, refused)
			again = Source.checkout(returned)
			value = Source.at(again.scratch, 0)
			final = Source.release(again, { token: again.checkouts, len: 4 })
			return Json.to_str({ refused_identity: refused.token == item.token, reused: !final.live, value })
		}
		if name == "partial_write_retry" or name == "error_with_prefix_retry" or name == "empty_buffer_retries_flush" {
			sink = Writer.memory(if name == "partial_write_retry" 1 else -1, if name == "empty_buffer_retries_flush" 1 else 0, name == "error_with_prefix_retry")
			written = Writer.write_all(Writer.buffered(sink), [10.U8, 20.U8])
			failed = Writer.finish(written.buffer)
			retried = Writer.finish(failed.buffer)
			return Json.to_str({ accepted_before_retry: failed.buffer.sink.output.len(), pending_before_retry: failed.buffer.pending, output: retried.buffer.sink.output, flushes: retried.buffer.sink.flushes })
		}
		result = process(input, if name == "threshold" 20 else 10, if name == "refused_item" 1 else 8)
		if name == "success" or name == "threshold" {
			checked = Source.checkout(result.source)
			changed = { ..checked, scratch: Source.put(checked.scratch, 3, 99) }
			returned = Source.release(changed, { token: changed.checkouts, len: 4 })
			again = Source.checkout(returned)
			backing = Source.at(again.scratch, 3)
			final = Source.release(again, { token: again.checkouts, len: 4 })
			return Json.to_str({ accepted: result.stats.accepted, sum: result.stats.sum, checksum: result.checksum, audit_calls: result.stats.calls, frames: final.frames, rows: result.rows, output: result.buffer.sink.output, flushes: result.buffer.sink.flushes, reused: backing == 99, backing, checkouts: final.checkouts, returns: final.returns })
		}
		reusable = !result.source.live
		if name == "refused_item" {
			return Json.to_str({ error: result.error, refused: result.refused, rows: result.rows, accepted: result.stats.accepted, sum: result.stats.sum, audit_calls: result.stats.calls, output: result.buffer.sink.output, pool_reusable: reusable })
		}
		Json.to_str({ error: result.error, cursor: result.source.cursor, rows: result.rows, output: result.buffer.sink.output, pool_reusable: reusable })
	}
}

expect {
	result = Pipeline.process([2.U8, 1, 10, 1, 0], 10, 8)
	result.error == "WrongLength" and result.buffer.pending == [10] and
		result.buffer.sink.output.is_empty() and result.buffer.sink.flushes == 0 and
			!result.source.live and result.source.checkouts == result.source.returns
}
