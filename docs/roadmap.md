# Vero roadmap

Vero v0.0.1 is experimental and unreleased. The [specification](spec/README.md)
defines the language and the [standard library](stdlib.md) defines API
behavior and cost. This page tracks what the compiler implements, what
the tests cover and where the two still differ.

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

## Current priorities

Fix unsoundness, wrong results, lost cleanup and stale diagnostics first.
Otherwise prioritize decisions that affect many callers and will be hard
to change after release. A missing guarantee outranks a convenience API.
Use an existing application to distinguish alternatives, then stop once
the result settles the decision.

### What would keep a team from choosing Vero?

1. **Reasoning about code across modules.** Vero checks who may use
   storage, but a service author also needs to know which writes another
   task can observe. A parser author needs to know what input survives an
   error. Resolve the [open contracts](#open-contracts) before adding
   syntax. For ordinary edits, compare extracted helpers with Rust, Swift
   and Mojo: which loans, captures or type arguments must callers repeat?
   Remove annotations only when the public interface still explains both
   an accepted edit and its rejected counterpart.
2. **Feedback as the codebase grows.** [Session reuse](#editing-a-dependency)
   avoids preparing built-ins again; it does not make body checking
   incremental. Measure body edits, inferred effect changes and undo as
   dependency counts grow. Compare cached and fresh diagnostics, navigation
   and native results. Track cold build, warm check, median and p90 edit
   latency and peak memory. Keep the three-package p90 target below 16 ms.
   Compare rust-analyzer and gopls with delivery mode and debounce recorded.
   Profile before choosing which checked facts to reuse.
3. **Library coverage for complete workflows.** Trace a request through
   parsing, indexing, I/O and recovery. Compare against Go and Rust for
   copies, error conversions, lost progress and cleanup. Prefer a reusable
   contract over a new helper per example. Revisit borrowed map insertion
   only if profiling identifies a material cost or multiple callers cannot
   express the required failure behavior.
4. **Predictable native cost.** Compare a whole CLI with Rust and Go on
   identical valid and late-failing inputs. Measure wall time, allocation
   and peak memory. For services add throughput, tail latency and
   cancellation under load. For compute compare with Mojo and C++ under
   matching overflow and rounding rules. Optimize a kernel when its cost
   matters to the application and the [semantic gates](#language-design-review)
   still pass.
5. **Adoption outside this checkout.** Native builds require Rust and
   LLVM/MLIR 23. Check the [installation path](../README.md#install-and-run)
   on clean hosts, including recovery from missing tools, opening a package
   in an editor and changing a dependency. Count undocumented steps and
   compare time to a first working edit with Go and Zig. Keep device
   qualification separate from native readiness.

For each [comparison](comparisons.md#compare-by-workload), record the
inputs, toolchains, output oracle, spread across runs and change in caller
code. Explain differences in guarantees rather than ranking unlike programs.

### Open contracts

These are decisions to review, not additional language guarantees.

- **First: host task visibility.** [Structured concurrency](spec/08-concurrency-and-compute.md#structured-concurrency)
  defines task lifetimes. Specify which writes become visible at admission,
  join and scope exit, including typed failure, cleanup and descendants.
  Compare [Rust join](https://doc.rust-lang.org/std/thread/struct.JoinHandle.html#method.join)
  and [Go synchronization](https://go.dev/ref/mem). The [scope regression](../tests/scope_gate3.rs)
  observes cleanup after a failed task joins but rejects access to a
  descendant’s scratch storage before drain. Passing runs cannot prove
  a memory model.

  Proposed minimum: writes before a successful spawn publishes its captures
  become visible to the child. A join makes the joined task’s writes and
  cleanup visible to the caller, not those of unfinished descendants.
  Drain covers all admitted descendants and abandoned-result cleanup.
  None of these visibility rules creates a new right to access storage.
  The [host scheduler](../src/backend/runtime_sched.rs) currently checks
  completion under the scope lock, both on immediate return and after
  waiting. Do not turn incidental ordering from that lock into a promise.
  Review lock handoff and channel delivery separately; freeing queue
  capacity need not mean that the receiver processed the item.
- **Read failure.** [Read and read_exact](stdlib.md#stdio) distinguish a
  positive short read from failure. Decide what callers may infer about
  buffer contents and source position after an error. Compare a direct
  read with a decoder that consumes input before rejecting a frame.
  A delivered-byte count alone cannot establish that retry is safe.
- **Reduction reproducibility.** Worker-count independence for
  `.FixedTree` does not settle whether different backends must use the
  same grouping. Compare non-associative inputs before committing to a
  portable tree or changing lowering.

### Focused implementation work

- **Keep view checks precise across modules.** Extract a helper, call it
  through a trait or return a view through a wrapper. The caller must keep
  every possible backing alive, including a view written before a later
  failure. [Direct field reads](../tests/checker.rs), [read-only
  regional getters](../tests/regions.rs), and declared [view-struct field
  sources](spec/02-ownership-and-borrowing.md#component-result-sources) can
  leave unrelated backing free for reuse. Fields without declared sources,
  whole-record calls and indirect access can still keep every dependency
  live. [Cursor tests](../tests/regions.rs) cover copying a view out of
  scratch before failure and clearing the slot afterward.
  [Regional writeback sources](spec/02-ownership-and-borrowing.md#regional-writeback-sources)
  let one method update two private regions without tying their backing
  together. [Tests](../tests/regions.rs) cover [paired updates](design-witnesses.md#paired-regional-updates)
  on both exits, writes through helpers and span cells, and the loss of
  precision when a wrapper publishes a common bound.
- **Keep edits local.** Moving a callback should not force callers to
  repeat type annotations. Editing an imported helper should refresh
  diagnostics in its callers.
  Compare [incremental checks](#editing-a-dependency) with fresh checks,
  including edits that change an inferred effect but no written signature.
  A diagnostic should identify both the failing use and the declaration,
  loan or capture that explains it.
- **Vectorize checked reductions without changing results.** Native SIMD
  already uses vector reductions for integer minima and maxima. Checked
  integer sums still add lanes in order. A faster implementation must
  preserve intermediate overflow traps, even when the final sum fits.
  Strict floating-point sums must preserve rounding order.
- **Measure load and qualify hardware.** Blocked-I/O cancellation and mixed
  socket load have regression tests. Sustaining 100,000 concurrent
  connections is a measurement goal, not a supported capacity. CUDA and
  hardware Vulkan still need device runs for correctness and completion.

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
The [test guide](../tests/README.md) lists the suites.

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
