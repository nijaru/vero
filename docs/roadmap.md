# Vero roadmap

Vero is experimental and unreleased. Start with the [active sprint](#active-sprint--days).
For today's compiler, see [implementation and qualification](#implementation-and-qualification)
and [release criteria](#what-would-make-v001-ready).

## Current priorities

The [language redesign](design/README.md) is the active project. Start
from the [constitution](constitution.md), not the compiler's grammar.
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

### Active sprint · days

**Define and implement the [Design 11](design/next.md) call boundary.**
Start with the [readings program](design/next.md#extract-the-decision-not-the-input-loop)
and [two policy providers](design/next.md#a-second-provider). The proposal
was adopted at the end of the review of `78a57bc`. The programs are
design examples, not passing compiler tests.

1. **Source semantics.** The [call rules](design/next.md#call-semantics)
   define formation, invocation and release. The checker no longer prefers
   a receiver over another possible source. It still elides more than
   direct loans. [Action checking](spec/06-callables-and-erasure.md#action-restrictions)
   covers direct functions and named scoped callback forwarding.
2. **First implementation.** Take a reading command and imported policy
   through checking, inspection, editor feedback and native execution.
   Start with the smallest complete path, not a broad syntax migration.
   Check first ties, a valid provider change, a retained refillable view,
   hidden logging and a lost worker guarantee. The readings regression
   now covers first ties, a private layout edit, retained configuration and
   logging inside a pure decision helper, with CLI and editor checks.
   The stored scorer now publishes pure invocation and worker transfer.
   The [editor regression](../tests/incremental_lsp/project.rs) checks a
   logging scorer, a worker-local capture and loss of the transfer promise.
   The [allocator probe](../src/backend/erasure_tests.rs) checks that a
   nonempty direct scorer leaves the first allocation for an explicit box.
   A second [table provider](../tests/scope_gate3.rs) lends a captured
   owner to a private lookup helper. The worker test observes no release
   on refusal and one release after retry or abandonment. Logging during
   lookup and discarding the table in pure code fail at the provider.
3. **Generalize.** The [four gates](#language-design-review) passed with
   the table provider changes on macOS arm64 using Metal.
   [Two searches](../tests/stdlib_modules.rs) now use
   [`std.query.find`](stdlib.md#stdquery) to borrow from a refillable
   cursor. Save the first match if it must survive another search.
   A temporary cursor cannot back a stored result. The same suite checks
   that `find_map` stops on a projection error, keeps it separate from a
   read error and rejects a borrowed error payload. The imported warning
   filter now maps a borrowed slice before projecting it. The
   [adapter tests](../tests/lang_polish.rs) check replay versus resumption,
   shared predicates, cleanup and static dispatch. Keep the gates as
   controls for each change. The [inventory ledger](../src/backend/map_tests.rs)
   retries binary encoding and decoding after refusal of the output buffer,
   row list, second name and sort scratch. Next compare this counted input
   with JSON rows whose count is unknown before traversal.

A solver, proof notation, fixed IR layout and verified backend were not
chosen by adoption. A source guarantee is not a claim about the binary.

### Safety decisions for the candidate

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
  Review skipped checks against the [support table](#implementation-and-qualification).
  A known safe-code soundness bug, wrong result, stale build or lost cleanup
  on a supported path blocks the release.
- Compare build time, execution time and memory use against a recorded
  baseline on the same inputs. Investigate regressions before making performance
  claims. Document required tools, known limitations and unverified targets.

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

## Implementation and qualification

[Install from source](../README.md#install-and-run) and try the
[runnable examples](../examples/README.md). [Ledger](../examples/ledger/README.md)
shows package checking, tests and inspection. The [seven specimens](specimens/README.md)
combine features in larger programs, including failure and cleanup paths.

The compiler lowers [one checked program](spec/09-representation-and-tooling.md#one-authoritative-checked-program).
Native CPU builds use MLIR and LLVM. Device code generation alone does not
establish that a kernel runs correctly on hardware.

| v0.0.1 target | Evidence |
| --- | --- |
| CPU on macOS arm64 and Linux x86-64 | Qualified native hosts with LLVM 23. |
| Metal on Apple Silicon | Tested on hardware. |
| Vulkan on Linux | Tested on Lavapipe (software), including [transpose](specimens/gpu-transpose/README.md). |
| CUDA and hardware Vulkan | Experimental. [Simulated CUDA readback failures](../tests/gpu_gate4.rs) test cleanup on Linux. Neither backend is qualified on hardware. |
| TPU | Reserved in the placement model. No [discovery or execution](stdlib.md#mapping-to-a-host-result). |

### Implementation limits

- [Declared result sources](spec/02-ownership-and-borrowing.md#component-result-sources)
  and [regional writebacks](spec/02-ownership-and-borrowing.md#regional-writeback-sources)
  can keep unrelated backing free on both exits. Whole-record access,
  indirect calls and wrappers publishing a common bound can still retain
  all dependencies. See [paired updates](design-witnesses.md#paired-regional-updates)
  and the [region tests](../tests/regions.rs).
- [Read accessors](../tests/accessors.rs) on shared receivers can lend
  views. A sole mutable receiver with shared backing can lend a
  replaceable `Str` or `Span[T]` through one named region or the whole
  receiver. Built-in map entries track dependent values separately.
  A second mutable argument or writable referent could receive a
  replacement during cleanup. Keep such accessors unsupported until
  all destinations follow from the signature.
- Native SIMD reduces integer minima and maxima with vectors. Checked
  sums still add in order to preserve intermediate overflow traps.
  Strict floating-point sums must preserve rounding order.
- Blocked-I/O cancellation and mixed socket load have regression tests.
  100,000 concurrent connections is a measurement goal, not a capacity claim.

### What the tests cover

These are specific workloads, not a guarantee for every combination of
features and targets.

| Area | Evidence and limits |
| --- | --- |
| Ownership | [Nested writebacks through failing helpers](../tests/checker.rs), [span reborrows](../tests/span_reborrow.rs), [partial moves and destruction](../tests/drop.rs), and [conditional and guaranteed accessors](../tests/accessors.rs), including indexed receivers and access inside `defer`. |
| Inference and calls | [Generic bounds](../tests/generics.rs), [array and branch inference](../tests/ergonomics.rs), [variadic packs](../tests/variadic_packs.rs), [scoped and owned callables](../tests/closures.rs), [opaque returns](../tests/opaque.rs) and [erased traits and boxed callbacks](../tests/erasure.rs), including cleanup when an argument fails before dispatch. |
| Traits and errors | [Structural equality, ordering, hashing, `Debug` and `TryClone`](../tests/structural_traits.rs), [discard checks for `Result` and `@must_use`](../tests/must_use.rs), [recoverable and saturating arithmetic and `Option`/`Result` combinators](../tests/core_ops.rs). |
| Collections | [Borrowed `Str` probes on text maps and sets, list edits, entry updates, `fold` and `try_fold`](../tests/stdlib_contracts.rs), [map compaction](../tests/map_gate2.rs) and [span copies and allocation refusal](../tests/stdlib_modules.rs). [Lazy `Each.filter` and `Each.map` chains](../tests/lang_polish.rs) cover early stop, producer failure and borrowed projections. |
| Traversal | [Early exits](../tests/each.rs) cover nested loops, forwarded visits, cleanup order and resumption after a body error. The checker rejects known stream advancement and unresolved callbacks during stop-sensitive cleanup. A custom producer must [preserve unread input](spec/05-generics-and-traits.md#scoped-iteration); the checker cannot infer the meaning of arbitrary field updates. |
| Storage and layout | [Arena lifetimes and refusal](../tests/arena_list.rs), [pool identity recycling, stale IDs and exhaustion](../tests/pool.rs), and [table columns](../tests/table.rs). |
| Text and I/O | [Streaming `std.fmt` adapters and `f32.parse`/`f64.parse`](../tests/fmt_parse.rs), [stable text and byte line cursors](../tests/text_set_env.rs), [buffered output](../tests/fixtures/buffered_writer.vro) and [journal recovery](../tests/append_journal.rs). |
| Hosted tasks | [Admission, cancellation and drain](../tests/scope_gate3.rs), [channels](../tests/mutex_channel.rs), [atomic ordering](../tests/sync_time.rs) and [socket readiness and cancellation](../tests/net_io.rs) with `kqueue` on macOS and `epoll` on Linux. Cases include UDP receive, descriptor reuse and early scope exit. |
| Compute | [Packed SIMD, vector operations and individual lane stores](../tests/compute_foundation/simd.rs), [mask operations](../tests/core_ops.rs), [checked indices and compile-time ranges](../tests/compute_foundation.rs), [portable computation](../tests/compute.rs), [kernel specialization](../tests/gpu_compute.rs) and [device completion](../tests/gpu_gate4.rs). |
| Native interfaces | [C layout, callbacks, linking and owner-backed spans](../tests/ffi.rs). Raw loads and stores of potentially view-bearing values are unsupported. |
| CLI and modules | [Package creation, entry validation, `check --all` and test discovery](../tests/cli_tooling.rs), [block-local imports](../tests/block_imports.rs), [atomic per-file formatting](../tests/fmt.rs) and [target-scoped check and inspection caches](../tests/incremental_cache.rs). |
| Editors | [Dependency refresh and references](../tests/incremental_lsp.rs), [completion, workspace symbols and cross-file rename](../tests/incremental_lsp/project.rs). References cover loaded analyses. Rename checks local bindings, eligible package declarations and struct fields; edits stay within one package. See [editor setup](../editors/README.md) for client testing. |
| Applications | [CLI examples](../tests/e2e_apps.rs), [JSON codecs](../tests/json_codec.rs), [directory inventory](../tests/fixtures/inventory/README.md) and the [multi-package KV server](../tests/kv_server.rs). |

For a compiler change, start with a complete caller and an edit that should
fail. Check the diagnostic at the intended operation. Exercise cleanup and
recovery through the relevant [CLI commands](spec/09-representation-and-tooling.md#project-and-target-selection).
The [test guide](../tests/README.md#verify-a-checkout) selects checks by change type.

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
