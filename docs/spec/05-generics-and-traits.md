# 5. Generics, Traits, and Derives

## Check-once generics, inference, and defaults

Generic functions, structs, enums, traits, and `impl` blocks bind `[origin a, T: Bound, const N: int]`.

- **Check once:** Every generic body is type-checked and borrow-checked once against its declared bounds and published structural properties. Specialization substitutes concrete types and generates native instances; it never rechecks source bodies or rescues a missing bound.
- **Sized default:** Owning type parameters implicitly require `T: Sized` unless explicitly relaxed in reference-only/unsized positions (`T: ?Sized` on `Box[T]`, `ref T`, `mut T`, or trait `Self`).
- **Declaration-scoped defaults:** Generic type/const parameters may carry defaults (`struct Map[K, V, H = DefaultHasher]`). Local type constraints always resolve before declared defaults apply; named interfaces fix their applications independently of bodies.
- **Constant parameter defaults:** Named functions and trait requirements may declare scalar or static-view value defaults (`fn report(limit: int = 100, sep: TextView = ",")`). Defaults are checked once at declaration, execute zero runtime code, supply no type-inference constraints, and are omitted only through statically resolved declarations (never through `fnptr`, abstract callable bounds, or `dyn Trait`).
- **Typed variadic packs:** A trailing `...T` type-pack binder expands pointwise
  over a statically sized type tuple, for example `values: ...ref T`. A named
  function with a value pack has one positional pack: fixed parameters before
  it fill first, then the pack takes all remaining positional arguments. Fixed
  parameters after the pack are named-only and may use ordinary constant defaults.
  The pack itself is not a named argument; use positional arguments or spread
  `...values`. An empty pack is allowed. Argument preparation follows written
  order, including when option labels are reordered. Use `for ...value in values`
  for checked iteration over the pack. A concrete function pointer has its full
  expanded arity, including the fixed suffix; it does not carry labels or defaults.

## Coherent traits and associated members

Traits declare method requirements, optional default bodies, ordinary associated types (`type Item`), and **origin-indexed associated families** (`type Item[origin a] where Self: origin a`).

- **Coherence:** An `impl Trait for Type` must live in the defining module of either `Trait` or `Type` (references and aliases are transparent when identifying the nominal head). Overlapping implementations and unconstrained type parameters reject. No specialization or negative impls.
- **Inherited impl signatures:** Inside `impl Trait for Type`, methods may omit parameter types, result types, or method generic binders to inherit them directly from the substituted trait requirement (unlike free/inherent functions, where omitted result means `void`).
- **Qualified projection:** `T.Item` works when declared bounds uniquely identify the member; otherwise write `type[T as Trait[Args]].Item[origin a]`. A member type obtained from a declared bound can be used or inferred in the body even if it does not appear in the enclosing signature.
- **Guarded bounds:** Bound intersections may include positive implications `(T: Copy => Copy)` or `(T: Send => Send)`. Producers prove the consequent under the antecedent; consumers apply it only when the antecedent is proved from public facts.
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
    type Item[origin a] where Self: origin a
    fn next[origin a](self: mut[a] Self) -> Option[Self.Item[origin a]]
}

impl[origin d, I: Iterator] Iterator for mut[d] I {
    type Item = I.Item
    fn next(self: mut Self) -> Option[Self.Item] { (deref self).next() }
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
  loan. A `for` loop stops at its first `None`; if the loop borrowed the
  cursor the caller may step it again. Cleanup follows the actual remaining
  values on each exit, including when a later step returns `None` while an
  earlier item is live. The [loan retention rules](02-ownership-and-borrowing.md#loan-retention-across-interfaces)
  apply to both the result and the updated cursor.
- `Lender.Item[origin a]` borrows from `self` for the current step (enabling
  zero-copy line/buffer reuse). Generic lending selectors like `find_lending`
  quantify predicates over the full fresh domain
  `for[origin call where L: origin call] mut fn(ref L.Item[origin call]) -> bool`
  so a false predicate cannot retain a borrowed candidate across steps. A generic
  selector destroys rejected candidates before the next borrow; it does not
  fulfill a separate release protocol. If continuing requires returning a
  checked-out owner, use an explicit release or a release-aware API.

### Plain and callback-fallible algorithms

Algorithms with a fixed callback shape provide paired plain and `try_*` entry points over one shared `Result`-based engine (e.g., `insertion_sort` / `try_insertion_sort`, `find` / `try_find`, `find_lending` / `try_find_lending`, `fold` / `try_fold`). Plain facades wrap the borrowed callback into `Result[..., never]` and use infallible `?` extraction. Unconstrained `map` preserves `Result` values as ordinary data.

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
| `Copy` | Structural bit/descriptor duplication; forbidden with custom `Drop`. |
| `Clone` | Clones active fields in declaration order (hosted containers allocate with abort-on-OOM; immutable `Text.clone()` shares backing in O(1)). Rejected on custom-`Drop` types (implement manually when valid). |
| `Equal` | Compares variant tag then active fields left-to-right, short-circuiting on mismatch. |
| `Order` | Requires `Equal` in the same derive set. Compares variant ordinal then active fields lexicographically; generates matching `PartialOrder`. Floats are excluded (`PartialOrder` only). |
| `Hash` | Requires `Equal` in the same derive set. Hashes variant ordinal (8-byte LE) then active fields in declaration order. Equal values produce identical byte streams; floats are excluded. |
| `Debug` | Streams compact UTF-8 representation (`Type { field: val }`, `Type.Case`, `Type.Case(payload)`, `Type.Case { field: val }`) to any `io.Write` sink with zero heap allocation. Private fields are formatted; use a manual impl for redaction. |

`Default` and `TryClone` are intentionally excluded from `@derive`: default values are domain choices, and fallible error aggregation is API policy. Standard container `TryClone` implementations (`List`, `Box`, `Text`) guarantee non-aborting OOM refusal without allocating the error; a bare generic `T: TryClone` bound alone specifies only the fallible signature unless paired with an operational guarantee.

## Fixed operator traits and scalar `const fn`

- **Operators:** Arithmetic (`Add`, `Sub`, `Mul`, `Div`, `Rem`, `Neg`, `BitAnd`, `BitOr`, `BitXor`, `BitNot`, `Shl`, `Shr`), compound assignment, equality (`Equal`), ordering (`PartialOrder`, `Order`), and checked addition (`CheckedAdd`) are fixed traits in `std.ops`. Short-circuit `and`/`or`, plain `=`, and `ref`/`mut`/`deref` are not overloadable.
- **Restricted scalar `const fn`:** Functions explicitly marked `const fn` operating on integers, booleans, and bounded scalar control flow execute identically at compile time (for `const` items, array lengths, and parameter defaults) and at runtime. Evaluation uses the target's checked integer arithmetic under a deterministic work/depth budget. Symbolic const expressions compare structurally with explicit `where N = M` equalities (no general SMT/algebraic solver).
