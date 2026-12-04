# Numeric composition mutations

Apply to [the complete libraries and callers](README.md), not isolated expressions.
These are design expectations, not compiler results.

## Arithmetic and parse policy

- Replace checked multiply-by-ten with checked shifts by three and one plus add.
  For u64 prefix 2305843009213693952 the shifts lose bits and their sum succeeds;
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
- Replace the explicit i64 source in checked_numeric_rules by an explicitly u64
  shift. It changes the operation's source domain and conversion outcome. A bare
  `u64.try_from(1 << 63)` instead defaults its shift to int: native64 produces the
  signed minimum and OutOfRange, while native32 traps on the shift count. The
  destination conversion does not retarget that arithmetic.
- Materialize u8.try_from with an explicit fn(u64)->Result[u8,NumericError] interface,
  or use u8.try_from[u64] directly. Preserve the same source-domain conversion.
  A bare generic source has no implicit Integer/Float requirement; supply the
  conversion callback or a public trait operation rather than rechecking its body.
- Convert each whole u64 to int for formatting. That needlessly loses portable
  values on narrower targets. Only the bounded cursor/index needs resident size.

## Bounded file input

Use [the application loader and path control](application/README.md) with the
[filesystem contract](../../stdlib.md#files-and-standard-streams).

- Project the same ObservedPath twice to size then open. Its counter would be two,
  not one; metadata convenience does not grant permission to replay projection.
- Open the prefix before an embedded NUL or silently replace invalid host spelling.
  Reject as InvalidPath before host I/O instead. Unix non-NUL byte names remain
  byte-preserving; Text and TextView do not repair arbitrary path bytes.
- Return a path view in `IoError`. The paths.vro local backing has ended before the
  error is inspected; the standard owned error must not retain that loan.
- Use limit zero with an empty/nonempty file: only the empty file can succeed.
  A negative limit returns TooLarge before opening, not before evaluation of the
  call's arguments. An eager path projection still occurs once. A positive cap
  limits accepted length, not peak capacity or a consistent snapshot.
- Retry after an error by reopening the path. That is a new read with ordinary
  projection/host effects, not continuation of an undisclosed partial buffer.
  Successful read does not certify successful best-effort handle release.

## Scalar byte typing

- Replace `b'0'` with numerical 48 under the same u8 context. Runtime meaning stays
  the same, but the ASCII encoding becomes less visible. Replacing radix 10 or an
  offset/capacity with a character-looking literal would obscure a number instead.
- Send `b'9'` through byte_identity with its T = int default, materialize the
  function with a u8 interface, or retain the result before another use. T remains
  u8; a wider expected output conflicts rather than retyping this literal. Widen
  explicitly in an ordinary expression; primitive conversion calls remain outside
  bounded const evaluation. Static calls require an explicitly eligible scalar
  const fn and closed arguments, as in the digit formatter.
- Match an int/u16 with `b'0'` or a byte-literal range. Reject the type mismatch, not
  the pattern syntax or a supposedly out-of-range value. Use ordinary numerical
  patterns for that wider type. An integer bound next to a byte bound is u8.
- Use `b'é'`, empty/multiple contents, raw controls/newlines, a malformed hex escape,
  Unicode/octal escapes or a suffix. Reject at the scalar byte literal; do not
  select a codepoint, first UTF-8 byte, replacement or contextual integer type.
  `b'\xe9'` remains one raw byte; `b"é"` is the different two-byte view.
- Borrow `b'0'` into a result requiring `'static`. It is an ordinary temporary
  u8, not static descriptor backing. Existing temporary/loan rules must reject an
  escape that would also fail for a numerically spelled u8 value.

## Generic extraction and failure ownership

- Compare read with read_via_fold, a contextually typed closure forwarding add_field,
  or a nominal callable with the same public call contract. Do not add Copy, static,
  CheckedAdd or a private-body permission summary to make the wrapper work.
- Materialize add_watched or keep_failed as a function value. Fix their declared
  the counter's lifetime from the state/item type while keeping the outer state borrow
  fresh. Do not skip that origin's explicit argument slot with a type argument,
  identify it with the fresh call origin, or promote a fixed instance to universal.
- Install count before attempting sum. Failure then leaves an incremented count;
  the generic fold must return that actual mutated state, not reconstruct old state.
- Capture state and iterator into an owning map_err callback. Their acquisition is
  unconditional even on success, so they are unavailable for the next loop iteration.
  Keep the consuming match in fold.try_run.
- Expect the failed item in the returned remainder. next already removed it; the
  callback may transfer it into returned state, E or continuing external storage,
  or destroy it. Resume policy must account for the actual transfer. In
  fold_recovers_item_in_state, discarding state loses the saved owner even though
  the integer error carries no item.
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

## Inherited implementation headers

- Repeat every inherited parameter/result annotation. Keep the same checked input
  acquisition, origins, labels, generic defaults and cleanup. Omitting the result
  does not choose void or infer a more convenient return from the body.
- Remove Out's method-binder list and writer's Out annotation from Number.debug,
  keeping the mut writer binding and local fnptr type. Out is no longer a body name;
  do not import the trait's binder spelling instead.
  Rename the declaration's writer binder independently of Out. Acceptance must not
  change. An enclosing W remains that outer W, not an alias for a hidden method W.
- Turn the universally quantified invocation lifetime into a single fixed invocation borrow.
  Taking one type instantiation does not make its invocation origins monomorphic;
  fragment emission must remain callable through distinct short writer reborrows.
- Complete an annotation's omitted origins using free-function defaults instead of
  its trait requirement. This must not merge separate Equal input origins, detach
  a decoded Record from its frame or lengthen a source item's call borrow.
- Read Drop's mut self as an owned mutable value, or Add's var self as a target
  borrow. They are different ordinary binding forms over the inherited input.
  A rigid generic T cannot become a reference merely because a mut binding wants one.
- Rename Sink's local bytes parameter and call `sink.write_all(bytes: ...)`.
  Reject the label, not the implementation: Write still publishes input. Keep
  positional delivery and reverse-position cleanup regardless of local names.
- Remove Threshold.make's explicit opaque Copy return. Public_copy must then
  reject reuse; the private closure being Copy is not a published promise. Adding
  an explicit closed opaque annotation to a borrowed return must still forbid
  retained nonstatic dependencies; only a wholly omitted result inherits permissions.
- Omit a required method, add an unknown member, narrow its generic domain or add
  stronger input bounds. Header inheritance supplies no default body or extra
  proof. A free/inherent function or trait declaration still needs a complete interface.

## Shared diagnostic derivation

- Infer a Debug requirement from every generic parameter rather than actual stored
  field types. Phantom arguments add none; `Envelope[T]: 's` requirement belongs to
  its formatter impl, not every construction. Known unsupported concrete fields
  diagnose, as do conditional requirements that cannot be published without private
  identities. A manual formatter can choose explicit redaction instead.
- Omit a private field, copy an affine field, walk another type's hidden layout or
  grant a narrower access envelope because its manual formatter ignores the counter.
  The marker discloses all its own fields; nested calls retain ordinary shared access.
  A suspended exclusive child can still prevent formatting the containing value.
- Give Bytes/ByteView a byte-string presentation while List[u8]/ref Slice[u8] print
  numeric elements. They are aliases. fmt.bytes is the explicit borrowed adapter,
  not a type-policy exception, validation, copy or lifetime extension.
- Change Write.Error into a universal code, reconstruct an owned error, flush on
  formatting success, or release an output on failure. Forward the actual error;
  a returned resource can retain its loan after the sink is destroyed.
- Treat nested accepted counts as whole-format byte positions or retry after them.
  The partial-output case deliberately becomes EnEnvelope on whole retry. Only
  the application encoder keeps a resumable cursor. Success is UTF-8; a failing
  byte prefix need not end at a scalar boundary.
- Insert hidden truncation/depth budgets or a heap Text builder into generated code.
  Use a stated bounded sink when needed; field/manual/sink effects remain ordinary.
  Debug output is not a stable wire format or a guarantee arbitrary callbacks finish.

For [exact text output](application/README.md#exact-text-on-an-ordinary-writer):

- Append a bare text argument to `print_to`. It is another value, never `sep` or
  `end`. Passing the pack itself by its label rejects; forwarding it with
  `...values` preserves the number and order of elements.
- Replace a later option expression in the refusal control with an early exit.
  Earlier argument effects remain, but no byte-writer call occurs. Do not
  interleave evaluating the printed values with rendering them.
- Ask a `Display` implementation to pass a raw `ByteView` to `write_text`, or a
  `TextSink` to retain the fresh request in its error. Both reject: the fragment
  must be validated and its temporary borrow must not escape. An error carrying
  independent sink state is still allowed.

## Fixed operator contracts

- Replace `ref left + ref right` with `left + right` when only the borrowed implementation
  matches. Reject rather than inserting borrows, clones or a return-type-selected
  implementation. Owning Number+u64 is a different published operation.
- Write `fn twice[T: ops.Add[Output=T]](value:T) -> T { value + value }` without Copy.
  Its first acquisition moves unknown T; a later i64 specialization cannot rescue
  the second. Require positive Copy evidence or supply two actual owned values.
- Expect u64 directly from borrowed addition or expect owning failure to become
  NumericError. Output is the selected associated type; match/propagate it explicitly.
  An error containing Number cannot be replaced with a reconstructed placeholder.
- Capture self in an owning map_err while still needing it on successful offset
  addition. That moves self on both paths. The consuming match protects actual
  ownership, including custom Drop; do not extract its counter field.
- Dispose the original Number's parent counter while Refused still holds Number.
  The loan is retained by the real owner; pure NumericError and Refused have different
  dependencies. A temporary borrowed operand may die once its pure result is protected.
- Read Number+u64 as permission for u64+Number, or Number==u64 as u64==Number.
  No commutative or reverse implementation is synthesized. Qualified/function-value
  calls use ordinary shared-input borrowing, not a reverse implementation or an
  operator-specific permission.
- Implement PartialOrder without its Equal requirement, or derive order from Equal
  alone. The first lacks a public capability; the second invents one. Satisfying
  the requirement does not prove agreement or permit effect-erasing optimizations.
- Expand <= into `< or ==`, reverse operands for >, or use `not (left < right)` for >=.
  These can change dispatch/effects, and negation makes unordered inputs true.
  Preserve one left-method invocation and the explicit result table.
- Rank intervals solely by low endpoint while equality still compares both endpoints.
  This is a different comparator policy, not an equivalent PartialOrder. Use an
  explicit ranking comparator instead of claiming equality agreement.
- Force Shl's default Rhs=Self onto an already typed u64 count for a u8 operand.
  Defaults select omitted declaration arguments, not operator operand conversions.

## Compound updates

- Expand values[index()] += rhs into repeated destination expressions or a
  value-producing Add plus replacement. The index runs once before rhs; AddAssign
  need not provide Add, return Self or support Copy. A custom-Drop owner remains
  initialized rather than being extracted/reconstructed.
- Evaluate RHS before selecting the destination, or retarget it after rebinding an
  independent owned descriptor. The trace is 1,2, not 2,1; selected a becomes 16,
  not b becoming 18. Borrowed descriptor-slot leases can still forbid rebinding.
- Write x += { x = 7; 2 }, move the target on RHS, grow its container, or retain an
  overlapping reference as RHS. Reject at preparation/activation even for primitives
  or a privately harmless implementation. A temporary scalar read is different.
- Use += on an immutable binding, borrow out an affine target to call owning Add,
  invent a writable mut descriptor slot, or install a default/sentinel. Require
  the actual target access and fixed in-place implementation. *pointer updates
  its referent; pointer as a target has the reference type as Self.
- Return Result from an AddAssign method or use += where a value expression is
  required. It is a void-returning operation in statement syntax. Recoverable
  failure remains explicit, and RHS try still targets the enclosing function.
- Replace try_add_assign or Totals.add preflight with += and expect a recoverable
  error or count/sum rollback. Primitive overflow traps in both build profiles;
  user methods have their stated effects, not a synthesized transaction.
- Keep an abandoned reservation through guard cleanup, invoke the operation after
  RHS try, or dispose the target/owned RHS twice. Cancel before crossed cleanup;
  retain completed trace effects and loans kept by ordinary stores. Cleanup
  remains non-publishing.
- Force ShlAssign's Rhs default onto a typed u64 count for u8, permit floating
  remainder/bitwise assignment, or infer automatic forwarding through references.
  Primitive availability matches the binary operators; no extra operation is implied.

## Required-field helper extraction

- Read ok_or's error argument as conditional on a missing field. It is evaluated
  and acquired even for Some. A resource-bearing/fallible constructor can therefore
  change success-path behavior; use an ordinary consuming match when that is not
  the intended policy, rather than inventing Option propagation or lazy captures.
- Inline required-field lookup into the parsing loop so the left value is parsed
  before checking that right exists. Malformed left plus missing right must still
  report Missing("right"); helper extraction does not change error precedence.
- Treat required's static name as a candidate for result elision or make a descriptor's
  local storage static because its data is static. The returned value follows the
  document, while the error's retained name is explicitly static.

## Named calls, pipes and interrupted preparation

- Map pick's labels using target-local first/second instead of public left/right.
  Its named arguments belong to the function-value interface. Keep written right/left
  evaluation while delivering in positional order; labels are not overload selectors.
- Repeat a marked/positional slot by name, use a missing public label, or add a
  positional argument after a named one. Reject rather than inventing another mapping.
- Evaluate the pipe's callable before its input. The 3/4/5 trace changes; ordinary
  calls and pipes deliberately have different preparation sequences.
- Remove a slot and fall back to the first argument, infer a target from arity,
  or allow two slots for a Copy input. Each stage requires one explicit argument
  marker; it is not a topic variable or an implicit partial application.
- Treat a dot RHS as replacing its written receiver with the input, or give a
  callable field a method receiver. Trace.mark's named value slot and Relay.forward's
  marked first ordinary parameter expose these wrong deliveries.
- Ban eager nested receiving calls and split the last pipe_argument_slots case into
  two stages. Its input/outer-callable/outer-argument/inner-argument trace changes
  from 1,2,3,4 to 1,4,2,3 despite returning 7. Do not call that a preserved refactor.
  On refusal before invocation, also preserve the [prepared-owner order](../../spec/04-control-and-errors.md#named-arguments-and-explicit-slot-pipes):
  passing the marker does not move the input into a nested preparation region.
- Put the selected call inside a conditional, short-circuit operand, or deferred
  body. One textual slot does not guarantee eager, once-only delivery. Ordinary
  unrelated RHS expressions may still use those constructs.
- Activate as soon as input preparation completes. The input-only expect_sum
  pipe still has to evaluate its factory before activation. Protect the selected
  place throughout; a factory write/move/replacement is not allowed merely because
  the final call has not started. Returning a callback that retains a shared view
  into that same target also blocks activation; copying the scalar is different.
- Wrap the input mut in a block, bind it first, or route it through a preceding
  identity call, then expect the deferred reservation to survive. Those produce
  actual descriptors. With `fn identity[T](value:T)->T { value }`, a first pipe
  activates its own input before returning; a second acquires the returned value.
- Pipe move parent, then reuse parent in the factory/arguments: the forced transfer
  invalidates it. A plain descriptor place at a known exclusive input reserves
  a child, as does explicit `mut parent.*`. Temporary shared reads can finish
  before activation. No failed-access retry or
  retroactive reservation of a returned reference is permitted.
- Pipe a temporary Digits.view() through identity and bind the returned view beyond
  that expression. The temporary owner still dies at its ordinary boundary. A
  hidden let, inserted block or hoisted owner is not automatically equivalent.
- Keep the pipe input as a reservation after its selected call has invoked, or
  defer its activation until an enclosing call. The delivered value and every
  loan-bearing result wrapper now follow ordinary public contracts. A later RHS
  failure cannot erase a loan still retained by a result or continuing slot.
- On try failure, skip prepared-owner cleanup, invoke commit anyway, or keep the
  cancelled reservation during OnDrop. These respectively leak/delay the actual
  Number, change sum, or reject the required guard effect. Preserve the protected
  error and actual resources; cancellation is not rollback or loan erasure.
- Clean a consuming environment before its remaining parameters, or destroy it
  twice as both a parameter and caller auxiliary. It is the distinguished first
  receiver. Borrowed environments are not destroyed by invocation; their temporary
  owners still clean at the caller region if not transferred.
- Apply reverse named-argument completion to a successful callee's parameter cleanup.
  Named second/first preparation reverses to first/second on abandonment, whereas
  normal reverse-position cleanup is second/first, then a consumed environment.
