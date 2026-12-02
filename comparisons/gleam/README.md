# Gleam records and streaming programs

This is a Gleam/BEAM implementation of the [shared CLI](../README.md#common-executable-boundary):
`records FILE`, `query FILE KEY`, `recover FILE`, and `pipeline CASE`. It runs its
own parser, selected-frame filter, bounded store, processor and buffered writer.
It does not call another comparison implementation.

## Build and check

From the repository root, with Gleam, Erlang/OTP, `erlc` and Python available:

```sh
comparisons/gleam/build.sh /tmp/vero-gleam
python3 comparisons/run.py --binary /tmp/vero-gleam --generated
comparisons/gleam/test.sh
gleam format --check comparisons/gleam/src comparisons/gleam/test
printf '\002\001\012\002\001\024' | /tmp/vero-gleam pipeline success
```

The executable is a shell launcher, **not a native executable**. Keep it together
with `/tmp/vero-gleam.beam/`, which contains this application's compiled BEAM
modules and the pinned Gleam standard library. The launcher requires `erl` and
uses two BEAM schedulers; this is not a benchmark configuration or an AOT route.
The build and focused checks use temporary project directories, leaving no build
artifacts in the source directory. `build.sh` requires an absolute destination;
choose a directory outside the sources. Missing tools and compilation failures
fail the command. Hex dependency downloads are needed if not already cached.

Qualified on 2026-10-16 UTC, macOS arm64 (Darwin 25.6.0): Gleam 1.19.2,
`gleam_stdlib` 1.0.3 (locked in `manifest.toml`), Erlang/OTP 29.1.2 / ERTS 17.1.1,
Python 3.15.0. The commands above pass all 45 shared cases, the focused checks and
format checking. The route is Gleam's default development Erlang compilation,
followed by the installed BEAM JIT. JavaScript, AOT, other OTP versions and other
platforms are not qualified here.

The full 45-case CLI rerun passed on 2026-12-02 on macOS arm64 with Gleam 1.19.2,
`gleam_stdlib` 1.0.3 and OTP 29.1.3. The separate
[interleaved report](../probes/policies/README.md#interleaved-batches-after-sum-refusal)
tests continuing immutable state after overflow.

## Resource model and costs

The pool owns one **logical** four-byte scratch resource. Each checkout creates a
real Erlang reference ticket and removes the free slot. Its opaque `Lease(a)`
retains the original `a`; `get` and `release` check the current ticket. A second
checkout while occupied fails. Generic `Store(a)` refusal contains the supplied
`a`, including its ticket and resource-cell identity, not a reconstructed lease.
The JSON identity observations compare those references, not boxed-term addresses.

Private, process-owned ETS cells provide shared state. Updating a cell installs a
new immutable binary; it does **not** mutate the bytes of the old BEAM binary.
Reads and writes incur ETS lookup/term-copy costs, and binaries, lists, closures
and state records are allocated and garbage-collected. This matches neither a
physically bounded four-byte native allocation nor static borrowing. A saved
`View` of the cell can observe a later checkout's bytes; a saved immutable binary
continues to contain its old bytes. The focused control keeps both alive.

Records retain their input binary and integer spans. Query slices may retain that
binary. `recover` returns the immutable owner without invalidating the index;
replacing byte 2 constructs another binary. This differs from consuming a native
owner and mutating it in place. The read loop requests at most 1 MiB plus one
sentinel byte and preserves byte-order diagnostics before delimiter/EOF errors.

Frame processing retains a cell view, not a hidden payload snapshot. The selected
row's ownership copy is the explicit `host.copy` call in `process_item`; retained
rows remain independent of scratch reuse. Observation serialization also reads
snapshots. Policy refusal is not native allocation failure: no recoverable BEAM
OOM or exact allocation bound is qualified.

## Libraries and callers

- `records` scans bytes with binary patterns and keeps an offset index.
- `pool`, `source` and `store` define opaque generic resources, a `Source(item)`
  function dictionary, and a selected-item-returning higher-order filter.
- `process` combines that generic source with a captured selection predicate,
  named accounting function, and a per-item helper. `use result.try` propagates
  typed errors **after** the caller has released the item.
- `output` separates accepted-byte progress from its typed result. Its drain
  reuses `write_all`, retains only the unaccepted suffix, and distinguishes old
  drain progress from acceptance of new input. Failed completion contains the
  actual live buffer; successful completion detaches its sink.
- `drivers` and `observations` serialize executed transitions. The completion
  fixture returns a real success lease; disposal releases that checkout, and
  `destroyed` observes the resulting return count. It is not a native allocation
  or finalizer count.

`src/beam_host.erl` is the disclosed FFI: ETS cell primitives, reference creation,
`binary:copy`, file/stdio access, arguments, exit and the CLI exception boundary.
All parser, source, store, writer and completion policy is Gleam. The stdout
logger is removed so a closed peer produces only `io error\n`, status 1, rather
than a second VM logger diagnostic. Successful stdio writes are synchronous I/O
requests, not buffered application output awaiting a later flush.

The focused checks protect ticket/cell identity and stale views with live storage,
earlier-success plus same-call-error progress, zero progress, zero new-input
acceptance on failed drain, and success/failure completion ownership. Body errors
never flush; completion failure disposes held success and leaves the buffer live
for retry. Cleanup of arbitrary external values still requires the supplied
callback. `with_lease` handles returned results, not exceptions; a crashed process
reclaims its private ETS tables, not arbitrary external resources. Logical pool
closure is not ETS-table destruction; remaining cells live until process exit.

## Implications for Vero comparisons

The generic returning filter and extracted processor helper compose here because
Gleam does not tie the returned item's lifetime to the source. The ticket checks
and explicit release order carry that obligation instead. This is useful caller
behavior to compare, not evidence that static lending has been implemented.

`use result.try` is concise inside the item helper, but the outer processor must
save its result, release the item, and only then propagate failure. Completion
needs a separate disposer for resource-bearing success. Those concrete boundaries
are worth preserving in Vero's helper and cleanup UX; passing these programs does
not execute Vero, prove lifetime safety, or establish a performance advantage.
