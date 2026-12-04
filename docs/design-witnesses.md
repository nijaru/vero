# V2 design witnesses

Each control changes one property of a program and checks the resulting
acceptance, diagnostic, or observable trace. Fragments use
[V2 syntax](spec/README.md) and assume the surrounding setup described in the
text. The [specimens](README.md#contract-topics-and-combined-programs) provide
complete workflows. The [specification](spec/README.md) and
[standard library](stdlib.md) own the contracts.

## Reference acquisition and call preparation

Use a fresh setup for each row. The descriptor slot is writable so both
borrowing the slot and rebinding it can be tested.

```vero
struct Stats { count: int }

fn tick(stats: mut Stats) { stats.count += 1 }
fn forward[P](value: P) -> P { value }

fn twice() -> int {
    var first = Stats { count: 0 }
    var stats = mut first
    tick(stats)
    tick(stats)
    stats.count
}
```

| Change | Expected distinction |
|---|---|
| Keep both `tick(stats)` calls | Accept and return 2. Each known exclusive input temporarily lends a child. |
| Replace the first with `tick(mut stats.*)` | Same result. The child is explicit. |
| Use `drop(forward(mut stats.*))` before the second call | Accept. The unconstrained helper acquires the child and its disposal frees the parent. |
| Use `drop(forward(stats))` before the second call | Reject the second call. The unconstrained input acquired the descriptor. |
| Use `tick(mut stats)` | Reject the nested type `mut mut Stats`. At a matching nested input, a write through one `.*` can rebind the descriptor. |
| Use `tick(move stats)` before the second call | Reject the second call. Explicit transfer overrides call-site reborrowing. |
| Use `let saved: mut Stats = stats` before the second call | Reject the second call. A local type annotation keeps value acquisition. |

For a retained-child control, return `mut stats.count` from a known exclusive
input and keep that child live past another `tick(stats)`. Reject the overlap
and identify the live child. End its access before the second call to accept.
For a scalar descriptor `p: mut int`, compare `p.* += 1` with `p += 1`.
The latter selects no referent operator.

At an immediate call `update(stats, stats.count)`, a known `mut Stats`
first input can reserve access while the second argument reads an independent
scalar. Replace the scalar with an access the callee could retain, including
`ref stats` at a matching input, to reject activation. If the second argument
instead propagates an error with `?`, the callee is skipped and the abandoned
reservation ends before a deferred access to `stats`. Any completed second-
argument effects remain visible.

[Acquisition and call preparation](spec/02-ownership-and-borrowing.md#borrowing-at-call-sites-and-implicit-exclusive-reborrowing)

## Output-origin elision

Give the same implementation the following two signatures in separate checks.
The index owns bytes, and the body returns its byte view or the supplied static
fallback. The key is used only for comparison.

```vero
fn find(index: ref Index, key: ByteView, fallback: ByteView['static])
    -> Option[ByteView]

fn find['a](index: ref['a] Index, key: ByteView, fallback: ByteView['static])
    -> Option[ByteView['a]]
```

- Reject the first signature as ambiguous even when the body always returns
  the fallback. The index and key supply two distinct non-static candidates.
- Accept the second. Return the key's view instead to reject unless the
  declared domain also lets it supply `'a`.
- Remove the key from the first signature and accept the index's sole
  non-static origin. Keep the static fallback in the call in both cases.
- Hoist the caller's returned view beyond a short-lived key and verify that it
  remains usable while the index lives. Replacing the index with a
  full-expression temporary must prevent that escape.

[Output-origin elision](spec/02-ownership-and-borrowing.md#output-origin-elision)

## Named regions and whole-owner access

Use an input view that remains live through a stats update, on both owned
storage and an existing exclusive descriptor. For example:

```vero
pub struct Reader {
    source: List[u8],
    calls: int,

    pub region input { source }
    pub region accounting { calls }
}

impl Reader {
    pub fn bytes['a](self: mut['a](input) Self) -> mut['a] Slice[u8] {
        self.source.view_mut()
    }

    pub fn count(self: mut(accounting) Self) { self.calls += 1 }
}
```

- While the returned view has a later use, accept `reader.count()`. Reject
  whole-owner shared and exclusive borrows, movement, replacement, and drop.
  End the view's access and repeat the whole-owner operations.
- Change `bytes` to a shared regional borrow. With the view still live,
  whole-owner shared access coexists, and whole-owner exclusive access rejects.
- Make `count` read `self.source` or pass a whole `self` to a helper. Reject
  in the method body even when all callers currently have full authority.
- Move accounting fields within the private representation while preserving the
  published region and marker facts. A separately checked caller should need
  no new rights or field knowledge.

[Named disjoint regions](spec/02-ownership-and-borrowing.md#named-disjoint-regions-partial-self-borrowing) ·
[Streaming pipeline](specimens/streaming-pipeline/README.md)

## Outcome-conditioned retention and public splits

Force `try_push` to accept or refuse an affine descriptor into an empty
`List[mut int]`. Keep the list live through a later append and use independent
backing for that append. In the refusal run, match after moving the entire
result and keep the error's actual owner observable.

```vero
var count = 0
var other = 0
var items: List[mut int] = List.new()
let attempt = items.try_push(mut count)
let moved = move attempt
match moved {
    .Ok(()) => {}
    .Err(refusal) => {
        refusal.item.* += 1
        drop(move refusal)
        count += 1
        items.push(mut other)
    }
}
```

| Mutation | Expected distinction |
|---|---|
| Run the refusal arm as written | Accept. The matched list has its old contents and capacity. The returned item is the original and its disposal ends its access. |
| Write `count` before the last read through `refusal.item.*` | Reject the conflicting write while the returned item remains live. |
| Add a use of the list after a direct `count` write on success | Reject. The list can retain access. |
| Seed the list with the tested loan before a different insertion | Refusal preserves that old loan. It cannot make the old backing writable. |
| Discard or overwrite the unrefined result | Join the possible list states before later reuse. Disposing of the error carrier alone cannot release a possible list loan. |
| Carry the unrefined result across a loop back edge, then test it | The next iteration uses the joined state. Its match cannot recover the expired correlation. |
| Erase precise carrier identity through an unknown index | Use the conservative join, even if a later runtime index happens to recover the same value. |
| Establish a pattern and then fail its guard | The failed guard alone cannot eliminate the result's variant. |
| Add independent results whose combined histories would prove a write | Use joined facts for the interaction. Stress increasing call and loop counts without enumerating combinations. |

Repeat through an imported third-party `push_or_return` with this public
signature and a body forwarding `dst.try_push(move item)`:

```vero
pub fn push_or_return[T](dst: mut List[T], item: T)
    -> Result[void, alloc.PushError[T]]
ensures {
    .Ok => retains(dst.*, old(dst.*), item)
    .Err => retains(dst.*, old(dst.*)), returns(result.item, item)
}
```

The moved-result caller should get the same refinement. Remove the public
summary and require the conservative interface result. Add an exit cleanup
that changes continuing retention beyond the published bound and reject the
promise at the definition.

For disjointness, forward `split_at_mut` through a separate library:

```vero
pub fn halves['a, T](parts: mut['a] Slice[T], mid: int)
    -> (mut['a] Slice[T], mut['a] Slice[T])
ensures {
    split(parts.*, result.0, result.1)
} {
    parts.split_at_mut(mid)
}
```

Pass both returned children to one call that writes through both. Repeat
after moving the pair and projecting its fields. Check a zero-length endpoint
by passing both children to a callee that checks bounds before writing.
Access to the whole parent remains blocked while the children retain access.
Removing the public split loses the pair proof. Origin names alone cannot
prove it. Separate split calls give no proof about children from different pairs.

[Bounded analysis and summaries](spec/02-ownership-and-borrowing.md#bounded-loan-analysis) ·
[Public splits](spec/02-ownership-and-borrowing.md#public-disjoint-splits)

## Late-use defer

```vero
fn reset_at_exit(count: mut int) {
    defer { count.* = 0 }
    let child = mut count.*
    child.* += 1
}
```

- The temporary child ends before the deferred write. Return `ref count.*`
  with the same registration to reject: the outgoing value protects the
  referent before cleanup. Use a typed residual or loop break value carrying
  the same access to exercise the other exits.
- Register use of an affine owner, then move it on just one path that reaches
  the defer. Reject against that exit. Restore the slot on every moved path
  before cleanup to accept. An exit before registration runs no body.
- Register with a writable owner slot, replace its value, then shadow the
  name. Observe destruction of the old value on assignment and deferred use
  of the replacement. The shadow is a separate binding.
- Register two bodies around a declaration with observable destruction.
  Fallthrough, `return`, `?`, `break`, and `continue` should all honor the same
  reverse registration and declaration order on crossed blocks. Count a new
  registration per iteration. Trap during the later entry stops the trace.
- Register `defer { lease.release() }` against a live lease, then reborrow its
  item temporarily. Accept when that child ends before exit. Keep a conflicting
  child in the outgoing value to reject. On success the call can publish the
  item's loan into the pool and the caller must account for that survivor.

Use this scope pair with a task that keeps exclusive access until drain. A
jointly observed trace must put task cleanup before the outer deferred write.

```vero
fn reset_after_task(count: mut u32) -> Result[void, SpawnError] {
    defer { count.* = 0 }
    scope s {
        let child = mut count.*
        s.spawn(consume fn[move child]() { child.* = 1 })?
    }
    Ok(())
}
```

Move the registration inside `scope`, before spawning, to reject against the
admitted task. Dropping an observation ticket leaves the same conflict.
Explicitly join before the inner deferred use to accept when the join proves
the loan has ended. Repeat on propagation out of the scope after admission.

[Late-use lexical defer](spec/04-control-and-errors.md#late-use-lexical-defer) ·
[Scope cleanup](spec/04-control-and-errors.md#interaction-with-scope)

## Non-publishing Drop and explicit completion

Use a lease holding `mut int` drawn from a pool. Compare these paths while the
pool survives:

| Exit | Observable distinction |
|---|---|
| Custom `Drop` writes only to a borrow-free counter | Accept. Observe one destruction with the counter updated. |
| Custom `Drop` installs an item carrying the loan into the pool | Reject, including through an ordinary helper or interior mutation. |
| Explicit consuming `lease.release()` installs the actual item | Accept. The pool can be used again, but it carries the item's loan. Directly writing the borrowed integer still conflicts. |
| A helper saves an outcome, releases, then returns the outcome | Release occurs even on the error branch. Reject an outcome borrowing the local lease across release. |

Repeat with a buffered writer and an observable sink. Drop with pending bytes
and require no implicit flush. Inject a flush failure after an accepted prefix
and observe the explicit error and actual sink state. Delivering the whole
request can still leave completion pending. A completion-only retry, when
offered by the writer, issues no duplicate request.

[Destruction and completion](spec/04-control-and-errors.md#non-publishing-drop)

## Ordinary iteration versus lending

Use a generic caller so no concrete cursor representation can justify
acceptance. Exercise a one-step refill lender and a cursor that splits off
exclusive items from an externally backed remainder.

| Control | Expected distinction |
|---|---|
| Keep a `Lender.Item['a]` from the reusable buffer across another `next` | Reject if the first item still borrows that invocation's receiver. |
| Discard the rejected candidate before a lending selector retries | Accept with the full fresh invocation domain. Run candidate cleanup before reborrowing. |
| Keep two disjoint `Iterator.Item` values across another step and cursor teardown | Accept and use both afterward. Their backing outlives the cursor, and neither item borrows its invocation receiver. |
| Implement the cursor by borrowing a descriptor slot it will later destroy | Reject creation of an escaping item. The type must permit a move or drop of the cursor while a yielded item survives. |
| Return `None` from a step that advances or destroys the remaining cursor state | Observe that effect with the old item still live. A separate test should return an item on a later call after the first `None`. |

Check a caller's `for` loop against the first `None` and inspect the actual
remaining state using a borrowed cursor. The empty result cannot prove the
cursor retained nothing or that an earlier item's loan ended. For an owned
loop, count cleanup of the actual remainder once on exit.

[Iteration and lending](spec/05-generics-and-traits.md#iteration-and-lending-iterator-and-lender) ·
[Row-store cursor](specimens/row-store/README.md#why-the-iterator-owns-a-remainder)

## Closures and opaque adapters

```vero
pub fn later(test: fn() -> bool) -> opaque[..] fn() -> bool {
    fn[test]() { test() }
}
```

Pass a closure that borrows a local and call `later` in another module.
Inspection should show the anonymous input binder in the expanded list even
when a different body would leave that binder unused. Replacing `opaque[..]`
with closed `opaque` rejects the dependence. Naming the binder and publishing
it explicitly restores the same permission. Attempting to capture a
method-local anonymous type binder in a trait method's opaque family rejects.
If two arms return different closure types, require a common hidden type even
when the public callable bounds match.

For `target: mut some Store[Row]`, passing an exclusive descriptor to the
known input reborrows it. Removing the `mut` input shape in favor of an
unconstrained value binder changes acquisition. A pair of `some` parameters
introduces two binders, so use different implementations to check independence
and then name a single binder to require the types to agree.

[Inline bounded parameters](spec/05-generics-and-traits.md#inline-bounded-parameters) ·
[Opaque result dependencies](spec/06-callables-and-erasure.md#return-position-opaque-types)

### Erased handler errors

Use a handler whose `handle` method accepts `ByteView['a]` and returns
`Result[void, Self.Error['a]]`. Have the implementation return a refusal
that holds the view of the particular event.

```vero
fn dispatch['env, 'call, 'a](
    handler: mut['call] dyn['env] Handler[Error['b] = Refusal['b]],
    event: ByteView['a],
) -> Result[void, Refusal['a]]
where 'env: 'call {
    handler.handle(event)
}
```

Run two dispatches with different events, retain the first error, and reduce the
second to a scalar before refilling its buffer. Accept reuse of the handler and
second buffer. Keep the first event protected through the last access to its
error, even after handler teardown. Omitting the associated family equation or
supplying equality for one invocation origin loses the required public proof.

Erase a borrowed handler and compare its payload address before and after
erasure. Then erase an explicitly boxed, non-static handler using
`Box[dyn['env] Handler[Error['a] = Refusal['a]]]` and observe its destructor once.
The default `Box[dyn Handler[Error['a] = Refusal['a]]]` requires a
`'static` payload. An already-erased exclusive descriptor may reborrow to a
shorter object origin on a known same-trait input. Move that weakening to an
ordinary mutable value assignment to exercise the referent-invariance rejection.

[Dynamic dispatch](spec/06-callables-and-erasure.md#dynamic-dispatch-dyn-trait-and-erased-callables) ·
[Event refill](specimens/event-service/README.md#refuse-report-and-refill)

## Check-once comptime and placed helpers

- Put a proof requiring `N == 16` in the true arm of
  `comptime if N == 16 { ... } else { ... }`. Check the two arms with their
  declared facts. Give the unused arm an undeclared member or an escaping
  borrow and require rejection even if every observed invocation chooses the
  valid arm. An unselected valid arm contributes no execution or code.
- In `comptime for i in 0..N { ... }`, use the symbolic range to index an
  array of length `N`. Take an affine owner and restore its slot before every
  back edge. Add a `continue` bypassing the repair to reject. Compare zero,
  one, and several iterations for readiness and cleanup. Unrolling should
  reuse the checked acquisition plan and respect the expansion budget.
- Map a portable callback capturing a scalar with
  `compute.map_to_host`. Extract the calculation to a portable helper that
  borrows the captured value after placement. Compare the inline and
  extracted routes on CPU and an admitted GPU target. Replacing the scalar
  capture with a host reference rejects through either route, even with
  `Copy` or thread-safety evidence.
- Return the scalar-capturing callback through an imported opaque factory
  publishing `opaque (portable fn(u32) -> u32 + Transfer)`. Keep the
  same accepted routes. Remove `Transfer` from that public result and
  require rejection even if the hidden environment would satisfy it.

[Compile-time evaluation](spec/05-generics-and-traits.md#bounded-compile-time-evaluation) ·
[Transfer and placement](spec/08-concurrency-and-compute.md#memory-spaces-and-transfer)

## Exact write progress and batch admission

Use one encoded request of eight bytes with a scripted writer. Record each
offered suffix, the accepted count, and the actual sink error. Give the writer
older buffered data to drain independently.

| Script for the new request | Expected trace |
|---|---|
| `(3, Ok(()))`, then `(2, Err(e))` | Offers lengths 8 then 5. Returns `accepted == 5` with `.Sink(e)`. Retry starts at offset 5 when allowed. |
| `(8, Err(e))` | Returns `.Sink(e)` and `accepted == 8`. No bytes remain to resend. |
| `(0, Ok(()))` on a nonempty request | Returns `.NoProgress` without issuing the same offer again. |
| Count outside the offered length | Trap before using it as a cursor. |
| Empty request | No call. |

Count only acceptance from the current request, including on errors after
draining older bytes. Run the same trace with a boundary inside a multibyte
UTF-8 scalar. Retry operates on the original bytes at the reported offset.
Record flush separately from the progress trace.

For batch admission, start with a populated destination and an owned batch.
Run the same input through these fault points:

1. **Stage.** Parse every record and prepare all fallible updates before
   mutating the destination. A malformed late record leaves the caller's
   published aggregate as it was before the call. Completed reads and other
   external effects still occurred.
2. **Reserve.** Inject storage refusal after successful staging. For a route
   promising unchanged contents and capacity, fail the reserve without
   publishing any staged update. A route promising to return the input owner
   must return the actual owner.
3. **Commit.** After successful reserve, publish the complete batch in order
   without further fallible allocation. An incremental append with a later
   refusal exposes a prefix and fails this batch guarantee.

For an accelerator admission control, inject refusal before enqueue and then
inject an ambiguous enqueue outcome. The first path returns unchanged owners
on the owned submission route. The second preserves storage protection even
if the caller drops the observation ticket. Reuse requires a fence proving
quiescence. An error in a dependent pass cannot publish a complete host result.

[Exact write progress](stdlib.md#exact-write-progress) ·
[Batch log accumulator](../examples/README.md#skip-a-rejected-log-file) ·
[Admission and quiescence](spec/08-concurrency-and-compute.md#admission-and-quiescence)
