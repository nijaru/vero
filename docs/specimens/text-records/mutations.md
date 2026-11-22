# Text composition mutations

Apply these to [the complete source](README.md). These are intended language/API
outcomes, not results from the current compiler.

## Preserve behavior and disclose costs

- Forward lookup through a named helper, materialized function value or nominal
  callable with the same independent document/key origins. Keep the result after
  a temporary key ends. A bound that ties the output to both inputs is not equivalent.
- Use literal, borrowed and temporary-owner TextView keys through both Document.find
  and Index.find. Preserve duplicate-first lookup and document-backed results after
  the key and index end; do not introduce an owned query copy just to change strategy.
  Compare values from the returned rows, and retain the index's explicit eight-row
  construction limit rather than claiming equivalence for all document sizes.
- Extract exact byte comparison and input slicing into helpers accepting Copy views
  by value, with explicit data-origin outputs where returned. Do not add a reference
  to a descriptor slot or a hidden independent copy.
- Copy a found TextView descriptor and keep the copy after discarding the original.
- Give the resumable report and a deferred reader independent owners: take
  `text.share()` before transferring `text` to the report. After disposing of the
  report, the reader must still see the same bytes. Capturing only a TextView
  instead must not extend the lifetime of the report's handle.
  It retains the same document loan; only its metadata was copied.
- Replace offsets with stored views into the Document's own affine TextBuilder. This is an
  architectural change to an excluded self-referential representation, not a harmless
  refactor. Separate owner/view scopes or keep the numeric offsets.
- Compare render's repeated use of the original document view with render_existing's
  copied output substring. The latter pays for an unnecessary owner and second copy
  while propagating typed allocation refusal at every allocating step.
  TextBuilder.append preserves validated text; freeze publishes immutable Text
  without another validation scan but may refuse metadata allocation, returning the
  actual builder. Prefix scalar counting still scans.
- Change the field to formatter-generated text, as in render_generated. Reuse the
  saved output range with append_within, without rerunning the formatter. Original
  input reuse changes the bytes; a scratch builder preserves effects but adds an owner
  and another selected-byte copy. Retain ordinary overlap exclusion for live views.
- Substitute an ordinary generic reserve-and-copy helper for extend_from_slice.
  Preserve Copy, full preflight refusal, old prefix and real embedded loans. Do not
  add a trusted private-body borrowing postcondition or snapshot an overlapping input.

## Reject for the intended reason

- Append a TextBuilder-backed view to that same builder, including a copied view descriptor.
  It remains borrowed at exclusive receiver activation; reservations do not make
  the source independent. Reuse an independent original source when available, or
  use append_within with checked offsets, or make a separate fallible builder copy
  before destination append. Offsets alone do not authorize a self-view across growth.
- Move, consume or mutate Document while a found view or copied descendant is still
  needed. Backing address stability and iterator/view-wrapper disposal do not erase
  the actual loan. In reload_with_copied_cache, replace the independent Text copies
  with borrowed lookup views and keep using them after replacement: reject the
  exclusive acquisition by replace(mut current, next). Constructing next does not
  make the borrowed current owner ready or silently copy the retained data. In
  the staged retry, replace the preparation and commit with `reload(mut current,
  refused)` before the last use of `previous`. Reject at exclusive call entry,
  even if the particular candidate would fail validation without publishing.
- Return the temporary key's view under the document output origin. The interface
  admits short keys and supplies no key-outlives-document requirement.
- Return a view into owned input rejected by the loader after disposing that owner.
  Rejected contains actual Bytes, not a self-borrowing error or reconstructed static
  replacement. Recover and retain the owner before borrowing it.
- Capture the sole source TextBuilder into an owning map_err callback to construct Rejected,
  then use it on success. Callback construction has already acquired it on both paths;
  keep the consuming match in Document.from_bytes.
- Return the fresh prefix in an observer error, or borrow continuing callback-owned
  storage into fixed E. Higher-ranked input and receiver leases cannot be erased by
  wrapping the view in Err. A detached owned capture is different.
- Treat RenderError[never] as wholly uninhabited and extract render with `?` in a
  plain-returning function. Missing and Allocation still require a Result destination.
- Dereference writer inside the `[mut writer]` capture. That name binds the Memory
  target place; pass `mut writer`, not `mut deref writer`. A plain descriptor binding
  would be a different interface.
- Keep an unrefined validation Result that may contain a successful input view, mutate
  the input owner, then inspect that result. Selecting Err is what exposes the pure,
  nonborrowing Utf8Error payload; an unknown tag does not erase the success loan.

## Failure and boundary pressure

- Use invalid leading/continuation bytes, overlong sequences, encoded surrogates,
  above-U+10FFFF sequences and truncated tails. Report the first sequence's starting
  offset in the checked input, not a scalar index or a replacement character.
- Slice a subview and validate its raw byte slice. Error coordinates are local to
  that checked input; translating them to document coordinates is explicit arithmetic.
- Check bounds before start boundary before end boundary. Empty slices inside a
  multibyte scalar still fail; zero/end positions are valid boundaries. Combining
  marks and grapheme clusters add no implicit normalization or slicing rule.
- Refuse offset-list insertion after some valid rows, including a later malformed
  row. Under this one-pass algorithm allocation can win before later syntax; a
  global syntax-first policy requires another pass or storage strategy.
- Refuse TextBuilder.append's complete preflight. Owner, bytes and capacity remain
  unchanged; empty input needs no allocation. Test int/layout-limit refusal before
  overflowing arithmetic. Native OOM injection is still required before claiming
  allocator-failure execution; a simulated refusal is not that evidence.
- For append_within, validate entry bounds before start/end scalar boundaries,
  even for empty ranges; no allocation or mutation precedes range validation.
  Refuse complete growth/layout preflight and preserve actual bytes and capacity.
  Check spare-capacity and valid-empty paths without allocator calls, and force a
  relocating growth path before claiming old-address safety. Do not simulate OOM
  and report it as real allocator-refusal execution.
- Keep a pure AppendWithinError alive across later edits; it carries no builder loan.
  Keep an actual output view alive instead: the exclusive within call must reject.
  Formatting and separator effects precede an append refusal; retry only that append
  when retaining the builder, never the whole rendering body.
- Allocate again after inserting a partial UTF-8 suffix, allow a recoverable exit
  there, or observe an invalid validated-builder prefix. That violates the append contract. Known-valid
  fragments do not require scanning the existing prefix again.
- Use another text owner's coordinates or stale offsets. They select the current input
  under bounds/boundary checks, not an owner-identity or Unicode/grapheme proof.
- Retain an observed prefix beyond its invocation in continuing callback state,
  a stored closure or delayed Drop. The fresh input origin cannot escape into fixed P;
  invocation-local guards may still inspect it before returning. Explicit independent
  Text copies or scalar counts are different.
- Refuse growth after the first observer call. Its counters remain changed, no
  later observer runs, and the renderer drops its local output and acquired callback
  normally. A method preserved its receiver; the caller did not return it in an error.
  Returning partial output/state for retry would require an explicit owning policy.
- Fail an observer: protect the actual E before cleanup, stop before later appends/
  invocations, and preserve earlier external effects. Do not reconstruct an equal-
  looking error or destroy its resource with the remaining callback. A never-invoked
  callback still owns and destroys its captures. Mutable invocation is not consuming
  invocation or capture destruction.
- Keep a void callback and try an inhabited write error inside it. Propagation targets
  that callback, not render_with; use a Result callback rather than an external flag
  that lets rendering continue after the failed preview.

- Refuse managed metadata allocation at freeze after both observer calls. Keep
  their effects, protect the actual allocation cause, then discard the returned
  builder and remaining callback under ordinary cleanup. No report is published.
  Retrying the renderer would replay observations; this helper offers no retry owner.
- Substitute Text.from_bytes for Document's private builder validation, then assume
  into_bytes always recovers its input. Managed Text exposes fallible unique-backing
  recovery instead; changing the representation would require changing that API.
- Replace the independent seven-byte caches with owning ranges of a managed old
  document. Such ranges can retain its full allocation; they do not establish the
  actual-buffer recovery/reuse guarantee. Duplicating the independent caches retains
  only their selected backing. An ordinary discarded Copy read does not dispose its
  original owner; the driver explicitly moves each cache into disposal.

## Resumable output

- Interpret fallible_preview's accepted=5 as a whole-render cursor, or restart the
  renderer after refusal. The sink already holds the first 6-byte snapshot plus 5
  bytes of the second; restart replays effects and may fill the destination. That
  renderer returned no Text owner to resume. Its raw `|` control proves availability,
  not UTF-8 repair, a validated transcript or successful completion.

- Replace TextReport.send's byte slice with Text.try_slice at the byte cursor. In
  resumable_report cursor 12 is inside the second `é`, so this fails Boundary(12)
  even though the whole owned Text remains valid. A ByteView suffix needs no UTF-8
  validation and retains the actual owner only for the call.
- Round that cursor backward/forward, decode the suffix with replacement, rerender,
  or retry the whole report. These duplicate, omit or change bytes. Preserve the
  accepted coordinate of the submitted suffix, not the sink's physical byte count.
- Replace the buffer after refusal or pass the suffix to a fresh destination.
  Accepted bytes include the old buffer's pending `C3`; the cursor alone cannot
  recover it. Resume the continuing logical output, including its live buffers.
- Retain the first WriteError while moving and resuming TextReport. Its accepted
  count remains 12, not the eventual report length, and it holds no text loan.
- Retry send after downstream flush failure. It succeeds with empty input but must
  not retry flush. Explicit completion retry is still required even with no pending
  bytes; it must not resubmit any report input or certify durability.

## Ordering and indexed lookup

- Retain a RowView across another next call or iterator destruction. Its document
  origin remains, not a loan into reusable iterator storage. A receiver-bound item
  would be a different lending interface, not equivalent helper extraction.
- Add a custom IntoIterator for Rows after implementing Iterator. It overlaps the
  standard self-conversion blanket and rejects. A wrapper is needed for a distinct
  conversion policy; for does not secretly privilege this iterator type.
- Replace the short consuming split with two dynamically indexed exclusive borrows
  in swap. Unequal arithmetic values are not a separation proof. Keep the ordinary
  split and initialized exchange rather than moving out indexed affine elements.
- Treat a comparator error as restoration. The prefix may already be reordered;
  preserve the actual remaining permutation and returned error. Comparator context
  effects remain. Passing mut compare preserves that environment; passing an owned
  affine comparator transfers it and runs its cleanup on the callee's exit.
- Collapse unordered into Equal because neither operand is less. This silently
  changes a partial relation and can hide NaNs. Use the explicit fallible adapter
  or choose a documented ordering policy; an Ordering result alone proves no laws.
- Require sorting to detect every unordered pair, including in a singleton. It only
  reports actual comparison failures. Validate the whole domain separately if that
  is an application requirement; do not fake the observation with an extra test.
- Replace a named comparator pointer with an owned affine closure or mut reference
  to a nominal callable. Check state and exactly-once cleanup under the chosen
  ownership. The borrowed route must forward through generic callable bounds, not
  just direct call syntax. Shared ref compare cannot upgrade a mut-only target.
- Make the comparator stateful or nontransitive. The loop still makes bounded
  progress for returning calls and preserves owners, but sorted/search meaning is
  not promised. Do not use purity/transitivity as backend assumptions.
- Replace the final shared Slice.get with explicitly checked indexing. Preserve
  the same data-origin result and comparison count; neither form borrows the local
  reference slot. Shared/exclusive getters borrow the sequence referent; using a
  continuing stored exclusive reference still retains its actual outer storage lease.
- Keep a generic ref RowView across index destruction. It still borrows metadata;
  duplicate the selected target first when its public Copy contract permits it. The copied view
  retains Document, so freeing Document instead must still reject.
- Insert a ninth row or force metadata allocation refusal. Reject without publishing
  a partial index; no payload copy or reconstructed Document is needed. Actual OOM
  remains unqualified. Removing the cap changes this bounded algorithm's cost scope.
