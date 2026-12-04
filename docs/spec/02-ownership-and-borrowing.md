# 2. Ownership and Borrowing

## Values, storage, and `Copy`

Vero is an affine value language. Every owning position (binding, parameter, field, return, capture, consuming pattern) uses one rule:

- If `Copy` is proved in the declaration's checked context, reading a place duplicates the value.
- Otherwise, ownership transfers (moves) out of the place, invalidating it until reinitialized.
- Freshly constructed or returned values flow onward without another acquisition.
- Generic bodies freeze their Copy-or-Move plan once from declared bounds; specialization never turns a rigid generic move into a copy.

**`Copy` is structural, positive, and checked.** It duplicates scalar bits and shared reference descriptors (preserving their loans) compositionally through fields. It never runs user code, never clones heap allocations, and is forbidden on types with custom `Drop`. Nominal types opt in via `@derive(Copy)`. Scalars, `ref T`, `fnptr(...)`, and tuples/arrays of `Copy` types are `Copy`; `mut T`, `List`, `Box`, `Text`, `Shared`, `Arc`, and `BorrowCell` are affine.

**`move place`** forces transfer even when the type is `Copy`, invalidating the source place. It requires owned storage (never moving out of a borrowed referent).

## Unified first-class references

Vero has **one canonical reference syntax** across parameters, locals, structs, closures, and generics:

| Parameter / binding | Meaning |
|---|---|
| `x: T` | Owns `T` in an immutable slot |
| `var x: T` | Owns `T` in a writable slot |
| `x: ref T` | Owns a `Copy` shared reference descriptor (`ref[a] T`) |
| `x: mut T` | Owns an affine exclusive reference descriptor (`mut[a] T`) |

There are no separate `ref x: T` / `mut x: T` parameter-mode spellings and no non-owning default parameter convention. `var` governs only whether the local slot itself may be reassigned; an immutable `x: mut T` may mutate its referent (`x.count += 1` or `deref x = 5`), while reassigning `x = other_ref` requires `var x: mut T`.

- `ref place` and `mut place` form one reference layer; `deref r` accesses one referent layer.
- Borrowing a non-place expression (`ref make_value()`, `mut make_value()`) stores it in an anonymous owner scoped to the enclosing full expression, then borrows that owner.
- **Auto-projection:** Field access (`r.field`), built-in indexing (`xs[i]`), and borrowed method receivers (`r.len()`, `r.push(v)`) automatically follow safe reference layers without explicit `deref`. They preserve shared clamping (never granting exclusive access through a `ref` shell) and never extract affine values out of borrowed storage.
- Whole-referent scalar operations use explicit `deref` (`deref count += 1`,
  `deref a + deref b`). A bare reference operand still has its reference type;
  operator selection does not search for a referent operator after a type or
  access failure. A value read of `deref p` needs Copy on the selected target
  and preserves any loans that target itself carries. Assignment to a writable
  descriptor slot (`var p: mut T; p = q`) rebinds the descriptor; `deref p = value`
  overwrites one referent layer.

## Borrowing at call sites and implicit exclusive reborrowing

To keep ordinary calls ergonomic without making value positions ambiguous, Vero applies two bounded, type-directed **call-site rules** (for direct, qualified, generic, named, piped, and indirect calls) before access checking:

1. **Bounded shared-input borrowing:** When a parameter has an independently known `ref T` (or `ref Slice[T]`) type, passing an owned place, value, or full-expression temporary/literal of type `T` (or `Array[T, N]` / `List[T]`) automatically borrows `ref ...` (or projects its shared slice view) for the enclosing full expression. Passing an existing `ref T` copies the descriptor. Passing `mut T` lends a shared child for the call.
2. **Call-only implicit exclusive reborrowing:** When a parameter has an independently known `mut T` (or `mut Slice[T]`, or `mut dyn Trait`) type:
   - Passing an existing `mut T` descriptor **place** `p` automatically lends an exclusive child (`mut deref p`) for the call, leaving `p` usable afterward once any returned loan ends.
   - For an already-erased `p: mut[b] dyn[origin b] Trait` passed to `mut[a] dyn[origin a] Trait` with `origin b: a`, call-site exclusive reborrowing permits **same-trait object-origin weakening** (`b` → `a`) without weakening ordinary mutable referent invariance.
   - Write `move p` to transfer the descriptor instead of reborrowing.
   - Passing a computed `mut T` expression forwards it directly.
   - Borrowing **owned storage** `var x: T` exclusively still requires an explicit `mut x` at the call site (outside dot-method receivers, which adjust automatically from the method's `self: ref Self` / `self: mut Self` signature).

**Value positions never implicitly reborrow or auto-borrow.** `let q = p`, `let q: mut T = p`, explicit value capture `[p]`, `return p`, and calls to an unfixed generic `fn identity[T](x: T) -> T` always perform ordinary Copy-or-Move acquisition. `mut p` on a descriptor place borrows the descriptor slot itself (`mut mut T`); write `mut deref p` to explicitly lend a target child outside a known-input call.

```vero
fn increment(count: mut int) { deref count += 1 }
fn total(values: ref Slice[int]) -> int { ... }
fn forward(stats: mut Stats, config: ref Config) {
    record_before(stats, config)   # Implicit reborrow of `stats`; `stats` remains live!
    record_after(stats, config)    # Still usable here.
}

var n: int = 0
increment(mut n)                   # Owned storage requires explicit `mut`.
var xs: Array[int, 3] = [1, 2, 3]
let s = total(xs)                  # Known shared slice input borrows automatically.
```

## Call preparation and exclusive reservations

Calls evaluate the callable/receiver first, then arguments left-to-right in written order (named arguments remap slots, not evaluation order).

An eligible direct exclusive borrow at an immediate call or aggregate construction—`mut place`, an implicit exclusive method receiver, or a call-site exclusive reborrow—creates an internal **reservation**:

- The projected target place is frozen when the operand evaluates (including before any `dyn` erasure). Temporary shared reads that produce independent values (such as `items.len()` in `items.push(items.len())` or `p.count()` in `use_count(p, p.count())`) are allowed while reserved; conflicting writes, moves, overlapping reservations, or any later argument that retains **reachable access** to the reserved target—including via a borrowed descriptor slot like `use_both(p, ref p)`—reject.
- Once all arguments finish evaluating, reservations activate together as exclusive access before entering the callee.
- If an argument exits early (e.g., via `?` or `return`), pending reservations for the abandoned call cancel before crossed cleanup runs; already-executed side effects are not rolled back.
- Reservations are not first-class values and never tunnel through blocks, conditionals, or computed reference-returning calls.

## Named disjoint `region`s (partial-self borrowing)

To solve whole-`self` borrow conflicts without exposing private fields or requiring whole-type restructuring, a nominal struct may declare **pairwise-disjoint named `region`s** partitioning its fields:

```vero
pub struct Processor[S: stream.Source] {
    source: S,
    stats: Stats,
    audit: Audit,
    config: Config,

    pub region input { source }
    pub region accounting { stats, audit }
    pub region policy { config }
}

impl[S: stream.Source] Processor[S] {
    pub fn next_item[origin a](self: mut[a](input) Self)
        -> Result[Option[S.Item[origin a]], S.Error] {
        self.source.next()
    }

    pub fn audit_calls(self: ref(accounting) Self) -> int {
        self.audit.calls
    }

    pub fn record_accept(self: mut(accounting) + ref(policy) Self, value: u8) {
        self.audit.calls += 1
        if self.config.enabled {
            self.stats.accepted += 1
            self.stats.sum += u64.from(value)
        }
    }
}
```

### Region rules

1. **Pairwise disjointness:** Every struct field belongs to **at most one** declared `region`, checked once at struct declaration. Disjointness between any two regions `r1` and `r2` on `Self` is O(1): they overlap if and only if `r1 == r2` or either access is whole `Self`.
2. **Overlap vs. conflict:** Overlapping **shared** regional accesses coexist (`ref(r)` coexists with `ref(r)` and with whole `ref Self`). Conflict occurs only when at least one overlapping access is exclusive: `mut(r)` conflicts with `ref(r)`, `mut(r)`, and whole `ref Self`/`mut Self`; whole `ref Self` conflicts with any live `mut(r)` but not with live `ref(r)` loans.
3. **Encapsulation and regional markers:** A `pub region` exposes its name and its structurally derived regional `Send`/`Share` facts, never its member fields. Reorganizing private fields inside a region preserves caller compatibility unless it weakens the region's published `Send`/`Share` properties.
4. **Method receivers and authority forwarding:** Inherent methods may declare `self: ref(r) Self`, `self: mut(r) Self`, or a disjoint sum such as `self: mut(r1) + ref(r2) Self` (each region listed at most once). Inside the body, every field access, method call, helper call, and closure capture through `self` must prove its requested footprint and permissions are a subset of the receiver's declared regional authority; a region-qualified receiver never widens to an ordinary whole-`Self` descriptor.
5. **Calling and coexistence:** Calling `self.next_item()` borrows only `self.(input)`. While its returned `item` remains live, calling `self.audit_calls()` (`ref(accounting)`) or `self.record_accept(...)` (`mut(accounting) + ref(policy)`) succeeds because the regions are disjoint. Disjoint region projection works identically through owned `var p: Processor` and exclusive references `p: mut Processor`; regional closure captures borrow only the projected regional footprint (with that region's `Send`/`Share` properties).
6. **Whole-owner operations:** Whole `mut Self` methods, moves, replacement, and `Drop` require all regions to be free.
7. **Scope boundary:** Named regions are inherent-receiver qualifiers on nominal structs, not arbitrary trait-level effect sets or first-class stored reference types. When a trait or open abstraction needs independently borrowable sub-handles, return an ordinary split-parts record of borrowed facet handles.

## Origins, elision, and variance

Origins name validity domains in their own namespace:
- Bind with `[origin a, T]`; apply with `Type[origin a, T]`; write references as `ref[a] T` / `mut[a] T` (or `ref[_] T` / `origin _` for local inference).
- Outlives bounds: `origin a: b` (`a` outlives `b`), `T: origin a` (embedded borrows in `T` are valid throughout `a`). `origin static` denotes static validity.
- Forming `ref[a] T` or `mut[a] T` requires `T: origin a`. Nominal structs publish these formation bounds structurally from their fields. Input well-formedness also supplies these facts, including in the domain of a higher-ranked callable. An extra outlives requirement needed only to form a result must be proved from that domain or written as an explicit bound; the result type does not silently narrow the domain.
- Outlives facts apply to shorter origins: from `T: origin data` and `origin data: call`, infer `T: origin call`. This proves that `T` can be borrowed for the call. It does not prolong the actual borrow or identify its backing place.

### Output-origin elision

In function and method signatures, each omitted input origin introduces a fresh invocation binder. For omitted output origins (whether on `ref T`, `mut T`, or a borrowed view like `ByteView`), filter out input candidates statically proved equivalent to `origin static`, then:

1. If exactly one input parameter contributes non-static origins and has a sole outer borrow origin (including `self: ref Self` / `self: mut Self`), use that outer borrow origin.
2. Otherwise, if all expanded input types contribute exactly one distinct non-static origin, use it.
3. For a closure with an implicit shared/exclusive environment receiver and no non-static explicit input candidates, use the environment receiver's invocation origin.
4. Otherwise, if a static input candidate existed, use `origin static`; else require an explicit named origin.

Elision never inspects function bodies or guesses between competing input origins (`find(index: ref Index, key: ByteView) -> Option[ByteView]` requires naming `origin a` on `index` and the result).

### Origin variance

Origin variance is derived structurally from stored fields and published as part of a type's checked interface:
- `ref[a] T` is covariant in `a` and covariant in `T` (as `T` permits).
- `mut[a] T` is covariant in `a` and **invariant** in `T`.
- Callable inputs are contravariant; outputs are covariant.
- Associated-family projections (`L.Item[origin a]`) are invariant in opaque arguments unless normalized by an equality bound.

## Loan retention across interfaces

A call can transfer loans to its result or change which loans continuing
storage carries. A caller checks access against every source a survivor could
retain under the public contract and the actual inputs. The declared types
and bounds can exclude a source; a callee's private choice of field or
execution path cannot. An origin name expresses validity, not the identity
or disjointness of a backing place. Different names alone do not exclude a
source if the public bounds allow it to supply the surviving type.

Disposing of a value ends its retention of a loan, not anyone else's. The
loan still protects its backing if another surviving value can carry it. A tag
such as `.None` proves absence of that result's payload, not absence of a
loan in continuing storage. To let the caller reuse a backing while keeping
another part of the state, return only the part that can survive under the
new type, for example by consuming a cursor and returning its diagnostic
handle. See [the cursor cases](../specimens/row-store/mutations.md#reject-for-the-intended-reason).

## Partial field moves and readiness

Plain assignment prepares the entire right-hand value before evaluating the
place to be written. If preparation exits early (`?`, `return`, `break`, or
`continue`), it neither evaluates that destination nor destroys its old value.
This doesn't undo effects the right-hand expression has already performed.
On the continuing path, evaluate the destination once, dispose of its old
initialized value, and install the prepared value. If the destination exits
instead, the prepared value is cleaned up normally. Compound assignments
instead prepare and reserve the place before evaluating the right-hand side.

Owned records without custom `Drop` support moving individual fields out, leaving the rest initialized. The whole record cannot be moved or passed to whole-owner operations until moved-out fields are repaired via assignment; normal exits clean up only the remaining initialized fields in declaration order. Extracting an affine field out of a type with custom `Drop` is rejected (use `replace` or destructuring inside a consuming method without custom `Drop`).

Every acquisition (local binding, call, aggregate, return, exchange) checks **complete readiness**: a suspended exclusive descriptor cannot be moved or parked in a container until its child loans end.
