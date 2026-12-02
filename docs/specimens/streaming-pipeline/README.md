# Borrowed-buffer pipeline stress test

**Design-only source, not runnable or compiler-qualified.** This stresses the
[chosen core](../../core-design.md) with complete libraries and failure paths, not
a feature showcase or a second specification. No `vero check/run` command is currently
expected to succeed. Composition failures may reopen the core; expected outcomes must
not be weakened merely to fit the compiler.

## Read the program

Start with [the driver](main.vro), then follow the implementations:

| Module | Responsibility |
|---|---|
| [pipeline](pipeline/lib.vro) | Generic filtering/processing, direct consuming capture, repeated accounting callback |
| [stream](stream/lib.vro) | Length-prefixed input, borrowed frame family, borrowed decoding |
| [pool](pool/lib.vro) | Generic checkout, explicit release or detachment |
| [store](store/lib.vro) | Owned row construction, generic fallible insertion, actual refused owner |
| [io](io/lib.vro) | Short-writing sink, buffering, progress, retry and explicit buffer completion |
| [collection](collection/lib.vro) | Borrowed-source collection with current-candidate errors and an owned-row insertion callback; a separate application recovery policy |
| [retained](retained/lib.vro) | Application-level completion retry that keeps the actual successful value; not another standard API |
| [faults](faults/lib.vro) | Adapter returning an accepted prefix and error in the same write |

A packet is one u8 length followed by that many bytes. A valid message has exactly
two payload bytes: kind and value. Kind 1 with value at least the configured minimum
is selected. Payloads are borrowed during processing, then explicitly copied into
owned row storage with `Bytes.try_extend_from_slice`; that allocation is not
disguised as a zero-copy operation. Full preflight replaces incremental payload
insertion, so allocator/refusal timing is not claimed identical. Both routes return
an allocation error or the actual independent owned copy; neither returns partial
payload progress or mutates the borrowed input.
Each selected value is also written as one output byte. The payload checksum sums bytes
modulo 2⁶⁴ after both accounting calls, keeping the actual byte view live across them.
One four-byte caller-owned scratch buffer is reused for all frames. There are no threads or external I/O.
The concrete writer and frame/source implementations use
[inherited method contracts](../../spec/05-generics-and-traits.md#coherent-traits-and-associated-members).
Their omitted results keep the same error/progress types and origin-indexed item
families; no body inference chooses a more convenient owning or static result.

The processor's loop acquires one item, calls `process_frame` with a shared borrow,
finishes the item, then propagates the saved outcome. The helper decodes once and
returns a checksum contribution or the actual error, neither borrowing the frame.
The payload is still live through both accounting calls. Filter rejection contributes
zero; the item still finishes before the next read. Exhaustion is distinct from a
read failure, which occurs before there is an item to finish. Each `Source` supplies
its own error type. The processor and collector preserve it in their `Read` case;
only `Framed` selects the scratch
buffer and truncation errors. Neither consumer needs to know that a source uses
a buffer. The [inline table source](table/lib.vro) exercises the other end of that
interface: it yields owned two-byte records and has `Error = never`. The same
processor filters the first record and writes the second without an adapter or
scratch pool. This makes reading from the table infallible, not processing it:
allocation, insertion, and output can still fail.

`Processor.process_into` owns selection/accounting policy but borrows its output;
it does not decide how successful output is completed. It borrows the audit field
and passes narrow source/statistics/configuration references to process. A mutable
closure owns the audit descriptor and runs before and after storage/output
acceptance while the decoded view is still needed. `Processor.run` is the convenience
adapter: it captures ready Self/target descriptors and invokes that same body under
with_buffer. A caller can instead choose retained.run without copying the processing
body or exposing Processor's private fields.

Insertion precedes the write. With accounting enabled, `Stats.accepted` counts
rows whose output byte was accepted by the buffer, not rows inserted or bytes
delivered downstream.
`retry_refused_byte_without_reinserting` makes the difference observable: three
rows are stored, two bytes are buffered, and none have reached the sink. On
refusal, `Write` returns the new byte alongside the cause. `Buffered.write`
has accepted none of that byte; accepting it would have returned `Ok(1)`.
The caller using `process_into` still owns the buffer, so it can write the
returned byte through the same buffer, then call `process_into` to continue at
the fourth row. After flush the sink has `[10,20,30,40]` with no duplicate
insertion. The manual write repairs output but does not rerun accounting.
The next report distinguishes the running accounting totals (3 rows, sum 70)
from the checksum for this invocation (41, from `[1,40]`). Calling `process_into`
again resumes the source; it does not retry or account for the failed row.
The filter's explicit [minimum] value capture snapshots its local Copy minimum.
Capture construction and invocation access remain distinct. The run adapter owns
its acquired descriptors, not Processor storage; no whole-Self acquisition occurs
while a frame survives.

This concrete path needs no Work wrapper or split factory. The separate [opaque Parts
witness](../../design-witnesses.md#numeric-layout-and-authoring-checks) still qualifies
public decomposition when callers cannot see an owner's fields.

Checkout removes the actual buffer from the pool. Only an explicit release puts
it back; dropping a lease or frame leaves the pool empty. Release makes the pool
reusable, **not** its backing buffer independently accessible. That buffer stays
borrowed until all actual retainers end. Frame decoding lends through the frame
borrow, never directly for the embedded buffer's longer origin.

## Expected observations

These are review obligations, **not recorded execution results**. Future execution
should return status 0 from main only when all driver checks succeed. Unexpected
allocation refusal makes a deterministic success fixture fail rather than pretending
that native OOM behavior has been qualified.

| Driver case | Expected observation | Distinct risk |
|---|---|---|
| `success` | Three frames, two rows, sum 30, checksum 32, audit calls 4, output `[10,20]`, one flush; two later checkouts preserve a sentinel; backing storage usable after pool disposal | Rejected-frame cleanup, generic accepted-item return, repeated callback access, genuine buffer recycling |
| `refused_item` | Policy refusal returns the actual row 20 with payload `[1,20]`; first row retained, audit calls 3, no output emitted | Non-Copy refusal recovery; pending byte 10 is discarded on body failure |
| `borrowed_refusal` | Zero-capacity policy returns the actual borrowed lease; mutation through it survives its later return to the pool | Generic refusal must not require Copy/static or erase borrowed cleanup |
| `collection_refusal` | Insert row 10, return actual independent row 20 on Policy refusal, edit it to 21 and continue from frame three into the same List; final rows/payloads 10/21/30 survive scratch overwrite | Consuming an Insert error leaves no candidate payload; source becomes available while actual E/row survives, without replay or replacement collection |
| `collection_candidate` | Parse retains malformed frame two with WrongLength. The insertion callback ran once for row 10, and its guard has dropped once. After finishing the candidate, the frame count is 2; resuming brings it to 3 and leaves independent rows 10/30 after scratch overwrite | Candidate protection through callback cleanup, source loan survives error delivery, explicit release before producer reuse |
| `parse_error_returns_buffer` | WrongLength, no stored rows/output; pool can be checked out afterward | Preserve the decode error while explicitly releasing the frame before propagation |
| `drop_does_not_finish` | Dropping the first frame ends the loan, but the second read reports BufferUnavailable with frame count still 1 | Ordinary destruction does not return checked-out storage |
| `partial_write_retry` | First drain emits 10 and returns a live buffer containing only 20; retry emits 20 once | Prefix acceptance must not cause resubmission or loss |
| `error_with_prefix_retry` | A drain error accepts byte 10. With two input bytes, only 20 is retried; with one, nothing is resent. The first call does not flush the sink; retry flushes it once | Full byte acceptance does not turn an error into success or complete a flush |
| `empty_buffer_retries_flush` | Bytes already emitted; first downstream flush fails; retry calls flush again despite zero pending bytes | Drained does not mean flushed |
| `completion_failure_destroys_success` | Byte 9 emitted; flush fails; held success guard destroyed exactly once | Protecting and then disposing success ownership across fallible completion |
| `retained_pipeline` | The real three-frame pipeline produces two rows, Report(2,30,32), audit calls 4 and output `[10,20]`; two flush failures retain that report, third flush succeeds; body count stays 1 | Selecting retained completion around the same processing body, without private-field access, repeated input/accounting/insertion or duplicate output |
| `retained_completion(false)` | Body runs once; two failed flushes retain the same live guard; third flush succeeds, byte 9 emitted once; guard destroyed once after delivery | Completion-only retry across repeated failure, without body replay or loss of U |
| `retained_completion(true)` | First drain refuses byte 9; abandoning Pending destroys the guard once and leaves output byte zero | Abandonment must not initiate drain/flush or emit a retained suffix |

The bounded store has a deliberate policy refusal before insertion. Real allocation
refusal remains the ordinary `List.try_push` branch, preserving its actual rejected
value and cause. The policy fixture tests ownership on refusal; it does **not** inject
or qualify a native allocator failure. Memory's write allowance causes one short
write followed by one zero-acceptance error, then permits retry. Flush failures are
also one-shot. Negative policy limits, allowances or failure counts violate
constructor preconditions. These faults belong to ordinary concrete implementations,
not compiler flags or alternate semantic rules.

## Collection recovery policy

[collection.run](collection/lib.vro) borrows the caller's Source and acquires an insertion
callable by value. It decodes each frame, explicitly copies its payload into an owned
Row, then passes only that Row to the callable. It is not process with a different
error alias: it performs no selection, accounting or output. Processor.run keeps its
existing terminal policy.

The collection error distinguishes the stage that still owns the current work:

| Error | Current work retained | Caller recovery boundary |
|---|---|---|
| Read(cause) | No acquired candidate | No generic retry promise; the concrete `Framed` source leaves its cursor at the length prefix |
| Parse { item, cause } | Actual opaque S.Item[origin s] | Inspect the current candidate; its source/storage loans remain until it and any retained views end |
| Own { item, cause } | Actual candidate, no partial owned row | Retry copying that candidate without calling next again, or finish it to continue |
| Insert(error) | Exactly what the fixed E retains | The concrete Refused[Row] carries an independent row; arbitrary E need not |

The collector does not return an owned Source beside its source-borrowing item.
Keeping source and target caller-owned avoids that self-reference. Parse and Own
return before `item.finish()` so the caller can inspect the candidate and finish
it explicitly. Once the row has been copied, the collector saves the insertion
outcome and finishes the frame before reporting success or refusal. Insert thus
has no candidate payload, but its actual E may still retain unrelated dependencies.
Retry still needs actual source acquisition, not merely expiry of a type origin. The callable receives no frame or decoded view, so it does
not need the fresh-family predicate relationship required by lending selection.
Each invocation borrows its environment; the acquired F value cleans up on exit,
not after each row. Continuing callback state must be borrowed or returned explicitly.
No target changes, destructor effects or consumed input are rolled back.

Lexical catch constructs candidate errors only on the executed error path. An eager
map_err closure owning item would acquire it even on decode success, when the
successful Record can still borrow that item. On copy failure, Record's last use
has ended; its plain shared-view cleanup does not observe the candidate. Ordinary
acquisition permits returning the whole item, not a view of a dying local slot.

The refusal driver removes the bounded insertion policy with into_items, not by
reconstructing its accepted prefix. `try_reserve(2)` covers the two outer List insertions,
**not** the separate payload-copy allocation for the final frame. The candidate driver
inspects and finishes its malformed packet, rather than repairing or rereading it.
Both overwrite the recycled buffer through a fresh lease after source cleanup, requiring unchanged
owned payloads. Direct scratch observations follow disposal of that lease and pool.
The deterministic Parse and Policy paths do not exercise Own's native allocator
refusal; that branch still needs injected native allocation failure and checking of
actual candidate/prefix preservation. The terminal processor is simpler when no
candidate needs to escape. A one-shot callback could also hold the outcome across
finish, but the named helper keeps the work and completion separate without a
capture list. Unconditional release would consume the candidate the collector
promises to return.

## Completion policy

This is a memory-writer library, not a fictional filesystem implementation.
`Writer.write` counts acceptance from its current input, including buffering, with
counts in 0..input.len(); nonempty zero progress is rejected. Write_all validates
the count on either result before arithmetic. Invalid progress is a programming
contract violation, not recoverable I/O or a silently clamped count. `drain` counts against the old pending bytes;
`Buffered.write` converts a drain failure to zero acceptance of its new input.
`BufferedFlushError.Drain` carries progress for that layer's drain, not a new
caller input. `Downstream(cause)` preserves the sink's typed error. To distinguish
layers, wrap the existing partial-write fixture in a second buffer. The outer
drain accepts both bytes into the inner buffer; Memory accepts 10, then refuses.
The failure is `Downstream(Drain(...))` with accepted 1 in the **inner** buffer's
coordinates. The outer has no pending bytes; the inner retains 20. A second
completion attempt on this sink emits 20 once without resubmitting input.

`into_flushed` drains and flushes, then returns the still-owned sink. On failure it
returns the actual Buffered owner and its unaccepted pending suffix. The concrete
sink's contract, not the presence of that owner, determines retryability.
`with_buffer` returns both the successful value and sink after successful completion.
On body failure it discards pending output without flush. On completion failure it
destroys the held success and returns the failed buffer. Its two propagation
steps use ordinary map_err and postfix `?`: a body error leaves the parameter for cleanup,
while a completion error owns the failed buffer and leaves the held success for
local cleanup. The outgoing error must survive that cleanup. Neither step needs
an exception/transaction mechanism or implicit error conversion.

Retrying the returned buffer cannot recover the destroyed success value. An
application requiring both completion retry and that actual value must choose an
explicit retained-result policy. [retained/lib.vro](retained/lib.vro) implements the
[witness](../../design-witnesses.md#completion-only-retry-with-a-retained-result)
with an ordinary Pending owning both U and FinishError. Its lexical handler moves
value into Pending only on failure; success moves it into Completed. `retry`
attempts only completion and replaces the old diagnostic with the new outcome.
Old counts remain historical. These fixtures retry a Memory sink with temporary
refusals. A sink whose failed flush permanently closes the session can still return
its actual owner; a caller should not retry that error. `Pending` means incomplete,
not certified resumable.

The caller distinguishes two policies rather than silently changing with_buffer.
`retained_pipeline` uses process_into under retained.run and keeps its actual Report
through repeated flush failure; rows, source position, accounting and body count
are checked independently of completion. The smaller guard callers additionally
make held-value destruction observable, including abandonment.
On repeated flush failure, Pending retains a live guard and empty buffer; reads go
through that guard's own counter reference, never a suspended parent. Two retries
produce flush counts 1/2/3 without replaying the body or byte 9. A separate zero-
acceptance drain refusal leaves byte 9 pending; explicit abandonment destroys U and
discards it. The sink would accept a later retry, so unexpected output would expose
an erroneous flush-on-Drop. No rollback, external release,
filesystem durability or automatic retry is implied. Standard buffer cleanup does
not call flush; custom value/sink destructors retain their ordinary effects. This is intentionally
not the core contract's owned-file `with_output` release policy.

The source implements these policies. A future native adapter would require its own
release contract and evidence; replacing Memory with a file is not automatic qualification.

### Checking the retry contract

Use the nested-buffer refusal above as a verification control. Compare two
candidate specifications: the returned inner buffer contains `[20]`, or the
sink's accepted trace followed by the pending bytes equals `[10, 20]` in order,
with each layer counting only against its own input. The first allows a broken
writer that submits `10` twice while returning the correct inner buffer. The
second rejects that mutation. The observation point is acceptance by the Memory
sink, not the attempted-write trace, flush calls, or persistence.

Keep the same claim when extracting the drain loop behind a helper. Its caller
needs the helper's relation between short acceptance, the trace and pending state
on *both* results, not its private loop body. A separate ownership control must
show that a returned buffer is the actual owner, not a reconstructed buffer with
equal bytes. Neither obligation implies that arbitrary sinks can be retried.
The [comparison checks](../../../comparisons/contracts.md#writer-progress-invariants-and-native-schedules)
cover modeled transitions and native schedules separately; they are not a proof
of this Vero source.

## Standard-library boundary

The source relies on ordinary accepted standard operations rather than implementing
allocation or raw slice formation here:

- Array/list/slice indexing, view/view_mut, len, slice, empty construction and fallible
  list insertion follow [the container contract](../../spec/03-data-and-containers.md).
- `replace` moves the initialized old owner; it does not destroy it or permit acquiring
  an otherwise suspended value. Direct-call reservations retain
  the core's capture/activation/cancellation distinction.
- Option.as_ref/as_mut borrow a present payload through the receiver. Consuming
  Option.unwrap returns that actual payload or traps on None. These ordinary
  methods suffice for the [runnable Pool/Lease control](../../../tests/fixtures/option_resources/pool.vro),
  not for qualification of the complete pipeline. The [language reference](../../language.md)
  owns current support.
- Result.map_err consumes the result and prepared callable, invoking it only for Err;
  constructors select explicit error variants. Numeric conversion is explicit.

Pool, lender, filter, mutable callback, refusal ownership, buffering and completion
are not left behind an abstract boundary. Source and the local Writer are ordinary traits; the specimen supplies concrete
implementations. The local Writer combines progress and flush with fixed error
types for these fault controls; it is not the standard `io.Write` or
[`io.ProgressWrite`](../../spec/04-control-and-errors.md#explicit-external-completion).
When PrefixError offers its inner writer one byte, a reported count of two traps
before translation even if two would fit the outer input. Standard allocation/slice primitives
are the trusted boundary, not a second interpreter or inferred private-body authority.

## Frame acquisition and decoding are separate

For the in-memory `Framed` source, a read error leaves the cursor at the current
length prefix and leaves scratch bytes unchanged. An incomplete payload is
reported before checkout, with the length-prefix offset and the expected and
available payload lengths. A complete payload that will not fit reports the
required and actual scratch capacity and returns the lease without writing to it.
Retry does not reinterpret a payload
byte as a header. This is a policy of `Framed`, not a rollback guarantee for
arbitrary `Source` implementations. Once `next` hands out a complete frame, it has
advanced the cursor; a later `Message.decode` error does not rewind it.

## Attempts to break composition

Use [the mutations](mutations.md) with the complete program. Preserve output, order,
resource reuse and failure ownership for claimed behavior-preserving refactors.
Do not repair a rejection by adding Copy/static bounds, hidden cloning/boxing,
replacing the reusable buffer, or inferring permissions from the selected body.

The principal Vero qualification gap is **abstract rejected-item recovery**:
the processing loop must check once under Source/Message, not specialize Framed or
assume that destroying a wrapper releases all its loans. The core's
[acquisition/retention argument](../../spec/02-ownership-and-borrowing.md#partial-field-moves-and-readiness)
distinguishes borrowed-current-storage children from long children of detached
owners. When refactoring the loop, dropping an item on `continue` is not a
substitute for finishing it before the next acquisition.

Selection and processing deliberately share one decoded record. A helper that
returns only the selected item makes the caller decode it again; `Message.decode`
does not promise purity or that a second call succeeds. Returning both an item and
a record that borrows it is not an ordinary tuple return. Keep use of the record
inside the item’s scope here; a returning filter or a scoped visitor is a different
interface, not a prerequisite for using this pipeline.

The shorthand F/A bounds introduce independent invocation origins. For covariant
Record with bool output, and borrow-free Stats/Config with void output, public
origin-shortening adaptation must work through generic wrappers as through direct
function values. Apparent signature similarity or an explicit adapter's success
alone is insufficient. Opaque invariant family arguments keep their explicit indices.

Lease.get/get_mut infer their receiver's outer storage borrow. Frame.decode's
borrowed Record result also defaults to that borrow because the receiver is its
only origin-bearing input; extracted free helpers get the same relationship. A
competing borrowed input requires a named carried-result relation. Independently
valid shared data can instead use an explicit data origin; defaults never consult
the body.

Additional risks are fixed-origin callback substitution and cleanup that tries to
reinstall a suspended parent. Returning a ready borrowed descriptor to a pool is
legal and retains its backing loan. Physically safe suspended relocation still
rejects, deliberately. The mutations distinguish these cases.

No benchmark, broad learnability claim or soundness proof follows from this source.
