# Standard-library algorithms

**Design-only source; not compiler-checked or runnable.** [slices/lib.vro](slices/lib.vro)
contains the complete generic algorithms. [main.vro](main.vro) starts with ordinary
sort-and-search use, then supplies integer controls, including negative/extreme
optional lookups, negative slicing and empty reverse traversal using len-1.
[records/lib.vro](records/lib.vro) uses affine, Drop-bearing records with keys borrowed
from local backing storage. The [text index](../text-records/index/lib.vro)
uses these same algorithms rather than maintaining another implementation.
[iter/lib.vro](iter/lib.vro) adds complete lazy iterator adapters and selection kernels;
[iteration/lib.vro](iteration/lib.vro) exercises affine owners, mutable references, and
buffer-reusing lenders. [registry/lib.vro](registry/lib.vro) composes shared identity,
checked interior storage and reentrant resource cleanup through ordinary helpers.
[ordered/lib.vro](ordered/lib.vro) composes sort and search through one retained
comparator; [audit/lib.vro](audit/lib.vro) forwards any result without interpreting it.
All callers share the driver, not a separate test protocol.

## Third-party library wrapper parity

[The wrapper module](wrappers/lib.vro) publishes three guarantees using
ordinary library declarations.

| Wrapper | What the caller can rely on |
|---|---|
| `push_or_return` | `ensures` forwards retention on `.Ok` and returns the actual refused item on `.Err`. After ending that item's loan, the caller can read its backing while the list stays live. |
| `split_halves` | `ensures` forwards the disjointness of the two slice views. The caller writes through both and keeps both views live. |
| `placed_transform` | `opaque[..]` carries the input callable type and publishes `Transfer` alongside its portable callable bound. The caller passes it to `compute.map_to_host`. |

[Public proof forwarding](../../spec/05-generics-and-traits.md#public-proof-forwarding)
and [standard-library contracts](../../stdlib.md).

## Start with ordinary sort and search

Read `search_and_sort` and `find_sorted` in [main.vro](main.vro) first. The caller
sorts an owned array through `mut values`, then searches it through a shared slice
input. The helper owns its scalar key and lends it only for lower_bound's call;
returning an index exports no borrow of that local key. It checks the candidate
before returning Some, because an insertion position alone is not an exact match.
Neither caller repeats the generic algorithms or introduces a comparison trait.

Then follow the same APIs into [affine records](records/lib.vro), where comparison
can fail after earlier exchanges, and into the [text index](../text-records/index/lib.vro),
where a short-lived query selects metadata borrowing the document rather than the
query. These are growth of the ordinary route, not replacement algorithms.

## Sort and search by a borrowed key

The [runnable job queue](../../../examples/job-queue/README.md) loads owned
records and lets a caller select title or team at runtime. A projection
`fnptr(ref Job) -> ByteView` lends one field of the current job, not a copied
key. Insertion sort compares those views before exchanging the records. The
read-only result carries the projection it actually sorted with, rather than
asking the finder to supply a second one. `find` gives the first matching job;
`matches` gives a shared slice of all exact matches in stable order. Both borrow
job storage, not the query or the temporary sorted view. Resorting while either
the view or a result is still in use rejects
with B002. The view requires consistent keys while in use; borrow checking
alone does not prove that a callback always returns the same key.

In Rust 1.100.1, [`sort_by_key`](https://doc.rust-lang.org/stable/std/primitive.slice.html#method.sort_by_key)
returns a fixed `K` from `FnMut(&T) -> K`. Passing `Job::title` (whose borrowed
result depends on the invocation's input lifetime) rejects; `sort_by` can
compare two such borrows directly. The [matched Rust wrapper](../../../comparisons/rust/controls/job_queue.rs)
uses `for<'b> fn(&'b T) -> &'b K` and retains the chosen projection for both
phases. The matched Vero and Rust programs ran on macOS arm64 without cloning
keys. The Rust control uses two `partition_point` calls for the interval; both
programs reuse one query buffer before visiting the first result. Returning an
index pair would leave callers responsible for not applying old bounds to a
reordered queue; a lazy filter would have to keep the query (or a copy) if it
made key comparisons during iteration. The runnable Vero wrapper fixes the
projection result to `ByteView`.

### Generalize the projection, not the key's lifetime

The [design-only queue refactor](projected_queue.vro) uses one [sorted view](ordered/projected.vro)
for a title (`Text`) and a rank (`priority` plus team bytes borrowed from a
local table). Callers pass `title` or `rank` as an ordinary function and
supply the key ordering once. The generic library names the relationship in
`Key[T, K]`: each projection returns `ref['a] K` for the row's current borrow
`a`. The input supplies `T: 'a`; for an arbitrary result key type, the
extra `K: 'a` belongs on the callback binder. `K: 'data` at the
sort and lookup boundaries proves key validity for their shorter row
borrows. It doesn't keep those borrows live across swaps, or require a
`static` key. In the caller, switching from title to rank changes only the
projection and ordering supplied to the sort.

The rank lookup takes a team byte at runtime. Its extracted helper must be
able to build a query using local scratch and return a slice borrowing the
queue. With an already-typed view, `matches(ref K)` fixes the query's inner
origins and types: a callback stored for `Rank['table]`
needn't accept a rank borrowing the helper's scratch. `matches_by` lets that
caller supply a separate query and its comparison to the stored key, just as
`find_by` does for one row. Both rank comparisons delegate to the same
priority-then-team order. For each search the comparison must give a Less
prefix, then any Equal matches, then Greater; the view cannot check agreement
by inspecting an opaque callback. The start is the first not-Less position,
while the end is the first Greater. Both use the same key-to-query comparison;
no reverse comparison is required. With no matches the slice is empty.
Both boundaries are determined immediately, in logarithmically many comparisons
and constant index storage. Queries that already fit `K` use the stored order.

The [Rust rank control](../../../comparisons/rust/controls/job_queue_rank.rs)
ran with a locally borrowed key, a temporary query, stable ties and misses.
The earlier first-match control rejected the short query (E0597) when it used
`find` instead of `find_by` with the comparator stored in the view. A concrete
Vero rank prototype likewise
rejected a short query forced into the table origin (B003), and ran with
separate query typing. The generic Vero library is **design-only**: the
current checker rejects the generic projection call even with the explicit
outlives bound, when it needs the fact for a shortened element borrow.
Neither workaround changes what the generic contract should mean.
No key-specific syntax, implicit copy, or implicit narrowing of a callback's
domain is needed.

## Slice algorithm contracts

`lower_bound(data, key, compare)` returns an int in `0..=data.len()`: the first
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
never cross. Plain Ordering comparators use insertion_sort and lower_bound, returning
void and int. Result[Ordering,E] comparators use try_insertion_sort and try_lower_bound,
returning Result[void,E] and Result[int,E]. Each plain facade explicitly borrows its
actual callback into a Result/never normalizer over the same fallible engine. Callers
choose the entry point; neither requires Copy, static data, a new ordering trait or
compiler knowledge of comparator bodies.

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
fit int, including n = int.max. An empty range makes no callback or element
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

The sort uses ordinary Slice.swap rather than constructing two mutable element
references at each call. The method checks both indexes before mutation, including
before its valid-equal-index no-op; invalid equal indexes still trap. Its source
implementation splits at the larger index and calls ordinary initialized swap on
the two disjoint regions. Dynamic index inequality alone grants no borrowing
privilege. Element references do not survive the method call.

The sort's `data: mut Slice[T]` slot holds an exclusive descriptor. A call with
a known exclusive input reborrows it; an owning position transfers it. The
iteration module's forward helper returns its descriptor, not a reference to its
local slot. Known shared slice inputs accept Array/List views; borrowing owned
storage exclusively still needs `mut values`. Explicit view methods remain useful
when storing or returning descriptors.

The boundary is the [existing container and split contract](../../stdlib.md#stdcollections),
[initialized swap](../../spec/02-ownership-and-borrowing.md#partial-field-moves-and-readiness), and ordinary
int arithmetic. Length/index address formation and disjoint splitting still need
trusted storage operations. The convenience adds no raw pointer, indexed hole,
allocation, T destruction or private-body privilege. Empty and zero-sized regions
retain their logical-position contracts.

Comparators take shared element references with fresh invocation borrows. They may
change independent context; returning Ordering is not a purity promise. A callback
is passed by ordinary value: a named function copies, an affine closure transfers,
and `mut compare` retains the caller's environment/state through ordinary
[callable forwarding](../../spec/06-callables-and-erasure.md#callables-and-function-values).
Only slots needing exclusive invocation are var. The shared Result engine explicitly
propagates the actual E; plain facades extract their publicly uninhabited residuals.
Owned-source facades retain their source so callback cleanup still precedes source
cleanup. There is no custom completion-constructor dispatch.
Inferred or explicit captures retain their own public invocation/access contracts;
immutable owned configuration captures remain read-only.
Borrowed forwarding does not destroy the target environment.
Errors cannot hide a reference to a dead per-comparison element borrow or local
callback environment. Ordinary cleanup checks still apply to E and captures.

## Complete callers and expected outcomes

These are independent review expectations, not Vero execution evidence. The driver
returns 0 only if all checks hold.

| Caller | Expected outcome | Risk exercised |
|---|---|---|
| `search_and_sort` | `[9,4,2,7,4]` sorts to `[2,4,4,7,9]`; exact lookup of 4 returns Some(1), and 5 returns None | Ordinary owned input, explicit exclusive sorting, shared exact-search helper and a local key that does not escape |
| `signed_bounds` | Optional lookups at -1, int.min and int.max return None; negative slicing returns Bounds; empty reverse traversal visits nothing and ends at -1 | Signed endpoints without unsigned wraparound or unchecked access |
| `composed_sort_and_search` | Generic sort then lower-bound returns 1 from `[9,4,2,7,4]`, using the same comparator for 11 comparisons; audit starts/completes once | Explicit child forwarding across phases, plain facade, arbitrary-R instrumentation |
| `fallible_sort_and_search` | Success returns 1 after 11 comparisons; failure at comparison 10 occurs after sorting and returns the actual error with sorted values retained; audit starts/completes once in either case | Fixed Result sequencing, error in the second phase, generic item transport and no early propagation before audit completion |
| `callback_outcomes` | Comparison error 7 precedes exchange through try_insertion_sort; a plain contextual Ordering comparator then sorts `[2,1]`; find_map returns Some(Ok(7)) as data | Fixed callback shapes, numeric error inference and no implicit peeling of nested Result |
| `integer_boundaries` | Empty search returns 0; empty/singleton sorts make no comparisons. `[3,1,2,1]` becomes `[1,1,2,3]`; keys 0,1,2,3,4 yield positions 0,0,2,3,4; singleton keys before/at/after yield 0,0,1 | Endpoints, duplicate-first behavior, inferred named function value, unchanged generic API |
| `sorted_and_reverse` | Four sorted integers need 3 comparisons; reverse order needs 6 and produces the same ascending values | Retained mutable callback state, best/worst paths, no owner replacement |
| `records.check` | Borrowed keys start as b,a,a with serials 0,1,2. Failure on comparison 2 leaves serials 1,0,2 and call count 2. Plain retry yields 1,2,0 and position 0. Audit completes both attempts; each temporary key drops once on leaving its block. Heterogeneous lookup selects serial 1 after its block-local key ends | Actual error/state, partial permutation, stable equivalence, independent query cleanup and result validity |
| Same records, cleanup | Every element reports 0 drops before/after retry; each independent counter is 1 after array disposal; backing can then be changed | No lost/duplicated/destroyed element, borrowed backing retained through actual cleanup, library swap and callback substitution |
| `container_ownership` | Same-index swap preserves rows; swap 0/1 then pop returns serials 0/1, another pop is None. Both popped owners outlive the empty List, remain undestroyed until disposal, then both counters are 1 | Actual affine extraction, borrowed keys, no element destruction during swap/pop, no false per-counter precision |

`plain_fold_ownership` returns the actual affine state with value 3 and no drops;
disposing it then records one drop. The scalar fold also returns 3.

Row is nominally affine even before Watched adds custom Drop and an exclusive
counter reference. Keys share backing bytes; counters are separate local slots.
Comparisons and observations read narrow key/serial fields, not an acquired whole
suspended owner.
The selected `ref Watched` borrows array storage, not the local query descriptor or
key backing. It must cease being used before array disposal. Dropping the array
destroys its current elements once; each counter stays with its owner through
swaps. No borrowing is erased by moving a descriptor.

### Checking the sort contract

Sorted keys alone accept both a sorter that duplicates a row and one that
reverses the two equal-key rows. State permutation over logical row identities
and stability over the comparator's equivalence classes on successful completion,
conditional on a consistent ordering. On refusal, require the actual current
permutation and no exchange for the failed comparison, not sortedness or rollback.
The comparison count in `records.check` is a control for this algorithm, not a
law for every stable sort.

Substitute a separately authored comparator that returns a refusal retaining
independent key backing. A logical permutation does not show that this error can
survive a retry on the row slots, or that writes to the retained backing reject.
Use the callable's checked loan and cleanup contracts for those obligations; do
not infer them from a proof of ordering or from a private comparator body.

## Shared registry and actual-owner recovery

[registry/lib.vro](registry/lib.vro) stores an affine resource in BorrowCell[Option[T]].
Its generic `exchange` returns the actual replacement on refusal, leaving the
cell alone. On success it returns the displaced value without Copy,
reconstruction, or a reference into guard storage. At the registry, exchanging
`Some(registration)` installs a value; exchanging `None` removes it. The caller can dispose of that owner after
writer release rather than invoking its destructor inside the critical section.
The resource's Drop uses an ordinary Weak
upgrade and another protocol acquisition; it is not given private access privileges.

| Caller | Expected outcome | Risk exercised |
|---|---|---|
| `registry.reentrant_cleanup` | Installing candidate 2 while a reader holds entry 1 returns Busy and leaves entry 1 readable. Retrying candidate 2 after reader release returns entry 1, whose destructor can already read the newly published entry 2. Directly replacing entry 2 under a writer and disposing of it before releasing the guard observes Busy. Explicit removal returns entry 3, whose destructor sees an empty but live registry. Final strong release destroys entry 4 after weak upgrades close. The trace distinguishes all four destructor calls in order | Actual affine owner, helper cleanup boundary, shared protocol through wrappers, weak-backed reentry versus teardown |
| `registry.recovery_helpers` | Fresh recovery returns 3. An explicitly shared sibling makes recovery refuse with the actual claim; after discarding the sibling the helper recovers 5. Unique extraction returns 9; sharing and keeping the closed weak claim still cannot upgrade | Ordinary consuming calls, explicit fan-out, actual refused owner and weak metadata lifetime |

Shared.new and the list setup use hosted allocation. BorrowCell.new remains
inline and allocation-free; `try_borrow` and `try_borrow_mut` handle contention
independently of how storage was allocated. No allocation error is silently added to the fixed
bool controls or reentrant Drop interface.

Events are kept in an independent shared cell. They remain observable after the
registry root ends; they do not retain that root. Weak back-links deliberately avoid
a strong cycle. Replacing them with a strong registry claim can retain the whole
cycle and suppress final cleanup; reference counting does not collect it. Explicit
cycle breaking is a different workflow, not an implicit final-root fallback.

No payload callback runs during Busy refusal or guard release. Resource cleanup is
explicitly before or after release. A live child loan prevents releasing or
moving its guard.
[Shared storage and interior mutability](../../spec/03-data-and-containers.md#single-threaded-shared-ownership-and-interior-mutability)

## Iterator adapters and lending selection

`filter_map`, `map`, `filter`, `find_map`, and `find` acquire their
iterator and callback by value. Affine inputs transfer; Copy acquisition duplicates
the value, including shared reference descriptors, without deep-cloning referents. This gives owning pipelines one composition rule through
their terminal selector, without staging a writable cursor solely for that call.
Pass mut iterator to advance the actual cursor while retaining it and its
unconsumed remainder. This uses the standard [Iterator forwarding implementation](../../spec/05-generics-and-traits.md#coherent-traits-and-associated-members),
not a second constructor/consumer or implicit reborrowing. Returned ordinary items
do not gain a loan of local adapter/reference metadata.

An owned source and callback finish cleanup before their result is delivered,
including when an actual item is returned in E. A borrowed source stays with its
caller; only the helper's reference descriptor ends. Returning a selected item from
an owning for-loop already needs this same protected-result cleanup. Unknown Drop
retains its ordinary effects; neither mode makes items borrow-free or establishes
that all backing loans ended. The lending selectors remain borrowed: their result
may depend on the source's actual reusable storage, not a dying local source.

find_map accepts Option[O] callbacks and returns Option[O]; try_find_map accepts
Result[Option[O],E] callbacks and returns that fixed Result shape. find and try_find
likewise distinguish bool from Result[bool,E] predicates. Plain facades explicitly
normalize callbacks over shared Result loops. The lazy pure FilterMap.next delegates
to find_map; map/filter retain ordinary complete output-as-data semantics.
There is no callback-output lift or body-dependent carrier search. Private FilterMap[I,F,O] stores I and F;
O selects its output contract without an extra runtime field, an unconstrained impl
parameter, or a new callable-output projection. Each adapter invokes its callback
once per consumed input item, never to dispose of an unrequested tail or handle
end-of-input. Iterator/callback cleanup retains its ordinary effects. Callback
effects are not rolled back. Err returns the actual E and stops the selection loop.
For k examined items, that loop invokes the callback k times and next at most k+1
times; those user operations have their own costs. It requests no more items after
choosing a result, but destructors still run ordinary user code. Ordinary array/list
iterators destroy the remaining owners;
with n such Drop-bearing owners, even an immediate match can require O(n) destruction.
Custom Drop cannot publish loan-bearing values into surviving storage; explicit
resource handoff must preserve any retained loans. Passing mut I leaves source disposal with the caller. Moving from a
borrowed call to an owned pipeline can therefore change cleanup timing relative to
a later unwrap or error conversion; it is not a formatting-only refactor. Adapter
storage is its iterator and callback plus constant control state; those values may
themselves own allocations. No adapter allocation or cloning is introduced here.

Filter/find inspect ref I.Item, retaining affine candidates until the decision.
For Item = mut T this is genuinely ref mut T, not a flattened associated item.
The filter writes `item: ref mut i64`; `item.*.*` selects the scalar
place, with access still clamped by the outer shared descriptor. A known shared
input can borrow that place without acquiring the exclusive item. The caller's
selected item remains affine and writing its scalar target uses `selected.*`.

`reference_inputs` explicitly projects through three descriptor layers, lends an
exclusive descriptor to a known shared input, and forwards the shared projection
through pointer, generic and pipe calls. Ordinary snapshots and arithmetic read
the scalar with `.*`. Its unfixed `carry` acquires the original exclusive
descriptor instead of reborrowing. `repeated_call_inputs` exercises implicit
exclusive reborrows in direct, pointer, generic and pipe calls; a returned child
suspends the parent until its last use. Passing `move parent` transfers the
descriptor. Independently reborrowing both tuple fields leaves the tuple intact;
destructuring and moving its fields later transfers them.

`known_input_storage` compares explicit children in value positions with known
inputs on monomorphic constructor pointers. A type annotation on a binding or
field does not insert a reborrow. A direct child of an array descriptor and the
explicit slice view both preserve the actual backing.

`find_lending` accepts bool predicates and returns Option[Item]; `try_find_lending`
accepts Result[bool,E] and returns Result[Option[Item],(E,Item)]. Both borrow one
mut['s] L input and require their predicate at fresh family origins over the full
L: 'call domain.
A fixed Item['s] predicate is insufficient: mutable callback state could save a
source view, return false, and leave the source borrowed at retry. Fresh outer ref Item
inspection alone prevents candidate-slot escape, not copying carried source data.
The higher-ranked family contract prevents retaining a new invocation-dependent
view in fixed predicate storage; independent data publication keeps its real loans.
It does not require static sources or configuration that outlives the selected item.

On predicate error, try_find_lending returns `(E, L.Item['s])`, the actual cause and
candidate, rather than destroying the candidate or demanding a borrowed-error family
from the predicate. The caller can inspect that owner, discard it to release the
source, or copy independently carried shared data and keep the source suspended
after wrapper disposal. No new HKT or predicate protocol is needed. A caller wanting
only the cause must explicitly discard the item; resource recovery is not implicit.
For a plain predicate, `(never, Item)` is publicly uninhabited; the explicit normalizer
and ordinary ? therefore complete as Option[Item] without fabricating an error. False candidates
undergo ordinary destruction before retry; accepted/error items retain their actual
invariant family and source loans. Destruction does not perform a separate release
operation. These selectors suit the resident scratch lenders here: dropping a loan
ends access to storage the lender still owns. A source that checks ownership out
of a pool needs an explicit completion policy, like the streaming pipeline.
Exclusive-inner data inspected through ref Loan
does not acquire a longer validity domain just because the outer item can be returned.

A persistent filtered Lender has different requirements: its predicate must work
at fresh invocation origins, and items retain its actual wrapper/storage lease.
It cannot replace a free selector whose temporary predicate/configuration ends
before the selected item. This is not a prohibition on persistent lending adapters;
a generic consumer needing one would earn a separate composition case. The
[fallible pipeline collector](../streaming-pipeline/collection/lib.vro) distinguishes
read errors with no candidate from parse or copy errors with an actual frame. It
is not replaced with a pure Lender or a count loop.

### Borrowed scalars and descriptor edits

The [image report's modal scan](../numeric-report/application/image_report.vro)
needs the bin index for its result. Iterating those indexes and reading
`let frequency = counts[bin]` takes one scalar snapshot; it removes the separate
index counter and repeated `.*` of the reference-yielding loop. Both scans
choose the lowest bin on a tie. This works because the elements are `int`, not
because indexing copies arbitrary borrowed values.

The [log counter](../../../examples/log-summary/levels/lib.vro) instead obtains a
borrow of the actual entry. `count.* += 1` changes that entry, not a snapshot.
The [CSV sum](../../../examples/csv-report/summary/report.vro) reads the old value
and commits the checked result only on success. A repeated `.*` there buys a
visible distinction between reading and committing; it is not required to make
an owning `int` value writable.

`edit_checked_out_reference` grows the release example into a pool of
exclusive descriptors. With `slot: mut mut int`, `slot.* = mut second`
changes what the pool will lend next. `slot.*.* += 3` updates the current
integer instead. Changing only `get_mut()` to `get()` must reject either write:
walking another layer cannot undo shared access. Replacing the slot with a
reference to an inner block's integer also rejects if that integer dies before
the pool is used again. Ordinary lookup or closure capture must not erase these
layers or their loans.

One-layer scalar operator projection would make the log increment shorter, but
not the descriptor edit or the need for the bin index. It would make `+=` target
an integer while `=` targets the descriptor, and force a different spelling on
extracting the same operation over a rigid type parameter. Unrestricted projection
also changes the candidate for the existing [borrowed `Add`](../numeric-report/operators/lib.vro).
Retain explicit whole-referent selection here; the language can revisit narrower
shorthand if a larger program shows a material recurring cost.

### Iterator caller outcomes

These are design obligations, not execution results:

| Caller in iteration/lib.vro | Expected outcome | Distinct risk |
|---|---|---|
| `reference_inputs` | Direct, pointer, generic and piped shared inspection each read 4; the snapshot stays 4 while the target reaches 6; both target addition orders produce i64 5 and a target-bound u8 count gives u64 512 | Selected-input coherence, ordinary generic descriptor ownership, scalar copy-out, no invented metadata lease |
| `repeated_call_inputs` | Direct/pointer/generic/pipe reborrows and final transfer reach 19; tuple-field reborrows then transfers reach 3/3 | Immediate-call reservation, retained children and explicit ownership transfer |
| `known_input_storage` | Explicit children in value positions and implicit reborrows at known constructor inputs preserve parent reuse; scalar 7 and array [3,5] | Ordinary acquisition versus explicit lending, active non-call views and no invented metadata lease |
| `compound_target` | Rebinding the local descriptor during RHS evaluation leaves the prepared destination fixed: a becomes 16 and b stays 9 | Primitive target selection before reservation, RHS scalar preparation, plain descriptor replacement |
| `edit_checked_out_reference` | First scalar becomes 12, descriptor replacement selects the second, then the next checkout sees 23; after release and pool disposal, the two scalars are 12 and 23 | Nested scalar mutation versus descriptor replacement and actual resource return |
| `arithmetic_snapshot` | Reading 4 before an RHS write to 7 produces 5 and leaves the target at 7 | Primitive arithmetic copies at operand evaluation, unlike a retained shared comparison borrow |
| `borrowed_chain` | Three counted filter calls retain the original 7 beyond local cursor/adapters; writing 70 produces `[1,4,70,10]`, while unrelated configuration reaches 9 | Explicit mutable counter plus value-rest scalar snapshot, public shared-input target selection, affine mut items independent of metadata |
| `borrowed_adapter` | Only the first item is mapped; cursor resumes after adapter disposal, and two retained references produce `[111,22,3]` | Generic mut I forwarding, direct next through an immutable reference binding, no invented wrapper lease |
| `owned_chain` | Only owners 2 and 9 are mapped; 2 is rejected, 9 returned intact, 7/11 destroyed without mapping; all four counters end at 1 | Lazy composition, tuple extraction without partial custom Drop, remainder and selected cleanup |
| `refusal_and_remainder` | Callback consumes 2 then returns the actual owner 7 in error on call 2; iterator still yields 9; source hook stays 0 until caller disposal, then 1; all item counters end at 1 | Borrowed generic source, owned error, remainder and deferred source cleanup |
| `owned_cleanup(false/true)` | Reject 2, return actual owner 7 on success/error; source hook and callback guard already report 1 while item count is 0; after disposal all item counts are 1 | Unknown iterator/callback cleanup must protect the outgoing owner on both paths |
| `copy_snapshot` | Direct Copy input selects 0 without moving its original cursor; mut input selects 0 and advances that cursor to 1 | Ordinary value acquisition, not forced transfer or implicit source borrowing |
| `terminal_callbacks` | try_find returns cause 7 on call 3, then plain find resumes at 3; an exhausted try_find makes no callback call. Plain find_map returns Some(Err(7)); try_find_map returns Ok(Some(Err(7))) | Actual progress, explicit entry-point choice and nested Result preserved as data |
| `lending_selection` | Input `[3,11,5,21]` selects 11 then 21; observed prior releases are 1 then 3, mutation to 99 succeeds after local configuration ends, final releases 4 and exhaustion None | Non-Copy rejected-item cleanup, invariant accepted family, nonstatic source and short-lived predicate |
| `lending_refusal` | Reject/drop 3, return actual loan 11 with cause and release count still 1; caller disposal increments it to 2 | Custom-Drop candidate is protected on error, not destroyed by the selector |
| `borrowed_error` | Err returns cause and actual candidate 8; a copied shared error view survives candidate disposal. After its last use selection returns validated 13 | Source-loan retention, whole-candidate error recovery, an actually invariant family (shared data plus a validation-function input) |

The negative controls must reject source reuse/destruction while a Loan or borrowed
error is still needed, exporting a reference to the candidate's local slot,
shortening/widening an opaque invariant family, and storing a rejected candidate's
new source view in continuing predicate state. Read parent counters only after
all retaining owners end; a private predicate does not identify which parent is free.
The existing [PieceSource witness](../../design-witnesses.md#ordinary-iteration-versus-lending)
separately protects associated-family trait bounds and their complete domain.

For example, inserting this mutation into iteration/lib.vro must reject at the capture
assignment: the fresh invocation cannot outlive the fixed `'s` slot. With a fixed
Item['s] predicate instead, the assignment would type-check and obstruct retry.

```vero
fn stash_rejected['s](source: mut['s] SharedReplay) -> void {
    let first: Option[ByteView['s]] = None
    let _ = iter.find_lending(source, fn[var first](item) {
        if let Some(previous) = ref first { return previous[0] == item.bytes[0] }
        first = Some(item.bytes)
        false
    })
}
```

## Algorithm rationale and implementation boundary

The algorithms use ordinary ownership operations. The split-and-two-borrows sequence
is localized in one helper; a convenience rotation or swap-at API is not required
to express them. Returning an insertion position separates search from exact-match
policy without extra generic bounds.

The complete specimen remains design-only. The executable
[generic search](../../../examples/basics/search_algorithm.vro) is a smaller route,
not execution of these trait, closure, sorting and lending callers. The
[current reference](../../language.md#numbers-and-conversions) owns the supported
search boundary; [conformance](../../conformance.md#coverage-and-evidence-navigation)
owns its exact generic shared-slice/function-pointer evidence, including affine
callers. Neither this source nor those narrower runs establish the full specimen's
checking time, native speed or observed authoring success.

Use the [qualification paths](../../roadmap.md#qualification-paths-through-existing-programs)
for implementation dependencies rather than another support inventory here. Deliver
missing relationships with their real generic callers, not a monomorphic translation
claimed as specimen execution. Returning a lending candidate on predicate error
preserves actual recovery state; it does not introduce a separate error-family
protocol. That combined generic lending program remains a qualification obligation.

## Independent references

Consulted 2026-10-31:

- [C++ working draft, lower_bound](https://eel.is/c++draft/lower.bound), paragraphs
  2–4: partitioned input, first non-less position and logarithmic comparisons.
  This is an algorithm reference, not adoption of C++ undefined-behavior policy.
- [Sedgewick and Wayne, Insertion.java](https://algs4.cs.princeton.edu/21elementary/Insertion.java.html):
  complete adjacent-exchange insertion sort, including comparator substitution.
  Its reference-array exchange does not establish Vero's ownership implementation;
  the initialized split-based library swap above must do that work.
