# Row ownership and iteration

**Design-only source, not runnable or compiler-qualified.** Read [main.vro](main.vro)
with the [chosen collection contract](../../core-design.md#4-nominal-data-and-ordinary-containers).
This extends the [streaming store](../streaming-pipeline/store.vro), rather than
inventing another row or bounded-insertion abstraction. The new caller uses one-byte
owned payloads, not the streaming protocol's two-byte decoded records.

## Library and caller

- [cursor.vro](cursor.vro) implements ordinary mutable iteration from one consuming
  slice split, initialized replacement, and direct indexed borrowing. Generic peel
  and take_two use only Iterator; neither inspects Elements or a concrete element.
- [watch.vro](watch.vro) owns arbitrary T and an exclusive borrowed destruction
  counter. Its hook increments the counter, then normal field cleanup destroys T.
  No Copy/static bound, shared mutable cell, global counter, or hidden clone is used.
- [main.vro](main.vro) inserts rows, retains independent mutable elements, extracts
  actual owners, abandons an iterator, and handles a fallible array factory.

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
| `retained_after_iterator_cleanup` | Generic take_two returns references yielding 33; untouched value remains 3 | Output depends on backing storage, not the iterator's dead descriptor slots |
| `owned_prefix` | First two owned elements remain live after tail disposal; unyielded elements belong only to that tail; all three counters end at 1 | Unknown Item moves into independent owners; dropping the iterator destroys only unyielded elements |
| `occupied_slots` | Indexed slot becomes None; selected owner stays live; other two are destroyed with the array; each counter ends at 1 | Explicit vacancy is initialized state, not a borrowed hole or implicit affine indexed move |
| `fallible_array` | Factory creates items 0/1, refuses actual item 2; prefix cleans up before error delivery; refused item has drop count 0 until disposal; final counters `[1,1,1]` | Repeated factory calls with retained disjoint items, protected non-Copy error, partial construction cleanup |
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
A destroyed wrapper may publish borrowing in general; this particular hook does not.
Do not extrapolate its recovery to unknown T or Drop.

## Why the iterator owns a remainder

Elements.next replaces its optional remainder with None, then consumes the ready
old descriptor with into_split_at_mut(1), then consumes the one-element head with
into_get_mut(0). Only the disjoint tail is reinstalled. The returned reference keeps
the data origin and incoming ancestry, not the consumed head's local storage. This
uses the ordinary consuming lookup from the core contract; it needs no extra
primitive, annotation or suspended-value transport.

Owned-descriptor indexing is a behavior-preserving alternative: borrow `&mut head[0]`
and leave the suspended plain head to implicit cleanup. That cleanup does not read
its element. Explicit drop(head), let _ = head, an identity call or packaging head
would instead acquire it and must reject while the child is still needed. The
consuming lookup avoids leaving that suspended binding for ordinary callers.

| Whole library/caller choice | Consequence |
|---|---|
| Consuming split plus consuming lookup | Ordinary source Iterator; retains successive disjoint items without a remaining suspended head binding; one narrow checked region-split boundary |
| Consuming split plus owned-descriptor indexing | Equivalent long element origin; suspended plain head must remain unacquired until its implicit cleanup |
| Receiver-borrowing split/get_mut on the current remainder | Items retain the current receiver loan; suitable for lending, not this retaining Iterator caller |
| Consuming split_first primitive | Also works; unnecessary here because split-at plus ordinary indexing expresses it |
| Opaque privileged mutable iterator | Can promise the same result, but hides rather than demonstrates the ordinary source composition |

A shorter reborrow is explicit: window.view_mut().into_split_at_mut(mid). Consuming
that child does not lengthen its data origin or erase its parent ancestry. There is
no new source split syntax, transport exception, unsafe block, or restoration trait.
The checked standard split is a trusted raw-region boundary, not an allocation;
this source does not implement pointer formation or establish optimizer aliasing metadata.

## Two meanings of extraction

Surrender an entire Array/List to its owning iterator when the caller wants an owned
prefix and a still-owned remainder. No source-visible partially initialized array is
returned. Abandoning the remainder destroys only its unyielded elements; iteration
requires no additional heap allocation for an inline array. Transferring that inline
array may still relocate many bytes; this is not a constant-time construction claim.

Use Array[Option[T],N] when a fixed set of slots must survive with explicit vacancies.
replace(&mut slots[index], None) exchanges initialized values and returns the actual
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
