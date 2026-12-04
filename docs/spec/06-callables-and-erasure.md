# 6. Callables, Opacity, and Dynamic Dispatch

Examples in this chapter use V2 specification syntax.

## Callables and function values

- `fnptr(A) -> R` is an environment-free `Copy` function pointer. It may
  quantify fresh invocation origins, as in
  `for['a] fnptr(ref['a] Row) -> ByteView['a]`. Type and const parameters
  must be fixed before conversion to a function pointer. A compatible
  noncapturing closure can coerce to a function pointer.
- A named generic function item is a zero-sized static value with its
  unapplied binders. It can satisfy a compatible universally quantified
  callable bound through static specialization.
- Callable bounds `fn(A) -> R`, `mut fn(A) -> R`, and `consume fn(A) -> R`
  require shared, exclusive, and owning environment access respectively.
  Shared invocation can satisfy an exclusive bound. Shared or exclusive
  invocation can satisfy an owning bound when result loans and cleanup allow
  the consumed environment to be destroyed. Reusable callable constraints
  can be named with `trait Name[Args] = CallableContract`.
- A nominal value with a compatible public inherent `call` method supports
  call syntax and satisfies the corresponding bound. `counter(2)` invokes
  `counter.call(2)`.

### Callable signature contracts

`for[binders where predicates]` prefixes a callable signature. The `where`
clause is optional and restricts the domain of the binders. Each call
instantiates those binders afresh. A supplied callable must satisfy the
signature for every substitution admitted by the declared domain.
`fnptr` and erased callables can quantify only origins. Static callables
can also quantify type binders such as `T` or `T: Bound` and const binders
such as `const N: int`. Those arguments are resolved at each call, with
specialization using the checked generic body.

Parameters in a callable signature may be written as `Type` or `name: Type`.
The optional names document parameter positions and play no part in
compatibility. Calls through an abstract callable bound, `fnptr`, or an
erased callable such as `dyn fn` use positional arguments. Named arguments
require a statically resolved declaration.

A callable contract may append `ensures { ... }` after the result type. The
supplied callable must prove every required predicate after substituting
the corresponding parameters by position.
The guarantee applies over the full declared domain and follows the
[transfer summary rules](02-ownership-and-borrowing.md#outcome-conditioned-transfer-summaries).

Ordinary origin elision applies to callable signatures. The result of
`fnptr(ref Row) -> ByteView` can borrow the row from that invocation.
Storing the pointer retains code alone.

### Passing callbacks by value or by reference

`ref F` forwards shared invocation. `mut F` forwards shared or exclusive
invocation as supplied by `F`. Each reference layer constrains access.
A shared layer cannot grant exclusive access through an inner descriptor.

An owning generic input such as `var keep: P` acquires the value given to it.
An owned callable carries its environment. A borrowed callable carries a
descriptor to its continuing environment. `var` makes the parameter slot
writable for exclusive invocation when the bound permits it.

For `p: mut F`, an owning generic input acquires bare `p` by transfer.
Pass `mut p.*` to lend the referent through a child loan and keep `p` for
reuse once the loan ends. `mut p` borrows the descriptor slot and requires
a writable binding. A known exclusive input follows the
[call-site reborrowing rule](02-ownership-and-borrowing.md#borrowing-at-call-sites-and-implicit-exclusive-reborrowing).
On either normal outcome, cleanup destroys remaining acquired owners or
ends the acquired descriptor's access. Surviving loans follow the public
result and continuing-storage contracts. Effects of earlier calls persist
on failure.

## Closures and captures

Closure syntax is `[for[binders where preds]] [portable] [consume] fn [[captures]] (params) [-> R] { body }`.
An expected callable contract supplies omitted parameter and result types and
origins. Without one, a closure can infer a monomorphic result from its tail
and return expressions if the result exposes no unannotated origins.

An omitted capture list infers the minimum access required for each free
path. Reads and Copy reads use shared borrowing. Exclusive access through
an immutable `mut T` descriptor uses unique-immutable borrowing and requires
exclusive invocation. Writes to outer storage borrow exclusively. Affine
consumption or explicit `move` transfers ownership. Captures narrow to
used record fields and declared `region`s, including disjoint projections
through a single exclusive reference. Narrowing stops at indexing and
whole-`self` receivers. Construction order follows declaration and field
order. An access conflict rejects the capture.

| Explicit capture | Effect |
|---|---|
| `[x]`, `[move x]` | Acquire by Copy-or-Move or force transfer |
| `[var s]`, `[var s = init]` | Acquire private writable state |
| `[k = expr]` | Evaluate an initializer once |
| `[ref x]`, `[mut x]` | Borrow the selected place |
| Final `..` | Acquire remaining free variables by Copy-or-Move |
| `[]` | Empty environment |

Explicit captures evaluate in written order. For example, this closure owns a
private counter and borrows its environment exclusively on each call.

```vero
var next = fn[var n = 0]() -> int {
    n += 1
    n
}
let first = next()
```

Plain `fn` infers the least invocation access required by the body.
`consume fn` forces owning invocation. An explicit environment receiver
(`self: ref Env`, `self: mut Env`, or `self: Env`) fixes access and can
expose ownership for recovery. Remaining captures are destroyed in reverse
construction order on normal cleanup, including interrupted construction
and disposal of a callable that was never invoked.

## Return-position `opaque` types

The callee selects one hidden concrete type for each opaque result
declaration, parameterized by its admitted dependencies. All returning
paths must agree on that type. Opacity uses static dispatch and requires
no boxing.

| Form | Admitted declaration dependencies |
|---|---|
| `opaque Trait` | None. The opaque type is closed. |
| `opaque['a, T] Trait` | Exactly the permitted binders named in the list. Const binders can also be named. |
| `opaque[..] Trait` | All in-scope declaration binders, including elided declaration origins and anonymous input type binders. |

The list controls which binders the hidden type and published bounds may
mention. A dependency may be permitted and unused. `[..]` expands from the
elaborated signature in declaration order, before the body is checked.
Binders local to a nested callable or family equation stay local to it.
Callers see the declared bounds, associated equalities, guarded bounds,
and checked origin variance. Private structural markers such as `Copy` or
`Transfer` must be published before callers can use them.

```vero
pub fn constant(value: int) -> opaque fn() -> int {
    fn[value]() { value }
}

pub fn later(test: fn() -> bool) -> opaque[..] fn() -> bool {
    fn[test]() { test() }
}

pub fn view_later['a, T](value: ref['a] T) -> opaque['a, T] fn() -> ref['a] T {
    fn[value]() { value }
}
```

For `later`, `vero inspect --decl later` shows a fresh inference-only
binder for `test` bounded by `fn() -> bool` and the expansion of `[..]`
to that binder alone. Inspection gives the binder a declaration-local
label and reports the same capture list regardless of the body.

Trait-method opaque returns define an implementation-specific result
family indexed by enclosing trait binders (including `Self`) and method
origins. Method-local type or const binders, including anonymous inputs,
cannot index that family. A `[..]` expansion containing an ineligible
binder rejects. A precise list can omit it.

A value produced through an opaque value retains only the loans allowed
by the operation's published interface. For example, a preview iterator
can retain both a document and a query while giving each item the document's
origin, provided its public bounds exclude the query as a possible item
supplier. Apply the [loan-retention rules](02-ownership-and-borrowing.md#loan-retention-across-interfaces)
after normalizing the associated equality.

## Dynamic dispatch (`dyn Trait` and erased callables)

### Types, origin bounds, and representation

`dyn Trait` is an unsized existential used behind `ref`, `mut`, or
`Box`. These handles are sized and carry a data pointer and a vtable.

| Spelling | Meaning |
|---|---|
| `ref['a] dyn Trait`, `mut['a] dyn Trait` | Borrow for `'a` and require object validity for `'a` |
| `ref['a] dyn['env] Trait` | Borrow for `'a` with object validity for `'env`, requiring `'env: 'a` |
| `Box[dyn Trait]` | Owned erasure with default object validity `'static` |
| `Box[dyn['env] Trait]` | Owned erasure whose payload can retain loans valid for `'env` |
| `dyn['env] (Trait + Send + Share)` | Erasure that publishes the checked thread-safety bounds |

At a known erased destination, a compatible `ref T`, `mut T`, or
`Box[T]` coerces its handle when `T: Sized` and the trait, origin, and
marker bounds hold. Coercion preserves the payload address without
allocating. Known exclusive inputs still reborrow. To erase an owner,
construct the box explicitly with `Box.new` or `Box.try_new`. The core
provides neither implicit downcasting nor trait-to-trait upcasting.
Disposing of a borrowed handle leaves the referent alive. Disposing of a
box invokes the checked destructor through the vtable before freeing storage.

### Dyn-compatibility (object safety)

After alias normalization, fix trait arguments and associated members with
public equations. For an associated family, use binder form
`Handler[Error['a] = Refusal['a]]`. The family index on the left binds
`'a` universally over the equation's declared domain. Each call uses its
own invocation origin. The equation does not equate that origin with
object validity or independently promise a receiver loan.

Dispatchable methods use `self: ref Self`, `self: mut Self`, or
`self: Box[Self]`. They may quantify fresh invocation origins. After
applying the equations, their signatures may use `Self` only in the
receiver and its outlives predicates. They cannot return implementation-specific
opaque results. Static methods, by-value receivers `self: Self`, and
methods with type or const binders (including anonymous binders and packs)
must be excluded from the vtable with `where Self: Sized`. A trait
requiring `Self: Sized` is ineligible. Source impls cannot overlap the
checked evidence that `dyn Trait` implements `Trait` and its supertraits.

### Erased callables

`dyn fn`, `dyn mut fn`, and `dyn consume fn` provide single-method
erasure with shared, exclusive, and boxed owning receivers.

```vero
let check: ref dyn fn(ref Row) -> bool = ref predicate
let update: mut dyn mut fn(ref Row) -> bool = mut stateful
let job: Box[dyn consume fn() -> Result[void, JobError]] = Box.new(task)
```

`check(row)` shares the environment, `update(row)` borrows it exclusively,
and `job()` consumes the box, executes the owning call, and frees the box
after checked cleanup. Shared and exclusive boxed callables invoke through
`.as_ref()` and `.as_mut()`.
