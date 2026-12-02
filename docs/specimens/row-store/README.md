# Row ownership and iteration

**Design-only source, not runnable or compiler-qualified.** Read [main.vro](main.vro)
with the [chosen collection contract](../../spec/03-data-and-containers.md).
This extends the [streaming store](../streaming-pipeline/store/lib.vro), rather than
inventing another row or bounded-insertion abstraction. The new caller uses one-byte
owned payloads, not the streaming protocol's two-byte decoded records.

## Library and caller

- [cursor/lib.vro](cursor/lib.vro) implements ordinary mutable iteration from one consuming
  slice split, initialized replacement, and direct indexed borrowing. `Counted`
  adds a counter with an origin independent of the data. Generic `peel` and
  `take_two` use only `Iterator`; neither inspects the cursor or its element.
- [watch/lib.vro](watch/lib.vro) owns arbitrary T and an exclusive borrowed destruction
  counter. Its hook increments the counter, then normal field cleanup destroys T.
  No Copy/static bound, shared mutable cell, global counter, or hidden clone is used.
- [main.vro](main.vro) inserts rows, retains independent mutable elements, extracts
  actual owners, abandons an iterator, handles a fallible array factory, and composes
  the existing [generic fold](../numeric-report/fold/lib.vro) with fallible insertion.

Bounded.view_mut lends initialized elements without exposing a mutable List that
could bypass the insertion limit. Bounded.into_items consumes that policy wrapper
and transfers the actual List. Its limit field has ordinary scalar cleanup. Neither
operation copies rows or creates a second allocation. Row payload construction and
List growth can allocate; unexpected allocation refusal makes the success fixture
return false rather than claiming native OOM qualification.

## Expected outcomes

These are design obligations, not observations from Vero execution. main should
return 0 only when all cases succeed.

| Case | Expected | Distinct risk |
|---|---|---|
| `retained_rows` | Retained rows become 11 and 22; remove returns actual row 22, swap_remove returns row 11, remaining row/payload is 30 | Two mutable items remain usable across next and iterator disposal; extraction preserves payload ownership |
| `retained_after_iterator_cleanup` | Generic `take_two` yields references whose updated values sum to 33; the untouched value remains 3. The caller can increment the count to 3 while both references live. | The data loan survives iterator cleanup, but the separate counter loan does not. |
| `owned_prefix` | First two owned elements remain live after tail disposal; unyielded elements belong only to that tail; all three counters end at 1 | Unknown Item moves into independent owners; dropping the iterator destroys only unyielded elements |
| `occupied_slots` | Indexed slot becomes None; selected owner stays live; other two are destroyed with the array; each counter ends at 1 | Explicit vacancy is initialized state, not a borrowed hole or implicit affine indexed move |
| `fallible_array` | Factory creates items 0/1, refuses actual item 2; prefix cleans up before error delivery; refused item has drop count 0 until disposal; final counters `[1,1,1]` | Repeated factory calls with retained disjoint items, protected non-Copy error, partial construction cleanup |
| `fallible_collection(false)` | Prefix row 10, refused row 20 and iterator tail 30 remain live in the owned fold error; abandoning it ends all three counters at 1 | Joint ownership of partial collection/error/remainder, no implicit rollback or lost tail |
| `fallible_collection(true)` | Transfer the existing List out of its policy wrapper, change refused row/payload to 21, reserve two slots, insert it and resume the tail once; final rows/payloads 10/21/30 have live counters 0, then all 1 after disposal | Actual refused owner, no accepted-prefix replay, generic named step, reservation and continuation without cloning |
| `empty_factory` | No element factory invocation; captured owner is acquired and destroyed once; counter 1 | Zero length does not erase callable acquisition/environment cleanup |

Reading a parent counter while Watched still retains its exclusive descriptor is
invalid. Live observations use Watched.drop_count through its own shared receiver;
parent counters are read only after their actual retainers end. After generic peel,
the public interface does not identify which original counter each returned item
retains. Even though this body's third element is destroyed with tail, the caller
cannot read third_drops while its other returned items remain live merely from
private-body knowledge or numeric value tags. It checks all parent counters after
both returned owners end. Intermediate cleanup timing is a contract obligation,
not a parent-counter observation secretly justified by this helper's implementation.
Custom Drop cannot publish loan-bearing values into surviving storage. This hook
updates only a borrow-free counter; disposing of the wrapper still destroys its
actual T, with all of that value's cleanup obligations.

## Fallible collection and continuation

The [native row-step control](../../../tests/fixtures/result_recovery/row_step/main.vro)
qualifies a smaller route: one imported generic helper invokes the row policy
and packages its result with the accepted prefix and deferred tail without
requiring Copy. A [second caller](../../../tests/fixtures/result_recovery/row_step/borrowed_callback.vro)
selects the callback at runtime. In either arm all three returned exclusive loans
are usable together, and direct writes to their backing places are rejected
while they are live. The [owned-loop control](../../../tests/fixtures/result_recovery/row_step/owned_loop_main.vro)
extends this to a generic cursor and List state. Its count-based policy stops
before inserting the refused item; the caller repairs that item and resumes
from the returned cursor. It does not implement the specimen's trait-based
store, callable state, or fallible allocation.

The generic insert function forwards unknown T into any Store[T]; fold.try_run fixes
its T and store type once while preserving fresh invocation borrows. The first
bounded insertion grows the actual List. Its limit then rejects row 20 before any
allocation attempt for that item, returning its owner rather than a replacement row.
The fold error owns the accepted collection, failed item through Refused, and iterator
already advanced past that item. No Copy/static bound or new collect API is needed.

Abandoning the whole error disposes those three partitions once. Continuation instead
consumes Bounded.into_items, transferring the original List rather than constructing
another collection or cloning its rows. It edits the actual refused row, then
`try_reserve(2)` at length one covers both that retry and the single remaining
row. Relocation may move inline owner metadata, but runs no element Drop. The
covered `push` calls cannot grow the backing; the second fold is plain. Unexpected
row construction, initial insertion or retry reservation refusal fails the fixture;
this is not native OOM injection.

The second fold uses a List step whose parameter/result types follow from its known
state and item. The original named step has no captured state to recover. General
callback state follows the [fold's ownership policy](../numeric-report/README.md#input-and-aggregation),
not an automatic continuation guarantee. Parent counters are read only after all
returned retainers end, never inferred from the helper body or numeric row labels.

A borrowed iterator/target loop returning only Refused would be simpler when both
remain caller-owned. This case deliberately hands ownership to the existing fold
and then recovers it; its error bundle is not mandatory collection syntax. Returning
only the cause, rebuilding an empty List or restarting the original input would
discard recovery state or replay already accepted work. For an origin-indexed stream,
see the [borrowed-source collection policy](../streaming-pipeline/README.md#collection-recovery-policy):
a source-borrowing candidate cannot be packaged beside a moved source as this fixed-
Item iterator's remainder can.

## Why the iterator owns a remainder

The [runnable mutable-slice reduction](../../../tests/fixtures/traits/mutable_elements.vro)
uses this approach via `std.iter`. It checks two retained mutable items, a
loan returned from a direct loop, and removal of an actual row after those
loans end. It does not implement the Array factory, Store abstraction, or
fallible fold of the full specimen.

Elements.next replaces its optional remainder with None, then reborrows the ready
old sequence through split_at_mut(1). The head's get_mut(0) returns the element;
only the disjoint tail is reinstalled. Both methods borrow sequence referents,
not local reference slots, so no consuming getter or writable metadata binding is
needed. The returned reference retains its data origin and incoming ancestry.

Direct indexing `mut head[0]` has the same element-origin relationship. The suspended
plain head and old whole reference may undergo implicit cleanup, which does not read
their referents. Explicit drop(head), let _ = head, an identity call or packaging
head would acquire it and must reject while its child remains needed.

| Whole library/caller choice | Consequence |
|---|---|
| Referent split plus get_mut or indexing | Ordinary source Iterator; retains successive disjoint items; one checked region-split boundary |
| Split through a continuing stored exclusive reference | Retains that outer storage lease; cannot freely export a longer data origin |
| Separate consuming split/lookup APIs | Unnecessary: ordinary reference receivers already express the required access |
| Opaque privileged mutable iterator | Can promise the same result, but hides rather than demonstrates the ordinary source composition |

A borrowed dot receiver reborrows its target. A free helper with a known exclusive
input likewise reborrows on `helper(window)`; `helper(mut deref window)` spells out
the child. `helper(move window)` transfers the descriptor, as does passing it to
an unfixed owning generic input. None extends an incoming short origin.
Some(data), Some(tail) and Some(item) transfer the actual descriptors into the
optional remainder or result; result annotations do not insert children of dying
local descriptor storage. There is no new split syntax, transport exception,
unsafe block or restoration trait. The checked
standard split is a trusted raw-region boundary, not an allocation; this source does
not implement pointer formation or establish optimizer aliasing metadata.

## Two meanings of extraction

Surrender an entire Array/List to its owning iterator when the caller wants an owned
prefix and a still-owned remainder. No source-visible partially initialized array is
returned. Abandoning the remainder destroys only its unyielded elements; iteration
requires no additional heap allocation for an inline array. Transferring that inline
array may still relocate many bytes; this is not a constant-time construction claim.

Use Array[Option[T],N] when a fixed set of slots must survive with explicit vacancies.
replace(mut slots[index], None) exchanges initialized values and returns the actual
old Option. It requires that value's ordinary readiness and does not admit suspended
transport. The empty Option remains a valid array element. This representation pays
an occupancy discriminator per slot subject to ordinary layout optimization; it is
not a free alternative to consuming the array.

Array/slice patterns or per-index uninitialized holes do not improve this program
enough to justify another mechanism. Known heterogeneous roles can use records;
homogeneous runtime collections use the library operations above. This is a bounded
comparison, not a claim that array patterns could never earn their cost elsewhere.

See [mutations](mutations.md) for helper, loop, generic, cleanup and invalid-access
changes. Native comparison evidence is recorded with its limits in the
[comparison findings](../../../comparisons/README.md); none qualifies this source.
