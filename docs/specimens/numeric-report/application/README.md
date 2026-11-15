# Everyday report application

**Accepted-design source, not runnable or compiler-qualified.** This is the readable
application route within the numeric-report specimen, not another language contract.
[Core](../../../core-design.md) owns its syntax and semantics;
[current support](../../../language.md#accepted-core-work-not-yet-implemented)
owns implementation gaps.

[main.vro](main.vro) reads [records.txt](records.txt), keeps values at least 10,
and prints exactly `count: 2\nsum: 42\n` on successful output. Runtime paths use
the process working directory; this fixture assumes that directory is this one.
No current compiler invocation is claimed.

- [load.vro](load.vro) explicitly borrows the document for summarization, retaining
  the actual owner for a summary failure. Input, record and summary errors remain
  ordinary Result payloads.
- [summary.vro](summary.vro) parses in encounter order and commits count/sum only
  after both checks succeed; callback effects are not rolled back. `summarize` is
  the ordinary all-rows operation; `summarize_with` takes a full-arity policy.
- [output.vro](output.vro) retains the computed Summary on recoverable writing or
  explicit flush failure. Retrying flush does not rerender the report.
- [calls.vro](calls.vro) extracts helpers, passes policies explicitly through function
  values, reuses managed Text through ordinary Copy acquisition, and uses Option
  propagation. Concrete greeting defaults belong to declaration calls, not the
  generic callable interface. [api.vro](api.vro) re-exports canonical identities.
- [interfaces.vro](interfaces.vro) names full-arity generic callable constraints.
  `counter_shapes` uses the same counter at scalar and affine record inputs.
  `count_ranked` constructs an owned threshold predicate; `count_ranked_with` accepts
  a supplied one. An empty traversal still destroys the acquired threshold.
  The supplied route has no minimum argument: its construction and destruction do
  not happen. After that route, minimum_drops remains two, not three. Affine row
  counters are read only after their actual owners end.
- [results.vro](results.vro) names a producer's exact output family, stores it in
  Saved, and relates two producers or a replacement through public type equality.
  Fixed-T helpers need only MakeCall[T]; a u64-only producer need not implement a
  universal factory. DefaultMaker's type[T] witness promises uniform result identity
  across other invocation origins; it is not a capture permission.
  `make_selector` and SnapshotMaker explicitly publish guarded Copy on their opaque
  results; hidden_selector deliberately does not. CopyPreservingMaker promises Copy
  of eligible results, not Copy of the producer. SnapshotMaker's adjustment is an
  owned snapshot, and its callbacks survive the local maker while an affine
  threshold retains its own real counter loan. `producer_results` and
  `snapshot_results` are additional controls, not called by report main.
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
- [lending.vro](lending.vro) uses the public lending protocol through for.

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
Its scalar/snapshot controls print nothing. Each policy runs four times: two
scalar installations and two affine installations. Producing a replacement alone
does not invoke the installation policy. The old five-invocation installer route
and its unused-minimum destructor are deliberately not preserved by the new API.
The replacement remains installed through the checkpoint, then ends before the
producer and policy. Returning the old callback for destruction by the caller
would change the specified trace.

The module is this directory, not each file. Imports are file-local. The existing
[document module](../../text-records/document/lib.vro) and
[decimal module](../decimal/lib.vro) remain the sole parser implementations; this
application does not copy them. The original [numeric controls](../README.md)
retain their distinct overflow, recovery, partial-write and cleanup obligations.

These sources specify expected behavior and refactors. They do not establish the
guarded checker, pack expansion, standard-output shutdown, allocation cost or native
execution of the new APIs. Qualification belongs to conformance, not this README.
