import Writer
import Source
import Store

Tests := [].{}

# Draining OLD pending bytes may accept a prefix but must accept zero NEW bytes
# on error. Retry starts with the exact still-pending suffix, not the old prefix.
expect {
	filled = Writer.write_all(Writer.buffered(Writer.memory(1, 0, False)), [10.U8, 20.U8])
	failed = Writer.write(filled.buffer, [30.U8])
	retry = Writer.write_all(failed.buffer, [30.U8])
	completed = Writer.finish(retry.buffer)
	failed.failed and failed.accepted == 0 and failed.buffer.pending == [20] and
		failed.buffer.sink.output == [10] and completed.buffer.sink.output == [10, 20, 30]
}

# Cumulative acceptance belongs to the NEW input, so retry uses that exact
# suffix even after an intermediate drain accepted part of the OLD buffer.
expect {
	input = [65.U8, 66, 67, 68]
	failed = Writer.write_all(Writer.buffered(Writer.memory(1, 0, False)), input)
	retried = Writer.write_all(failed.buffer, input.drop_first(failed.accepted))
	completed = Writer.finish(retried.buffer)
	failed.failed and failed.accepted == 2 and failed.buffer.pending == [66] and
		completed.buffer.sink.output == input
}

# A single short write can accept data and report failure in the same call.
expect {
	result = Writer.all_sink(Writer.memory(-1, 0, True), [10.U8, 20.U8])
	result.failed and result.accepted == 1 and result.sink.output == [10]
}

# Completion must call the underlying flush even when the prior drain emptied
# the buffer. An empty pending suffix is not proof that completion succeeded.
expect {
	filled = Writer.write_all(Writer.buffered(Writer.memory(-1, 1, False)), [10.U8, 20.U8])
	failed = Writer.finish(filled.buffer)
	retried = Writer.finish(failed.buffer)
	failed.failed and failed.buffer.pending.is_empty() and !retried.failed and retried.buffer.sink.flushes == 2
}

# Selection returns the real frame token; repeated reads use the released pool.
expect {
	(source, selected) = Source.selected(Source.create([2.U8, 0, 3, 2, 1, 10, 2, 1, 20]), |message| message.kind == 1)
	match selected {
		Ok(Item(item)) => {
			refusal = Store.insert([], 0, item)
			match refusal {
				Err(refused) => {
					returned = Source.release(source, refused.item)
					(again, next) = Source.selected(returned, |message| message.value >= 20)
					match next {
						Ok(Item(frame)) => {
							decoded = Source.decode(again, frame)
							final = Source.release(again, frame)
							decoded == Ok({ kind: 1.U8, value: 20.U8, len: 2.U64 }) and final.returns == 3
						}
						_ => False
					}
				}
				Ok(_) => False
			}
		}
		_ => False
	}
}
