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

A separate writer-transition check requires the `z3` executable on PATH, but no
Python solver package:

```sh
python3 -B comparisons/check_writer_progress.py
```

Its [scope and native schedule controls](contracts.md#writer-progress-invariants-and-native-schedules)
are separate from the CLI corpus. It checks an idealized model, not compiled Vero.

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

## Compare by workload

Start with a whole caller and an edit that could change its behavior. Pull the
best matching upstream example or released library source first. Link its exact
tag or revision when available; don't vendor it just to fill a table. Write a
local port where it answers a question the upstream source cannot, such as
whether a retry preserves the actual continuing state. Keep the same observable
tests, not the same source layout. Record different guarantees and costs, and
don't force a borrowed-storage program into a language with no such model.

| Workload and change | Current Vero | Intended source and comparison |
|---|---|---|
| Records lookup → reuse the input after ending a view | [Records CLI](../examples/README.md), with its own output convention | [Shared CLI](#common-executable-boundary) and [all full ports](#read-the-implementations); compare actual owner recovery separately from immutable binary retention |
| Sorted job lookup → keep all matches, then reuse the query | [Job queue](../examples/job-queue/README.md#keep-all-matches-without-keeping-the-query) returns a borrowed equal range, not a filtering iterator | [Generic projected-key specimen and Rust controls](../docs/specimens/stdlib/README.md#sort-and-search-by-a-borrowed-key) separate the lifetime of the query from the actual matched storage |
| Records selection → return a lazy preview, then reuse the query | [Parsed rows](../docs/specimens/text-records/README.md#document-reload-and-retained-copies) qualify retained views after cursor cleanup, not lazy filtering | [Vero preview, Rust and Go controls](contracts.md#lazy-selection-and-retained-rows); separate the key the adapter captures from the backing each row retains |
| Buffered stream → short write, then retry flush without resending | [Report delivery test](../examples/text-records/README.md#retry-only-the-unsent-suffix) retries acceptance and the drain separately on an in-memory writer; not the full stream or host-file completion | [Vero pipeline](../docs/specimens/streaming-pipeline/README.md); [native schedules and transition model](contracts.md#writer-progress-invariants-and-native-schedules); [Go exact delivery](probes/policies/README.md#exact-delivery-and-flush-retry) distinguishes retryable and sticky flushes against a real file |
| Report → two continuing policies interleaved across a failed batch | [Declared UTF-8 batch test](../examples/text-records/README.md#reuse-a-policy-across-batches) checks the partial result and continuing plans; not the full report specimen | [Vero design batch and matching Rust, Go, Gleam, Elixir programs](probes/policies/README.md#interleaved-batches-after-sum-refusal); compare reborrow against explicit state return |
| Stored handler → retain one failure and refill the next input | [Code pointer with caller-owned state](probes/callbacks/current.vro), not a handler registry | [Vero event-service refactor, Rust closed/erased dispatch and Go buffer reuse](probes/callbacks/README.md#refill-a-callers-scratch-buffer); distinguish the retained event from the stored provider |
| Parser → switch from first result to all choices | No implicit replay in ordinary Vero `Result` | [Koka's upstream parser and Effekt's resumption/region examples](contracts.md#upstream-choice-and-state-examples); compare changed control and state semantics, not just fewer error branches |
| Affine selection → refusal returns the unconsumed item | [Resource examples](../examples/resources/release.vro) and [generic refusal fixture](../tests/fixtures/allocation/fallible_list_append.vro) exercise narrower routes | [Focused kernels](probes/README.md): Bend, Austral, Valen, Hylo, Granule, Linear Haskell and Lean; see the stated limits on borrowing, rebuilding, proofs, and cleanup |
| Log summary → release each file before reading the next | [Batch log CLI](../examples/README.md#combine-several-log-files) keeps counts and copies level names only on a miss | [Borrowed probes and file admission](contracts.md#short-queries-and-stored-log-keys) distinguish short lookup from key retention, and compare partial merge with staged commit |
| PGM decode → retain a report across the next refill | [Streaming P5 entries](../examples/pgm-inspect/README.md#compare-consecutive-captures) reuse one buffer for exact-input checking or consecutive captures | [Wuffs split/resume and Vero iteration controls](probes/pgm/README.md) distinguish a byte boundary, a yielded summary, clean EOF, and failure |
| Image transform → keep a second stencil step resident | [Current Vero CPU stencil](probes/stencil/current.vro), no native Vero resident route | [Swift/Metal private-buffer probe](probes/stencil/README.md), [intended Vero stencil caller](../docs/specimens/parallel-compute/README.md#two-resident-stencil-passes); [Mojo/MAX and Futhark](contracts.md#the-host-result-image-caller) provide related API boundaries |

The [implementation inventory](#read-the-implementations), [focused kernels](probes/README.md),
and [reference models below](#select-reference-models) cover the rest of the corpus.
For a broad pass, look for a useful example in every active model and identify
missing or inapplicable coverage. A specific decision needs only the references
that discriminate between the alternatives. Look beyond the existing list when
an unfamiliar language offers a different answer, not just another port:
for example, Pony's actor-local capabilities, Hylo's scoped projections, Lean's
persistent snapshots, and Koka's effect handlers. A source-only comparison is
useful when labeled; it is not a missing run to count as a pass. Execution commands,
toolchain revisions and gaps stay with the port or probe. Keep comparative findings
in [Contract review](contracts.md) and any adopted change in the [Vero spec](../docs/spec/README.md).

## Select reference models

This page is the entry point for comparative coverage, not a ranking. The
[implementation table](#read-the-implementations) and [kernel index](probes/README.md)
cover the existing programs, focused controls and source-only notes. Per-project
pages own versions, execution routes and gaps; [contract review](contracts.md) owns
findings from that corpus. The sources below add models without a local port.

Start a design comparison from this map, then select the models relevant to the
question. Consider the strongest competing design, not only languages closest to
Vero or most recently discussed. A scoped projection, persistent value, effect
handler or region allocator can be a coherent alternative even when it does not
reproduce Vero's loan contract. State the guarantees and costs that change.

Read the affected implementation and public contract before relying on a summary.
Compare complete tasks and relevant helper, generic-wrapper, callback, retained-item
and failure-path refactors. Separate API choices and checker limitations from
language rules. Explain which evidence supports the recommendation and what remains
uncertain. Existing execution evidence can be reused; this does not require rerunning
every language, adding ports, or consulting every model for every spelling change.
A permitted syntax or reviewer preference is not comparative evidence.

Use the full programs for everyday ergonomics: the [Rust, Go, Zig, Swift and C++
ports](#read-the-implementations) test distinct approaches to borrowing, buffered
I/O, allocation, cleanup and abstraction. Start with the tagged standard-library
API where it solves the task; label separately any external package that supplies
a capability the standard library does not. For compute, use the
[host-result image comparison](contracts.md#the-host-result-image-caller) to pick
between Mojo/MAX's explicit device control, Futhark's array composition and Bend's
same-program CPU/Metal probe. Reuse those focused results within their actual scope,
not as evidence that every model supports the whole program.

The [storage, staging and optimization review](contracts.md#storage-staging-and-optimization-review)
uses the existing Swift/Lean/Koka/Rust routes alongside Perceus and compiler documentation.
It compares persistent document snapshots and static computation as well as buffer reuse,
with separately identified [native reload/cache controls](contracts.md#native-reloadcache-controls)
and [generic acquisition/capture controls](contracts.md#snapshot-acquisition-through-helpers-and-captures).
Source-only research references are not execution evidence; the controls are not cost measurements.

The [effects, failure-control and suspension assessment](contracts.md#effects-failure-control-and-suspension)
compares the current Result model, behavioral rows, contextual capabilities, typed
abortive failures and resumable handlers against actual recovery and cleanup. It
uses the local Koka route alongside primary Koka/Effekt, Swift, OCaml and Affect
sources. External implementations and narrower calculus proofs do not qualify Vero
continuations, public purity guarantees or native costs.

Additional primary-source routes are documentation/source review, not locally
executed comparisons:

- **Goose:** [language reference](https://aardappel.github.io/goose/docs/reference.html)
  and [specification](https://aardappel.github.io/goose/docs/goose_spec.html) for data
  stacks, roots, placement and specialization. The
  [defer implementation](https://github.com/aardappel/goose/commit/e1d95ed09c0c99dad39b9c9726e00f0e6e67c64b)
  distinguishes block cleanup from value destruction.
- **High-level GPU algorithms:** [Futhark](https://futhark.readthedocs.io/en/latest/performance.html),
  [Taichi](https://docs.taichi-lang.org/docs/kernel_function) and
  [Helion](https://github.com/pytorch/helion) for array/loop composition and scheduling.
- **Kernel abstractions and progressive control:**
  [Slang](https://shader-slang.org/slang/user-guide/capabilities),
  [Triton](https://triton-lang.org/main/programming-guide/chapter-1/introduction.html)
  and [Gluon](https://triton-lang.org/main/gluon/index.html).
- **Tensor compilation and GPU/TPU kernels:**
  [StableHLO](https://openxla.org/stablehlo) provides a high-level operation-set
  portability boundary between frameworks and compilers.
  [JAX Pallas](https://docs.jax.dev/en/latest/pallas/index.html) combines shared
  kernel concepts with distinct GPU and TPU APIs. These primary pages were checked
  on 2026-11-15; neither selects a Vero backend nor establishes universal operation,
  layout or performance portability.
- **Established offload models:** [CUDA](https://docs.nvidia.com/cuda/cuda-programming-guide/index.html),
  [HIP](https://rocm.docs.amd.com/projects/HIP/en/latest/),
  [SYCL](https://www.khronos.org/sycl/), [OpenMP](https://www.openmp.org/specifications/)
  and [NVIDIA HPC compilers](https://docs.nvidia.com/hpc-sdk/compilers/hpc-compilers-user-guide/index.html#stdpar),
  including standard-parallel and Fortran routes.

The November 2026 [balanced cross-target review](contracts.md#cross-target-reuse-without-a-second-language)
also reads [Halide scheduling](https://halide-lang.org/docs/tutorial/lesson_08_scheduling_2.html)
and [Chapel data parallelism](https://chapel-lang.org/docs/language/spec/data-parallelism.html),
alongside Futhark, JAX, Slang and StableHLO. These links identify comparison routes,
not reproduced performance or portability results. Recheck rolling contracts against a selected version before relying on
capabilities or limitations. Vero's intended meaning remains in
[core design](../docs/core-design.md); its
[device-boundary witnesses](../docs/design-witnesses.md#parallel-and-device-boundary-compatibility)
are requirements, not GPU execution evidence.

## Syntax and authoring sources

The [reference-transparency comparison](contracts.md#reference-transparency-and-source-clarity)
adds a 2026-11-15 review of target access, descriptor identity and binding rules.
The [Mojo evolution review](contracts.md#mojos-evolution-is-part-of-the-comparison)
extends it on 2026-11-16: historical Python goals versus interoperability, current
1.2.0 ownership/generics/callbacks, and tagged collection, text and file APIs. It also
selects concrete questions for further Swift, Rust, Julia and Zig histories.
The same date's [access/capture review](contracts.md#access-evolution-and-capture-countermodels)
adds Swift's shipped 6.4 reference types versus future access remedies, Rust's
unique-immutable captures, Hylo's specified versus lowered captures, and C++23 shallow
const. These are source contracts and research questions, not new native runs or
performance results; per-project execution records retain their own versions.

Use these primary sources alongside the local programs, not as a feature checklist.
Source review on **2026-11-12/13** covered the selected topics below, not every facility
or the whole current release. Pinned editions are identified; rolling documentation
must be rechecked when a recommendation depends on current behavior. Source-only
review neither qualifies a local port nor demonstrates an authoring or runtime win.
[Contract review](contracts.md#syntax-and-authoring-evidence) owns the resulting
observations; [open evaluations](../docs/roadmap.md#open-design-evaluations) own
unsettled Vero questions.

| Model / source route | Useful comparison and evidence boundary |
|---|---|
| Rust: [use declarations](https://doc.rust-lang.org/reference/items/use-declarations.html), [anonymous bounded parameters](https://doc.rust-lang.org/reference/types/impl-trait.html), [propagation](https://doc.rust-lang.org/reference/expressions/operator-expr.html) | Re-export identity, named versus anonymous generic slots, postfix sequencing; rolling reference, with the [local program](rust/README.md) owning its execution route |
| Rust [return-type notation RFC](https://rust-lang.github.io/rfcs/3654-return-type-notation.html) and [unstable book](https://doc.rust-lang.org/stable/unstable-book/language-features/return-type-notation.html) | Downstream anonymous-result bounds; still unstable at the review date. The RFC's accepted scope excludes field types and arbitrary/nested outputs; it does not qualify Vero projection |
| Rust [precise capture](https://doc.rust-lang.org/reference/types/impl-trait.html#precise-capturing) and [associated families](https://doc.rust-lang.org/reference/items/associated-items.html#associated-types) | Hidden-type dependency permissions versus outlives bounds, and named indexed outputs. Current capture restrictions do not establish Vero's selective type indices; neither facility automatically infers an unchanged installer's default family. [Factory comparison](contracts.md#factory-identity-and-conditional-properties) |
| C++ [decltype](https://eel.is/c++draft/dcl.type.decltype), [draft reflection queries](https://eel.is/c++draft/meta.reflection.queries) and [result control](cpp/README.md#result-projection-control) | Unevaluated applied-result naming and parameter/result metadata; reflection is source review only, not exercised by the C++23 control. Native storage evidence is not check-once source, static borrowing, opacity or value-default evidence |
| TypeScript [ReturnType](https://www.typescriptlang.org/docs/handbook/utility-types.html#returntypetype) and [Parameters](https://www.typescriptlang.org/docs/handbook/utility-types.html#parameterstype) | Raw generic result/parameter extraction can yield unknown; overload extraction uses the last signature. Source review only, no local port or affine qualification |
| Zig [0.15.2 reference](https://ziglang.org/documentation/0.15.2/) | Prefix try/catch, explicit cleanup and structural specialization; compare the [local pipeline](zig/README.md), without attributing static loan guarantees to it |
| Haskell [2010 modules](https://www.haskell.org/onlinereport/haskell2010/haskellch5.html), [GHC type families](https://ghc.gitlab.haskell.org/ghc/doc/users_guide/exts/type_families.html), [quantified constraints](https://ghc.gitlab.haskell.org/ghc/doc/users_guide/exts/quantified_constraints.html) and [local program](haskell/README.md) | Export lists, typeclass abstraction, indexed type functions, conditional evidence and normalization constraints; distinguish Haskell 2010, the rolling GHC extension guide and the Linear Haskell kernel |
| OCaml [5.4 modules](https://ocaml.org/manual/5.4/moduleexamples.html), [polymorphism](https://ocaml.org/manual/5.4/polymorphism.html), [optional arguments](https://ocaml.org/docs/labels), [local program](ocaml/README.md) | Signatures, inclusion/local opens, functors, value restriction and retained optional-argument types; lightweight functional abstraction is not an affine resource contract |
| Scala 3 [polymorphic function types](https://docs.scala-lang.org/scala3/reference/new-types/polymorphic-function-types.html) and [dependent function types](https://docs.scala-lang.org/scala3/reference/new-types/dependent-function-types.html) | First-class type binders and dependent result refinements are distinct mechanisms; documentation review, no local port or affine/default-family qualification |
| Go [specification](https://go.dev/ref/spec) and [local program](go/README.md) | Method-value receiver capture, interfaces, explicit errors and constants; rolling spec, not static lifetime evidence |
| Gleam [use](https://tour.gleam.run/advanced-features/use/), [pipelines](https://tour.gleam.run/functions/pipelines/), [local program](gleam/README.md) | Flat callback composition and argument placement; official use guidance also discusses readability costs, not just concision |
| Elixir [special forms](https://elixir.hexdocs.pm/Kernel.SpecialForms.html) and [local program](elixir/README.md) | with sequencing and stage-specific failure context; rolling documentation, BEAM/macros rather than Vero control or ownership |
| Ruby [4.0 Proc](https://docs.ruby-lang.org/en/4.0/Proc.html) | Lightweight blocks, lambda/proc arity and return destinations; documentation-only, **no local port or execution** |
| Swift [closure guide](https://github.com/swiftlang/swift-book/blob/main/TSPL.docc/LanguageGuide/Closures.md), [opaque types](https://github.com/swiftlang/swift-book/blob/main/TSPL.docc/LanguageGuide/OpaqueTypes.md), [typed throws proposal](https://github.com/swiftlang/swift-evolution/blob/main/proposals/0413-typed-throws.md), [local program](swift/README.md) | Trailing closures, capture, typed failure modes and stable opaque identity; the local program is not a typed-throws/anonymous-family affine witness, and the guides are rolling |
| Mojo [local program](mojo/README.md), [evolution/current API review](contracts.md#mojos-evolution-is-part-of-the-comparison) and [argument/reference proposal](https://github.com/modular/modular/blob/main/Mojo/proposals/resyntaxing-arg-conventions-and-refs.md) | Historical goals and adopted/released changes versus 1.2.0 source contracts; the October 2024 proposal excludes its future directions. Local CPU runs and their versions are recorded separately from source review |
| Koka [book](https://koka-lang.github.io/koka/doc/book.html), [local program](koka/README.md), and [focused models](probes/README.md) | Effect/handler composition, scoped projections, uniqueness and linear alternatives; select the relevant model and its exact evidence route rather than treating newer syntax as a benefit itself |

For check-only commands, rebuild measurements, ownership diagnostics and compiler
testing research, see [compiler feedback and validation reference points](contracts.md#compiler-feedback-and-validation-reference-points).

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

## Findings

[Contract review](contracts.md) owns comparative findings: ownership versus
borrowing, view invalidation, cleanup versus reclamation, actual refused owners,
helper extraction and progress. Its [source verification](contracts.md#source-verification)
separates port adapter defects from language properties, and its
[syntax review](contracts.md#syntax-and-authoring-evidence) records documentation-only
observations. Per-project pages own versions, commands and focused failures;
this map does not maintain a second set of verdicts.

The corpus is not an authoring study or performance comparison. No human/agent
superiority, Vero execution of the pipeline, general soundness, native OOM behavior,
or external completion/durability qualification follows from these results.

[Rosetta Code](https://rosettacode.org/wiki/Rosetta_Code:About) can supply follow-up
task ideas and alternative idioms, not a substitute for module/resource composition.
No submitted Rosetta solution code is vendored: its [default GFDL terms](https://rosettacode.org/wiki/Rosetta_Code:Copyrights)
require separate attention before reuse. The programs here are fresh implementations
of this repository's published contracts.
