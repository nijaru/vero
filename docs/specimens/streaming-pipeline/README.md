# Borrowed-buffer pipeline stress test

**Design-only source, not runnable or compiler-qualified.** This tests the proposed
uniform-acquisition revision against complete library code. It is not a showcase,
a new accepted specification, or evidence that a compiler recognizes the syntax.
No `vero check/run` command is currently expected to succeed on these files.

The [core contract](../../core-design.md) at `1470e83` still chooses permissive local
transport, explicit restoration and universally releasing destruction. This candidate
instead requires type-promised usability at all owning acquisitions and ordinary
borrows/exchanges, permits ordinary RAII transfer of ready borrowing values, omits
routine `restores` clauses, and infers shared read captures even for Copy values.
Explicit ownership/exclusivity spellings are unchanged: `[move x]`, `[move var x]`,
`[&x]` and `[&mut x]`. The old bare `[x]` read-capture shorthand becomes redundant;
this candidate omits it rather than giving it another meaning. The core owner must
be reconciled before adopting these choices; this specimen must not silently override it.
Readiness is access-relative: a shared borrow requires shared usability, not the
exclusive rights of the owned value. A caller can remain suspended while an actual
returned loan is live; ending a call alone does not release retained loans.

## Read the program

Start with [the driver](main.vro), then follow the implementations:

| Module | Responsibility |
|---|---|
| [pipeline](pipeline.vro) | Generic filtering/processing, one split into borrowed parts, repeated accounting callback |
| [stream](stream.vro) | Length-prefixed input, borrowed frame family, borrowed decoding |
| [pool](pool.vro) | Generic checkout, automatic return, explicit detachment |
| [store](store.vro) | Owned row construction, generic fallible insertion, actual refused owner |
| [io](io.vro) | Short-writing sink, buffering, progress, retry and explicit buffer completion |
| [faults](faults.vro) | Adapter returning an accepted prefix and error in the same write |

A packet is one U8 length followed by that many bytes. A valid message has exactly
two payload bytes: kind and value. Kind 1 with value at least the configured minimum
is selected. Payloads are borrowed during processing, then explicitly copied into
owned row storage; that allocation is not disguised as a zero-copy operation.
Each selected value is also written as one output byte. A payload checksum is
computed after both accounting calls, keeping the actual byte view needed across them.
One four-byte caller-owned scratch buffer is reused for all frames. There are no threads or external I/O.

`Processor.parts` splits source, statistics, audit and configuration once. A mutable
closure owns the audit descriptor and is called before and after storage/output
acceptance while the decoded view is still needed. The filter's inferred capture
borrows its local minimum; the enclosing consuming callback owns its prepared handles.
Those are different capture/invocation decisions, not body-inferred permission changes.

The Lease invariant is Some throughout observable use; only consuming detach and
Drop empty it. Returning the descriptor makes the pool reusable, **not** its backing
buffer independently accessible. That buffer stays borrowed until all actual retainers
end. Frame decoding lends through the frame borrow, never directly for the embedded
buffer's longer origin.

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
| `parse_error_returns_buffer` | WrongLength, no stored rows/output; pool can be checked out afterward | Error propagation through a borrowed decode and lexical lease cleanup |
| `partial_write_retry` | First drain emits 10 and returns a live buffer containing only 20; retry emits 20 once | Prefix acceptance must not cause resubmission or loss |
| `error_with_prefix_retry` | An Err accepts 10 in its own call; only 20 remains and is retried | Error progress must count even without an earlier successful write |
| `empty_buffer_retries_flush` | Bytes already emitted; first downstream flush fails; retry calls flush again despite zero pending bytes | Drained does not mean flushed |
| `completion_failure_destroys_success` | Byte 9 emitted; flush fails; held success guard destroyed exactly once | Protecting and then disposing success ownership across fallible completion |

The bounded store has a deliberate policy refusal before insertion. Real allocation
refusal remains the ordinary `List.try_push` branch, preserving its actual rejected
value and cause. The policy fixture tests ownership on refusal; it does **not** inject
or qualify a native allocator failure. Memory's write allowance causes one short
write followed by one zero-acceptance error, then permits retry. Flush failures are
also one-shot. These faults belong to ordinary concrete implementations, not compiler
flags or alternate semantic rules.

## Completion policy

This is a memory-writer library, not a fictional filesystem implementation.
`Writer.write` counts acceptance from its current input, including buffering, with
counts bounded by input length; nonempty zero progress is rejected. Implementations
owe that ordinary API behavior. `drain` counts against the old pending bytes;
`Buffered.write` converts a drain failure to zero acceptance of its new input.
A FlushError.Drain carries progress for that drain, not a new caller input.

`into_flushed` drains and flushes, then returns the still-owned sink. On failure it
returns the live Buffered owner, including only the unaccepted pending suffix.
`with_buffer` returns both the successful value and sink after successful completion.
On body failure it discards pending output without flush. On completion failure it
destroys the held success and returns the live failed buffer. No rollback, external
release, filesystem durability or automatic retry is implied. This is intentionally
not the core contract's owned-file `with_output` release policy.

The source implements these policies. A future native adapter would require its own
release contract and evidence; replacing Memory with a file is not automatic qualification.

## Standard-library boundary

The source relies on ordinary proposed standard operations rather than implementing
allocation or raw slice formation here:

- Array/list/slice indexing, view/view_mut, len, slice, empty construction and fallible
  list insertion follow [the container contract](../../core-design.md#4-nominal-data-and-ordinary-containers).
- `replace` moves the initialized old owner; it does not destroy it or permit acquiring
  an otherwise suspended value under this candidate. Direct-call reservations retain
  the core's capture/activation/cancellation distinction.
- Option.as_ref/as_mut borrow a present payload through the receiver. Consuming
  Option.unwrap returns that actual payload or traps on None. They are ordinary
  library methods with those required contracts, not delivered APIs or extra
  privileged ownership mechanisms. The accepted core does not yet spell these
  Option methods; their library surface needs reconciliation too.
- Result.map_err consumes the result and prepared callable, invoking it only for Err;
  constructors select explicit error variants. Numeric conversion is explicit.

Pool, lender, filter, mutable callback, refusal ownership, buffering and completion
are not left behind an abstract boundary. Source and Writer are ordinary traits;
the specimen supplies concrete implementations. Standard allocation/slice primitives
are the trusted boundary, not a second interpreter or inferred private-body authority.

## Attempts to break composition

Use [the mutations](mutations.md) with the complete program. Preserve output, order,
resource reuse and failure ownership for claimed behavior-preserving refactors.
Do not repair a rejection by adding Copy/static bounds, hidden cloning/boxing,
replacing the reusable buffer, or inferring permissions from the selected body.

The principal unresolved model obligation is **abstract rejected-item recovery**:
`next_selected` must typecheck for the declared Source/Message interfaces, not only
Framed. Uniform acquisition, the outer descriptor-slot lease bound, and retained
loans in continuing storage must justify that reuse without a hidden restoration
promise. A narrower implementation or success of a concrete Frame translation is
not enough. Returning the accepted family item also needs branch-sensitive loan
ending; a count-only filter does not cover it.

The candidate argument has two routes to check. A child derived through borrowed
source storage remains bounded by that storage lease and cannot enter a longer
fixed-origin slot. A displaced owned descriptor may retain its original data origin,
but its now-suspended parent cannot be acquired back into the source. Moving a ready
independent descriptor, as Lease does, remains allowed. Every implementation of the
family must work over its whole declared domain: an implementation cannot exploit
one call's coincident origins or add an inverse outlives bound. This is the reasoning
to validate operationally, not a replacement for checking the abstract program.

The source also makes an existing syntax cost visible: Lease.get/get_mut name their
receiver origin explicitly because both the receiver and pool origin occur in the
input. The core's output-elision rule gives self no priority. The specimen follows
that rule instead of inferring a relationship from the method body.

Additional boundary risks are callback-domain compatibility and cleanup that transfers
ready borrowed resources versus cleanup that tries to reinstall a suspended parent.
The mutations distinguish them. Rejecting the latter does not establish that all
physically safe transport is supported; that loss is a deliberate candidate trade-off.

No benchmark, broad learnability claim or soundness proof follows from this source.
