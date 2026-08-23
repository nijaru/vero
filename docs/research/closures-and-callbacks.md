# Closures and callbacks — captures, escaping, invocation, async, and concurrency

Status: **active vNext design direction**. This document refines `syntax-decisions-r2.md`, `async-concurrency-reset.md`, and older closure examples where they conflict.

Closures are ordinary Kero values whose environment may contain owned values, copies, and dependent shared/exclusive accesses. They should reuse the same ownership/dependency/effect model as structs and function parameters rather than acquiring a separate closure-only lifetime system.

## Decision summary

1. A closure is an anonymous nominal/compiler value containing a structurally tracked capture environment.
2. Capture analysis is **place-precise**: the compiler tracks the smallest safe projected places used by the closure rather than treating every capture as the entire root variable when disjointness can be preserved.
3. Ordinary read-only captures are implicit shared captures.
4. Exclusive/mutating capture of outer storage is explicit (`mut` capture; exact list syntax remains adjustable).
5. Ownership transfer into a closure is explicit (`owned` capture).
6. Snapshot copying of an outer value is explicit when it can change observable semantics. Immutable `Copy` bindings may be captured by value automatically because replacing the binding is impossible and copying preserves value semantics.
7. A mutable `var` binding is **not** silently snapshotted merely because its type is `Copy`; default read capture observes the outer place. Use explicit `copy` capture/local snapshot to request snapshot semantics.
8. Owning a capture does **not** by itself make a closure one-shot. Invocation mode depends on what the body does with the captured environment.
9. Closure invocation has the same three semantic receiver modes as ordinary values: shared-callable, exclusive-callable, and consuming-callable. Exact public protocol names are intentionally not frozen.
10. If the body only reads/reborrows captures, the closure can be invoked through shared access; if it mutates captured environment/exercises exclusive capture, invocation requires exclusive access; if an invocation consumes a captured owned value, that invocation consumes the closure.
11. Kero does not require a separate `@escaping` type modifier. Whether a callee can retain a callback follows ordinary parameter ownership: shared/`mut` callback parameters are temporary accesses; an `owned` callback may be stored/returned/transferred.
12. A closure containing dependent captures is itself a dependent value. Returning/storing it is legal only when its dependency anchors remain valid; opaque ambiguous public returns use ordinary dependency metadata/`from`-like contracts if needed.
13. Escaping does not silently introduce heap allocation, reference counting, or capture boxing. If an environment needs stable/shared heap storage, the program requests an explicit owning/erased/shared representation.
14. Closure environment destruction deterministically destroys owned captures and releases capture access capabilities according to normal lifetime rules.
15. Dynamic closure/type erasure is explicit and its storage/allocation strategy is visible.
16. Async closure calls follow Kero's direct-style async model rather than returning source-level futures by default.
17. Structured spawned children may borrow parent storage—including an exclusive borrow—when the lifetime tree proves the child joins before the parent resumes conflicting use. Cross-worker shared captures require `Sync`; exclusive/owned transfers require `Send` as appropriate.
18. Disjoint mutable projections may be lent to different structured child tasks concurrently when the checker proves disjointness.
19. Detached/unstructured retention of borrowed captures is not safe; long-lived work must own its captures or depend on a longer-lived owned supervisor/domain.
20. Higher-order generic APIs propagate callable invocation mode and operational effects symbolically; they do not need a general effect-handler system.

## Why closures should be ordinary dependent aggregates

A closure is conceptually an environment plus code identity:

```text
closure Environment:
    captures...
    code...
```

The environment can naturally contain the same things as an ordinary struct:

- owned `String`/file/socket values;
- `Copy` scalars;
- `Ref[T]` / `Span[T]` shared dependent values;
- `MutRef[T]` / `MutSpan[T]` exclusive dependent values;
- explicit shared/domain handles.

Therefore the closure's ownership, dependencies, `Send`/`Sync`, destruction, and relocation properties can be structurally derived from those fields and body operations. There is no need for a special “closure lifetime” syntax.

Rust's closure model demonstrates the value of precise place capture, but it also has four inferred capture modes including a unique-immutable mode that exists nowhere else in the source language. Swift's noncopyable/escaping closure work demonstrates how escaping closures become difficult once closure lifetime is treated separately from ordinary ownership. Kero can avoid both complications by making closure captures explicit at the ownership-changing points and ordinary dependent state otherwise.

## 1. Implicit shared capture

Ordinary read use is quiet:

```text
let prefix = ...
let render = fn(value):
    write(prefix)
    write(value)
```

`prefix` is captured through shared access unless a semantics-preserving immutable `Copy` capture optimization applies.

The closure environment structurally depends on `prefix`'s anchor for as long as that captured access remains live.

Creating the closure does not allocate or clone `prefix`.

The outer owner cannot be destroyed/consumed while a live closure still depends on it.

## 2. Explicit exclusive capture

Mutating outer storage requires visible authority:

```text
var count: USize = 0

let next = fn[mut count]():
    count += 1
    count
```

Working capture-list syntax only; the semantic `mut` requirement is decided.

The closure holds an exclusive access capability to the captured place. Conflicting access to `count` is rejected until the closure's exclusive capture ends at last use/destruction.

The capture may be narrowed to a projected place when the body only needs part of an aggregate and the place model proves disjointness.

Example conceptually:

```text
let update_left = fn[mut state.left]():
    state.left += 1
```

Exact permission for place expressions in capture lists is syntax-prototype work, but capture precision is a semantic commitment.

## 3. Explicit owned capture

Transfer an affine value into the environment visibly:

```text
let worker = fn[owned job]():
    process(job)
```

At closure formation, ownership of `job` transfers into the closure environment.

The outer binding is no longer usable.

The closure owns the capture and destroys it normally if it is never otherwise consumed.

There is no hidden `Shared[job]` or heap box.

## 4. Owned capture does not imply one-shot

Consider:

```text
let logger = fn[owned file] (msg):
    file.write(msg)
```

If `write` only borrows/mutably reborrows the owned `file` and leaves it in the environment, the closure can be called repeatedly (subject to required exclusive invocation if `file.write` mutates state).

By contrast:

```text
let take = fn[owned file]():
    consume(file)
```

consumes the environment's `file` on invocation. The closure cannot be invoked again afterward and the invocation therefore consumes the closure value.

This is the same distinction as a struct method that owns a field versus one that consumes the field.

Do not infer one-shot behavior merely from capture **formation** mode.

## 5. Invocation modes

Kero needs three semantic callable modes but does not need to freeze Rust-style public names (`Fn`, `FnMut`, `FnOnce`) now.

Conceptually:

### Shared callable

Calling requires only shared access to closure environment.

Body does not mutate/consume capture state.

### Exclusive callable

Calling temporarily requires exclusive access to closure/capability state because the body mutates captures or exercises an exclusive captured access.

The closure remains valid for later calls.

### Consuming callable

Calling consumes ownership of the closure/environment because the body moves/destroys state that is not replaced.

Only one consuming invocation is possible.

The compiler infers the least restrictive valid invocation capability from the checked body and records it in the closure type/interface metadata.

Higher-order APIs state which invocation capability they require; the compiler never uses speculative runtime dispatch to guess.

## 6. `let` closure binding and exclusive invocation

A closure requiring exclusive invocation does not necessarily require its local binding to be declared `var`.

```text
let next = fn[mut count]():
    count += 1

next()
next()
```

The `next` binding is not replaced. Each call exercises the exclusive capability stored in the closure, analogous to exercising a `MutRef` stored in a `let` binding.

The checker ensures calls/accesses do not overlap.

This preserves the broader Kero distinction:

```text
let/var                 -> binding replacement/mutation
shared/mut/owned access -> authority exercised by an operation
```

## 7. Copy snapshot semantics

Capturing `Copy` values needs deterministic observable semantics.

For an immutable binding:

```text
let limit: I32 = 10
let f = fn(x): x < limit
```

capturing `limit` by value is semantics-preserving because the binding cannot later hold another value. The compiler may store the `I32` directly in the closure environment and eliminate the dependency.

For a mutable binding:

```text
var limit: I32 = 10
let f = fn(x): x < limit
limit = 20
```

implicit capture must observe the live outer place, so `f` sees the updated value. The compiler may not silently snapshot `10` merely because `I32: Copy`.

A snapshot is explicit:

```text
let f = fn[copy limit](x):
    x < limit
```

Exact capture spelling remains a syntax choice, but **snapshot versus live-place capture cannot be changed by optimization**.

## 8. `Copy` types containing dependencies

A `Copy` value can still structurally contain a shared dependent capability/reference.

Copying such a value duplicates that safe shared access representation but does not erase its dependency anchors.

Therefore automatic capture-by-value of an immutable `Copy` value may eliminate dependency on the *binding*, but the closure still inherits dependencies stored inside the copied value.

This falls out of structural dependency propagation rather than requiring closure exceptions.

## 9. No separate `escaping` modifier

Kero can express retention using ordinary parameter ownership.

A callback parameter borrowed by default:

```text
fn visit[F](items: Span[T], f: F):
    ...
```

is only available to `visit` through temporary shared access. `visit` cannot store it into a longer-lived owner because it does not own `f`.

An exclusive callable can be accepted through a `mut` parameter/access:

```text
fn visit_mut[F](items: Span[T], mut f: F):
    ...
```

Still non-owning/nonescaping.

To retain a callback:

```text
fn register[F](owned f: F) -> Registration[F]:
    ...
```

ownership visibly transfers.

Thus “escaping” is not an orthogonal boolean attribute. The callee either owns the callback or it does not.

## 10. Escaping borrowed closure values

A closure itself may contain borrowed/dependent captures and still be returned or stored **when the dependency model proves the anchors remain valid**.

Conceptually:

```text
fn filter_for(prefix: Str) -> some Callable from prefix:
    fn(value):
        value.starts_with(prefix)
```

The exact anonymous/opaque callable return syntax is open.

The important semantic rule is that the returned closure carries dependency on `prefix` just like returning a `Str` view would.

A caller cannot store that closure beyond `prefix`'s anchor.

Kero does not need to prohibit all escaping borrowed closures merely because escape occurred.

## 11. Opaque/public dependency metadata

For a concrete function whose compiler sees the closure body, dependency sources are inferred.

For an opaque public/protocol declaration whose result is a closure/callable depending on inputs, interface metadata records the dependency relation.

If source syntax is genuinely needed because multiple candidate anchors are ambiguous, use the same finite source-dependency mechanism as other dependent values (`from ...` working spelling).

Do not introduce closure-specific lifetime binders.

## 12. Closure environment storage

A statically known closure has a statically known environment representation.

Creating it does not imply heap allocation.

The compiler may:

- scalarize captures;
- pass environment fields directly;
- eliminate a zero-capture environment;
- inline the body;
- store the environment in caller/result-place storage;
- move/transfer ownership without physical relocation where required.

If a closure must be placed behind dynamic erasure or shared long-lived storage, the source chooses that representation explicitly.

## 13. Dynamic closure erasure

Do not implicitly turn anonymous closures into heap-boxed runtime interfaces.

Borrowed erasure can conceptually use:

```text
DynRef[CallableSignature]
```

with environment pointer/reference + call witness and no allocation.

Owning erasure uses an explicit owning representation whose inline/heap/storage policy is part of its constructor/type contract.

Async erased callbacks additionally expose frame-storage/allocation policy as already required by the async design.

Exact dyn callable types/syntax remain part of `abstraction-and-evolution.md` prototype work.

## 14. Closure destruction

When a closure value's lifetime ends normally:

- owned captures are destroyed in deterministic closure-environment field/order semantics;
- exclusive/shared dependent captures release their access capability; they do not destroy the anchor;
- explicit shared/domain handles release according to those library types;
- no arbitrary hidden asynchronous cleanup occurs.

A consuming closure call transfers/destroys environment fields according to the body and then destroys any remaining initialized captures normally.

This reuses partial-destruction semantics.

## 15. Capture place precision

The compiler should preserve projected capture paths where sound.

If a closure reads only:

```text
state.config.timeout
```

it should not necessarily block exclusive use of unrelated:

```text
state.cache
```

for the closure's whole lifetime.

Likewise two structured closures can capture disjoint mutable fields.

Do not copy Rust's historical implementation quirks where packed layout/deref precision forces broader captures into source semantics; Kero's place graph and layout/alignment rules explicitly determine when narrowing is sound.

If a custom projection does not expose enough disjointness proof, capture conservatively widens and tooling reports the reason.

## 16. Capturing a non-relocatable value

A borrowed capture of a non-relocatable object anchors its storage for the closure's dependency lifetime as ordinary place access would.

An owned capture transfers ownership into the closure environment. If physically constructing/moving the closure would require relocating that capture, result-place/environment construction must place it directly into final storage or reject the requested storage operation.

There is no closure-specific `Pin` mechanism.

## 17. Higher-order callback parameters

Generic APIs need to state invocation needs without inheriting hidden capture details.

Conceptually a generic algorithm can require:

- shared-callable `(T) -> R`;
- exclusive-callable `(T) -> R`;
- consuming-callable `(T) -> R`.

Exact protocol/type spelling is open.

The body is definition-checked against that declared capability.

A shared-callable can satisfy an API that only needs shared invocation. An exclusive-only closure cannot be passed without giving the callee exclusive access to its callback value. A consuming-only closure cannot be invoked repeatedly by an API that promises multiple calls.

Diagnostics explain invocation-count/access mismatch directly rather than naming internal solver traits.

## 18. Effect polymorphism

Calling a callback propagates its operational effect summary.

Conceptually:

```text
Effects(map(f)) = Effects(map_body) union Effects(f)
```

Therefore a `@no_alloc` higher-order function can accept a callback only when the callback's invocation path is proven allocation-free.

Similarly for trap/block/suspend facts.

This is the finite symbolic effect algebra already established; closures do not require general algebraic effects.

## 19. Async closures

An async closure has the same environment/capture rules.

Calling it with `await` performs direct-style async execution in the current task:

```text
let fetch_one = async fn(url):
    await fetch(url)

let response = await fetch_one(url)
```

Exact literal syntax (`async fn`, etc.) remains grammar work.

The source-level call does not first produce a nested future object.

If capture/environment/frame is statically known, same-task async calls remain compatible with zero-owning-allocation/`@no_alloc` requirements.

Captured dependencies must remain valid across suspension for as long as the frame actually needs them; the async frame's structural dependency metadata records this.

## 20. Async closure invocation mode

Async suspension does not by itself force consuming invocation.

An async closure that only shared-borrows environment can be shared-callable sequentially/concurrently where `Sync` and runtime rules allow.

An async closure that exercises an exclusive captured capability requires exclusive invocation for the full suspended operation's access duration.

A consuming async closure transfers environment ownership into the invocation/frame and cannot be called again.

The compiler must not release an exclusive invocation borrow merely because the task suspended; suspension is not the end of the access.

## 21. Structured spawn with shared captures

A structured child may capture parent data by shared access while the child lives.

For executor-local child work, ordinary dependency/access rules suffice.

For work that may execute on another worker thread:

- shared captured `T` requires referent `T: Sync`;
- the dependent capture remains valid because structured scope guarantees child completion before the anchor is destroyed.

The parent can continue making nonconflicting shared uses but cannot mutably/consume the anchor until the child ends.

## 22. Structured spawn with exclusive captures

Kero should allow a stronger pattern than the earlier conservative task-group draft: **one structured child may receive an exclusive borrow of parent storage** when the scope proves it is joined before parent conflicting use.

Conceptually:

```text
spawn let task = async fn[mut buffer]():
    await fill(buffer)

# conflicting buffer use forbidden here while child is live
await task
use(buffer)
```

For cross-worker execution, an exclusive captured `T` requires the ability to move/exercise that exclusive access across threads, conceptually `T: Send` (analogous to transferring `&mut T`), not `T: Sync`.

The parent loses conflicting access for the child lifetime.

This is safe structured concurrency and is important for parallel decomposition without mandatory shared locks.

## 23. Disjoint exclusive captures across children

If the place checker proves disjointness, multiple children may receive separate exclusive projections:

```text
let (left, right) = buffer.split_at_mut(mid)?

spawn let a = async fn[mut left](): ...
spawn let b = async fn[mut right](): ...

await a
await b
```

This enables safe parallel work over arrays/matrices/packet partitions.

The checker must not collapse disjoint projections back to a whole-root lock simply because tasks are involved.

Cross-worker referent requirements apply independently to each capture.

## 24. Owned spawn captures

Longer-lived/independent child state transfers ownership explicitly:

```text
spawn let task = async fn[owned request]():
    await process(request)
```

For cross-worker spawn, owned `request` must satisfy `Send`.

The child owns/destructs it normally.

A parent cannot use `request` after closure formation/spawn.

## 25. Local versus transferable spawn

The spawn API/scope declares whether a child may move to another worker.

Local structured spawn can contain non-`Send` owned/exclusive state as long as access/dependency rules hold.

Transferable spawn uses `Send`/`Sync` requirements described above.

Do not make legality depend on whether today's runtime happens to schedule a task locally; the execution domain is an API contract.

## 26. Detached/unstructured callbacks

Safe borrowed captures cannot be detached beyond their structural owner scope.

Long-lived services use an owned supervisor/service group. The supervisor owns child closure environments or depends on anchors that outlive the supervisor by ordinary dependency rules.

Foreign callback registration uses the owned `Registration`/context lifetime model from `ffi-abi-semantics.md`.

There is no safe universal “make this closure static by leaking its captures.”

## 27. Reentrancy and concurrent invocation

A shared-callable closure is not automatically safe for concurrent invocation. Concurrent shared invocation requires the closure/environment to satisfy `Sync` and any dynamic target APIs to permit it.

An exclusive-callable closure cannot be invoked concurrently through the same capability because each invocation requires exclusive access for its duration.

A closure with internal atomics/locks can expose shared-callable behavior when its safe body only uses shared APIs whose interior mutation is synchronized.

This falls out of ordinary method/access rules.

## 28. Closure identity/equality

Closures do not have implicit structural `Eq`/`Hash` based on captured fields and code identity.

If an application needs stable callback identity for registration/removal, use an explicit registration token/handle or named function + context identity.

Do not expose compiler-generated closure type/layout names as stable serialization/ABI identity.

## 29. FFI callbacks

A noncapturing closure/function can coerce/export to a foreign function pointer when ABI-compatible.

A capturing closure uses an explicit trampoline + context owner. No hidden heap allocation or executable trampoline generation is inserted by ordinary coercion.

Thread/reentrancy/lifetime contracts from the foreign API determine `Send`/`Sync` and retention requirements.

## 30. Diagnostics

Examples should focus on ownership/access intent:

- “closure reads `config` through shared capture; `config` cannot be consumed while this closure remains live.”
- “closure mutates `count`; add an explicit `mut count` capture.”
- “closure consumes `job`; add an explicit `owned job` capture.”
- “this callback parameter is borrowed; it cannot be stored in the returned value. Accept it as `owned` or return a value that depends on the callback.”
- “spawned worker shares `state`; `State` must be `Sync` for cross-worker shared access.”
- “spawned worker exclusively borrows `buffer`; conflicting parent access resumes after the child joins.”

Structured fix-its may add capture modifiers where unambiguous.

## Open surface questions

Do not freeze yet:

1. exact closure literal parameter syntax;
2. exact capture-list punctuation and whether projected capture places are written directly;
3. public callable protocol/type names for shared/exclusive/consuming invocation;
4. opaque anonymous closure return syntax (`some Callable`, inferred local-only type, etc.);
5. dynamic callable erasure type naming/storage policy;
6. whether explicit `copy` capture uses `[copy x]` or a local `let snapshot = copy x` convention;
7. async closure literal spelling;
8. spawn syntax and local-versus-transferable API spelling.

The ownership/dependency/invocation model can be implemented/prototyped before those are frozen.

## Acceptance tests

Before normative freeze require:

1. implicit shared capture of affine value with last-use release;
2. explicit `mut` capture and repeated invocation;
3. explicit owned capture with repeated nonconsuming invocation;
4. closure becoming consuming-callable only when body consumes captured state;
5. immutable `Copy` capture optimization without semantic change;
6. mutable `Copy` binding remains live captured unless explicit snapshot;
7. returned borrowed closure whose dependency anchors are enforced;
8. owned escaping callback stored without hidden allocation when statically sized;
9. explicit dynamically erased owning callback with visible storage cost;
10. place-precise disjoint captures from one aggregate;
11. custom projection capture preserving disjointness;
12. callback effects propagating through `@no_alloc` higher-order function;
13. direct async closure with borrowed capture across suspension;
14. structured shared cross-worker capture requiring `Sync`;
15. structured exclusive cross-worker capture requiring `Send` and blocking parent conflicts;
16. two disjoint mutable captures executing in parallel child tasks;
17. local spawn using non-`Send` owned state;
18. foreign asynchronous callback registration holding context until unregister;
19. consuming closure partial destruction of remaining environment fields;
20. diagnostics compared against equivalent Rust/Swift ownership failures.
