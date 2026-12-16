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

## Development goals

The release checks above establish whether a developer can use Vero from
source. These goals guide what to improve between releases:

- **Make everyday code easier to change.** Use parsers, CLIs and larger
  [applications](specimens/README.md) to find where extracting a helper
  forces a copy, obscures a failure or requires new annotations. Compare
  language changes with simpler library or diagnostic fixes.
- **Make standard APIs predictable.** Compare related operations across
  text, collections and I/O. Callers should know when storage grows, who
  owns a result and what remains usable after an error.
- **Keep compiler and tools consistent.** Share checked facts across
  consumers. An editor working on unsaved code should give the same
  answer as the CLI checking that version from disk.
- **Track cost from edit to execution.** Compare build latency, throughput
  and memory with earlier revisions and other languages on the same
  workload. Investigate differences before choosing an optimization.

## Current priorities

**Next: separate posting from reporting.** Use Ledger to compare Vero,
Rust and Go on the same failure: the book has committed, but writing the
report stops halfway through a label. Recover without posting twice,
duplicating output or assuming that flushing means durable storage. Check
which state a caller must keep and how the API communicates that obligation.

### Evidence from Ledger

[Ledger’s batch edit](../examples/ledger/README.md#retry-a-batch) moved
the CLI’s parse-and-post loop behind a package interface. On a returned
error the book rolls back, but an input source may have advanced. The
[store tests](../examples/ledger/src/store/store_test.vro) exercise a
corrected retry. The signature distinguishes input and posting errors;
callers still need the documentation to know how much to replay.

A [second caller](../tests/e2e_apps.rs) extracts a label through an
imported helper. The editor and CLI must point to the update, the loan
and the later use. Moving that use before the update must clear the error.

On an M3 Max with LLVM 23.1.7, the optimized Ledger CLI processed 20,000
postings in 5.33 ms before the change (`8d10d25`) and 5.36 ms afterward
(`bf5927c`). These are medians of 30 alternating pairs with output sent to
the null device. The middle half of paired differences ranged from
−0.01 to +0.09 ms. A malformed final posting also showed no clear change.

A warm `vero check` took 2.07 ms. Changing a validation condition in the
imported parser took 23.82 ms, close to 23.65 ms with `--no-cache`. In a
separate instrumented run, registering built-ins took 12.93 ms and parsing
the five source files took 0.38 ms. The [editor](#editing-a-dependency)
now reuses the initial built-ins. A one-shot CLI check still prepares them
on a cache miss.

The [partial-write comparison](comparisons.md#distinguish-cleanup-from-completion)
shows why a retry cannot always replay the whole input. An imported
[helper](../tests/io.rs) can leave the caller with just the unaccepted
bytes, including a suffix that is not valid UTF-8 on its own.

Use the application edit to assess the language and tools together:

| Area | What to check |
| --- | --- |
| Language design | Can a caller tell which inputs the book retains and what changes on failure? Extract a label helper and check that retaining its result keeps the required owner alive. Compare an accepted edit with a rejected one and its repair. |
| Standard library | Trace splitting, trimming, integer parsing, collection growth and buffered output. Identify where the caller must copy text, translate errors or repeat validation. Check the [API contracts](stdlib.md) before proposing a change. |
| Compiler architecture | Trace a changed helper through the [checked program](spec/09-representation-and-tooling.md#one-authoritative-checked-program). If inspection, diagnostics and native execution disagree, fix the fact they share rather than teaching each consumer to infer it. |
| Editor and CLI | Change the imported helper without saving, navigate to its declaration and undo the edit. After saving each version, compare caller diagnostics with a [fresh check](#editing-a-dependency). |
| Performance | Measure cold builds, warm checks and time to feedback after the edit. For large batches, compare throughput and peak memory against the previous revision and an [equivalent implementation](comparisons.md#compare-by-workload) with the same validation, output and failure behavior. |
| Application readiness | From a source install outside the compiler checkout, use the guide to build, inspect and test the package. Verify the book’s state after failure, the CLI’s exit status and both output streams. Record any step that required reading compiler source. |

Record what the edit exposed, what changed for the caller and what remains
unverified. A compiler regression test can settle a defect without answering
whether the resulting API is easy to use.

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
