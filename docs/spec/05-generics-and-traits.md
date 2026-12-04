# 5. Generics, Traits, and Derives

Examples in this chapter use V2 specification syntax.

## Check-once generics, inference, and defaults

Functions, structs, enums, traits, and impls can bind origins, types, and
constants, as in `['a, T: Bound, const N: int]`. Check each generic body
once for types, loans, and cleanup using declared bounds and published
structural properties. Specialization substitutes in the checked program.

Owning type parameters default to `Sized`. Use `T: ?Sized` where an
unsized referent is permitted, including behind `Box`, `ref`, and `mut`.
Type and const parameters can declare defaults. Apply them after local
constraints resolve. Named interfaces fix their applications from declarations.

Named functions and trait requirements can set scalar or static-view value
defaults, as in `limit: int = 100` or `sep: TextView = ","`. Check defaults
at declaration. Defaults supply no type constraints or runtime computation.
Only a call through a statically resolved declaration can omit such inputs.

A trailing `...T` binder expands pointwise over a statically sized type
tuple. A named function can have one positional value pack, such as
`values: ...ref T`. Fixed parameters before it fill first. The pack
takes the remaining positional arguments. Fixed parameters after it
are named-only, with ordinary defaults allowed. Supply pack elements
positionally or with a spread `...values`. Empty packs are valid.
Arguments prepare in written order. Use `for ...value in values` for
checked pack iteration. A function pointer takes the full expanded arity
including any fixed suffix and carries no labels or defaults.

### Inline bounded parameters

```vero
fn insert(target: mut some store.Store[store.Row], row: store.Row)
    -> Result[void, store.Refused[store.Row]] {
    target.insert(row)
}

fn selected(row: ref Record, select: fn(ref Record) -> bool) -> bool {
    select(row)
}
```

Each parameter-position `some Bound` introduces a fresh inference-only type
binder with that bound. `target: mut some store.Store[store.Row]` elaborates
to a known exclusive input `target: mut S` with a fresh `S: store.Store[store.Row]`.
Normal call-site borrowing applies through that input. A parameter written as
a callable bound introduces the same kind of binder. For example,
`var account: mut fn(ref Record) -> bool` is a writable value parameter of
fresh type `F` bounded by `mut fn(ref Record) -> bool`. The inner `mut`
governs invocation access. `fnptr` and `dyn` remain concrete type forms.

Anonymous binders occupy no explicit type-argument slots. Each occurrence has
its own identity, even with identical bounds. Name the binder in the generic
list to share it across parameters, project an associated member in a return
type, or name it in an explicit opaque capture list. `opaque[..]` can capture
anonymous input binders when the [opaque result rules](06-callables-and-erasure.md#return-position-opaque-types)
permit their dependencies. Method-local anonymous binders are subject to the
same trait-method restrictions as named method type parameters.

## Coherent traits and associated members

Traits declare method requirements, optional default bodies, ordinary associated types (`type Item`), and **origin-indexed associated families** (`type Item['a] where Self: 'a`).

- **Coherence:** An `impl Trait for Type` must live in the defining module of either `Trait` or `Type` (references and aliases are transparent when identifying the nominal head). Overlapping implementations and unconstrained type parameters reject. No specialization or negative impls.
- **Inherited impl signatures:** Inside `impl Trait for Type`, methods may omit parameter types, result types, or method generic binders to inherit them directly from the substituted trait requirement (unlike free/inherent functions, where omitted result means `void`).
- **Qualified projection:** `T.Item` works when declared bounds uniquely identify the member. Use the qualified form `type[T as Trait[Args]].Item['a]`. A member type obtained from a declared bound can be used or inferred in the body even if it does not appear in the enclosing signature.
- **Guarded bounds:** Bound intersections may include positive implications `(T: Copy => Copy)` or `(T: Send => Send)`. Producers prove the consequent under the antecedent. Consumers apply it only when the antecedent is proved from public facts.
- **Intentionally excluded from core:** Applied invocation-result reflection (`type[f as fn(...) -> _].Output`) and type/const-indexed associated families (`type Selection[T]`) are omitted to keep type normalization predictable and fast. Use ordinary generic forwarding `F`, per-type traits (`SelectorFor[T]`), nominal wrappers, or `dyn Trait` ([chapter 6](06-callables-and-erasure.md)) instead.

### Iteration and lending (`Iterator` and `Lender`)

```vero
pub trait Iterator {
    type Item
    fn next(self: mut Self) -> Option[Self.Item]
}

pub trait IntoIterator {
    type Item
    type Iter: Iterator[Item = Self.Item]
    fn into_iter(self: Self) -> Self.Iter
}

pub trait Lender {
    type Item['a] where Self: 'a
    fn next['a](self: mut['a] Self) -> Option[Self.Item['a]]
}

impl['d, I: Iterator] Iterator for mut['d] I {
    type Item = I.Item
    fn next(self: mut Self) -> Option[Self.Item] { Iterator.next(mut self.*.*) }
}

impl[I: Iterator] IntoIterator for I {
    type Item = type[I as Iterator].Item
    type Iter = I
    fn into_iter(self: Self) -> Self.Iter { self }
}
```

- `Iterator.Item` cannot retain the temporary `next` receiver borrow, but it
  can retain other loans. On normal return, the updated iterator and any
  yielded item are ready together. Keeping the item does not prevent
  another step or prevent an owner from moving or dropping the iterator.
  The implementation must ensure that retained exclusive access is
  compatible with continuing access, for example by splitting a mutable
  slice before yielding its head. Shared items may alias. The item need
  not come from existing iterator storage.
- `None` means no item was yielded on this call. It does not imply that
  the iterator was unchanged, exhausted for good, or released any particular
  loan. A `for` loop stops at its first `None`. The caller may step the cursor again if the loop borrowed it. Cleanup follows the actual remaining
  values on each exit, including when a later step returns `None` while an
  earlier item is live. The [loan retention rules](02-ownership-and-borrowing.md#loan-retention-across-interfaces)
  apply to both the result and the updated cursor.
- `Lender.Item['a]` can borrow from `self` for the current step (enabling
  zero-copy line/buffer reuse). Generic lending selectors like `find_lending`
  quantify predicates over the full fresh domain
  `for['call where L: 'call] mut fn(ref L.Item['call]) -> bool`
  so a false predicate cannot retain a borrowed candidate across steps. A generic
  selector destroys rejected candidates before the next borrow. If continuing requires returning a
  checked-out owner, use an explicit release or a release-aware API.

### Plain and callback-fallible algorithms

The pairs `find` / `try_find`, `fold` / `try_fold`, and `sort` /
`try_sort` expose plain and callback-fallible forms of the same algorithm.
Each pair shares a `Result` engine. The plain facade adapts the callback to
return `Ok` with error type `never` and extracts success with infallible `?`.
This keeps acquisition, callback order, cleanup, and partial effects aligned
while giving common callers a plain return type. The fallible form stops at
the first callback error. The algorithm's interface defines what survives
that error. An unconstrained `map` keeps `Result` as ordinary data.

### Public proof forwarding

Ordinary libraries can declare and forward Chapter 2's
[outcome-conditioned transfer summaries](02-ownership-and-borrowing.md#outcome-conditioned-transfer-summaries)
with `ensures`. For example, a wrapper around `List.try_push` can publish
`returns(result.item, item)` and `retains(dst.*, old(dst.*))` on `.Err`.
It proves the clauses from the callee's public summary, including any
additional cleanup on the wrapper's exit paths. Each promise must hold
on every return producing its variant. Refinement tracks one outer
result discriminant at a time.

A wrapper can also forward a checked `split` guarantee or prove one from
known disjoint projections. It can express structural eligibility with
a `Transfer` bound and publish that proof on a wrapper or opaque result.
Third-party and standard library functions use the same contracts.
Callers need only the published interface, including when the contract
is carried by an abstract callable. See
[public splits](02-ownership-and-borrowing.md#public-disjoint-splits)
and [memory-space transfer](08-concurrency-and-compute.md#memory-spaces-and-transfer).

## Closed structural derives

Nominal structs and enums accept any nonempty, distinct subset of **`@derive(Copy, Clone, Equal, Order, Hash, Debug)`**. Names resolve to standard prelude identities independent of local imports. Requirements are generated solely from **stored field types** (never phantom generic parameters), checked once in the defining module.

```vero
pub trait Copy where Self: Sized {}
pub trait Clone { fn clone(self: ref Self) -> Self }
pub trait TryClone {
    type Error
    fn try_clone(self: ref Self) -> Result[Self, Self.Error]
}
pub trait Order: PartialOrder {
    fn compare(self: ref Self, right: ref Self) -> Ordering
}
pub trait Hasher {
    fn write(self: mut Self, bytes: ByteView)
    fn finish(self: ref Self) -> u64
}
pub trait Hash: Equal {
    fn hash(self: ref Self, state: mut dyn Hasher)
}
pub trait Debug {
    fn debug[W: io.Write](self: ref Self, writer: mut W) -> Result[void, W.Error]
}
```

| Derive | Generated behavior |
|---|---|
| `Copy` | Structural bit/descriptor duplication. Custom `Drop` forbids this derive. |
| `Clone` | Clones active fields in declaration order (hosted containers allocate with abort-on-OOM, while immutable `Text.clone()` shares backing in O(1)). Rejected on custom-`Drop` types (implement manually when valid). |
| `Equal` | Compares variant tag then active fields left-to-right, short-circuiting on mismatch. |
| `Order` | Requires `Equal` in the same derive set. Compares variant ordinal then active fields lexicographically and generates matching `PartialOrder`. Floats are excluded (`PartialOrder` only). |
| `Hash` | Requires `Equal` in the same derive set. Hashes variant ordinal (8-byte LE) then active fields in declaration order. Equal values produce identical byte streams. Floats are excluded. |
| `Debug` | Streams compact UTF-8 representation (`Type { field: val }`, `Type.Case`, `Type.Case(payload)`, `Type.Case { field: val }`) to any `io.Write` sink with zero heap allocation. Use a manual impl to redact private fields. |

`Default` and `TryClone` are intentionally excluded from `@derive`: default values are domain choices, and fallible error aggregation is API policy. Standard container `TryClone` implementations (`List`, `Box`, `Text`) guarantee non-aborting OOM refusal without allocating the error. A bare generic `T: TryClone` bound alone specifies only the fallible signature unless paired with an operational guarantee.

## Fixed operator traits and scalar `const fn`

Arithmetic (`Add`, `Sub`, `Mul`, `Div`, `Rem`, `Neg`, `BitAnd`,
`BitOr`, `BitXor`, `BitNot`, `Shl`, `Shr`), compound assignment,
equality (`Equal`), ordering (`PartialOrder`, `Order`), and checked addition
(`CheckedAdd`) use fixed traits in `std.ops`. Short-circuit `and` and `or`,
plain assignment, borrowing, and postfix `.*` are intrinsic operations.

### Bounded compile-time evaluation

A scalar `const fn` supports integers, booleans, and bounded scalar control
flow. It uses the same target arithmetic at compile time and at runtime.
Evaluation for constants, array lengths, and defaults has deterministic work
and depth limits. Symbolic const expressions compare structurally with
declared equalities such as `where N = M`.

#### Static branches

`comptime if cond { ... } else { ... }` selects an arm using a compile-time
boolean. Resolve names and type- and borrow-check both arms once against the
declared bounds. Each arm may use the narrow static facts established for it,
such as `N == 16` in the true arm or a capability entailed by a declared
target profile. Refinements use bounded rules over declared constants and
capabilities. Both arms must satisfy the surrounding result and continuation
contract for their reachable paths. Only the selected arm executes or
contributes code. Selection cannot probe for undeclared members, rescue a
missing bound, or trigger speculative checking at instantiation.

#### Static loops

`comptime for i in 0..N { ... }` requires a finite compile-time iteration
count. Check the body once with the symbolic bound `0 <= i < N` and an
inductive invariant on loop-carried owners, place readiness, and loans.
Establish the invariant before entry and reestablish it on every reachable
back edge, including `continue`. Moving an outer affine owner requires repair
before the back edge unless the public facts prove at most one iteration.
Check exits against the corresponding post-loop obligations, including the
zero-iteration path. Iteration-specific loans cannot cross an edge unless the
invariant permits them.

Source-level `comptime` work and expansion limits are deterministic and
independent of build mode and optimization settings. Exceeding a source limit
produces a diagnostic. The backend may substitute indices and unroll the
checked body using its refinements, access plans, and cleanup schedules.
Exhausting an optional lowering or unrolling budget skips that optimization
and preserves source acceptance.
