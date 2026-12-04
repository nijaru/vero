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
| `x: ref T` | Owns a `Copy` shared reference descriptor (`ref['a] T`) |
| `x: mut T` | Owns an affine exclusive reference descriptor (`mut['a] T`) |

There are no separate `ref x: T` / `mut x: T` parameter-mode spellings and no non-owning default parameter convention. `var` governs only whether the local slot itself may be reassigned; an immutable `x: mut T` may mutate its referent (`x.count += 1` or `x.* = 5`), while reassigning `x = other_ref` requires `var x: mut T`.

- `ref place` and `mut place` form one reference layer; `r.*` accesses one referent layer.
- Borrowing a non-place expression (`ref make_value()`, `mut make_value()`) stores it in an anonymous owner scoped to the enclosing full expression, then borrows that owner.
- **Auto-projection:** Field access (`r.field`), built-in indexing (`xs[i]`), and borrowed method receivers (`r.len()`, `r.push(v)`) automatically follow safe reference layers without explicit `.*`. They preserve shared clamping (never granting exclusive access through a `ref` shell) and never extract affine values out of borrowed storage.
- Whole-referent scalar operations use explicit `.*` (`count.* += 1`,
  `a.* + b.*`). A bare reference operand still has its reference type;
  operator selection does not search for a referent operator after a type or
  access failure. A value read of `p.*` needs Copy on the selected target
  and preserves any loans that target itself carries. Assignment to a writable
  descriptor slot (`var p: mut T; p = q`) rebinds the descriptor; `p.* = value`
  overwrites one referent layer.

## Borrowing at call sites and implicit exclusive reborrowing

To keep ordinary calls ergonomic without making value positions ambiguous, Vero applies two bounded, type-directed **call-site rules** (for direct, qualified, generic, named, piped, and indirect calls) before access checking:

1. **Bounded shared-input borrowing:** When a parameter has an independently known `ref T` (or `ref Slice[T]`) type, passing an owned place, value, or full-expression temporary/literal of type `T` (or `Array[T, N]` / `List[T]`) automatically borrows the value (or projects its shared slice view). A temporary supplies a loan valid through its enclosing full expression. Passing an existing `ref T` copies the descriptor. Passing `mut T` lends a shared child for the call.
2. **Call-only implicit exclusive reborrowing:** When a parameter has an independently known `mut T` (or `mut Slice[T]`, or `mut dyn Trait`) type:
   - Passing an existing `mut T` descriptor **place** `p` automatically lends an exclusive child (`mut p.*`) for the call, leaving `p` usable afterward once any retained child access ends.
   - For an already-erased `p: mut['b] dyn['b] Trait` passed to `mut['a] dyn['a] Trait` with `'b: 'a`, call-site exclusive reborrowing permits **same-trait object-origin weakening** (`'b` to `'a`) without weakening ordinary mutable referent invariance.
   - Write `move p` to transfer the descriptor instead of reborrowing.
   - Passing a computed `mut T` expression forwards it directly.
   - Borrowing **owned storage** `var x: T` exclusively still requires an explicit `mut x` at the call site (outside dot-method receivers, which adjust automatically from the method's `self: ref Self` / `self: mut Self` signature).

**Value positions never implicitly reborrow or auto-borrow.** `let q = p`, `let q: mut T = p`, explicit value capture `[p]`, `return p`, and calls to an unfixed generic `fn identity[T](x: T) -> T` always perform ordinary Copy-or-Move acquisition. `mut p` on a descriptor place borrows the descriptor slot itself (`mut mut T`); write `mut p.*` to explicitly lend a target child outside a known-input call.

```vero
fn increment(count: mut int) { count.* += 1 }
fn first(values: ref Slice[int]) -> int { values[0] }

fn example() -> int {
    var n: int = 0
    let count = mut n
    increment(count)
    increment(count)
    first([count.*, 3])
}
```

For a writable descriptor slot `var stats: mut Stats`, these four forms request
different operations:

| Argument | Operation |
|---|---|
| `stats` at a known `mut Stats` input | Lend an exclusive child for the call. The parent is suspended while any returned or otherwise retained child access remains live. |
| `mut stats.*` | Explicitly lend the referent. This also works at an unconstrained generic input `P`, which receives the child as an owned descriptor. |
| `mut stats` | Borrow the descriptor slot as `mut mut Stats`. The slot itself must permit exclusive access. |
| `move stats` | Transfer the descriptor and invalidate its slot. |

At an unconstrained `P` input, plain `stats` moves. The checker selects the
input plan before checking access and does not retry another plan on failure.
A diagnostic for a consumed descriptor should identify the acquisition and
suggest `mut stats.*` when a child can meet the required type and validity.
A nested-reference mismatch should distinguish borrowing the slot from borrowing
the referent. A diagnostic for a conflicting reborrow should identify the live
child or survivor that prevents it.

## Call preparation and exclusive reservations

Calls evaluate the callable/receiver first, then arguments left-to-right in written order (named arguments remap slots, not evaluation order).

An eligible direct exclusive borrow at an immediate call or aggregate construction—`mut place`, an implicit exclusive method receiver, or a call-site exclusive reborrow—creates an internal **reservation**:

- The projected target place is frozen when the operand evaluates (including before any `dyn` erasure). Temporary shared reads that produce independent values (such as `items.len()` in `items.push(items.len())` or `p.count()` in `use_count(p, p.count())`) are allowed while reserved; conflicting writes, moves, overlapping reservations, or any later argument that retains **reachable access** to the reserved target—including via a borrowed descriptor slot like `use_both(p, ref p)`—reject.
- Once all arguments finish evaluating, reservations activate together as exclusive access before entering the callee.
- If an argument exits early (e.g., via `?` or `return`), pending reservations for the abandoned call cancel before crossed cleanup runs; already-executed side effects are not rolled back.
- Reservations are not first-class values and never tunnel through blocks, conditionals, or computed reference-returning calls.

## Named disjoint `region`s (partial-self borrowing)

To solve whole-`self` borrow conflicts without exposing private fields or requiring whole-type restructuring, a nominal struct may declare **pairwise-disjoint named `region`s** grouping its fields:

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
    pub fn next_item['a](self: mut['a](input) Self)
        -> Result[Option[S.Item['a']], S.Error] {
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

Origins name validity domains in a separate namespace. Bind them in
`struct Page['a]` or `fn find['a](...)`, apply them in `Page['a]`, and write
reference types as `ref['a] T` and `mut['a] T`. Use `'_` for local inference
(for example, `ref['_] T`). `'static` names static validity.

- `'a: 'b` means that `'a` outlives `'b`. `T: 'a` means that all borrowed
  dependencies of `T` are valid throughout `'a`.
- Forming `ref['a] T` or `mut['a] T` requires `T: 'a`. Nominal types publish
  the formation bounds implied by their fields. Input well-formedness supplies
  those bounds, including within the domain of a higher-ranked callable. A bound
  required only by the result must follow from the declared domain or appear
  explicitly in it.
- From `T: 'data` and `'data: 'call`, infer `T: 'call`. This permits borrowing
  `T` for the call. The actual backing storage and access still govern the loan.
- Borrowing a temporary cannot extend its full-expression lifetime or promote
  it to static storage.

### Output-origin elision

Each omitted input origin in a signature introduces a fresh invocation binder.
Expand aliases and use the public type and bound information. Merge candidates
proved equivalent and set aside candidates proved equivalent to `'static`.
Resolve each omitted output origin in this order.

1. If exactly one input parameter contributes non-static origins and it has
   a sole non-static outer borrow origin, the outer origin is that parameter's
   only candidate. This includes borrowed receivers.
2. Select the sole distinct non-static candidate if there is exactly one.
3. If multiple distinct non-static candidates compete, diagnose ambiguity
   and require an explicit origin. An unrelated `'static` input cannot
   resolve the ambiguity.
4. With no non-static candidates, use the implicit environment receiver's
   invocation origin for a shared or exclusive closure. Otherwise use `'static`
   if there was a static input candidate. If neither applies, require an
   explicit origin.

For example, `index: ref Index` and `key: ByteView` contribute distinct
non-static candidates. Adding a `fallback: ByteView['static]` leaves an
elided `Option[ByteView]` result ambiguous. This signature selects the index's
origin explicitly.

```vero
struct Index {
    bytes: Bytes,
}

fn find['a](index: ref['a] Index, key: ByteView, fallback: ByteView['static])
    -> Option[ByteView['a]] {
    let bytes = index.bytes.view()
    if bytes.len() == key.len() {
        Some(bytes)
    } else if fallback.len() == key.len() {
        Some(fallback)
    } else {
        None
    }
}
```

Elision uses only the signature. The checker separately verifies that the returned
view can be supplied for the selected origin.

### Origin variance

- `ref['a] T` is covariant in `'a` and in `T` to the extent that `T` permits.
- `mut['a] T` is covariant in `'a` and invariant in `T`.
- Nominal types publish structural variance from their stored fields. Callable
  inputs are contravariant and outputs are covariant.
- Associated-family projections such as `L.Item['a]` are invariant in opaque
  arguments unless normalized by a public equality bound.

## Bounded loan analysis

The minimum acceptance model is finite-domain, Polonius-style origin and loan
analysis over the control-flow graph. Implementations can use an equivalent
representation. The analysis propagates loan membership and outlives/subset
relations at each point, tracks which places carry loans, and uses liveness of
reachable access, including potential destructor use. A loan identifies the
backing place, access kind, and relevant reborrow relationship. Copying or
moving a carrier propagates its loans. Exclusive children suspend overlapping
parent access until the children cease to protect that storage.

- Track initialized and ready place components separately from possible loans.
  At a join, union possible loans and intersect definite readiness. Derive
  accesses and conflicts with those facts, including loans retained indirectly
  by a live value or by destruction.
- Distinguish finite known projections such as fields, active variants, and
  proved disjoint regions or split children. Summarize unknown indices and
  recursive storage with finite overlapping place abstractions. An opaque index
  or recursively reachable slot cannot be assumed to identify a unique place.
- Strongly update a place, killing its previous carrier facts, only when the
  write is proved to replace that entire uniquely identified place. A weak
  update retains all possible old facts and adds the new possibilities. An
  update to one carrier never kills a loan still carried elsewhere.
- Iterate finite dataflow to a fixed point at loops. For a checked body and its
  finite public interfaces, the fact domain and analysis cost are polynomial
  in the size of those inputs. Keep per-discriminant alternatives flat. The
  checker need not enumerate path histories or products of outcomes.

## Loan retention across interfaces

Check a call against its declared inputs, results, bounds, and public loan
guarantees. The ordinary call rule propagates every input loan that the public
interface permits a surviving result component or writable place to retain.
It includes continuing writable reach through owned inputs containing
references and through interior mutability. Private implementation choices
give callers no extra facts. A distinct origin name does not establish a
distinct source or disjoint place.

Disposing of one carrier ends that carrier's retention. A loan still protects
its backing while a live result, continuing slot, or any other survivor can
carry it. An empty payload alone provides no fact about continuing storage.

### Outcome-conditioned transfer summaries

A checked signature may publish a transfer summary in an optional
`ensures { ... }` clause after the result type and any `where` bounds.
Any result type can carry unconditional predicates, such as
`split(parts.*, result.0, result.1)` for a tuple result. Entries of the form
`.Variant => predicate(...), predicate(...)` require an outer enum result
type. Each named variant must belong to that enum and occur at most once in
the clause. Separate entries with newlines or semicolons. A predicate uses
fixed projection paths into parameters or the result. Public clauses can name
only projections visible to callers. In a variant entry, `result` denotes
that variant's payload.
`old(place)` denotes the pre-call contents of a continuing place.

- `retains(place, sources...)` bounds the loans that the continuing place can
  carry by the incoming loans of the listed sources. At the caller, keep all
  those possible loans, including `old(place)` when listed. Apply a replacement
  of the caller's facts only where a strong update is justified.
- `returns(path, input)` guarantees that the result component receives the
  actual acquired input value by transfer, carrying its embedded loans. It
  requires checking value flow even for an input whose loans alone would not
  distinguish it from a replacement.
- An omitted variant, place, or result relationship uses the ordinary interface
  rule for that part. A retained loan bound supplies no new readiness. It
  cannot erase another carrier's facts or discharge the continuing place's
  type and validity requirements. Check each guarantee after exit cleanup on
  every normal return where it applies. Checking a body can use declared facts
  and its callees' published summaries.

For example, `List.try_push` has the following transfer contract, where
`PushError[T].item` holds the refused input. A third-party wrapper can declare
the same contract and prove it by forwarding the call:

```vero
import std.alloc

pub fn push_or_return[T](dst: mut List[T], item: T)
    -> Result[void, alloc.PushError[T]]
ensures {
    .Ok => retains(dst.*, old(dst.*), item)
    .Err => retains(dst.*, old(dst.*)), returns(result.item, item)
} {
    dst.try_push(move item)
}
```

After an `.Ok` the receiver may carry the inserted item's loans as well as
its pre-call loans. After an `.Err` the receiver retains only its pre-call loans,
and the refused item itself remains available in the error. Reusing the item's
backing on `.Err` still requires ending that item's access and any other
retention of the same loan.

### Discriminant refinement and invalidation

Each tracked call result has one abstract discriminant identity. A move of the
result, including through a wrapper or an exactly tracked projection, carries
that identity. A `match` on the result refines the alternatives on paths where
its variant is established, including when matching by reference. Propagation
and recovery refine the alternatives when they select a variant. A guard can
use the fact established by its pattern. Failure of the guard alone eliminates
no variant. At a join, retain the union of still possible effects and intersect
readiness.

Discarding the discriminant joins its remaining alternatives. Overwriting it
or a place on which its refinement depends invalidates the affected relation.
Check and apply the write to the conservative state for all alternatives
still possible at that point. Loss of precise carrier identity,
including storage through an unknown index, also joins the possibilities. A
copy need not preserve a refinement relation. At loop back edges, invalidate
outstanding call-result correlations and propagate the joined facts before the
next iteration. These operations do not clear loans still carried by survivors
or restore readiness lost on a possible path.

Summaries relate continuing state to one result discriminant at a time.
When an operation depends jointly on independent discriminants, use the
conservative joined facts for their interaction. The minimum model excludes
path-sensitive correlations between independent results, correlations with
unrelated Boolean tests, and products of result alternatives. Forwarding an outcome or explicitly matching and
reconstructing it can prove a wrapper's own summary, provided every
corresponding exit satisfies its promises.

### Public disjoint splits

The fixed predicate `split(parent, left, right)` relates two returned
exclusive references to an input place. A variant entry names children of
that variant's payload. An unconditional entry uses paths from the whole
result and applies on every normal return. The entry proves that the two
exclusive child references derive from `parent`, cover only its authority,
and designate pairwise-disjoint subplaces for their live access. This is a footprint guarantee and supplies neither a coverage
promise nor an arithmetic relationship between their extents.

```vero
pub fn halves['a, T](parts: mut['a] Slice[T], mid: int)
    -> (mut['a] Slice[T], mut['a] Slice[T])
ensures {
    split(parts.*, result.0, result.1)
} {
    parts.split_at_mut(mid)
}
```

Each call gives the two projected children separate footprints under the
parent. Tracking moves and projections preserves those footprints. Conflicts
with the parent and with aliases outside that pair still follow the ordinary
overlap rules. Shared origins, distinct origin names, and results from separate
calls cannot establish a split on their own.

A library author can prove a split with known disjoint projections or by
forwarding a checked split. The same contract is available to third-party
functions as to standard library functions. Function values and abstract
interfaces carry these guarantees only when their checked public contracts
expose them. Erasing a guarantee falls back to conservative checking.

## Partial field moves and readiness

Plain assignment prepares the entire right-hand value before evaluating the
place to be written. If preparation exits early (`?`, `return`, `break`, or
`continue`), it neither evaluates that destination nor destroys its old value.
This doesn't undo effects the right-hand expression has already performed.
On the continuing path, evaluate the destination once, dispose of its old
initialized value, and install the prepared value. If the destination exits
instead, the prepared value is cleaned up normally. Compound assignments
instead prepare and reserve the place before evaluating the right-hand side.

Owned records without custom `Drop` support moving individual fields out, leaving the rest initialized. The whole record cannot be moved or passed to whole-owner operations until moved-out fields are repaired via assignment; normal exits clean up only the remaining initialized fields in declaration order. Extracting an affine field out of a type with custom `Drop` is rejected (use `replace` to leave a replacement field for destruction).

Every acquisition (local binding, call, aggregate, return, exchange) checks **complete readiness**: a suspended exclusive descriptor cannot be moved or parked in a container until its child loans end.
