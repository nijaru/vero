# Haskell comparison

A native GHC program with a retained mutable-array record index, a single-slot
resource pool, a returning selected-item filter, a polymorphic store and an
explicitly completed buffered writer.

```sh
comparisons/haskell/build.sh /tmp/vero-haskell
python3 comparisons/run.py --binary /tmp/vero-haskell --generated
comparisons/haskell/test.sh
printf 'a=old\n' >/tmp/haskell-records.txt
/tmp/vero-haskell recover /tmp/haskell-records.txt
```

`GHC=/absolute/ghc` selects the compiler for both scripts. Missing GHC fails;
there is no interpreted or other-language fallback. Builds use `-O2 -Wall`,
put intermediate files in a temporary directory and remove them. The executable
must be outside this source directory. Only GHC-bundled `base`, `array`,
`bytestring` and `unix` are used; this POSIX adapter ignores SIGPIPE and checks
stdout writes and final flush. No Hackage installation is needed.

Verified 2026-10-16 UTC on macOS arm64 with GHC 9.14.1 and Python 3.15.0:
the commands above passed 45/45 shared cases and the focused controls. The latter
exercise real scratch identity/reuse and stale views with all storage alive,
combined short-success/error progress, zero progress, failed old-buffer drains
accepting no new input, body failure without flush, and held-success cleanup and
transfer across completion. Other GHC versions and platforms were not tested.

## Representation and guarantees

`Records` indexes one `IOUArray` using offsets. File reads stop after 1 MiB plus
one sentinel, but first use a strict ByteString as staging storage and then copy
into the mutable array. Recovery returns that same array, not an input clone.
Views are ordinary GC-retained aliases: Haskell does not invalidate an old index
or view when recovery occurs. The CLI stops using the old view first; the focused
control intentionally retains one and sees the mutation.

`Source` owns the pool's available slot and live-lease state in IORefs. `bracket`,
`finally` and `onException` provide deterministic cleanup on the synchronous
single-threaded route. The protocol is not thread-safe or an affine type system;
an escaped raw `View` can observe later scratch contents after release. A selected
frame is returned unchanged from the higher-order generic filter. Rejected items
are released before retry. Policy refusal returns the actual generic value; the
lease-refusal driver compares the live IORef identity, not just equal contents.

`Pipeline` explicitly copies a selected row's payload into a list before storing
it. Strict stats and checksum accumulators force work within each item scope.
The persistent list store and GC allocate metadata and payload cells; they do not
match bounded native allocation. Store capacity is application policy, not a
recoverable native OOM experiment. Observation serialization may allocate copies.

`Output` keeps two mutable pending bytes and compacts the unaccepted suffix after
every drain. Failed completion carries the original live buffer, including after
a downstream flush error with no pending bytes. The generic completion combinator
disposes a body-success resource if completion fails, transfers it if completion
succeeds, and discards pending bytes without flushing on body failure. It is an
explicit protocol, not automatic finalization of arbitrary values. Tests cover
synchronous errors, not asynchronous-exception masking or concurrent use.

## Comparison observations

A typeclass for decoded/releasable messages and a parameterized `Source a` suffice
for returning a selected item through a generic forwarding helper. This is useful
composition, but does not encode that a later source call invalidates an earlier
view. Vero's proposed static lifetime boundary is a separate obligation.

Named accounting functions close over IORefs without exposing processor fields to
the generic loop. Exception cleanup naturally scopes the per-item helper; generic
successful-value disposal still needs an explicit callback because GC alone does
not express resource completion. These are whole-library/caller trade-offs, not
proof of Vero execution, soundness, performance, authoring advantage or native OOM
handling.
