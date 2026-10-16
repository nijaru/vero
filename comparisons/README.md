# Cross-language program comparisons

These executable controls compare two applications, not literal translations or a
ranking of language names. The [records guide](../examples/README.md) owns the input
grammar, first-match lookup and retained-input contract. The [streaming specimen](../docs/specimens/streaming-pipeline/README.md)
owns the borrowed-buffer, refusal and completion scenarios. Its Vero source remains
design-only. Passing another language's implementation is not Vero execution or a
proof of static lifetime safety.

## Run the comparisons

Install `rustc`, `ocamlopt`, `go`, `zig`, and Python 3.12+ (or uv). Each language's
`build.sh` builds a native executable into the runner's temporary directory; missing
tools or failed builds fail the run rather than silently skipping a language.

```sh
uv run comparisons/run.py
uv run comparisons/run.py --generated
uv run comparisons/run.py --language rust --language ocaml --generated
uv run -m unittest discover -s comparisons -p 'test_*.py'
```

The first command runs 37 fixed cases per language. `--generated` adds eight framed
inputs covering empty/all-rejected streams, intermediate drains, changed selection,
and values whose accumulated sum exceeds U8. `--binary /absolute/program` checks an
existing build; `--case ID` narrows a debugging run, and `--list` lists cases without
building. These are behavioral checks, not build-speed or runtime benchmarks.

## Common executable boundary

Each implementation accepts these commands:

- `records FILE`: print the record count, then each key, each followed by LF.
- `query FILE KEY`: print the first matching value plus LF; missing returns status 3.
- `recover FILE`: inspect key `a`, print its value, end the view, recover the original
  input owner, replace byte 2 with `n`, reparse and print the value again. This mode's
  fixture is `a=old\n`; no input-buffer clone is required by the operation.
- `pipeline CASE`: read framed bytes from stdin and run the named driver. Print one
  JSON object containing observed state, not a hardcoded pass/fail result.

Records input is read with a 1 MiB bound plus at most one sentinel byte. Malformed
input returns status 2 and the guide's lowercase reason with byte offset on stderr.
The comparison CLI normalizes oversized input to `too large\n` and other host I/O
failures to `io error\n`, status 1. It places parse diagnostics on stderr; the current
Vero examples place them on stdout. These adapter choices do not redefine Vero's
message streams or IoError variant reporting. Successful output must be flushed.

[cases.json](cases.json) owns independent input/output observations. Inputs are UTF-8
`text`, hexadecimal `hex`, or `prefix` + `repeat` repeated `count` times + `suffix`.
The runner creates `{input}` and substitutes a nonexistent path for `{missing}`.
Text observations compare stdout/stderr bytes and exit status; pipeline observations
compare decoded JSON objects, not key order or whitespace. Unexpected fields fail.
`closed_stdout` directs output to a socket whose reader has already closed, checking
actual output-error handling rather than only a simulated writer.

The pipeline uses a four-byte reusable scratch buffer, length-prefixed input, a
bounded generic store, explicit owned row payload copying, a two-byte output buffer,
and a short-writing memory sink. Implement the real pool/source/store/writer logic,
including exact retained suffix after partial acceptance and flush retry with no
pending bytes. `threshold` changes selection to 20; TooLong/Truncated exercise the
specimen's read-error mutations. The remaining drivers follow the specimen.

The success trace's checkout/return counts include two post-processing checkouts;
the last backing-byte observation occurs after the pool no longer retains it.
`refused_identity` compares the actual rejected lease/resource, not a reconstructed
placeholder. Serialized observations may snapshot data; application processing must
not silently clone frame payloads to avoid borrowing or resource-lifetime questions.
Native allocation refusal is not injected: policy refusal is a separate branch.

## Read the implementations

| Project | Organization and important difference |
|---|---|
| [Rust](rust/README.md) | Separate library modules; static borrowing and Drop; stable processing stays inline, with selected-item return checked separately |
| [OCaml](ocaml/README.md) | Module signatures, a source functor, result binding and a scoped fold; GC plus explicit resource release/destruction |
| [Go](go/README.md) | One small package split by responsibility; interfaces/generics, method values and per-item defer; no static view invalidation |
| [Zig](zig/README.md) | Separate modules with structural specialization, explicit cleanup and allocator handling; leases/slices require caller discipline |

The Vero counterparts are the current [records project](../examples/README.md) and
intended [streaming project](../docs/specimens/streaming-pipeline/README.md). The latter
is not executable on the current compiler. This is not a four-language rewrite of
one source layout: module boundaries, callback representation and cleanup differ.
Drivers/JSON serialization are observation adapters, not evidence that one language
needs more application boilerplate. Go and OCaml borrow/share their writer context;
Rust owns W through Drop and Zig explicitly deinitializes W. The memory cases do not
establish equivalent generic owned-sink destruction or file-adapter behavior.

Verified 2026-10-16 UTC on macOS arm64: Rust 1.99.1, OCaml 5.5.1, Go 1.27.2,
Zig 0.17.0, Python 3.15.0. The 37 fixed plus eight generated cases pass for each
native implementation. Per-language pages give profile, focused-control and
experimental-route details. Other platforms and Vero's full intended pipeline are
not qualified by this corpus.

## What is and is not matched

Compare observable application behavior separately from interface guarantees:

- A generic selected-item-returning filter is a separate obligation from inline or
  callback-based processing. Count-only filtering does not qualify it.
- Scoped callbacks, explicit release, dynamic checks, copying and GC retention can
  be legitimate idiomatic alternatives. Disclose their changed guarantees/costs;
  do not silently substitute them for the same static or bounded-resource contract.
- Never execute dangling-pointer probes. A live backing array may demonstrate a
  stale view observing later contents without manufacturing memory unsafety.
- Preserve actual refused owners, partial progress and live failed completion state.
  Do not reconstruct errors, restart accepted prefixes or pretend cleanup is flush.
- No wall-clock, allocation or authoring-superiority claim follows from these traces.

Authoring comparisons must examine complete implementations plus equivalent helper,
generic-wrapper, named-accounting, retained-item and failure-progress mutations.
Choose new language features only for a concrete improvement across those uses.

## Findings from this round

- Capturing a ready exclusive receiver into the consuming completion callback lets
  Rust and the intended Vero program borrow narrow fields inside it. Their concrete
  Processor needs no Work record or split factory. Vero's separate opaque Parts
  witness still matters; this simplification does not remove that obligation or
  qualify the design-only program.
- Stable Rust accepts the inline generic processor but rejects the returning opaque
  item filter at the retry edge. The opt-in experimental checker accepts that exact
  filter and rejects conflicting live-frame reuse. Go, OCaml and Zig return selected
  items but do not supply the same static lifetime guarantee. These are distinct
  outcomes, not a single pass/fail language ranking.
- Functional result binding and a scoped fold organize OCaml's processing without
  requiring a new language-wide effect mechanism. Explicit success destruction is
  still needed where GC cannot supply deterministic resource cleanup.
- Real stale-view controls keep all storage alive and show later mutation through an
  old view. This is a protocol difference, not a manufactured dangling-pointer test.
- Nominal protocol intent matters: Go's short-success writer uses WriteSome so it
  cannot accidentally satisfy the stricter standard io.Writer contract. Count plus
  error is nevertheless a useful ordinary representation of partial progress.
- A Rust prototype replacing the low-level write Result with an `{accepted, error}`
  record preserved the cases and simplified accumulation. It did not improve the
  whole API enough to replace Vero's Result: direct `?` propagation was lost, and a
  caller could read only the count without inspecting the error even with must-use.
  The Vero and Zig buffer drains instead reuse write_all, removing duplicated
  progress/error policy without changing representation. Neither form proves a
  writer implementation obeys its progress contract; the Vero source remains
  design-only.
- Independent checks found a delimiter-first diagnostic bug in the initial Rust
  parser and SIGPIPE-policy mismatches in the Go/OCaml CLI adapters. Shared
  regressions cover them. These were implementation/policy fixes, not evidence that
  the corresponding languages are intrinsically worse.

The corpus is not an authoring study or performance comparison. No human/agent
superiority, Vero execution of the pipeline, general soundness, native OOM behavior,
or external completion/durability qualification follows from these results.

[Rosetta Code](https://rosettacode.org/wiki/Rosetta_Code:About) can supply follow-up
task ideas and alternative idioms, not a substitute for module/resource composition.
No submitted Rosetta solution code is vendored: its [default GFDL terms](https://rosettacode.org/wiki/Rosetta_Code:Copyrights)
require separate attention before reuse. The programs here are fresh implementations
of this repository's published contracts.
