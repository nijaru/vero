# Collection composition mutations

Apply these to [the complete program](README.md). Outcomes describe the chosen
language, not current compiler results. Preserve owner identity, retained borrowing,
cleanup regions, and explicit allocation costs when claiming equivalent behavior.

## Preserve the contract

- Extract the iterator's head borrowing into a free function accepting an owned
  SliceMut['data,T] and returning an explicitly data-origin reference. Use the same
  checked split and bounds policy. Do not silently replace it with get_mut's shorter
  receiver-borrowing interface or a borrow of an owned temporary array.
- Replace head.into_get_mut(0).unwrap() with owned-descriptor indexing
  `let item: &'data mut T = &mut head[0]` and plain implicit head cleanup. Preserve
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

## Reject for the intended reason

- Replace the iterator's consuming split with a split through a short &mut receiver,
  or return head.get_mut(0) for the long data origin. This attempts to export a
  receiver/local-slot loan; longer-lived backing alone does not grant it.
- In the owned-indexing alternative, explicitly acquire head after borrowing its
  element: use drop(head), let _ = head, an identity call or an owning capture before
  returning item. Plain implicit cleanup does not acquire a suspended descriptor.
  In the consuming-lookup form head is already transferred; reusing it is a separate
  moved-value error, not this readiness control.
- Keep the old whole remainder in self while returning an exclusive head, or
  reinstall that whole descriptor after splitting. Its overlapping capabilities
  are suspended; a local assignment cannot bypass uniform readiness.
- Derive two mutable children from unrelated dynamic indexes and infer separation
  merely from index inequality or shared origin names. Use the checked region split.
- Move/destroy/reallocate the row backing while first or second remains needed.
  Iterator disposal alone does not end the retained element loans.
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
- Consume a shorter reborrow with into_split_at_mut, then try to retain its result
  beyond the parent receiver lease. Consumption must preserve that incoming ancestry.
- Split at zero and len, and exhaust an empty iterator repeatedly. No element is
  fabricated. An out-of-bounds split traps; no normal-error rollback or unwinding
  cleanup is promised.
