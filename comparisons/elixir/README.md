# Elixir records and streaming programs

This implementation runs the [shared CLI](../README.md#common-executable-boundary)
entirely in Elixir/BEAM: `records FILE`, `query FILE KEY`, `recover FILE`, and
`pipeline CASE`. It has its own parser, source, resource pool, store, processor and
buffered writer. No application logic is delegated to another comparison language.

## Build and check

From the repository root:

```sh
comparisons/elixir/build.sh /tmp/vero-elixir
python3 comparisons/run.py --binary /tmp/vero-elixir --generated
elixir --erl '+S 2:2' -pa /tmp/vero-elixir.beam comparisons/elixir/test/comparison_test.exs
mix format --check-formatted comparisons/elixir/lib/*.ex comparisons/elixir/test/*.exs
printf '\002\001\012\002\001\024' | /tmp/vero-elixir pipeline success
```

The build requires `elixir` and `elixirc`. Formatting additionally uses `mix`;
there are no Hex/package dependencies or Mix project. Compilation uses a temporary
output directory and installs the compiled modules beside the destination as
`/tmp/vero-elixir.beam/`. Keep this directory with the launcher. Choose an absolute
destination outside the sources. Missing tools and compilation errors fail the
build; there is no fallback implementation.

This is a runtime launcher, **not a native executable**. It starts the installed
Elixir/BEAM runtime with two schedulers. Qualified on 2026-10-16 UTC, macOS arm64
(Darwin 25.6.0): Elixir 1.20.4 compiled for OTP 29, Erlang/OTP 29.1.2 / ERTS 17.1.1,
Python 3.15.0. All 45 shared cases, five focused ExUnit tests, warning-as-error
compilation and format checking pass with the commands above. JSON uses OTP's
`:json` module. The route is `elixirc` BEAM compilation and the installed BEAM JIT;
other platforms, AOT and deployment releases are not qualified.

The full 45-case CLI rerun passed on 2026-12-02 on macOS arm64 with Elixir 1.20.5
and OTP 29.1.3. The separate
[interleaved report](../probes/policies/README.md#interleaved-batches-after-sum-refusal)
tests returning the new plan on the halt branch.

## Resource model and costs

The pool has a single logical resource slot, backed by a private ETS cell whose
value is a four-byte binary. A checkout removes that slot and creates a real
reference ticket. Lease access and release match that ticket against the pool's
current state; occupied/closed checkout fails, and stale access or duplicate
release raises. This is a single-process protocol, not a borrow checker or a
concurrent pool.

The bounded store accepts arbitrary terms. Refusal returns the supplied term,
including the original lease's cell and ticket. `refused_identity` compares those
identities with strict term equality, not a native pointer address. The reuse
observation compares the actual resource-cell IDs on successive checkouts.

ETS lookups and updates copy terms; binary replacement constructs a new immutable
value. Lists, maps, closures, small binaries and state updates incur BEAM/GC costs.
A cell view can read a subsequent checkout's bytes while a previously obtained
binary still contains its old bytes. The focused stale-view control keeps all of
this storage alive. Neither physical bounded four-byte native storage nor static
view invalidation is matched. Logical pool closure drops the free slot, not the
ETS table; process exit reclaims the private tables.

Records keep the input binary and integer spans. Lookup uses the first matching
span. Recovery returns that same immutable input owner, without consuming the
index; byte replacement creates another binary. Old indexes and sub-binaries can
remain usable, unlike consuming native owner recovery. The file reader requests
at most 1 MiB plus one sentinel byte, and byte scanning preserves invalid-byte
precedence and exact offsets before EOF/delimiter diagnostics.

Selected rows explicitly copy their payload with `:binary.copy` in the processor.
The source otherwise passes a cell view, not a concealed per-frame snapshot. JSON
observations read executed state. Store capacity refusal is policy, not native
allocation failure; these checks do not qualify recoverable BEAM OOM or a native
allocation bound.

## Libraries and callers

`Records` uses recursive binary patterns and an offset index. `Source` uses a
frame struct and a higher-order filter that returns the original selected frame;
rejected or malformed frames release their leases before retry. `Process` captures
a selection predicate and passes the named `account/3` function through its loop
and item helper. The helper's `try/after` releases the frame on both tagged errors
and exceptions, while `with` sequences decoding, store insertion and writing.
Elixir errors are tagged runtime terms, not Gleam-style statically checked unions.

`Output.write_all` accepts a write function or adapts a tagged resource writer.
Its `{accepted, result}` protocol permits short success and same-call error
acceptance. The buffered drain reuses that loop, removes only the accepted prefix,
and reports old drain progress separately from acceptance of new input. A failed
completion retains the same live buffer in its error; a successful completion
makes that buffer unusable and transfers the sink.

`Output.with_buffer` discards pending bytes without flushing on body failure. On
completion failure it disposes the body's success before returning the live buffer.
The completion fixture's success is a real checkout lease; `destroyed` observes
its release count, not a GC finalizer or native allocation count. Generic cleanup
is explicit through a callback; this does not establish owned external-sink
destruction or file durability.

ExUnit covers ticket identity/reuse, stale views and stale-ticket rejection with
all storage alive, combined earlier-success/same-call-error progress, zero
progress, failed drains accepting zero new input, and success/failure resource
transfer at completion. These expose lifecycle risks that final JSON alone could
miss. The CLI removes the default stdout logger so a closed peer produces only
`io error\n`, status 1, rather than a second VM logger message. Stdio writes use
synchronous BEAM I/O requests; no application-level output is left buffered.

## Implications for Vero comparisons

The extracted item helper needs only `try/after` to keep cleanup around nested
`with` expressions. Returning a selected frame is straightforward because the
runtime cell/ticket protocol carries the reuse obligation; it supplies no static
relationship between a returned frame and its source. Vero comparisons should
keep those caller operations separate from the stronger static guarantees.

Completion still has two different failure obligations in a GC language: body
failure must not flush partial work, while completion failure must dispose an
already-produced resource-bearing success and preserve retry state. Explicit
callbacks make that distinction visible without pretending GC is deterministic
resource cleanup. None of these results executes Vero, proves lifetime safety,
or establishes a performance or authoring advantage.
