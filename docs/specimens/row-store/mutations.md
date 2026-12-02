# Collection composition mutations

Apply these to [the complete program](README.md). Outcomes describe the chosen
language, not current compiler results. Preserve owner identity, retained borrowing,
cleanup regions, and explicit allocation costs when claiming equivalent behavior.

## Preserve the contract

- Extract the iterator's head borrowing into a free function accepting
  mut[data] Slice[T] and returning an explicitly data-origin reference. get_mut
  and indexed borrowing must preserve that relationship; neither borrows an
  independent local reference slot. A temporary backing array is different.
- Replace head.get_mut(0).unwrap() with indexed borrowing
  `let item: mut[data] T = mut head[0]` and plain implicit head cleanup. Preserve
  the element origin and incoming ancestry; acquiring head after that borrow is
  not equivalent to leaving it for cleanup.
- Route Elements through generic peel/take_two or a nominal wrapper with the same
  Iterator.Item. Keep the first item across the second next and dispose the iterator
  before using the returned items. No concrete-body, Copy, static, or covariance
  workaround is permitted.
- Rewrite borrowed collection for loops into explicit IntoIterator/next loops.
  Preserve per-item binding scopes, wildcard disposal, and iterator cleanup on break,
  return and normal exhaustion. Hoisting the iterator into a larger scope is not
  automatically equivalent when its remaining owners have Drop.
- Replace Array owning iteration with List owning iteration over the same owners.
  Disclose the List allocation rather than calling this a cost-preserving rewrite.
  Already yielded owners must not be destroyed by remainder cleanup.
- In occupied_slots, refill None through initialized replacement and extract again.
  The array stays fully initialized with the same type/origin obligations throughout.
  None does not retype invariant mutable storage to accept shorter elements. Reusing
  an extracted suspended descriptor is still invalid; Option is not a transport exemption.
- Change remove to swap_remove only where the caller permits the changed order.
  Test a last-element/one-element removal: the selected owner must not be moved or
  destroyed twice. No allocation or element destructor runs inside either removal.
- Move fallible insertion between a named generic step and a local closure. Fix
  the item/store types once while keeping the mutable state borrow fresh per call.
  The item's captured counter origin is not a new invocation binder.
- Choose a borrowed iterator/target loop when they remain caller-owned. It can return
  only Refused; that changes ownership handoff, not the obligation to preserve actual
  items and cursor progress. An owned error bundle is not a language requirement.

## Reject for the intended reason

- Keep the remainder installed and split through a continuing
  mut[slot] mut[data] Slice[T], then export a child for origin data. This attempts to
  erase its actual reference-storage lease; longer-lived backing does not grant it.
- In the owned-indexing alternative, explicitly acquire head after borrowing its
  element: use drop(head), let _ = head, an identity call or an owning capture before
  returning item. Plain implicit cleanup does not acquire a suspended reference.
  An unfixed owning generic input or explicit `move head` transfers only a ready
  descriptor; reusing the moved binding is invalid. A known exclusive input (or
  explicit `mut deref head`) lends instead, but still rejects access incompatible
  with the retained child.
- Give `Counted` a single origin for both the counter and the data without
  changing the caller. Its `Item` can now retain the counter loan: a valid
  override can take a head from the remainder, install that head in `calls`
  with `replace`, and return the old `calls` reference. The caller's
  `calls += 1` before the items' last uses must reject even with the
  row-only implementation. With separate origins and no bound allowing the
  counter to supply `Item`, the write remains legal.
- Keep the old whole remainder in self while returning an exclusive head, or
  reinstall that whole descriptor after splitting. Its overlapping capabilities
  are suspended; a local assignment cannot bypass uniform readiness.
- Derive two mutable children from unrelated dynamic indexes and infer separation
  merely from index inequality or shared origin names. Use the checked region split.
- Move/destroy/reallocate the row backing while first or second remains needed.
  Iterator disposal alone does not end the retained element loans. Keep an element
  reference across reserve/push: even already-covered capacity does not
  waive the declared exclusive receiver access.
- Acquire slots[index] as an affine Option/element without initialized replacement.
  Constant indexing is not a source owned-record edge and does not authorize a hole.
- Read a parent destruction counter before its Watched retainer ends. Reading through
  that owner's drop_count method is different from accessing the suspended parent.
  After generic peel, numeric item values or private-body knowledge do not identify
  which original parent counters were released by disposing its returned iterator.
- Extract a non-Copy value field from Watched. The custom-Drop ancestor prevents
  partial ownership, even though moving a whole Watched element is allowed.
- Use [watched; 0] to evade the repeat constructor's Copy requirement. from_fn can
  construct an empty affine array without that repeat expression or a hidden clone.

## Failure and cleanup pressure

- Refuse collection insertion after the accepted prefix. The current item is already
  absent from the remaining iterator: preserve it in Refused alongside the actual
  post-step state and tail. Drop the whole error or detach all three for continuation;
  do not reconstruct them from numeric row values.
- Retry by consuming the bounded wrapper into its existing List, mutate the refused
  row/payload, `try_reserve` for both it and the remaining tail, insert it once, then resume
  only that tail. Successful reservation covers the two fixture pushes without further
  allocation; relocation invokes no element destructor. Rebuilding an empty list,
  skipping the refused owner or restarting the input changes the result or cleanup.
- Refuse initial list growth or retry reservation. Policy refusal and allocator
  refusal are distinct; the normal fixture requires Policy and treats unexpected
  allocation refusal as failure. Simulated allocator cases do not qualify native OOM.
- Replace the capture-free initial step with a stateful callback. FoldError does not
  return F: preserve continuing callback state by borrowing it or choosing an explicit
  owning return policy, not by silently reconstructing that callback on retry.

- Refuse the array factory at its first, middle or last index. Destroy only the
  initialized prefix, in index order, before error delivery; preserve the actual
  refused owner and all borrowing until the caller chooses to dispose it. The
  factory environment cleans up after the prefix; a cleanup trap does not unwind.
- Return a borrowed resource as the refused item. Actual retained loans must survive
  error packaging, generic forwarding and later cleanup; no placeholder reconstructs
  it. Existing streaming-store refusal cases remain distinct from native allocator
  injection, which this program does not perform.
- Abandon an owning iterator immediately, after one item, and at exhaustion. Replace
  T with a zero-sized Drop-bearing type: logical element count, not address inequality,
  determines yields and cleanup. A mutable borrowed iterator must destroy no T.
- Split a shorter reborrow with split_at_mut, then try to retain its result
  beyond the parent receiver lease. Splitting must preserve that incoming ancestry.
- Return `None` while the cursor still carries a data loan in one
  implementation; have another with the same public types first discard
  that descriptor. Don't allow the caller to overwrite the backing just
  because it observed `None` while keeping the cursor. A consuming
  `finish` that returns only the separately borrowed counter lets the
  caller reuse the data on both implementations, provided no item still
  retains its loan.
- Split at zero and len, and exhaust an empty iterator repeatedly. No element is
  fabricated. An out-of-bounds split traps; no normal-error rollback or unwinding
  cleanup is promised.
