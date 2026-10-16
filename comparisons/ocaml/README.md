# OCaml records and streaming comparison

Native OCaml, standard library only. The executable implements the shared
[comparison boundary](../README.md) with a retained-input records index and a
reusable-buffer pipeline. It reads framed scenario input from stdin; observations
come from the source, store, accounting callbacks, pool and writers.

## Build and check

From the repository root, with OCaml 5.5.1 and the shared comparison runner present:

```sh
build_dir=$(mktemp -d /tmp/vero-ocaml.XXXXXX)
sh comparisons/ocaml/build.sh "$build_dir/program"
python3 comparisons/run.py --binary "$build_dir/program" --generated
sh comparisons/ocaml/build.sh "$build_dir/focused-tests" tests
"$build_dir/focused-tests"
```

Set `OCAMLOPT=/opt/homebrew/bin/ocamlopt` if needed. No opam, dune, packages or
installation step is used. `build.sh` requires an absolute executable path outside
this source tree. All `.cmi`, `.cmx`, `.o` files and executables go in that path's
single parent directory. The CLI ignores SIGPIPE to report a closed output reader as
an I/O failure instead of signal termination. Builds enable broad warnings as errors,
excluding fragile
matches, type-directed name-disambiguation warnings and missing-interface warnings.

```sh
printf 'a=old\n' > "$build_dir/records.txt"
"$build_dir/program" records "$build_dir/records.txt"
"$build_dir/program" query "$build_dir/records.txt" a
"$build_dir/program" recover "$build_dir/records.txt"
printf '\002\001\012\002\000\003\002\001\024' | "$build_dir/program" pipeline success
```

The shared corpus has 37 fixed cases and eight generated cases. The focused suite
adds pool identity/detachment checks, abstract selected-item return and exception
cleanup, a functional fold, safe stale-view controls, combined writer-progress
faults, and successful held-value ownership. The corpus separately checks failed
completion destruction and retry of the retained failed buffer.

## Implementation and limits

- `Records` stores offsets into the original input, validates bytes in encounter
  order, and returns the first matching key. File reads stop after at most 1 MiB
  plus one sentinel byte. `into_bytes` invalidates the index and returns the same
  input descriptor; recovery mutates and reparses it without an input clone.
- `Pool` lends one resource. `Source.Framed` reads into the same four-byte scratch
  buffer. The `Pipeline.Make` functor checks only `Source.S`: `next_selected`
  releases rejects and returns the actual opaque selected item. `fold_selected`
  scopes its consumer with `Fun.protect`, including exception cleanup. Named
  accounting and threshold-factory callbacks use the same generic processing path.
- Processing keeps the decoded payload view live through both accounting calls
  and the extracted checksum helper. `Store.own` deliberately copies a selected
  payload into owned row storage. It does not clone frames to bypass view lifetimes.
  Generic insertion preserves the actual refused value, including lease identity.
  Policy refusal is not native allocation refusal or an injected OOM test.
- Drivers use an eight-row store, eight-byte memory sink and two-byte output
  buffer. Trace counters, sums, checksum, rows and output are derived from execution,
  including empty/rejected streams, intermediate drains and sums above 255. The
  success trace includes two later sentinel leases and reads backing byte 99 only
  after pool disposal. Retry snapshots are taken before the live failed buffer is
  retried; already accepted output is never replayed or rolled back.

OCaml has no static borrowed lifetimes or affine consumption here. Abstract module
interfaces hide lease state, and runtime checks reject use of a released lease or
consumed index, but cannot invalidate an already returned `Slice.t` or `bytes` alias.
A caller can retain a view, release its frame and observe later scratch contents.
The focused control does exactly that with all backing kept alive; it never probes
dangling memory. Mutating aliases and escaping callbacks are also not rejected by
a lifetime checker. Single-resource checkout is a runtime discipline, not a proof
that no old view exists.

GC keeps retained backing reachable and reclaims descriptors, records, lists and
closures; those heap costs are not measured here. Explicit scopes/releases, not GC
finalizers, return leases. `with_buffer ~destroy` requires an explicit held-success
destruction callback: failure calls it before returning the failed output; success
transfers the value and leaves its eventual destruction to the caller. The writer
record is a borrowed/shared callback context, not an owned sink: discarding a buffer
does not close an underlying resource. The caller must scope such a resource; the
memory fixture does not qualify generic owned-sink destruction or a file adapter.
Neither the success value nor the returned writer is statically single-use. These are behavioral controls,
not equivalent static guarantees, allocator qualification, benchmarks or evidence
of language superiority from implementation time.
