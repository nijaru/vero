# Composition mutations

Apply these to [the complete specimen](README.md). Accept/reject below describes
the **chosen core**, not compiler results or existing test-suite coverage.
Keep each mutation's intended reason distinct from missing implementation support.

## Refactors that must preserve behavior

- Extract Frame.decode's byte parsing into a free helper taking `ByteView[origin a]` and
  returning `Result[Record[origin a], ParseError]`. Its output retains the view's data,
  not a helper-local descriptor slot. No private-body privilege is needed.
- Extract the post-accounting checksum into a function taking ByteView by value.
  Do not add a needless reference-to-descriptor layer or clone the payload.
- Expand with_buffer's two `?` steps into explicit success/error matches. Preserve
  the actual body error, no helper-initiated flush on body failure, and exactly-once
  held-success disposal before a completion error is delivered. Do not add Copy/static
  bounds or destroy the live failed buffer returned for retry. Custom cleanup effects
  remain real; normal scope exit is not an exception or rollback mechanism.
- Expand each while-let into an explicit loop/match. Preserve rejection cleanup
  before the backedge, the actual item and error on retention paths, exhaustion, and
  function-level error propagation. Neither spelling may retain an extra item or
  silently swallow an error.
- Invoke process through a named generic wrapper, preserving Source/Message,
  Store and callback bounds. Both rejection and acceptance must release the
  current item before reacquisition, without inspecting Framed or Lease.
- Inline `process_frame` back into `process`. Finish on success, filter rejection,
  decode/copy/insert/write failure, always after the last use of the decoded payload
  and before another read or giving the error to the caller. Do not move `?` onto
  the call to `process_frame`: its error would leave before explicit finish.
- Try extracting selection into a helper that returns the actual accepted item.
  This is a separate lending interface: qualify that opaque family-item return
  independently. Do not claim it preserves the pipeline's effects if the caller
  must invoke `Message.decode` again to recover the record.
- Replace account with a named nominal callable having a public inherent
  `call(self: mut Self, ...)` and the same invocation domain. It must work for
  repeated invocation while the payload is still read afterward.
- Swap two ready exclusive statistics references inside an accounting handle,
  then update them on the next call. Affine alternatives are correlated permutations,
  not independent choices that duplicate one source. Do not require a restoration
  clause simply because the handle is abstract or the fields have the same type.

A scalar threshold factory is an ordinary explicit owning capture:

```vero
fn at_least(minimum: u8) -> opaque fn(value: u8) -> bool {
    fn [minimum](value: u8) -> bool { value >= minimum }
}
```

Use that returned callable from a Record adapter. The environment owns its snapshot;
the entry uses ordinary acquisition, so Copy data need not lose its source binding.
The factory itself need not allocate. Omitting the capture list instead borrows the
minimum and must reject escape from its dying parameter slot, just as explicit
`[ref minimum]` would. `[minimum]` or `[..]` deliberately owns the snapshot; the
checker must not choose that policy merely because borrowed inference cannot escape.

Compare the shorthand F/A bounds with explicitly tied origins for the known
covariant Record and borrow-free Stats/Config. Preserve compatibility through generic
forwarding and a nominal callable, not just a direct call or a successful explicit
lambda adapter. These signatures are not textually identical; their public
origin-adaptation proof must cover every admitted invocation. Repeating this change
for opaque invariant family arguments is not generally valid.

The collection helper's insertion step may instead borrow a continuing callable.
Keep its actual state rather than reconstructing it after failure. For equivalent
observations, dispose that original environment at the same logical boundary;
ending its borrowed descriptor alone does not destroy it. Its input is the
independent owned Row, not the source's fresh family item; do not add a universal
family binder or Copy/static bound merely to admit this callback.

## Mutations that must reject

### Retain a frame across the next reusable-buffer borrow

In process, acquire another source item and then decode the first item again before
ending it. The first lease still retains the receiver/storage loan. Runtime indexes,
only one checkout actually succeeding, or a declared common origin cannot prove
permission for that second whole-source borrow. Finish the first item before
borrowing again to recover the original streaming behavior. Dropping a concrete
Frame instead can end the loan but leaves its pool empty; the next valid read
then reports `BufferUnavailable`.

### Erase a retained collection candidate

Read, move or reenter the whole source while a returned Parse/Own candidate still
needs it. Its presence in an error does not end its actual loan. Returning an owned
source beside that candidate would acquire the suspended source, not manufacture a
safe self-referential bundle. Disposing only the cause does not dispose the item.
After consuming Insert and extracting its actual E, conversely, do not invent a
candidate loan absent from that variant; preserve only dependencies really in E.

Replace the lexical decode handler with map_err and an owning item capture. Capture
acquisition happens before the result is selected; the successful Record may still
borrow item. Delaying callback invocation cannot repair that eager move.

### Move a lease while a derived view remains needed

Decode a Frame, move that Frame into another binding or closure, then inspect the old
Record.payload. Uniform acquisition rejects the moved suspended owner. A direct
inline use and an identity/helper call must not get different transport privileges.
Some physical relocations would be safe; their rejection is a deliberate core
restriction, not an assertion of physical memory unsafety.

### Use initialized exchange as a transport escape

```vero
fn bad[origin a](var parent: mut[a] i64, var spare: mut[a] i64) -> void {
    let child = mut deref parent
    swap(mut parent, mut spare)
    deref child = 7
}
```

The borrowed places are descriptor slots, but ordinary mut access and exchange
must supply the capabilities their types promise. At activation, parent is suspended
by the still-needed child. A storage-only exception would restore the old loophole.
Likewise `let parked = parent` or `replace(mut parent, spare)` cannot acquire that
suspended descriptor. Merely reserving an address does not grant readiness.

In contrast, direct `parent = spare` does not acquire the old descriptor: its plain
cleanup need not dereference it. That overwrite can accept while child continues to
refer to the original i64. It must not retarget child to the replacement.

### Export the buffer's embedded origin through a borrowed frame

Change Frame.decode to return Record[origin data] instead of Record tied to its receiver
borrow. Loading an exclusive buffer descriptor through a borrowed Lease does not
supply that long authority. The short slot/storage lease remains relevant even if
the backing array lives longer. Do not use runtime address stability as permission.

### Shared capture versus value snapshot

```vero
fn borrowed_threshold() -> bool {
    var minimum: u8 = 10
    let select = fn[ref minimum](value: u8) -> bool { value >= minimum }
    minimum = 20
    select(15)
}
```

The assignment conflicts with the still-needed explicit shared capture, even
though u8 is Copy. Omitting the capture list also infers a shared borrow and rejects
that assignment. `[minimum]` or `[..]` instead acquires a value snapshot and accepts
with true. Copy evidence chooses duplication versus transfer
within value acquisition; it never introduces a borrowing fallback. A generic
body's checked transfer cannot change under a later Copy specialization.

### Confuse invocation access with capture construction

A plain fn infers owning invocation when its body moves an owned non-Copy capture,
but cannot infer that a borrowed capture should become owned or writable. Explicit
consume fn forces owning cleanup even for a read-only body. Use an explicit owning
self when the body needs the whole environment, such as returning it intact for
retry; do not add an unused receiver binding or combine consume fn with explicit self.

fn [var count] may mutate count and therefore infers exclusive invocation.
fn [count] still rejects reassigning its immutable slot, even under consuming
invocation. An explicitly shared `fn [var count](self: ref Env)` rejects the write;
a shared callable bound rejects a body that inferred exclusive access. Mutating
only an explicit mut parameter must leave a literal shared-callable. No receiver
can upgrade a shared capture or recover ownership through it.

Rename state with [var count = start] and retain immutable configuration alongside
it. Trying to overwrite that configuration must reject without making all captures
mutable. Selecting a field in an initializer follows ordinary partial-move and
custom-Drop rules; capture syntax must not bypass them.

### Substitute a narrower callback domain

An accounting callable whose receiver is fixed to an enclosing long origin cannot
supply the generic fresh-receiver mut-fn contract. A Source implementation may not
add an inverse origin bound to its Item family or next method to make a stored
fresh child look long-lived. Validate the full invocation domain, including implied
well-formedness constraints, not just the printed input/output shapes or one call.

## Failure and cleanup pressure

- Give the reader an incomplete frame after a valid frame. `Truncated.offset`
  must identify the second length byte, not the start of its payload or of the
  entire input. The driver covers rejection at offset zero and checks that a
  complete oversized frame returns the lease without consuming the prefix.
- For collection, refuse the payload copy before calling insertion. Keep the actual
  current candidate and existing target prefix. Retry copying that frame without
  another next call, or abandon it; no partial row or input replay is implied. Native
  allocator injection remains required, not a deterministic parse-error substitute.
- Keep a malformed collection candidate across insertion-environment cleanup. The
  guard counter is 1, insertion calls 1 and prefix row 10 remains; inspect WrongLength,
  then explicitly finish the candidate before continuing to row 30. The body has not
  silently skipped, repaired or reread the failing frame.
- Refuse insertion with actual row 20, consume Insert and keep that row while reading
  source progress. Remove the policy wrapper, edit actual row/payload to 21, insert it
  before resuming the tail, and overwrite recycled scratch without changing any owned
  payload. Outer-list reservation does not prepay later per-row payload copies.
- Set the store limit to zero for an independently borrowed Lease, as borrowed_refusal
  does. Recover, use, and explicitly release the actual lease before trying the pool
  again. A nonstatic owner must not become Copy or static to cross refusal.
- Process more selected frames than fit the output buffer, then force a body error.
  Already emitted prefixes remain; pending bytes are discarded. No output rollback
  or implicit flush is permitted. Statistics distinguish storage/output acceptance
  from eventual downstream completion; they do not certify a transaction.
- Replace Memory with another conforming Writer that returns Err after accepting a
  prefix in that same call after an earlier successful write. drain must retain
  exactly the suffix after both counts. A nonempty zero-count Ok becomes NoProgress
  rather than an infinite loop. The driver covers short Ok then zero-acceptance Err,
  and a first-call Err with a prefix; their combination and zero progress remain
  separate mutations, not claimed execution evidence.
- Retain a successful CompletionGuard after a successful with_buffer. Compare a
  guard constructed inside the callback with one constructed beforehand, acquired by
  an explicit owning capture, and returned after write_all propagation as in the
  failure driver. Return the actual guard; do not clone or reconstruct it. Its count
  stays borrowed until the returned guard actually dies; do not inspect that count
  through the parent while it is borrowed. Capture/environment cleanup must not
  destroy a moved-out guard, and optimized native lowering must preserve that order
  and exactly-once disposal. On completion failure the guard dies once before the
  failed output is returned. A body trap has the no-unwind policy instead.
- For an application's retained-result completion policy, fail flush after the body
  has consumed input and inserted rows, then retry only completion. Preserve the
  actual held result and suffix without rerunning the body or rewriting historical
  progress. This intentionally differs from with_buffer's success-destruction policy;
  it is not a behavior-preserving substitution for that helper.
- Detach a lease explicitly. Pool checkout then yields None, but the detached T still
  owns its actual borrowing. Pool emptiness is not permission to access the backing
  buffer. Returning a ready borrowed descriptor on Drop is legal; manufacturing a
  long loan or reinstalling a suspended parent is not.

These are targeted counterexamples and review obligations, not a coverage quota.
Native allocation refusal, interior-mutable implementations, platform I/O and external
quiescence require separate evidence. Do not infer their qualification from Memory.
