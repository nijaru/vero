# Numeric composition mutations

Apply to [the complete libraries and callers](README.md), not isolated expressions.
These are design expectations, not compiler results.

## Arithmetic and parse policy

- Replace checked multiply-by-ten with checked shifts by three and one plus add.
  For U64 prefix 2305843009213693952 the shifts lose bits and their sum succeeds;
  multiplying by ten must overflow. try_shl checks counts, not mathematical result.
- Multiply before checking the next byte. MAX followed by `x` would report overflow
  instead of BadDigit(20). Keep byte validation before arithmetic for this parser.
- Validate all decimal grammar before accumulation. This is a legitimate different
  application policy/pass cost: MAX+1 followed by `x` would then prefer syntax over
  overflow. Do not call it a behavior-preserving helper extraction.
- Reject every input longer than twenty bytes. This incorrectly rejects arbitrarily
  many leading zeros. The twenty-byte output bound is not an input-length limit.
- Use a sign, Unicode digit, whitespace or repaired text. This parser deliberately
  rejects it; source literal grammar and UTF-8 validity do not imply decimal grammar.
- Hoist `1 << 63` into `let source: U64` before U64.try_from(source). It changes
  source typing from the default I64 of the original argument and changes the value.
- Convert each whole U64 to Usize for formatting. That needlessly loses portable
  values on narrower targets. Only the bounded cursor/index needs resident size.

## Generic extraction and failure ownership

- Compare read with read_via_fold, a contextually typed closure forwarding add_field,
  or a nominal callable with the same public call contract. Do not add Copy, static,
  CheckedAdd or a private-body permission summary to make the wrapper work.
- Install count before attempting sum. Failure then leaves an incremented count;
  the generic fold must return that actual mutated state, not reconstruct old state.
- Capture state and iterator into an owning map_err callback. Their acquisition is
  unconditional even on success, so they are unavailable for the next loop iteration.
  Keep the consuming match in fold.run.
- Expect the failed item in the returned remainder. next already removed it; the
  callback may transfer it into E or destroy it. Resume policy must account for that.
- Resume with a fresh mutable callback and assume its private counter/resources were
  preserved. This fold consumed F and cleaned it up. Borrow F or return it for a
  genuinely callback-preserving alternative; no new effect mechanism is necessary.
- Have E retain the fresh borrowed state slot. Its fixed type is outside that call
  origin; accepting it would invalidate ordinary exclusive state reuse. E may retain
  actual independent borrowing transported by an owned item instead.
- Read a particular parent drop counter while other generic-returned owners live.
  Numeric payloads do not prove which supplier they retain. Use actual carrier
  accessors, then read parents only after every potential retainer is disposed.

## Formatting and completion

- Return ByteView into a local Digits array instead of its owned record. It dangles;
  use the existing receiver-borrowed view while its owner remains alive.
- Replace temporary Digits arguments with named owners spanning append calls. This
  preserves this result, but does not establish general lifetime/cleanup equivalence.
- Retry the whole report after an accepted-prefix error. It duplicates data. Keep
  the same owned report/cursor and the same live buffered writer, submitting only
  the suffix; the writer may already retain accepted bytes absent from the sink.
- Treat a nested drain's accepted count as new report input. The writer can emit old
  pending bytes while accepting zero new bytes; preserve each layer's coordinates.
- Add a flush inside send, or mark completed on buffer acceptance. Either changes the
  explicit completion policy. Empty report suffix does not suppress downstream flush.
- Rerun read/format on output failure. Earlier consumption or user callbacks need not
  be repeatable, and already emitted bytes are not rolled back.
- Force a zero-progress writer: existing write_all must return NoProgress, not loop;
  this wrapper retains its unchanged cursor. Preserve the typed error, not a fallback.
