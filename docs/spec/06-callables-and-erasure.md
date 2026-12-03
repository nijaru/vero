# 6. Callables, Opacity, and Dynamic Dispatch

## Callables and function values

Vero has three callable forms sharing one invocation, borrowing, and cleanup contract:

- **Function pointers (`fnptr(A) -> R`):** Environment-free `Copy` code pointers. May quantify fresh invocation origins (`for[origin a] fnptr(ref[a] T) -> ref[a] U`), never runtime-universal type/const binders. Non-capturing closures convert implicitly to compatible `fnptr` types; capturing closures never do.
- **Static generic function items:** A named generic function item (e.g., `count_ranked_with`) retains its unapplied type/const/origin binders as a zero-sized static item type and satisfies compatible universal callable bounds (`for[T: Ranked, F: mut fn(ref T) -> bool] fn(...) -> int`) via static monomorphization—without implying runtime-erased polymorphic dispatch.
- **Callable bounds:** `fn(A) -> R` (shared environment), `mut fn(A) -> R` (exclusive environment), and `consume fn(A) -> R` (owning environment). Shared callables adapt to exclusive and either to consuming when results and cleanup permit. Reusable callable constraints may be named via `trait Name[Args] = CallableContract`.
- **Nominal callables:** Any nominal type with a public inherent `call` method satisfies the matching callable bound (`counter(2)` elaborates to `counter.call(2)`).

A projection such as `fnptr(ref Row) -> ByteView` uses ordinary origin elision:
its result may borrow the row passed to that invocation. This differs from a
callback returning a fixed `K` independent of the invocation origin. The
[sorted job view](../../examples/job-queue/README.md#keep-the-sort-and-search-on-the-same-key)
uses each projected key only for comparison, before moving any row, and uses
the same projection for lookup. Storing the function pointer stores code,
not a loan of any row previously passed to it.

### Passing callbacks by value or by reference

`ref F` forwards a shared `fn` of its referent. The forwarded callable can
satisfy a `mut fn` bound through shared-to-exclusive callable adaptation:
invocation still has only shared access to the referent. A shared reference to
a mutable-only callback cannot use that callback's mutable invocation.
`mut F` can forward either shared or mutable invocation. For nested references,
apply the forwarding rule at each layer; a shared layer never grants exclusive
access through an inner descriptor.

A generic value parameter such as `var keep: P` can acquire an owned callable,
a shared descriptor (`ref predicate`), or an exclusive descriptor (`mut plan`).
Only the first acquires the environment itself. The others invoke the actual
borrowed environment; destroying the descriptor does not destroy its target.
`var` lets the body invoke a mutable environment when `P` provides one. It does
not make a shared predicate mutable or add a `Copy` guarantee.

If `p: mut F` is already a descriptor, passing bare `p` to an owning generic
`P` transfers that descriptor. Pass `mut deref p` to lend a child and keep
`p` for a later call. `mut p` instead borrows the descriptor's slot and
requires a writable binding. A separately declared `mut F` input uses the
[known-input reborrowing rule](02-ownership-and-borrowing.md#borrowing-at-call-sites-and-implicit-exclusive-reborrowing).
On either normal outcome, ordinary cleanup destroys an acquired environment
that was not transferred out, or ends the acquired descriptor's access as
applicable. A new loan can outlive the call only if a checked result or
another published value retains it. Borrowing does not undo effects from
invocations before a failure.

The [report application](../specimens/numeric-report/application/README.md#pass-a-predicate-or-lend-a-continuing-policy)
uses one generic value parameter for a threshold predicate and a continuing
budget. A separate interface can use a known borrowed input when it needs to
promise that callers keep the callback.

## Closures and captures

Syntax: `[for[binders where preds]] [portable] [consume] fn [[captures]] (params) [-> R] { body }`.

- **Type inference:** Expected callable contracts supply omitted parameter types, result types, and origins. Without an expected contract, body tail/return expressions infer a monomorphic result type if it exposes no unannotated origins.
- **Inferred captures (omitted list):** Free paths are captured with the minimum required access:
  - Shared borrow for reads and `Copy` reads.
  - Unique-immutable borrow for exclusive referent operations through an immutable `mut T` binding (non-`Copy`, requires `mut fn`).
  - Exclusive borrow for mutating outer storage.
  - Ownership transfer for affine consumption or explicit `move`.
  - Captures narrow to used record fields and declared struct `region`s (including disjoint field/region projections through a single `mut` reference, stopping at indexing and whole-`self` receivers), ordered deterministically by declaration and field order—never body first-use order. Failed borrows never retry as ownership.
- **Explicit captures (`[...]`):**
  - `[x]` acquires `x` by value (Copy or Move); `[move x]` forces transfer even for `Copy`.
  - `[var s]` (shorthand for `[var s = s]`) and `[var s = init]` create private writable owned state; `[k = expr]` snapshots an initializer once in written order.
  - `[ref x]` / `[mut x]` explicitly borrow target places.
  - `[..]` at the end of a list selects Copy-or-Move value capture for remaining free variables (`fn[..]` captures everything by value).
  - `fn[]` captures nothing.
- **Invocation access:** Plain `fn` infers the least required environment access (`fn`, `mut fn`, or `consume fn`) from checked body operations. Write `consume fn` to force owning invocation/cleanup, or explicit `self: ref Env` / `self: mut Env` / `self: Env` to pin receiver access (e.g., returning `Err(self)` on retry).
- **Cleanup:** Remaining captures destroy in reverse construction order (unwinding in the same order as interrupted construction). Skipped callbacks still destroy their captures.

## Return-position `opaque` types

Return-position `opaque Trait` hides one concrete type selected by the callee without boxing or dynamic dispatch. All returning paths in the function must agree on the same concrete type.

```vero
pub fn filter[I: Iterator, P](iter: I, pred: P) -> opaque[I, P] Iterator[Item = I.Item]
where P: mut fn(ref I.Item) -> bool { ... }

pub fn make_checker[T: Ranked](min: T)
    -> opaque[T] (fn(ref T) -> bool + (T: Copy => Copy)) { ... }
```

- **Explicit dependency lists:** `opaque Trait` is closed (no free non-static origins or generic parameters). `opaque[origin a, T, N] Trait + Other` explicitly lists every free origin, type, or const parameter the hidden representation may depend on.
- **Published contract only:** Callers see only the declared bounds, guarded bounds (such as `(T: Copy => Copy)`), associated equalities, and checked origin variance—never private `Copy` or private fields.
- **Trait method opaque returns:** Trait requirements may return `opaque[...] Trait` indexed only by enclosing trait parameters and method origins (not method type/const parameters), defining an anonymous implementation-specific result family.

A hidden dependency of an opaque value is not automatically a dependency of
a value obtained through it. Normalize the published associated equality and
check the operation's [loan contract](02-ownership-and-borrowing.md#loan-retention-across-interfaces).
For example, a [lazy records preview](../specimens/text-records/README.md#preview-matches-without-retaining-the-query-in-each-row)
can retain a document and a query in its opaque iterator while publishing an
`Item` drawn only from the document. The interface must exclude the query as
an item supplier; spelling the origins differently does not suffice if the
public bounds allow the query to supply it. This also does not make two actual
inputs disjoint.

## Dynamic dispatch (`dyn Trait` and erased callables)

For open provider sets, heterogeneous collections, plugin boundaries, and reduced monomorphization bloat, Vero provides first-class dynamic dispatch via **`dyn Trait`**.

### Types, origin bounds, and representation

`dyn Trait` is an **unsized referent-only existential**: it cannot live inline by value, but `ref dyn Trait`, `mut dyn Trait`, and `Box[dyn Trait]` are all `Sized` fat pointers `(data_ptr, vtable_ptr)`.

| Spelling | Meaning |
|---|---|
| `ref[a] dyn Trait` | Shorthand for `ref[a] dyn[origin a] Trait` (`Copy`; target valid for `a`) |
| `mut[a] dyn Trait` | Shorthand for `mut[a] dyn[origin a] Trait` (affine; target valid for `a`) |
| `ref[a] dyn[origin b] Trait` | Borrowed for `a`; hidden target valid for `b` (`origin b: a`) |
| `Box[dyn Trait]` | Shorthand for `Box[dyn[origin static] Trait]` (affine owned erasure) |
| `Box[dyn[origin b] Trait]` | Owned erasure whose hidden target may hold loans valid for `b` |
| `dyn[origin a] (Trait + Send + Share)` | Erasure carrying checked concurrency markers |

- **Coercion at known erased destinations:** `ref T -> ref dyn Trait`, `mut T -> mut dyn Trait`, and `Box[T] -> Box[dyn Trait]` coerce explicitly when `T: Sized`, `T: Trait`, and origin/marker bounds hold—preserving the pointer address with zero extra allocation or payload move. Call-site implicit exclusive reborrowing applies when passing a `mut T` place to a `mut dyn Trait` parameter.
- **No hidden boxing:** An owned `T` never implicitly becomes `Box[dyn Trait]`. Use `Box.new(v)` (hosted) or `Box.try_new(v)` (recoverable, returning actual `v` on refusal) and then coerce the `Box[T]`.
- **No implicit downcasting or trait-to-trait upcasting** in the core baseline.
- **Drop:** Dropping `ref`/`mut dyn Trait` does nothing to the target. Dropping `Box[dyn Trait]` invokes the vtable's checked destructor once in deterministic order and frees the allocation.

### Dyn-compatibility (object safety)

A trait application is dyn-compatible if and only if, after alias normalization:

1. All trait parameters, associated types, and origin-indexed families are fixed by public equations (`Iterator[Item = u8]`, `Handler[for[origin a] Error[origin a] = RouteError[origin a]]`).
2. Every dispatchable method takes receiver `self: ref Self`, `self: mut Self`,
   or `self: Box[Self]`. Static methods, by-value `self: Self` methods, and
   methods with type/const parameters or packs must be excluded from the vtable
   with `where Self: Sized`. A trait requiring `Self: Sized` is not dyn-compatible.
3. Dispatchable methods may bind fresh invocation origins. After substituting
   the public equations, their signatures cannot mention `Self` outside the
   receiver (except receiver outlives predicates) or return implementation-specific
   `opaque` types.
4. No source `impl` may overlap the compiler-supplied evidence that `dyn Trait`
   implements `Trait` and its supertraits.

For example, a handler's public equation
`for[origin input] Error[origin input] = Refusal[origin input]` gives the
same result family at every invocation, instantiated with that call's input
origin. It neither fixes `input` to the stored object's origin nor implies a
loan of the receiver. In the [event host](../specimens/event-service/README.md#refuse-report-and-refill),
the resulting refusal can survive receiver reuse and destruction while still
protecting the actual event bytes. A generic projection with no such public
equation must be checked against its declared bounds; its origin argument alone
does not promise that it has no independent loans.

### Erased callables

`dyn fn(...) -> R`, `dyn mut fn(...) -> R`, and `dyn consume fn(...) -> R` are compiler-known single-method trait objects with receivers `ref Self`, `mut Self`, and `Box[Self]` respectively:

```vero
let check: ref dyn fn(ref Row) -> bool = ref predicate
let update: mut dyn mut fn(ref Row) -> bool = mut stateful
let job: Box[dyn consume fn() -> Result[void, JobError]] = Box.new(task)
```

Calling `check(row)` shares, `update(row)` exclusively borrows the target, and `job()` consumes the box, runs the environment's checked cleanup, and frees its storage. Shared/exclusive boxed callables invoke through `.as_ref()` / `.as_mut()`.

```vero
# Open runtime policy chain — no central enum or producer-family reflection needed
struct PolicyRunner[origin env] {
    steps: List[Box[dyn[origin env] mut fn(u64) -> bool]],
}

impl[origin env] PolicyRunner[origin env] {
    pub fn accepts(self: mut Self, value: u64) -> bool {
        for i in 0..self.steps.len() {
            let step = self.steps[i].as_mut()
            if not step(value) { return false }
        }
        true
    }
}
```
