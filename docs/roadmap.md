# Vero roadmap

Vero is experimental and unreleased. Start with the [active sprint](#active-sprint--days).
For today's compiler, see [implementation and qualification](qualification.md#tested-targets)
and [release criteria](#what-would-make-v001-ready).

## Current priorities

The current goal is a usable native preview. Test the [language
design](design/README.md) against complete applications and the
[constitution](constitution.md), not the compiler's grammar.
The current specification still governs programs built with this checkout.
[Design 11](design/next.md) is adopted. Implement it across complete
programs. Revise the design when evidence warrants it, not to preserve
an existing implementation. Distinguish the target from tested support.

### Engineering roadmap · months

A safe program that miscompiles, loses cleanup or reuses live storage
takes precedence over the queue. Otherwise prioritize changes that
remove a rule or unlock a class of programs. Feature counts, test totals
and lines written in Vero are not completion criteria.

The long-term target is a standard library, compiler and runtime written
in Vero. Rust is the current bootstrap, not the permanent implementation
of native interfaces. Migrate one boundary at a time. Before retiring a
bootstrap stage, build the next compiler with it, rebuild with that compiler
and compare diagnostics and executable behavior on the same programs.

| In order | Evidence needed to move on |
| --- | --- |
| **Language baseline · adopted** | [Design 11](design/next.md#changes-from-design-10) supersedes conflicting Design 10 rules. Retain the other contracts and their cross-module controls. |
| **Define what the compiler must preserve** | Give calls, implicit work and exits a precise source meaning. Trace the same operation through the [checked program](spec/09-representation-and-tooling.md#one-authoritative-checked-program), including generic assumptions, failure and cleanup. Identify which guarantees depend on trusted primitives. |
| **Deliver one complete path** | Take an application from source through checking, inspection, native execution and editor feedback. A valid private change should preserve callers. A broken promise should fail at the right boundary, with the same explanation in fresh and incremental builds. |
| **Generalize through the library** | Apply the rules to ordinary Vero collections, streams, user types, callbacks and services. Remove compiler exceptions and redundant APIs. Check the [module map](stdlib.md#module-map) against non-streaming programs too. |
| **Qualify native use** | Meet the [release checks](#what-would-make-v001-ready). Measure edit latency, allocations and execution on complete applications. Report what is checked, tested, assumed or still unverified separately for each target. |

Independent assurance and self-hosting span these milestones. Preserve the
distinction between validating source decisions, proving library behavior
and establishing that a particular binary preserves it. Don't wait until
the compiler is self-hosted to define those obligations.

### Language simplification · weeks

Cursor consolidation landed. `Pull[Item, E = never]` replaces separate
stream and line-source traits for loops, search and lazy adapters. Keep
`Each`, `EachMut` and `EachTake` for stable reads, mutation and transfer.

The [comparison](design/foundations.md#decision-trial-make-the-desk-a-service)
found that storing work as data and storing a function can give the same
answers but different transfer and effect guarantees. The [correctness
experiments](design/correctness.md#follow-up-experiments) found that a
broken restore can have the same public interface as two correct ones.
These results motivate reviewing public guarantees before consolidating
library operations. Neither establishes that the design is sound.

Judge the combined burden: infer a fact when syntax and published rules
settle it. Make a real change of authority, retention, failure or cost
visible. Compare as if each alternative were equally well implemented.
Use the [existing evidence](#current-compiler-evidence-to-retain) as
controls, not a separate backlog.

The [allocation policy](spec/03-data-and-containers.md#allocation-guarantees)
now covers ordinary growth, recovery of rejected owners and
[fallible map access](stdlib/collections.md#map-entries). Keep
[Inventory](../tests/fixtures/inventory/README.md) and
[Logscope](../examples/logscope/README.md) as controls for
[error tags](comparisons.md#when-should-propagation-add-a-tag): distinguish
the cause from the operation, path or byte offset.

[Return dependencies](spec/02-ownership-and-borrowing.md#return-dependencies)
now distinguish direct loans and same-type forwarding from a new loan
inside a different record. The [diagnostic edit](comparisons.md#can-an-importer-predict-when-a-diagnostic-releases-the-reader)
checks the provider, facade and reader separately.

The [loop extraction trial](comparisons.md#does-extracting-the-loop-force-an-indirect-call)
kept stop decisions with the caller. A [fallible binding](spec/04-control-and-errors.md#loops-and-scoped-iteration)
and an explicit step now propagate the same causes. Keep explicit reads
when adding a path or recovering after a bad line.

[Callback extraction](comparisons.md#what-changes-when-the-callback-returns-a-result)
now preserves `fail` under a known result type. Only a written fallible
header wraps a normal return as success.

The [interpreter](comparisons.md#does-a-second-argument-need-another-owner)
borrows an argument range directly from the caller's stack. Shared
reads now follow [borrowed bindings](../tests/accessors.rs) without
a helper, including through a matched list element.

[Projected bindings](comparisons.md#when-should-a-projected-binding-end)
keep an explicit release point. Use `with` for guaranteed access,
including shared owners and mutex guards. Only conditional accessors
use `if let`.

[Callback types](comparisons.md#which-call-can-fail) use `Result` for
invocation failure. A declaration's `!` marks its own success wrapping.
Pure code can now return records and enums with checked components and
no custom cleanup, and borrow `Box[pure own ...]` callbacks without
taking ownership. `pure own` and `+ Send` / `+ Share` markers work
uniformly across direct callable returns, owned parameters, and
aliased `Box[...]` callables.

[Stdlib surface area](design/semantic-audit.md#4-standard-library-surface-area)
now uses named defaults instead of duplicate method spellings where the
return type and contract match: `Str.find` and `split_once` take
`reverse: bool = false`, `Str.trim` takes `start`, `end` and `ascii`,
`std.fs.write` and `write_bytes` take `atomic: bool = false`,
`std.fs.create_dir` takes `parents: bool = false`, and all
`Duration.as_*` accessors return `u64`.

### Active sprint · days

**Active sprint status:**
- Stdlib consolidation (`bf18141`), closure/boxed callable ergonomics (`233715f`),
  and non-blocking `Channel.try_send`/`try_recv` + executable
  [spooler](design/spool.md) control (`ca652ae`) landed.
- Native suites (`ffi`, `gpu_gate4`, `scope_gate3`, `mutex_channel`)
  passed at `5555c8e`. See the separate [review gates](#language-design-review).
  Friction Ledger #3
  (fine-grained capabilities vs. `pure` + `via`) settled as `keep-binary-pure`
  in [semantic-audit.md](design/semantic-audit.md#1-effects-capabilities-and-error-boundaries).
- **Compiler architecture (Phases 1–3 landed):**
  - Deferred unreachable builtin and stdlib body checking in `check_package`
    (`eb66e17`), indexed inherent methods by name and trait impls by `TraitId`
    (`545c21b`), and eliminated redundant state cloning and live-set scans in
    `ownership::Analyzer::solve` and `liveness`, cutting `Inventory` cold/body-edit
    check time from `49.2–50.8 ms` to `23.6 ms` (`>2×` faster; `check::builtins`
    `18.9 ms → 0.6 ms`).
  - Per-module MLIR compilation units (CGUs) with stable cross-CGU symbols,
    parallel `mlir-translate`/`clang -c`, and a content-addressed `.o` cache
    (`.vero-cache/v1/cgu/`, `b55c39f`). On [Inventory](../tests/fixtures/inventory/README.md)
    (7 modules, macOS arm64, release `vero`, LLVM 23):
    - Cold build: `284 ms → ~260 ms` (`-O0`), `462 ms → ~320 ms` (`-O2`, `-31%`).
    - Real single-module body edit (`src/report`): `11/12` CGU `.o` hits,
      `291 ms → ~190 ms` (`-O0`), `489 ms → ~200 ms` (`-O2`, `-59%`;
      `56 ms` compile + `52–55 ms` direct `ld` link, bypassing the `clang`
      driver via a cached `clang -###` linker template).

**In progress: native readiness and literal search.** The [install and
cache checks](qualification.md#tested-targets) passed on both hosts.
Review outstanding correctness and diagnostic issues before sign-off.
The first serial search comparison matched enumeration, matching lines,
paths and counts on two controlled inputs on macOS. Forward search now
filters candidates before Two-Way setup (`51615bf`), line cursors validate
buffered UTF-8 across pulls (`a6cdac0`), and full SIMD masks allow a single
contiguous load after endpoint checks (`51477f8`). The SIMD trial overtook
scalar search on sparse matches after primitive mask operators became
available for inlining across units (`0f8796d`). The bottleneck was passing
individual lanes across a call, not the semantics of `Mask.to_bits()`.
Memory and scaling remain unmeasured.

[Native stack qualification](qualification.md#native-tail-calls) passes
again on both hosts. Recursive functions share code generation units with
helpers taking indirect parameters. An optimized Inventory report edit
still reused 11 of 12 objects and rebuilt in 190 ms on macOS arm64 (one
spot check). Shared helpers can broaden invalidation in recursive programs.

**Next: continue the caller and code generation audit.**
Fresh fixed-array repeats now initialize the local directly (`8fa9d06`).
A 16 KiB stdin reader's native compilation stage fell from 3,946 to 58 ms
in a macOS arm64 spot check (LLVM 23, optimized, no object hits).
A byte checksum using ordinary `map` and `fold` made two out-of-line
calls per byte. Making small static callbacks visible to LLVM (`de55bd2`)
let it vectorize both the closure and imported-function versions. Extending
that visibility to direct calls to small scalar leaves when optimizing
(`--opt > 0`) closed the remaining cross-module gap for ordinary `for` loops
and indexed destination writes without widening `-O0` cache invalidation:
across 32 passes over 1 MiB plus three bytes with an imported mapper (macOS
arm64, `--opt 2`, nine warm runs), direct wrapping loops fell from `31.94 ms`
to `4.44 ms` (matching `map().fold()` at `4.63 ms`), checked loops fell from
`31.75 ms` to `12.54 ms` (matching checked `map().fold()` at `12.61 ms`),
and indexed destination writes fell from `31.79 ms` to `6.71 ms`. Early stop
before a trapping element and checked overflow at the vector boundary passed
at both `-O0` and `-O2`.

Runtime forward substring search now uses a NEON/SSE2 packed-pair prefilter
with linear-time Two-Way fallback on repetitive inputs, and reverse single-byte
search uses a 16-byte SIMD scan (verified on macOS arm64 and Linux x86-64).
On the controlled literal-search workload, ordinary `Str.find` matched or beat
the earlier handwritten 32-byte SIMD filter, letting the caller remove its
manual `std.simd` code entirely.

A core slice of the [SIMD redesign](design/simd.md) is now implemented and
adopted in [portable SIMD](spec/07-numerics-and-text.md#portable-simd) and
[`std.simd`](stdlib/compute.md#stdsimd): `Simd[T, 1] == T` and
`Mask[1] == bool` canonical unification, `int`/`uint` lanes, lane comparison
operators (`==`, `!=`, `<`, `<=`, `>`, `>=`) returning `Mask[N]`, same-lane
scalar broadcasting, `Mask.select`/`prefix`/`count`/`first`, `Simd.from`/
`to_array`/`load`/`store`/`load_or`/`load_partial`, `reduce_wrapping_sum`, and a full-mask
contiguous fast path on `masked_store`. Remaining SIMD items (proven-length
`chunks`/`chunks_mut`, `preferred_width`, permutations, lossy conversions and internal
vector ABI) stay in [design/simd.md](design/simd.md) to be driven by the
JSON-query application. The [block iteration controls](design/simd.md#tail-and-iteration-controls)
use ordinary `Each`; no new loop syntax or standard block adapter is adopted.

The [directory cursors](stdlib/files.md) now lend a name with an optional
no-follow kind hint. The search control streams unsorted traversal and
collects paths only for sorting. A scalar JSON Lines query now exercises
borrowed records, nested object and array iteration, escaped keys and
recovery after malformed input. It can emit selected source slices or build
new JSON Lines objects with [`json.Writer`](stdlib/json.md). The dense
output control checks escaped keys and values, failures during a row and
at final flush, and memory use as the number of fixed-size records grows.

[Widening](spec/07-numerics-and-text.md#defined-numerics) now uses
`x.widen[i32]()` for a scalar or any lane count. The byte dot product
covers width one and a padded tail. Changing an imported producer from
`u8` to `u32` rejects the conversion at the caller rather than adding a trap.

Next, compare ownership at the JSON writer boundary. The writer owns its
sink for one document, so even recursive traversal helpers must take and
return the output buffer. Compare borrowing the sink with retaining one
writer across records. Check incomplete rows, partial writes, recovery
and explicit flush without adding a per-record staging buffer.

Profile parsing separately from traversal and dense output. [Vector overflow checks](design/simd.md#checked-addition-follow-up)
now cover selected native shapes without changing overflow semantics. Keep LLVM and MLIR for native
code; preserve failure, cleanup and safe access.

| Stage | Evidence needed to move on |
| --- | --- |
| P0 · Readiness audit | On macOS arm64 and Linux x86-64, install from source, use a package outside the checkout and compare an edited build with a clean one. Check native linking, diagnostics and known correctness failures before optimizing. |
| P1 · Literal search | Match output and exit status for enumeration, matching lines, first hit per file and counts on the same file set. Start serial. Measure traversal, sparse and dense matches, long lines and many small files. Add SIMD and workers separately. |
| P2 · Fix measured costs | Trace expensive operations from ordinary source through optimized IR and assembly. Check allocations, bounds and overflow checks, callbacks, error propagation and scheduling. Keep general improvements that survive a second caller. Investigate propagation inside result-returning closures before changing semantics. |
| P3 · JSON queries | Test a second application with nested data, borrowed views, parsing, validation and serialization. Check malformed input and recovery as well as throughput and memory. |
| P4 · First use | Follow the guide from installation through a cross-module change. Show safe reuse, failure and cleanup, useful diagnostics and how to repair a rejected edit. |
| P5 · [Qualification](#what-would-make-v001-ready) | Repeat the complete release checks on the candidate. A smoke test or a benchmark win does not qualify a target. |

Defer self-hosting, broader regex and compression support, a registry and
new GPU backends. Revisit intra-package check caching when a larger
application demonstrates a latency problem.

### Review coverage

These are questions to close, not nine serial redesigns. Start with the
highest-risk unanswered question a real edit exposes. Reuse one application
across rows, then try a different caller that could reverse the decision.

| Area | Existing control | Open decision or distinguishing edit |
| --- | --- | --- |
| Ownership and lifetime | [Loans and transfers](design/next.md#rules-at-module-boundaries) | Keep the [provider-to-reader edit](../tests/incremental_lsp/project.rs) as a control across extraction. |
| Expressions and control flow | [Iteration](design/iteration.md) | Keep the [extraction trial](comparisons.md#does-extracting-the-loop-force-an-indirect-call) as a control for exits and cleanup. |
| Calls and abstraction | [Stored policy](design/next.md#retain-the-scoring-rule) | Compare [stored and inline policies](comparisons.md#what-changes-when-the-callback-returns-a-result) with interpreted functions. |
| Data and failure | [Inventory](../tests/fixtures/inventory/README.md) | Change validation and retry independently. Which conversions repeat information? |
| Library contracts | [Traversal and growth](design/collections.md) | Replace a stable collection with a refillable source. Account for copies, retention and partial I/O. |
| Systems and concurrency | [Four gates](#language-design-review) | Change synchronous work to queued work. Check cancellation, foreign lifetime, numeric order and device visibility. |
| Packages and tooling | [Dependency edits](qualification.md#editing-a-dependency) | Change a private helper, then a public guarantee. Compare fresh, cached and editor explanations. |
| Compiler architecture | [Local caches](spec/09-representation-and-tooling.md#local-caches) | File-based MLIR CGUs with recursive helper grouping, `.vero-cache/v1/cgu/` `.o` caching (`b55c39f`) and cached direct linker invocation landed. Remaining: intra-package incremental check. |
| Whole language | [Programs](specimens/README.md) | Port the chosen rule between a command, library and service. Remove redundant mechanisms or explain the distinction a caller needs. |

For each decision, record the caller, strongest alternative, failure case,
measured or predicted cost and what would change the verdict. Compare
[contrasting models](comparisons.md#select-reference-models) where they
differ. A decision to keep a rule needs evidence too. Close the row with
links to the contract and checks, not another copy of the design.

### Evidence from the call boundary

The [readings program](design/next.md#extract-the-decision-not-the-input-loop)
is a design example. The [editor regression](../tests/incremental_lsp/project.rs)
checks a logging scorer, a worker-local capture and loss of the transfer
promise. A [table provider](../tests/scope_gate3.rs) checks release after
retry or abandonment, separate from pure invocation. The
[allocation probe](../src/backend/erasure_tests.rs) distinguishes a direct
scorer from explicit boxing. [Action checking](spec/06-callables-and-erasure.md#action-restrictions)
remains a subset of the target. The checker no longer prefers a receiver
but still elides more than direct loans.

[Repeated searches](../tests/stdlib_modules.rs) distinguish a projection
error from a read error and reject escaping a refillable view.
[Adapter tests](../tests/lang_polish.rs) cover replay versus resumption,
shared predicates, cleanup and static dispatch. The
[inventory ledger](../src/backend/map_tests.rs) retries after refusal of
the encoded buffer, decoded row list, second name and sort scratch.
[Counting JSON items](comparisons.md#should-an-importer-count-before-decoding)
reduced growth steps but moving the limit check changed the first error.
Peak memory remains unmeasured. The [cleanup ledger](../src/backend/container_tests.rs)
checks release versus [owner recovery](comparisons.md#recover-the-actual-item-on-refusal).
The [application tests](../src/backend/map_tests.rs) refuse the fifth
patch label and fail a ledger batch at label creation and list growth.
Both check the original state before retrying.
These are specific compiler results, not proof of general soundness.

### Safety decisions for the adopted target

Preserve these guarantees during migration:

- [Refilling a cursor](design/iteration.md#search-twice-without-losing-the-next-record)
  can invalidate a line. Ending a callback doesn't make its argument
  safe to retain.
- [Exclusive access](design/names.md#when-a-write-survives-failure)
  doesn't promise a callback ran, or that failure undoes a write.
- [Stopping admission](design/ordered-report.md) isn't drain. A
  [helper that returns early](design/registration.md) must still account
  for every captured dependency.
- [Losing an acknowledgement](design/spool.md) isn't refusal. Dropping
  a handle isn't [device retirement](design/compute.md#6-put-the-work-on-a-gpu).

### Current compiler evidence to retain

The following criteria belong to the current implementation. They are
controls for later qualification, not a second work queue. A known
soundness bug, wrong result or lost cleanup still warrants immediate repair.

| Area | Qualification criteria |
| --- | --- |
| [Cross-module contracts](#open-contracts) | Each decision below has a documented guarantee or explicit limit, an executable caller and a counterexample. |
| [Edit latency at scale](qualification.md#editing-a-dependency) | Measure cold build, warm check, peak memory and median/p90 diagnostics as dependency counts grow. Keep three-package p90 below 16 ms and match fresh results after body edits, inferred effect changes and undo. Compare rust-analyzer and gopls with delivery and debounce recorded. |
| Library usability | Trace parsing, indexing, output and recovery across an imported helper. Compare copies, annotations and error conversions across [contrasting models](comparisons.md#select-reference-models). Fix recurring friction without weakening the [review gates](#language-design-review). |
| Native cost | Measure CLI time, allocation and peak memory on valid and late-failing input against Rust and Go. For services measure throughput, tail latency and cancellation; for compute compare with Mojo and C++ under equivalent arithmetic rules. Explain material gaps or verify fixes in the application. |
| Independent use | Complete the [release checks](#what-would-make-v001-ready) on clean hosts, including missing-tool recovery and an editor change, without undocumented steps. |

Use [existing programs](specimens/README.md) unless they cannot distinguish
the alternatives. Record [comparable inputs and results](comparisons.md#compare-by-workload),
toolchains and variability. Stop when the evidence settles the decision.

[Host visibility](spec/08-concurrency-and-compute.md#host-visibility) is
specified. The [scope tests](../tests/scope_gate3.rs) distinguish join from
storage reuse, and the [channel tests](../tests/fixtures/mutex_channel.vro)
distinguish delivery and closure from processing. These are regression
checks, not proof of every possible interleaving.

### Open contracts

The current model does not guarantee everything in the design:

- [Input recovery](design/reader.md#what-a-failed-read-leaves-behind)
  is source-specific. A portable progress guarantee for arbitrary sources
  would need a caller that cannot use the standard cursor contract.
- [Reduction order](design/compute.md#what-fixed-tree-fixes) specifies
  grouping across targets separately from floating-point support.

These are design decisions, not claims about current backends.

## What would make v0.0.1 ready?

After installing Vero from source, a developer should be able to put the
compiler checkout aside, build a native program and change it across modules.
The initial targets are macOS arm64 and Linux x86-64 with LLVM 23.
Aim for a coherent, reasonably settled language and standard library by
release. Resolve known design problems before asking users to adopt them.

Before tagging a candidate:

- Verify the [source install](../tests/README.md#verify-a-checkout) on both
  hosts. Check, format and run a single file, then create and test a package
  that imports the standard library.
- Follow the [guide](guide/README.md) and change a working application.
  Extract a helper, introduce a rejected edit, repair it and compare the
  result with a fresh build. Check that the diagnostic explains the repair
  and that the public interface explains the accepted edit.
- Run the full host, sanitizer, executable documentation and editor checks.
  Review skipped checks against the [support table](qualification.md#tested-targets).
  A known safe-code soundness bug, wrong result, stale build or lost cleanup
  on a supported path blocks the release.
- Exercise both search and JSON processing. Compare build time, execution
  time, peak memory and stripped size on reproducible inputs. Record versions,
  safety settings, worker counts, cache state, variability and losses. Verify
  output and status before timing; include output consumption. Investigate
  regressions and document required tools, limits and unverified targets.

Additional device backends, a package registry and a stable ABI are not
prerequisites for trying the native language.

## Compatibility

There is no compatibility baseline before the first release. Change the
language, library and tools together with their callers, tests and
documentation. Remove superseded designs rather than keeping aliases or
workarounds for unreleased revisions.

The first published release sets the starting point for compatibility.
For subsequent 0.0.x updates, aim to preserve valid source, documented
library behavior, CLI usage and versioned tool output. Check [released
callers](../tests/README.md#compatibility-check) and explain any necessary
breaks and migrations. Fix soundness issues even if that rejects previously
accepted programs. Rebuild native artifacts after a compiler update.

## Language design review

Four cross-module cases test whether the public contract supplies enough
information to check a caller without reading a dependency’s implementation.
Keep both sides of each case when changing a rule. The
[cross-language comparisons](comparisons.md#compare-by-workload) explain
why matching output alone does not establish safe reuse or recovery.

| Case | Must work | Must be rejected |
| --- | --- | --- |
| [Refillable traversal](design-witnesses.md#gate-1-refillable-each-visits) | Return an owned projection and resume just after the match. | Retain a view into a buffer the next visit can reuse. |
| [Yielded mutation](design-witnesses.md#gate-2-early-exit-through-a-yielded-map-entry) | Keep completed writes on `?` and run caller cleanup before accessor cleanup, exactly once. | Reuse the parent while its yielded place is exclusively borrowed. |
| [Regional tasks](design-witnesses.md#gate-3-regional-access-through-task-drain) | Work on disjoint regions concurrently and drain admitted work on refusal. | Write a region still read by a task, including through a forwarded callback. |
| [Device completion](design-witnesses.md#gate-4-gpu-access-through-quiescence) | Use disjoint lanes and keep device storage live until work finishes. | Hide a conflicting access in a helper or recycle storage just because the completion handle was dropped. |

## Baseline exclusions

Vero uses explicit read and edit projections rather than parametric
mutability, and qualified calls rather than general overload sets. The
language has no general multi-channel select or caller-installed arena hooks.

Use [streaming display adapters](../tests/fixtures/inventory/README.md#formatting-workload)
for custom formatting. Keep codecs explicit where a wire format has its own
validation rules. The [inventory example](../tests/fixtures/inventory/README.md)
uses both JSON and binary encodings; deriving a field list would not enforce
its filename, size and duplicate-entry checks.
