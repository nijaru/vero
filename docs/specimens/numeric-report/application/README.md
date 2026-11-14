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

- [load.vro](load.vro) preserves the actual failed document and summary failure.
- [summary.vro](summary.vro) parses in encounter order and commits count/sum only
  after both checks succeed; callback effects are not rolled back.
- [output.vro](output.vro) retains the computed Summary on recoverable writing or
  explicit flush failure. Retrying flush does not rerender the report.
- [calls.vro](calls.vro) extracts helpers, retains defaults through indirect calls,
  preserves owned text through shared printing, and uses Option propagation.
- [interfaces.vro](interfaces.vro) names transparent generic callable constraints.
  Its counter_shapes helper uses one target at scalar and affine record inputs,
  projecting omitted/supplied callback shapes and checking actual threshold cleanup.
  The ordinary report main does not invoke this additional design witness.
  [api.vro](api.vro) re-exports canonical identities rather than wrappers.
- [results.vro](results.vro) returns the exact default callback through a generic
  producer, stores it in Saved, and relates a replacement to a previous callback.
  Its explicit result-family indices promise uniform identity across receiver
  borrows; they are not capture permissions. A scalar default supports the extra
  public Copy bound; hidden_selector deliberately does not publish Copy. The affine
  minimum and comparison row each drop once, after their actual owners end.
  SnapshotMaker publishes precise opaque[T] identity and a guarded Copy promise;
  snapshot_results stores outputs across local maker scopes/configurations, snapshots
  a scalar adjustment, and retains an affine minimum independently of its maker. CopyMaker carries the conditional property
  through an unknown producer without restricting every input to Copy.
  default_results and snapshot_results are not invoked by the report main.
- [cache.vro](cache.vro) names an inline default through public parameter metadata
  even though its installer returns void. Input holes resolve from the omission
  equation, not from uses of the alias. Named and positional parameter projections
  preserve the same identity and public Copy facts. The comparison reuses the
  separate make_selector producer rather than making extraction mandatory.
  PolicyCache retains an installer and its callback through InstallCall[T,F]; T/F
  are outer arguments, not a promise that every F has a default. Calls infer F from
  each known provider's public omission equation. The affine driver uses the same
  generic helper for inline and produced defaults, preserving construction order
  and the trace below. The scalar helper requests Copy explicitly at its abstract
  boundary. No Copy bound on the installer or private-body inference is needed.
  Installer additionally introduces one unknown provider-dependent input/default
  family through the checked `omitted(keep) => F = type[T] ...` relationship.
  drive_installer names it at scalar and locally borrowed affine T while owning one
  stateful installer; an independently supplied callback remains arbitrary F.
  factory_cache_shapes compares unchanged functions, a stateful method and FromMaker
  with SnapshotMaker's opaque output. Both policies run five times without copying
  their captured mutable counter. A producer is useful in FromMaker, not compulsory
  for inline installation. Neither helper is invoked by the report main.
- [lending.vro](lending.vro) uses the public lending protocol through for.

If default_cache_shapes is invoked successfully, its expected stdout is:

```text
drop: old threshold
drop: unused minimum
installed inline
drop: new threshold
drop: actual row
drop: old threshold
drop: unused minimum
installed produced
drop: new threshold
drop: actual row
```

Both installers destroy the replaced callback inside their body, before ordinary
cleanup of the unused supplied minimum. Returning the old callback for the caller
to destroy would change that order. The replacement remains installed through its
checkpoint. PolicyCache destroys its callback before its installer. Drop counters
are read only after the generic helper and its relevant owners end;
metadata does not prove that a mut-Self method released an earlier dependency.

If factory_cache_shapes succeeds, each of its four routes prints the same five-line
pattern above, with checkpoints `installed generic inline`, `installed generic
produced`, `installed generic policy`, and `installed generic opaque`, respectively.
Its scalar/snapshot checks print nothing. The complete owned installer ends before
counter assertions; forwarding a borrowed descriptor does not certify release.
The exact/opaque routes may have different type identities, but both preserve the
published scalar Copy contract and affine ownership/cleanup behavior.

The module is this directory, not each file. Imports are file-local. The existing
[document module](../../text-records/document/lib.vro) and
[decimal module](../decimal/lib.vro) remain the sole parser implementations; this
application does not copy them. The original [numeric controls](../README.md)
retain their distinct overflow, recovery, partial-write and cleanup obligations.

These sources specify expected behavior and refactors. They do not establish the
guarded checker, pack expansion, standard-output shutdown, allocation cost or native
execution of the new APIs. Qualification belongs to conformance, not this README.
