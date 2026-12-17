# Vero roadmap

Vero is experimental and unreleased. Start with the [active sprint](#active-sprint--days).
For today's compiler, see [implementation and qualification](#implementation-and-qualification)
and [release criteria](#what-would-make-v001-ready).

## Current priorities

The [language redesign](design/README.md) is the active project. Start
from the [constitution](constitution.md), not the compiler's grammar.
The current specification still governs programs built with this checkout.
Keep the compiler usable, but do not implement candidate syntax or promote
a proposal into the specification during the design pass.

### Engineering roadmap · months

The [product strategy](constitution.md#product-strategy) sets the direction
for years. These horizons describe the size of a decision, not promised
ship dates. Keep one active milestone and one bounded sprint. Replace the
sprint when its output is reviewed; keep the evidence with the design or
implementation it tests.

| Stage | Exit decision |
| --- | --- |
| I. Alternatives | [Three paper languages](design/README.md) cover the same CLI, generic library and service. Their predictions differ under the same edits. |
| II. Synthesis | [Design 10](design/candidate.md) covers the three programs with a [review grammar](design/surface.lark), proposed diagnostics and library contracts. Syntax checks do not establish semantic correctness. |
| **III. Validation (active)** | Decide whether the programs and edits justify adopting the proposed core, revising a specific contract or rejecting the candidate. Record unresolved risks and what would change the decision. |
| IV. Implementation | After design review and approval, map the candidate onto the compiler. Decide what to keep, change or replace. Migrate callers, specification, diagnostics and tests with each accepted change. |

### Validation milestones · weeks

The first comparisons exposed [real differences in behavior](comparisons.md)
and led to [one proposed core](design/README.md). The [combined report](design/lines.md)
tested extraction. The [safety decisions](#safety-decisions-for-the-candidate)
establish limits on individual proposals. None tells us whether a team
would prefer to keep using Vero as an application grows.

1. **Command to batch application — compared.** Keep the [booking
   interface](design/trips.md#print-before-the-next-sale) and one
   [format literal](design/formatting.md) for printing and saving. The
   [statement](design/statement.md) preserves earlier sales and both
   failures. Swift still makes late layout changes easier. The controls
   don't measure a Vero implementation.
2. **Operational constraints — compared.** The [booking service](design/booking-service.md)
   separates a serialized decision from a slow writer. [Both concurrency
   models](comparisons.md#who-got-the-last-seat) handled a lost reply.
   The [live display](design/live-frame.md) keeps ordinary ownership by
   default. Explicit reuse avoids steady-state pixel allocation but can
   reject updates a byte cap would admit.
3. **Whole proposal — revise before adoption.** The [unified design](design/README.md)
   keeps one access and failure model across the counter, service, report
   and display. Keep the [advanced application edits](design/README.md#which-capabilities-still-need-designs)
   in scope before adoption. No compiler migration.
4. **Keep historical values — compared.** The [two statements](design/retention.md)
   put `from` on the destination. A scoped session permits reordering.
   [Owning receipts](design/routes.md) survive rename and close without
   exposing the layout. [Repeated names](comparisons.md#what-does-a-stable-city-cost)
   favor a local immutable handle, not a blanket sharing rule.
5. **Search archives and publish one report — compared.** [First match](design/archive.md)
   needs a cooperative decoder. A loop alone [can't stop it](comparisons.md#does-break-stop-the-decoder).
   [The report](design/archive-report.md) combines failures when both
   steps must succeed. [Keep both outcomes](design/completion.md) when
   the value still matters after close fails.
6. **Parallel work behind a simple interface — compared.** [Ordered
   search](design/ordered-report.md) borrows a shared filter until join.
   A bounded window kept output in order but [changed which inputs could
   fail](comparisons.md#can-searches-overlap-without-reordering-the-report).
   Keep speculative reads opt-in.
7. **Work that outlives a helper — active.** A joined operation protects
   a captured filter. A background preview that returns to its caller
   before the work finishes needs a longer guarantee.

### Active sprint · days

**Replace a running dashboard search.** Start a preview with a caller's
filter, edit the filter before the old search drains, then close the panel.
Prevent stale results from replacing the new preview. Compare an owned
snapshot with borrowing through a specific enclosing group. Include a
helper-local capture, cancellation during I/O and a dropped handle.

Finish with a complete client, a cross-module rejection and repair, and
evidence for when the filter can be edited and which work can still
reach the display. Don't require every UI edit to wait for a slow read.

### Safety decisions for the candidate

**Device decision:** default to [joined device access](design/compute.md#6-put-the-work-on-a-gpu).
Explicit submission must return an unchanged owner on refusal and keep
accepted uses protected [through retirement](comparisons.md#when-can-a-device-buffer-be-recycled).
Keep [shape and lane checks](design/transpose.md#which-device-contracts-are-in-scope)
independent of completion. Arbitrary grid access and recovery after
device loss still need separate contracts.

**Task decision:** [joined disjoint inputs](design/compute.md#when-refusal-matters-charge-and-record-an-attempt)
keep loans until drain, even on second refusal. The [worker controls](comparisons.md#when-can-the-parent-reuse-a-ledger)
distinguish exclusive handoff from sharing. [Owned children](comparisons.md#can-a-worker-add-children-without-escaping)
can join the same drain. For [registration](design/registration.md),
publish the group duration on each retained operand. Receiving a count
doesn't end a group loan; a retained view can outlast drain.

**Entry decision:** [a scoped callback](design/names.md#when-a-write-survives-failure)
is sufficient for the monitoring update. [The negative controls](comparisons.md#does-an-entry-error-undo-a-write)
separate exclusive access from invocation count. Check mandatory
projection and all-path yield guarantees separately.

**Refill decision:** [search twice](design/iteration.md#search-twice-without-losing-the-next-record)
with caller-driven reads. A concrete cursor can lend its retained match.
An extracted projection cannot export its visit's temporary, even through
an error. The [controls](comparisons.md#can-the-next-search-reuse-the-buffer)
distinguish these cases. A result-valued loop alone cannot establish a
stop guarantee for push-only producers.

### Recovering a transfer

The [spooler](design/spool.md) distinguishes refusal with the original
batch from a lost acknowledgement after handoff. The draft uses exhaustive
matching rather than automatic retry. [Swift and C++ controls](comparisons.md#cancel-a-queue-submission) show why a stop
request alone cannot return ownership. The client must await the outcome.

### Reading a callback contract

Before the Design 8 receiver change, two fresh coding agents saw the programs, pocket reference and [reader
questions](design/reader.md) without the answers. Both matched eight of
nine expected decisions. Both accepted returning an existing captured view
through a generic callback, but rejected creating a new view of a capture.
The [revised rule](design/candidate.md#pocket-reference) distinguishes what
the callback may return from what a generic wrapper can forward.

A fresh agent given the revision matched all eleven decisions, including
two new transfer cases. Its decoder edit still lacked a consuming call
marker for a method whose signature was absent. The sheet now supplies
that signature. The [proposed repairs](design/callback-edits.md#repairs-for-the-three-programs)
parse under the review grammar. No human usability or semantic validation
follows from these results. The working rule still rejects a captured view even when an implementation
could prove the backing survives.

### Current compiler evidence to retain

The following criteria belong to the current implementation. They are
controls for later qualification, not a second work queue. A known
soundness bug, wrong result or lost cleanup still warrants immediate repair.

| Area | Qualification criteria |
| --- | --- |
| [Cross-module contracts](#open-contracts) | Each decision below has a documented guarantee or explicit limit, an executable caller and a counterexample. |
| [Edit latency at scale](#editing-a-dependency) | Measure cold build, warm check, peak memory and median/p90 diagnostics as dependency counts grow. Keep three-package p90 below 16 ms and match fresh results after body edits, inferred effect changes and undo. Compare rust-analyzer and gopls with delivery and debounce recorded. |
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

These questions remain open in the current model. Use them to challenge
candidate designs. Neither is a prerequisite for starting the redesign.

1. **Read failure.** Specify [buffer contents and source position](stdlib.md#stdio)
   after short reads and errors. Compare direct input with a decoder that
   consumes bytes before rejecting a frame. A delivered count alone
   cannot establish safe retry.
2. **Reduction reproducibility.** Decide whether `.FixedTree` requires
   identical grouping across backends or only independence from worker
   count. Use non-associative inputs that distinguish the two.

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

## Native tail-call optimization plan

Vero [does not guarantee tail-call elimination](spec/04-control-and-errors.md#recursion-and-stack-bounds).
The [stack tests](../tests/drop.rs) run the [ledger scanner](../tests/fixtures/scan_cleanup/main.vro)
through 65,536 entries on a 512 KiB stack, using direct and mutually
recursive calls on both success and refusal. Preserve pending defers,
caller-owned backing storage and destruction order when optimizing.
Indirect calls and other calling conventions need separate evidence.

## Editing a dependency

[Ledger’s batch edit](../examples/ledger/README.md#retry-a-batch) rolls back
the book on failure, but an input source may have advanced. Similarly,
[output recovery](comparisons.md#distinguish-cleanup-from-completion)
must account for bytes already accepted.
The [caller regression](../tests/e2e_apps.rs) checks that an imported
label keeps its backing live and that moving its use clears the diagnostic.

On an M3 Max with LLVM 23.1.7, the optimized Ledger CLI processed 20,000
postings in 5.33 ms before the change (`8d10d25`) and 5.36 ms afterward
(`bf5927c`). These are medians of 30 alternating pairs with output sent to
the null device. The middle half of paired differences ranged from
−0.01 to +0.09 ms. A malformed final posting also showed no clear change.

A warm `vero check` took 2.07 ms. Changing a validation condition in the
imported parser took 23.82 ms, close to 23.65 ms with `--no-cache`. In a
separate instrumented run, registering built-ins took 12.93 ms and parsing
the five source files took 0.38 ms. The editor
now reuses the initial built-ins. A one-shot CLI check still prepares them
on a cache miss.

The [CLI regression](../tests/incremental_cache.rs) checks a target that
imports 12 of 32 sibling modules. It records cold, warm and unrelated-edit
check times and compares diagnostics after a reachable edit with `--no-cache`.
An unchanged [cache hit](spec/09-representation-and-tooling.md#local-caches)
skips parsing and type checking, not directory discovery.

```sh
cargo test --locked --release --test incremental_cache large_package -- --nocapture
```

The [editor regression](../tests/incremental_lsp/edit_latency.rs) opens three
packages and changes an unsaved helper so that a call from `Drop` can suspend.
The server must diagnose the caller even though the helper’s written signature
has not changed. Undo must clear the diagnostic and navigation must follow
the current source.

The server prepares built-ins once per session, before loading any package
declarations into the checker. Each check copies that initial state, then
checks the current program. No user declarations or inferred effects carry
over from an earlier revision through this copy.

On the M3 Max, median time to diagnostics for a body edit fell from
33.17 to 9.73 ms (p90 36.00 to 10.33 ms) over 30 fresh sessions per
revision, `6ac3d7f` and `1207d4b`. The trade-off is retaining an additional
copy of the initial checker. In two separate Ledger trials with two files
open, peak server memory rose by about 3 MiB. To measure edit latency, run:

```sh
cargo test --locked --release --test incremental_lsp measure_edit_latency -- --ignored --nocapture
```
