# Slice search and stable insertion sort

**Design-only source; not compiler-checked or runnable.** [slices.vro](slices.vro)
contains the complete generic algorithms. [main.vro](main.vro) supplies integer
controls; [records.vro](records.vro) uses affine, Drop-bearing records with keys
borrowed from local backing storage. The [text index](../text-records/index.vro)
uses these same algorithms rather than maintaining another implementation.

## Algorithm contracts

`lower_bound(data, key, compare)` returns a Usize in `0..=data.len()`: the first
position whose element is not Less than key, or len when every element is Less.
For that key, Less answers must form a prefix followed by non-Less answers and
remain consistent during the search. Globally sorted input is sufficient, not
necessary. The heterogeneous callback needs only element-to-key comparisons;
there is no reverse comparison or T/K equality requirement. Equal and Greater
both move the high endpoint, so duplicates select the first position. This is an
insertion position, not proof that a matching element exists. The text index
checks the candidate separately when it needs exact lookup.

`insertion_sort(data, compare)` stably sorts in place when the callback describes
a consistent strict weak order: Equal denotes its equivalence classes. It compares
the current element with its predecessor and exchanges only on Less. Equal owners
never cross. `try_insertion_sort` uses the same loop with a fallible callback;
the infallible wrapper adapts through Result[Ordering,Never], not a second loop or
a fabricated error. Neither API requires Copy, static data, a new ordering trait,
or compiler knowledge of comparator bodies.

A comparison error stops before that comparison's exchange. It returns the actual
E, leaves all elements initialized in their current permutation, and does not roll
back earlier exchanges or callback effects. Retrying means sorting that permutation
with a suitable comparator. Observing no error does not certify that every possible
pair is comparable. The text-records float caller retains the distinct NaN case.

Inconsistent answers forfeit ordering/search guarantees, not bounds checks or
ownership safety. Both loops still terminate if each callback returns: search
shrinks its interval, and each sort exchange decrements slot. Ordering is a library
precondition, not an optimizer axiom. Traps retain the language's no-unwind policy.

## Invariants and costs

Search maintains `0 <= low <= high <= n`. Its midpoint is
`low + (high - low) / 2`, not `(low + high) / 2`; when the interval is nonempty,
`low <= middle < high <= n`. Consequently both middle + 1 and the midpoint sum
fit Usize, including n = Usize.MAX. An empty range makes no callback or element
access. There are at most floor(log2(n)) + 1 comparisons for n > 0, with O(1)
index/descriptor storage. Slice indexing is random access; no iterator traversal
is hidden in that bound. Comparator work and cleanup have their own costs.

Before outer iteration index, the prefix `[0,index)` is stably sorted. The new
element moves left over strictly greater predecessors until it reaches its place;
each exchange preserves all initialized owners. The outer increment is safe even
at maximum length: index < n implies index + 1 <= n. The inner subtraction occurs
only at slot > 0. Empty and singleton inputs perform no comparisons or exchanges.
Sorted/all-equal input takes n - 1 comparisons and no exchanges for n > 0; worst
case takes n(n - 1)/2 comparisons/exchanges. More precisely, exchanges equal the
input's strict inversion count. The algorithm uses O(1) descriptors/indexes and one
swap's element scratch, not storage proportional to n. Moving a large T need not
be cheap. These are algorithmic bounds, not measured runtime claims.

Binary insertion could reduce comparisons while retaining quadratic movement;
stability would require insertion after existing equivalents, not blindly reusing
lower_bound. Extract-and-shift insertion is cheaper in element moves but needs a
sound temporary-hole/initialization implementation, not ordinary assignment that
destroys displaced owners. Adjacent initialized exchange is chosen here for a
small-input baseline with explicit failure and ownership behavior, not as the final
large-collection sorting policy. Heapsort remains a useful later pressure case.

## Borrowing, helper extraction, and primitive boundary

`exchange_previous` is a complete ordinary helper, not an intrinsic. It consumes
a short explicit `&mut *data` reborrow, splits its referent at slot, then calls ordinary swap
on the left region's last element and right region's first. The sort establishes
`0 < slot < len` before calling it; each operation still checks its own bounds.
Dynamic index inequality alone grants no disjoint access. The split supplies it.
The parent descriptor resumes after the helper's Unit return and plain descriptor
cleanup; no element reference is retained across the next comparison or exchange.

The boundary is the [existing container and split contract](../../core-design.md#4-nominal-data-and-ordinary-containers),
[initialized swap](../../core-design.md#owned-record-field-transfers), and ordinary
Usize arithmetic. Length/index address formation and disjoint splitting require
trusted storage operations. Swap exchanges ready initialized T without cloning,
allocation or T destruction and preserves embedded obligations. No new swap_at,
raw pointer, unchecked hole or private-body privilege is introduced. Empty and
zero-sized regions follow the existing logical-position contract.

Comparators take shared element references with fresh invocation borrows. They may
change independent context; returning Ordering is not a purity promise. A callback
is passed by ordinary value: a named function copies, an affine closure transfers,
and `&mut compare` retains the caller's environment/state through ordinary
[callable forwarding](../../core-design.md#receiver-adjustment-and-function-values).
Only slots needing exclusive invocation are var. The wrapper owns its comparator
in `[var compare]`; the literal infers exclusive invocation from that declared
callback operation. Immutable configuration captures would remain read-only.
Borrowed forwarding does not destroy the target environment.
Errors cannot hide a reference to a dead per-comparison element borrow or local
callback environment. Ordinary cleanup checks still apply to E and captures.

## Complete callers and expected outcomes

These are independent review expectations, not Vero execution evidence. The driver
returns 0 only if all checks hold.

| Caller | Expected outcome | Risk exercised |
|---|---|---|
| `integer_boundaries` | Empty search returns 0; empty/singleton sorts make no comparisons. `[3,1,2,1]` becomes `[1,1,2,3]`; keys 0,1,2,3,4 yield positions 0,0,2,3,4; singleton keys before/at/after yield 0,0,1 | Endpoints, duplicate-first behavior, inferred named function value, unchanged generic API |
| `sorted_and_reverse` | Four sorted integers need 3 comparisons; reverse order needs 6 and produces the same ascending values | Retained mutable callback state, best/worst paths, no owner replacement |
| `records.check` | Borrowed keys start as b,a,a with serials 0,1,2. Failure on comparison 2 leaves serials 1,0,2 and call count 2. Retry yields 1,2,0; search with a block-local key selects serial 1 after the key ends | Actual error/state, partial permutation, stable equivalence, heterogeneous key and independent result validity |
| Same records, cleanup | Every element reports 0 drops before/after retry; each independent counter is 1 after array disposal; backing can then be changed | No lost/duplicated/destroyed element, borrowed backing retained through actual cleanup, extracted helper and callback substitution |

Row is nominally affine even before Watched adds custom Drop and an exclusive
counter reference. Keys share backing bytes; counters are separate local slots.
Comparisons and observations read narrow key/serial fields, not an acquired whole
suspended owner.
The selected `&Watched` borrows array storage, not the local query descriptor or
key backing. It must cease being used before array disposal. Dropping the array
destroys its current elements once; each counter stays with its owner through
swaps. No borrowing is erased by moving a descriptor.

## Findings and implementation boundary

This extraction exposes no missing ownership rule or primitive for these algorithms.
The source-level cost is the split-and-two-borrows sequence, now localized in one
ordinary helper. A rotation or swap-at API could be convenient elsewhere, but this
batch does not justify adding trusted machinery. Returning an insertion position
also separates search from exact-match policy without extra generic bounds.

The compiler still lacks the Usize/generic-slice/indexed-borrow/callable facilities
used here; see the [current reference](../../language.md#types-and-access). This is
a support gap, not a rejected ownership program. No checking time, native speed,
cleanup execution or observed user-authoring success is established by this source.

The first executable algorithm slice is the shared-search route: Usize lengths and
arithmetic, &Slice[T] references and indexed shared borrowing, and environment-free
function values with fresh invocation borrows. It needs the generic lower_bound
body checked once and lowered from checked operations. Sorting then adds &mut Slice[T],
disjoint split/tuple results and indexed exclusive exchange; the stateful/fallible
callers additionally need closure forwarding and cleanup. Deliver these prerequisites
in dependency-closed compiler increments, not a monomorphic U64 translation claimed
as this specimen's execution. Array-based drivers need their separate array support.
The [roadmap](../../roadmap.md#design-priority-and-implementation-order) retains the
broader implementation priorities; this batch is not a global design gate.

## Independent references

Consulted 2026-10-31:

- [C++ working draft, lower_bound](https://eel.is/c++draft/lower.bound), paragraphs
  2–4: partitioned input, first non-less position and logarithmic comparisons.
  This is an algorithm reference, not adoption of C++ undefined-behavior policy.
- [Sedgewick and Wayne, Insertion.java](https://algs4.cs.princeton.edu/21elementary/Insertion.java.html):
  complete adjacent-exchange insertion sort, including comparator substitution.
  Its reference-array exchange does not establish Vero's ownership implementation;
  the split/swap argument above must do that work.
