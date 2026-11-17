# Everyday report application

**Accepted-design source, not runnable or compiler-qualified.** This is the readable
application route within the numeric-report specimen, not another language contract.
[Core](../../../core-design.md) owns its syntax and semantics;
[current support](../../../language.md#accepted-core-work-not-yet-implemented)
owns implementation gaps.

[main.vro](main.vro) reads [records.txt](records.txt), keeps values at least 10,
and prints exactly `count: 2\nsum: 42\n` on successful output. Its AppError names
input and output failures separately; printing returns Result instead of terminating
on ordinary output refusal. Runtime paths use
the process working directory; this fixture assumes that directory is this one.
No current compiler invocation is claimed.

- [load.vro](load.vro) explicitly borrows the document for summarization, retaining
  the actual owner for a summary failure. Input, record and summary errors remain
  ordinary Result payloads. The 1 MiB cap and PathSource projection use Core's
  [bounded filesystem input](../../../core-design.md#bounded-filesystem-input)
  contract, not an assumed fs.read_bytes implementation.
- [paths.vro](paths.vro) supplies an effectful borrowed PathSource. Its separate
  filesystem_input_controls case expects true: one projection, InvalidPath for
  embedded NUL before host I/O, and an error surviving the local path/backing.
  It is not invoked by report main and needs no fixture file on that path.
- [summary.vro](summary.vro) parses in encounter order and commits count/sum only
  after both checks succeed; callback effects are not rolled back. `summarize` is
  the ordinary all-rows operation; `summarize_with` takes a full-arity policy.
- [output.vro](output.vro) retains the computed Summary on recoverable writing or
  explicit flush failure, identifying Count, Sum and Flush stages. Printing borrows
  values and uses an explicitly borrowed writer. Returning Summary preserves work,
  not an atomic-output or full-report retry promise; retrying flush does not rerender.
- [calls.vro](calls.vro) extracts helpers, passes policies explicitly through function
  values, borrows managed Text for presentation without a new owning claim, and uses Option
  propagation. Concrete greeting defaults belong to the canonical declaration;
  an exact static item retains them, unlike the abstract generic callable interface. [api.vro](api.vro) re-exports canonical identities.
- [interfaces.vro](interfaces.vro) names full-arity generic callable constraints.
  `counter_shapes` uses the same counter at scalar and affine record inputs.
  `count_ranked` constructs an owned threshold predicate; `count_ranked_with` accepts
  a supplied one. An empty traversal still destroys the acquired threshold.
  The supplied route has no minimum argument: its construction and destruction do
  not happen. After that route, minimum_drops remains two, not three; the supplied
  mutable predicate observes two visits. The two array rows each drop once, and their
  counters are read only after the actual owners end.
- [results.vro](results.vro) names a producer's exact output family, stores it in
  Saved, and relates two producers or a replacement through public type equality.
  Fixed-T helpers need only MakeCall[T]; a u64-only producer need not implement a
  universal factory. DefaultMaker's type[T] witness promises uniform result identity
  across other invocation origins; it is not a capture permission.
  `make_selector` and SnapshotMaker explicitly publish guarded Copy on their opaque
  results; hidden_selector deliberately does not. CopyPreservingMaker promises Copy
  of eligible results, not Copy of the producer. SnapshotMaker's adjustment is an
  owned snapshot, and its callbacks survive the local maker while an affine
  threshold retains its own real counter loan. A u64-only producer works with
  `save_selector`; `pick_selector`'s second producer may be monomorphic at the current
  T but must return the same Selection[C,T], not just a compatible callback signature.
  `replace_selector` constructs a replacement; `replace_selector_with` receives one
  from that exact family without an unused threshold. The supplied 25-threshold
  callback retains 25; an unrelated literal cannot retarget the family.
  `producer_results` and `snapshot_results` are additional controls, not called by
  report main. Their affine threshold and independent comparison row each drop once.
- [cache.vro](cache.vro) stores selection, producer and installation policy as
  separate owners, in that cleanup order. `install` constructs a selection, then
  `install_with` runs policy before replacing and destroying the old selection.
  A supplied selection must have that producer's exact family; an unrelated lambda
  needs a different cache instantiation or an explicitly designed sum/erasure API.
  The supplied path constructs no unused minimum. There is no parameter/default
  reflection, omitted-shape interface or retroactive naming of a void installer's
  anonymous default.
  `drive_maker` owns one unknown CopyPreservingMaker and one mutable policy, uses
  borrowed forwarding for scalar work, then transfers both into the affine cache.
  It duplicates the scalar selection without requiring producer Copy. An affine or
  unpromised opaque selection cannot use that duplication path. The owned producer,
  policy and selections end before counter reads; ending only a borrowed descriptor
  would not certify that an earlier dependency was released.
- [defaults.vro](defaults.vro) transports exact items through generic storage and
  identity, compares concrete nominal invocation with full-arity abstraction, and
  makes effectful/failing default prologues observable without output formatting.
- [lending.vro](lending.vro) uses the public lending protocol through for.

## Stored policy composition

The progression in [policy_calls.vro](policy_calls.vro) and
[open_calls.vro](open_calls.vro) uses the same parser and summarize_with operation,
with an ordinary through_policy helper in between. These controls return true and
print nothing; report main remains the small file-to-report application.

A plan visits entries left-to-right and stops at the first false. Minimum tests a
threshold. Budget rejects at zero; otherwise it spends one before accepting.
EveryNth advances only when reached and accepts every stride-th visit; zero stride
is invalid at construction. Earlier effects are not rolled back when a later entry
rejects. Each configuration occurrence constructs independent state. The same plan
survives all three batches; each batch starts a fresh Summary.

Three representations make different commitments:

- [Closed data](policy/lib.vro): List[Step] supports runtime order, length and
  repetition without recursive boxing or a target allocation per entry. Extending
  its vocabulary changes Step and the executor's exhaustive match.
- [Common state](word_policy/lib.vro): each Entry contains two words and an
  environment-free function pointer. This already expresses Minimum, Budget and
  EveryNth without erasing arbitrary types. New operations fitting that protocol
  need not change its executor; their word meanings/invariants are a provider
  convention, not distinct state types.
- [Owned targets](open_policy/lib.vro): List[OwnedMut[env,u64,bool]] admits private,
  differently typed environments. Configuration supplies factory pointers; each
  occurrence calls its factory once. [EveryNth](every_nth/lib.vro) is independently
  authored; [Membership](membership/lib.vro) also owns a watched List and a cleanup
  loan. Neither changes this executor or a common state format. Application imports,
  factory wiring and configuration syntax may still change. This is not a plugin API.

The scalar rules alone do not earn arbitrary environment erasure: the first two
representations already cover them. Membership makes the additional ownership
boundary concrete. It spends a visit even on a membership miss, owns the allowed
values, and retains its cleanup counter until destruction. Encoding that owner in
words would require another ownership/storage protocol, not merely another evaluator.
OwnedMut pays explicit target-storage acquisition, indirect invocation/destruction
and dispatch-code costs; those costs are not measured here. Prefer the closed plan
when the provider grammar really is closed.

For batches `[10,25]`, `[30,40]`, then `[50]`, the required `(count,sum)` results are:

| Plan | First | Second | Last |
|---|---|---|---|
| Minimum20, Budget2 | (1,25) | (1,30) | (0,0) |
| Budget2, Minimum20 | (1,25) | (0,0) | (0,0) |
| Two independently constructed Budget2 entries | (2,35) | (0,0) | (0,0) |
| Empty | (2,35) | (2,70) | (1,50) |
| EveryNth2 alone | (1,25) | (1,40) | (0,0) |
| Minimum20, EveryNth2, Budget2 | (0,0) | (1,30) | (1,50) |
| EveryNth2, Minimum20, Budget2 | (1,25) | (1,40) | (0,0) |
| Two independently constructed EveryNth2 entries | (0,0) | (1,40) | (0,0) |
| Minimum20, Membership([25,40], two visits) | (1,25) | (0,0) | (0,0) |

stored_policy_batches checks the closed ordering, repeated budgets, empty traversal
and separate EveryNth forwarding. word_policy_batches uses the common-state plan;
open_policy_batches checks both open orderings, independent repeated cursors and the
private owned provider. Its watched payload drops once after the plan ends. The
closed control need not execute every row of this table to specify the same plan
semantics.

Passing mut plan through both report helpers preserves its state and ownership.
Passing the plain affine plan transfers it into the helper instead. A shared callable
may use shared-reference forwarding, as policy_snapshot does: its explicit [minimum]
capture keeps 20 after the outer variable becomes 30, selecting 25. Omitting that
capture entry would borrow the variable and reject the intervening assignment; it
would not silently select a different snapshot.

### Admission, cleanup and fixed origins

[Core](../../../core-design.md#owned-fixed-value-callables) owns the full boundary.
The additional open_calls controls specify these observations:

- callable_admission constructs one Membership, spends its first visit on 10, then
  admits it with two visits left. Success continues with true for 25 and 40, false
  for the next 25. On refusal, the returned actual target still has two visits and
  zero drops; after accepting 25 it is retried, not reconstructed. A second refusal
  returns that progressed target with one visit, still zero drops. Every completed
  branch ends with one factory invocation and one payload drop. Factory effects
  are not rolled back by allocation refusal.
- callable_insertion admits and advances the target before List.try_push. Success
  stores it; refusal returns the actual erased owner with an unchanged empty list.
  Both continuations accept 40 then reject 25, with one factory and one drop.
- skipped_callable_cleanup never reaches Membership because the earlier threshold
  rejects; plan destruction nevertheless drops its payload once.
- fixed_value_shapes transfers the actual Bytes input through an erased operation
  returning Result[Bytes,void], then invokes a separate explicit tuple-input target.
  It observes byte 7 and sum 9, not implicit multi-argument packing.
- fixed_origin_retention returns an external view after its callable owner ends,
  retains a supplied view in caller storage after a recorder ends, and publishes a
  captured view from a never-invoked target's destructor. The backing lengths are
  respectively 1, 2 and 3 while held; only after each actual holder ends may the next
  byte be appended, finishing at length 4. Ending a carrier does not erase a loan.

These allocator branches are specified continuations, not forced-refusal execution
results. Fixture factories and document construction use fatal-allocation conveniences;
they are not a recoverable configuration builder. Refusal qualification belongs at
the trusted target-storage and List admission boundaries, without production-only
failpoints. [Distinct rejection controls](../../../design-witnesses.md#owned-callable-boundary-controls)
cover moved owners, shared access, dead slots and receiver-lending outputs.
The [comparison](../../../../comparisons/contracts.md#stored-runtime-policy-composition)
applies the same growth case to explicit owned targets and GC closure sharing.

## Canonical defaults and full-arity projections

The additional controls default_transport and default_prologue return true; they
are not invoked by report main and produce no stdout. Exact item storage retains
one canonical declaration, not a runtime-target-dependent initializer table.

| Caller | Required observations |
|---|---|
| default_transport | Stored/identity-returned default_echo yields (7u8,2) and explicitly applied (9u64,2); the full-arity helper yields (8u64,9), pointer (5u8,6). Concrete counter() and counter.call() yield 1 and 3; full-arity borrowed forwarding yields 7; opaque full-arity counter yields 3 |
| default_prologue, refusal | Written owner construction logs 1, first omitted default logs 2 and refuses, supplied later owner cleanup logs 5: 125. No later default or body runs |
| default_prologue, success | Written owner 1; declaration-order defaults 2,3; body 4; owner cleanup 5: 12345. Result 16 |
| default_prologue, supplied | Written owner/after/checked effects follow source order 1,6,7, not parameter order. No default runs even with refuse=true; body and cleanup add 4,5: 16745. Result 24 still has Result's fixed return carrier |

Negative edits: omit scale inside echo_full, step inside counter_full, a pointer
argument, or hidden's step; each rejects under its complete abstract contract.
Specializing those helpers with the concrete declaration does not recover omission.
A runtime choice between distinct declarations cannot unify their defaults merely
because full signatures agree. Public lookup and receiver access still apply.
The counter default only reads receiver state before body entry; it leaves no child
loan that would prevent the promised exclusive invocation. The log is checked
interior storage behind shared inputs, not a retained exclusive input reservation.

These are source expectations, not checked/executed Vero or allocator evidence.
Interleaved invocation-local backing and invalid earlier-owned-input borrowing
retain distinct controls at the [global witness owner](../../../design-witnesses.md#default-preparation-callable-shapes-and-everyday-output).

## Factory and cache observations

If `cache_shapes()` is invoked successfully, its expected stdout is:

```text
drop: old threshold
installed producer
drop: new threshold
drop: actual row
drop: old threshold
installed opaque
drop: new threshold
drop: actual row
```

`factory_cache_shapes(SnapshotMaker { adjustment: 0 })` has the same output.
Its scalar/snapshot controls print nothing. The diagnostic lifecycle paths deliberately use print_or_exit; they do not turn
ordinary print into a fatal or fallible-destructor operation. Each policy runs four times: two
scalar installations and two affine installations. Producing a replacement alone
does not invoke the installation policy. The old five-invocation installer route
and its unused-minimum destructor are deliberately not preserved by the new API.
The old 20-threshold predicate ends inside install_with; the 40-threshold replacement
remains installed through the checkpoint, then ends before the producer and policy,
followed by the actual row. Thresholds are constructed at their installation steps,
not eagerly as caller arguments. Counter descriptors move into the entries rather
than borrowing callee-owned parameter storage; borrowed callable forwarding retains
the actual original frame and descriptor leases. Returning the old callback for
destruction by the caller would change the specified trace. This producer API is
intentionally not lossless reflection of the retired default-based installer.

The module is this directory, not each file. Imports are file-local. The existing
[document module](../../text-records/document/lib.vro) and
[decimal module](../decimal/lib.vro) remain the sole parser implementations; this
application does not copy them. The original [numeric controls](../README.md)
retain their distinct overflow, recovery, partial-write and cleanup obligations.

These sources specify expected behavior and refactors. They do not establish the
guarded checker, pack expansion, standard-output shutdown, allocation cost or native
execution of the new APIs. Qualification belongs to conformance, not this README.
