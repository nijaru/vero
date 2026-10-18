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

The Vero counterparts are the current [records project](../examples/README.md) and
intended [streaming project](../docs/specimens/streaming-pipeline/README.md). The latter
is not executable on the current compiler. This is not a literal rewrite of one
source layout: module boundaries, callback representation and cleanup differ.
Drivers/JSON serialization are observation adapters, not evidence that one language
needs more application boilerplate. Owned-sink destruction, borrowing a sink context,
and explicit disposal callbacks are distinct APIs; the memory cases do not establish
an equivalent generic file-adapter or native-release contract.

Jai is not included: its compiler source is proprietary and there is no public
specification, so neither an executable port nor a citation-backed comparison is
possible. Third-party Jai-style reimplementations and conference demos are not the
language and are not treated as evidence.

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
  requiring a new language-wide effect mechanism. The Vero filter/processor instead
  flatten their ordinary loops with while-let and explicit `?`, retaining lexical
  rejected-item cleanup and the returning opaque-item helper. A scoped consumer is
  a legitimate library alternative, not proof of that returning contract. Explicit
  success destruction is still needed where GC cannot supply deterministic cleanup.
- The source review exposed an actual Vero grammar gap: whole-declaration `var`
  did not specify writable leaves in conditional/arm patterns. The chosen
  `Some(var item)` form permits owned mutation and mixed permissions without a
  second binding. Rebinding a selected affine leaf can change destruction order,
  so this is not only indentation or token count. The [witness](../docs/design-witnesses.md#pattern-local-writability)
  separates local-slot permissions from borrowing and acquisition; no compiler
  support claim follows.
- Repeated mutable-reference forwarding is terser in Rust, but hiding Vero's explicit
  child borrow would need another rule for whole-descriptor transfer through concrete,
  generic and function-value calls. Keep `f(parent)` versus `f(&mut *parent)` for now;
  the latter also retains the direct-call reservation rule, unlike an ordinary
  helper returning an already active reference. Four pipeline spellings alone do
  not justify changing the acquisition model.
- The callable review found two invocation-access declarations in Vero's explicit
  receiver form. The chosen surface now uses prefix shorthand only without self;
  with self, `fn(self: &Env)`, `fn(self: &mut Env)`, or `fn(self: Env)` declares access
  once, like an ordinary method. This retains actual-environment lending, generic
  forwarding, and independent capture permissions; it does not infer access from
  body use or expected types. See the [callable witnesses](../docs/design-witnesses.md#closures-and-opaque-adapters).
- [Rust's temporary-scope rules](https://doc.rust-lang.org/reference/destructors.html#temporary-scopes)
  distinguish Bool heads, match scrutinees and pattern-condition scopes. Vero instead
  chooses auxiliary cleanup before every control-flow body, after transferring
  selected owners. This avoids incidental guard retention in branch code, but an
  arm consuming a borrowed temporary view needs a named owner and an explicit scope.
  Ordinary call arguments retain their owners through invocation; therefore inlining
  a helper's match or inserting a block is not automatically lifetime-preserving.
  The [temporary-region witnesses](../docs/design-witnesses.md#temporary-regions-and-control-heads)
  cover both that cost and successful `?` remaining inside its surrounding expression.
- Comparing closure, named-function, nominal-callable, and wrapper interfaces exposed
  an underspecified Vero requirement boundary. Trait-level Self requirements are now
  explicitly public implications, so ordinary traits/blanket implementations can
  name reusable callable protocols without new trait-alias syntax or wrappers.
  The [protocol witness](../docs/design-witnesses.md#named-callback-requirements) retains
  fresh origins and exact opaque-family domains. The main pipeline keeps its direct
  bounds: two repetitions alone do not earn another abstraction. Stateful free
  functions still need explicit state binding; a fixed threshold is not equivalent
  to a configured one.
- The generic-signature review also distinguished absent argument lists from partial
  explicit applications. Required parameters can infer locally with no list, while
  declared defaults remain selected policy; explicit `_` requests inference instead.
  A missing required suffix in an explicit list diagnoses. Function values resolve
  one type/const instantiation, not new arguments at every call. The [default/inference
  witnesses](../docs/design-witnesses.md#generic-inference-and-declared-defaults) make
  these choices independent of later uses changing policy, body rechecking, or hidden
  reborrow conversion.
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
- The memory-buffer helper's nested matches can reduce to two ordinary `?` steps:
  body failure leaves output for parameter cleanup; completion failure returns the
  live buffer while normal local cleanup disposes the held success. A Rust 1.99.1
  counterfactual preserved all 45 cases in debug/optimized builds and focused actual
  error/success/sink-owner cleanup controls. Its Drop-bearing-sink probe used an
  explicit lexical region before observing backing storage; no Vero rule is inferred
  from Rust's drop checking. The Vero source is simplified, not compiler-qualified;
  the committed external implementations and shared observations are unchanged.
- Completion retry and success-gating are different library policies. Retrying a
  buffer cannot reconstruct the success value already destroyed by with_buffer.
  The [retained-result witness](../docs/design-witnesses.md#completion-only-retry-with-a-retained-result)
  instead owns the actual value and live failed buffer, rerunning only completion.
  It needs no new error effect; an owning error-mapper capture would prematurely
  consume that value even on success. The owned-file error schema separately puts
  secondary release errors only on Body/Drain/Flush stages, not on primary Release.
  Stage tags do not prove resource release, and each progress count retains its own
  input/layer coordinate rather than authorizing whole-operation replay.
- The [row-store design program](../docs/specimens/row-store/README.md) makes the
  mutable-slice split's consuming receiver explicit. Its ordinary source iterator
  retains only a disjoint remainder, so generic callers keep successive elements
  and use them after iterator cleanup. Receiver-borrowing getters/splits instead
  publish a shorter loan; they are not interchangeable merely because backing lives
  longer. One checked consuming split plus owned-descriptor indexing suffices here,
  without a second split-first primitive or privileged iterator implementation.
- Owned array iteration and Array[Option[T],N] solve different extraction tasks:
  surrender an owner and retain its remainder, or preserve explicit initialized
  vacancies at a per-slot representation cost. Neither needs affine indexed holes
  or new array-pattern syntax in this program. A safe Rust 1.99.1 counterfactual
  exercised disjoint retained elements, actual payload transfer, owning/borrowed
  iterator cleanup, factory captures and logical zero-sized elements at O0/O2.
  Its fallible-array reference used initialized Option slots, not a claim about a
  built-in try_from_fn implementation or Vero's representation. Cell/atomic counters
  were live safe instrumentation, not a new Vero sharing facility. Receiver-getter,
  lending-second-call, dynamic-index and suspended-parent controls rejected for
  their intended borrowing/move reasons. The copied Rust comparison still passed
  45/45 in both builds; committed ports/goldens and compiler support are unchanged.
- The [UTF-8 document/report comparison](../docs/specimens/text-records/README.md)
  keeps owned Text plus numeric offsets, returns actual Bytes on validation/parser
  rejection, and separates document-result borrowing from temporary query keys.
  Whole-input UTF-8-first precedence is explicit application policy; row allocation
  during parsing can still precede a later syntax error. Copy views do not copy data
  or authorize overlapping append, and error offsets retain their input coordinate.
- For one-shot self-derived report edits, an application-private Bytes builder can
  reserve before copying old byte coordinates and publish via one final validation.
  It avoids an intermediate substring owner without adding Text.try_append_range.
  The existing Text/from_view/append caller avoids the final scan but explicitly
  copies the substring and uses fatal allocation conveniences; those are different
  cost/failure contracts. A safe Rust 1.99.1 counterfactual checked both callers at
  O0/O2, actual owner transfer, strict UTF-8/error offsets and range outcomes against
  independent str boundary/slicing operations. Temporary-key destruction used a live
  borrowed Cell observer; input-owner pointer checks kept the actual buffer alive.
  No performance, native OOM or Vero execution claim follows, and the ASCII corpus
  and its committed implementations remain unchanged.
- The [numeric report](../docs/specimens/numeric-report/README.md) compares complete
  concrete and generic aggregation callers with ordinary checked arithmetic and an
  owned, resumable byte report. No new CheckedAdd trait, formatting mechanism or
  transaction effect is earned. Count-checked shifts still discard high bits;
  their sum can succeed when decimal multiplication must overflow. Conversion
  destinations likewise do not select an argument expression's source width.
- A safe Rust 1.99.1/Edition 2024 counterfactual mirrored that numeric source and
  reused the committed two-byte Buffered/write_all implementation. Seven focused
  numeric, borrowing-owner and nested-progress checks plus eight reused document/
  writer checks passed at O0/O2 with strict Clippy. Decimal output was compared with
  standard formatting, and parser successes with independent standard conversions;
  error precedence followed predetermined application cases. Rust's i32 default was
  explicitly typed i64 for the Vero I64 source-width contrast. Actual exclusive
  counter loans survived generic failure; an owned callback's Drop used a separate
  live borrowed Cell observer. Rust required a lexical block before parent-counter
  reads after partially moving a Drop-bearing error; that is not a Vero restriction.
  Fresh-state escape and local-digit-view controls rejected for their intended
  lifetime errors. The actual 64-bit slicing route ran; 32-bit execution, native OOM,
  performance and Vero execution remain unqualified. Existing CLI ports/goldens did
  not change.
- The [fixed operator extension](../docs/specimens/numeric-report/README.md#fixed-operator-interfaces)
  supplies ordinary public std.ops signatures, declaration defaults and associated
  outputs. Borrowed Number addition returns a pure numeric Result; owning offset
  addition returns the actual resource on refusal. Both feed the same report route.
  PartialOrder publishes Equal as a capability, not a proof; overlapping affine
  intervals keep all four order comparisons false. No new operator/effect mechanism
  or general-purpose numeric wrapper is proposed.
- A safe Rust 1.99.1/Edition 2024 counterfactual passed three focused operator cases
  plus fifteen reused numeric/document/writer checks at O0/O2, rustfmt and strict
  Clippy. Actual exclusive drop-counter loans cover borrowed temporary cleanup and
  owning failure/retry. Borrowed Cell observers cover one left comparison invocation,
  no equality/reverse fallback, method-value calls and single evaluation. Those Cells
  are native instrumentation, not a Vero interior-mutation API. Rust's default
  comparison methods were used without overrides; Vero exposes only the specified
  single comparison method. Its trait-default/application policy is not qualified
  by Rust inference. Five controls reject implicit owner borrowing, generic duplicate
  acquisition, a missing equality requirement, reverse heterogeneous equality and
  a desired output inconsistent with the selected operation. No Vero execution,
  allocator-failure or performance claim follows; external CLI sources are unchanged.
- The [named/piped report extension](../docs/specimens/numeric-report/README.md#named-arguments-and-pipes)
  separates written argument order, positional delivery, caller temporary regions
  and callee parameter/environment cleanup. Explicit slots select arguments without
  changing written receivers; they may choose eager nested calls. Direct &mut pipe
  inputs reserve before RHS evaluation, then wait for their selected callable even
  with no remaining arguments. Abandonment retains real owners/errors and cancels
  only abandoned reservations. Slot selection and nested receiving calls remain
  design obligations, not execution evidence.
- A safe Rust 1.99.1/Edition 2024 **manual positional lowering** passed five focused
  call/resource checks plus eighteen reused checks at O0/O2, rustfmt and strict
  Clippy. This exercises actual non-Copy owners, error cleanup and the unchanged
  buffered report route—not Vero's named/pipe syntax, label typing or reservation
  checking. Selection is modeled by a logical index before the eventual Rust borrow;
  it does not enforce protection against factory mutation. Borrowed RefCell event
  observers distinguish second/first/environment cleanup after invocation from
  first/environment on abandonment, without proposing source interior mutation.
  Controls reject moving/reusing a generic exclusive descriptor and escaping a
  temporary owner's view. A direct Rust free-call &mut followed by a scalar read
  rejects too; Vero intends to accept that reservation route. This remains an explicit
  Vero-specific qualification gap, not a passed Rust source equivalent. No native
  OOM, performance or new platform claim follows; external CLI sources are unchanged.
- The [bounded metadata index](../docs/specimens/text-records/README.md#stable-metadata-index)
  keeps document-backed row views independent of iterator/query-key slots. Stable
  insertion sort and lower-bound lookup need borrowed callbacks, not Copy on the
  element or another ordering trait. A short consuming split plus ordinary swap
  proves adjacent elements disjoint; comparator failure preserves the actual
  permutation, not rollback. An Ordering-returning adapter uses an uninhabited
  error domain, without claiming purity or mathematical laws.
- A safe Rust 1.99.1/Edition 2024 counterfactual checked five focused ordering/owner
  cases plus six reused document checks at O0/O2 with strict Clippy. Stable results
  and first-match lookup matched independent standard references across 1,093 small
  key sequences. Actual exclusive drop-counter loans, temporary-key destruction
  with a live borrowed Cell observer, fallible NaN comparisons, stateful callbacks,
  and zero-sized Drop-bearing elements retained their distinct scope. A process-wide
  atomic observed only the native zero-sized control, not a Vero static-owner API.
  Rust slices modeled source descriptors and Infallible modeled Never; no ABI/layout
  qualification follows. Dynamic double borrowing, escaping metadata references,
  conflicting iterator conversion, and explicitly ambiguous associated members
  rejected for the intended reasons. Declared Iterator.Item and qualified projection
  controls passed. No Vero execution, native OOM or performance claim follows; the
  existing external CLI implementations/goldens remain unchanged.
- Noncopyable ownership is useful without being a lifetime proof: Swift and C++
  transfer actual refused resources and completion results, while their generation
  checks and retained backing supply different view guarantees. Haskell's scoped IO
  cleanup, Odin's defer and Elixir's try/after localize cleanup; Gleam's typed result
  propagation still needs an explicit release boundary. GC does not supply generic
  deterministic resource disposal.
- Immutable storage is a legitimate alternative, not the same owner contract.
  Gleam/Elixir return an immutable input and allocate its modified replacement;
  Swift COW permits escaping slices but can change later mutation costs. The shared
  output traces do not establish in-place recovery or identical allocation behavior.
- The separate Mojo owned-capture control observes live/final destruction counts
  0/1 at `-O0` and 1/2 at `-O3`. Its counter is tracked, non-owning instrumentation
  kept alive through both observations, so repeated destruction cannot free the
  measurement. The working completion driver constructs success inside the callback;
  its 45-case pass does not qualify the captured-owner route. See its README for the
  exact failing source and version; no general optimization-pass diagnosis is made.
- Hylo's scoped projection kernel passes native checks, but its generic owned
  refusal carrier is frontend-only and its copied-scalar helper return is rejected
  during native compilation on the recorded revision. These are separate compiler
  qualification gaps, not reasons to weaken Vero's generic carrier or held-result
  contracts, and not proof that Hylo's language forbids those programs.
- Koka's state/effect encapsulation and Pony's reference capabilities describe useful
  access boundaries without establishing lending lifetimes. Roc instead carries
  source/writer state explicitly through failure, preserving older snapshots; it
  does not revoke all aliases. ATS transfers actual linear allocations and handles
  unknown-owned refusal, but explicitly returns frames and checks pool availability
  at runtime. These are different whole-model choices, not missing annotations on
  otherwise identical programs.
- The Austral and Valen kernels preserve named-owner generic/refusal, helper and
  cleanup controls alongside exact compiler failures. Austral's constrained linear
  route works while its broader universe/region routes remain unqualified; Valen's
  owned kernel does not establish borrowed guards or move/reinitialize loops. The
  common numeric kernel is useful evidence, not a substitute for those relationships.
- Bend 2 (not the HVM-based Bend 1, whose programs do not carry over) is the corpus's
  closest whole-model answer to "why not affine single-owner data with no borrows?".
  Its executed kernel matches the shared selection outcomes and carries the actual
  refused owner through a successful retry, so refusal identity and item return do
  not depend on borrowing. The same absence removes retained views, lease
  invalidation, in-place recovery and borrowed Drop from the source language:
  inspecting a `Type` value consumes it, and "read then use" must rebuild it.
  Explicit kind quantities, mandatory annotations and helper defs for local matches
  are the observable cost of no traits and no inference. The kernel is a probe, not a
  CLI port, and measures no parallelism, proof or GPU claim.
- Granule and Linear Haskell add the linearity axis without borrowing. Both execute
  the shared selection outcomes and carry an actual refused owner; Granule's linear
  list and graded scalar fields and Linear Haskell's linear arrows enforce single
  consumption, and both reject duplicating a slot. Neither has a reference type,
  view invalidation, or a destructor hook: a copy of the payload is data, not a loan,
  and reclamation is by the runtime. Clean's uniqueness/destructive-update model is
  recorded as a source-only note (no native macOS ARM compiler; Docker not run).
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
