# Cross-language program comparisons

These executable controls compare two applications, not literal translations or a
ranking of language names. The [records guide](../examples/README.md) owns the input
grammar, first-match lookup and retained-input contract. The [streaming specimen](../docs/specimens/streaming-pipeline/README.md)
owns the borrowed-buffer, refusal and completion scenarios. Its Vero source remains
design-only. Passing another language's implementation is not Vero execution or a
proof of static lifetime safety. [Contract review](contracts.md) reads the same corpus
against the accepted Vero contracts and records what it cannot falsify.

## Run the comparisons

Install Python 3.12+ (or uv) and the tools listed in each selected project's README.
Each `build.sh` produces a program in the runner's temporary directory: a native
executable or an explicitly documented runtime launcher. Missing tools and failed
builds fail the run rather than silently skipping a language. Focused kernels under
[probes](probes/README.md) have separate commands and are not full CLI passes.

```sh
uv run comparisons/run.py
uv run comparisons/run.py --generated
uv run comparisons/run.py --language rust --language ocaml --generated
uv run comparisons/run.py --language mojo --language swift --generated
uv run comparisons/run.py --language gleam --language elixir --generated
ROC=/absolute/path/to/new-roc uv run comparisons/run.py --generated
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
| [C++23](cpp/README.md) | Move-only RAII and typed refusal/completion; shared backing and generation-checked views, not static borrowing |
| [Swift](swift/README.md) | Noncopyable generic resources with ARC/COW-backed storage; runtime view invalidation and explicit lifetime observations |
| [Mojo](mojo/README.md) | Origins, nominal traits and movable resources; runtime pool exclusion; owned-capture optimization failure recorded separately |
| [Haskell](haskell/README.md) | Typeclasses, returning filters and scoped IO cleanup; GC-retained mutable views, not linear lifetimes |
| [Odin](odin/README.md) | Polymorphic procedures, allocator/context and defer; manual ownership and callback-state lifetimes |
| [Gleam](gleam/README.md) | Typed functional modules on BEAM; logical ETS-cell resources, explicit cleanup and copying |
| [Elixir](elixir/README.md) | BEAM dataflow, tagged errors and try/after scopes; logical resources rather than native borrowed storage |
| [Koka](koka/README.md) | Effect-polymorphic callbacks and scoped cleanup; reference-cell heaps and RC, not affine leases |
| [Pony](pony/README.md) | Capability-restricted references with actor-local aliases, tracing GC and runtime lease guards |
| [Roc](roc/README.md) | Explicit functional state and persistent snapshots; native speed/dev routes, not exclusive mutable borrowing |
| [ATS](ats/README.md) | Linear allocations and generic unknown-owned refusal/completion; explicit frame return, not a borrowed-source family |
| [Bend 2](probes/bend/README.md) | Probe only: affine `Type` values, reusable `Data`, no reference type, node freed by the match that opens it, and explicit kind-quantity generics. Shared selection outcomes and an actual-owner refusal/retry; no borrowed view, destructor or full CLI. |

[Lean's focused kernel](probes/lean/README.md) adds a reusable-value/RC comparison:
selection with a typeclass, actual-cell refusal/retry, accepted alias reuse and
persistent array snapshots. It is native-qualified separately, not a full CLI port.

The Vero counterparts are the current [records project](../examples/README.md) and
intended [streaming project](../docs/specimens/streaming-pipeline/README.md). The latter
is not executable on the current compiler. This is not a literal rewrite of one
source layout: module boundaries, callback representation and cleanup differ.
Drivers/JSON serialization are observation adapters, not evidence that one language
needs more application boilerplate. Owned-sink destruction, borrowing a sink context,
and explicit disposal callbacks are distinct APIs; the memory cases do not establish
an equivalent generic file-adapter or native-release contract.

[Jai's public Campfire source](jai/README.md) permits a pinned source-level review
of arenas, transaction cleanup, reflection and foreign boundaries. The closed-beta
compiler still limits independent rebuilding; a published image is a separate,
unrun prebuilt-binary route. This is not a CLI port or an independent benchmark.

The complete CLI projects pass the 37 fixed plus eight generated observations on
macOS arm64. Per-project pages own exact versions, optimization modes, runtime routes,
focused checks and remaining failures. Gleam/Elixir are BEAM launchers, not native
executables. Focused kernels qualify only their narrower source/routes. Other
platforms and Vero's full intended pipeline are not qualified by this corpus.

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

## Findings

Current corpus-level conclusions. Per-project pages own versions, commands, focused
controls and remaining failures; [contract review](contracts.md) maps the same
implementations to accepted Vero contracts. Repeated-check counts belong to those
pages, not here.

- **Affine reuse without borrowing is viable.** Bend 2, Granule and Linear Haskell
  execute shared selection/refusal kernels with single-owner values and no reference
  type. In those models inspection consumes or rebuilds the value, so retained
  views, lease invalidation, in-place recovery and borrowed Drop are absent by
  construction; Bend 2's explicit kind quantities and helper defs for local matches
  are the observable cost of no traits or inference in that kernel. ATS instead
  retains borrowing helpers and same-allocation recovery, and Valen's owned kernel
  leaves borrowed routes unqualified; both differ from Vero's contract without being
  reference-free.
- **Static view invalidation is a separate axis.** C++/Swift generation checks,
  Mojo origins and Hylo scoped projections preserve or reject views by different
  mechanisms. Noncopyable ownership plus runtime generation does not yield Vero's
  static backing guarantee, and Vero's loans do not supply their runtime reuse or
  reclaim-on-drop policies.
- **Storage reclamation and resource completion differ.** OCaml, Haskell, Go,
  Gleam, Elixir, Pony, Roc and Koka localize cleanup through scopes, defer, try/after
  or effects; those APIs supply contracts beyond storage reclamation. Lean's RC
  closes file handles when the last reference disappears, including escaped
  references, rather than promising Vero's lexical Drop order. Immutable storage
  (Gleam, Elixir, Roc) returns replacements instead of recovering an owner in place;
  Swift COW permits escaping slices and can move mutation cost later.
- **Refused-owner return is cheap and model-independent.** Every CLI port and the
  executed Bend/Granule/Linear Haskell kernels return the actual supplied value or
  handle, including GC languages and Bend's kind-generic result. Hylo's generic
  carrier is checked but not executed. In by-value models that return is a copy, so
  identity is observable for pointer-shaped resources but exclusivity is not
  implied.
- **Helper extraction and callbacks do not require copying.** Go method values,
  Swift method references, Haskell typeclasses, Mojo traits and Koka effects all
  process items through extracted helpers. A scoped consumer is a legitimate library
  policy, not the only form that keeps view safety. Rust's `f(parent)` is the only
  competing terser spelling, and it gives up the direct-call reservation rule.
- **Progress belongs in ordinary data.** Go's `(n, err)`, Zig tagged progress,
  Odin records, Rust error-prefix accumulation and Roc threaded state independently
  preserve accepted prefixes. The corpus supports reusing `write_all`-style drains
  rather than introducing a language transaction effect.
- **Direct explicit `&mut` argument reservation has no external equivalent.** Rust
  rejects the free-call case Vero accepts; Vero's bounded reservation route has
  native coverage in [conformance](../docs/conformance.md#coverage-and-evidence-navigation),
  while broader callable and piped combinations remain open. The corpus supplies no
  external confirmation of the rule.
- **Concrete ports expose real adapter defects.** Shared regressions found a
  delimiter-first Rust parser bug and Go/OCaml SIGPIPE-policy mismatches. Those were
  fixes in the ports, not evidence about the corresponding languages.

The corpus is not an authoring study or performance comparison. No human/agent
superiority, Vero execution of the pipeline, general soundness, native OOM behavior,
or external completion/durability qualification follows from these results.

[Rosetta Code](https://rosettacode.org/wiki/Rosetta_Code:About) can supply follow-up
task ideas and alternative idioms, not a substitute for module/resource composition.
No submitted Rosetta solution code is vendored: its [default GFDL terms](https://rosettacode.org/wiki/Rosetta_Code:Copyrights)
require separate attention before reuse. The programs here are fresh implementations
of this repository's published contracts.
