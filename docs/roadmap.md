# Vero roadmap

Vero v0.0.1 is experimental and unreleased. The [specification](spec/README.md)
defines the language and the [standard library](stdlib.md) defines API
behavior and cost. The compiler implements a growing subset. Start with the [runnable examples](../examples/README.md)
for small programs or the [specimens](specimens/README.md) for complete applications.

## Current priorities

- **Preserve view lifetimes across abstraction boundaries.** Extract a helper,
  wrap its result, or call it through a trait. The caller should retain the
  necessary backing storage without keeping unrelated owners alive. Check
  both the returned value and any writes completed before failure.
  [Writeback tests](../tests/checker.rs) cover a helper that writes through
  a wrapped slice of `rows[i]` and then fails. A saved view of the written
  column keeps its owner alive even when the row is unknown. A view of
  a neighboring column outside the slice does not. Nested writable
  descriptors (`MutSpan[Wrap]`, `MutSpan[MutSpan[Str]]`, and multi-span
  aggregates) retain written and rebound backing without leaving sibling
  buffers exclusively borrowed for reads, and reject undeclared, local,
  or self-referential rebinds into parameters—including through imported
  generic, trait, `dyn`, and function-pointer helpers that fail after
  writing.
  [Scoped loop tests](../tests/each.rs) cover returning slices of read-only
  captures and advancing a shared cursor before returning a field. If an
  earlier visit could have swapped cursor fields, the result keeps both
  possible sources alive. [Regional tests](../tests/regions.rs) check that a
  saved view keeps its backing alive after the last receiver use and that
  cleanup can update a disjoint region. A visitor can update an owned
  region before borrowing it for the result. A deferred write to that
  region conflicts with the saved loan. For cursors that copy shared views
  between regions, an inherited result keeps every possible incoming backing
  alive without borrowing the cursor. A broad result also keeps its region
  borrowed. A regional method can leave a mutable scratch span outside
  its grants and reuse it while the result is live. A visitor can also
  update scratch during traversal and cleanup if it returns a shared field
  from a separate read-only region. The result tracks the incoming owner
  even if the field was reassigned before traversal. Regional methods can
  also rebind the result field during traversal when their writeback
  contracts keep the shared fields independent of scratch. A method that
  can copy a view from exclusive scratch into those fields still blocks
  this proof.
- **Make traversal predictable on early exit.** A stopped producer must not
  advance again during cleanup. The [traversal tests](../tests/each.rs) cover
  direct calls, inline filters, and chains of locally named scoped adapters.
  They check `break` and early `return` after `.Stop`, including producer
  cleanup on a fallible stream. Nested forwarding loops can return `.Stop`
  or the checked decision itself. Cleanup that can run after a stop rejects
  unresolved callbacks and trait calls. When `if` or `match` selects an
  immutable function pointer, the checker accounts for every possible target
  in both cleanup and [suspension checks](../tests/sync_time.rs).
  [JSON cursor tests](../tests/json.rs)
  cover explicit `next()` calls on both item and member cursors, including
  calls through helpers. Preserving custom logical cursor state across
  ordinary field mutations remains a producer obligation; [traversal
  tests](../tests/each.rs) qualify using regions and disjoint exclusive
  access when compile-time isolation between traversal and cleanup is
  desired, alongside deferred consumed-buffer scrubbing and non-consuming
  parse recovery.
- **Keep ordinary programs easy to change.** Use parsers, collection operations
  and callbacks to test how much type information a caller has to repeat.
  [Callback tests](../tests/closures.rs) and [range tests](../tests/each.rs)
  cover inlining a typed literal, range or array after an unannotated closure.
  [Array and branch tests](../tests/ergonomics.rs) check that inferring
  an earlier value from a later one preserves scope and evaluation order.
  Nested array cases cover row order, length mismatches and numeric overflow,
  including when a later row supplies an earlier callback’s parameter type.
  Tuple cases split type information across rows and conditional arms.
  Result cases check independent success and error types and reject missing payload types.
  [Scoped closure tests](../tests/closures.rs) also cover binding a closure
  locally and reusing it across modules, including nested callbacks whose
  concrete environments differ between callers.
  Diagnostics should identify the conflicting argument, missing case or
  backing source and point to the declaration that matters. Writeback,
  closure-capture, task-scope, and GPU-escape V1005 diagnostics, regional
  receiver V1003 diagnostics, call-argument and trait-bound diagnostics, and
  non-exhaustive match diagnostics now cite their backing source,
  registrar/admission site, or callee/parameter/variant declaration in
  related spans.
- **Verify each execution target separately.** Priorities include cancellation
  during blocked I/O, scheduler behavior under load, and hardware validation
  for CUDA and Vulkan. Software execution alone cannot establish device behavior.

## Implementation and qualification

The compiler resolves a program once and lowers the [checked program](spec/09-representation-and-tooling.md#one-authoritative-checked-program)
through MLIR and LLVM. [Install from source](../README.md#install-and-run)
with Rust and Cargo. Native execution requires `rustc` and the LLVM 23
`mlir-opt`, `mlir-translate`, `llvm-link`, `opt`, `clang` and `llvm-ar` tools.

| v0.0.1 target | Evidence |
| --- | --- |
| CPU on macOS arm64 and Linux x86-64 | Qualified native hosts with LLVM 23. |
| Metal on Apple Silicon | Tested on hardware. |
| Vulkan on Linux | Tested on Lavapipe (software), including [transpose](specimens/gpu-transpose/README.md). |
| CUDA and hardware Vulkan | Experimental. Software tests and code generation do not establish hardware support. |

The following tests cover specific workloads, not every combination of
features or targets.

| Area | What the tests exercise |
| --- | --- |
| Ownership and cleanup | [Backing and writeback dependencies](../tests/checker.rs), [independent callback results](../tests/closures.rs), [partial moves and destruction](../tests/drop.rs), [span reborrows](../tests/span_reborrow.rs) and [conditional, guaranteed, indexed and `defer` accessor bodies](../tests/accessors.rs). |
| Generic code | [Bounds and inference](../tests/generics.rs), [variadic packs](../tests/variadic_packs.rs), [scoped and owned callable parameters and captures](../tests/closures.rs), [erased dispatch](../tests/erasure.rs) and [opaque results](../tests/opaque.rs). |
| Collections and layout | [List and arena storage](../tests/arena_list.rs), [list sizing, span copies and allocation refusal](../tests/stdlib_modules.rs), [streaming formatting adapters and float parsing](../tests/fmt_parse.rs), [stable text and byte line cursors](../tests/text_set_env.rs), [map entries, churn compaction and capacity](../tests/map_gate2.rs), [pool identity](../tests/pool.rs) and [table columns](../tests/table.rs). |
| Applications | [JSON codecs](../tests/json_codec.rs), [a directory inventory](../tests/fixtures/inventory/README.md), [buffered output and failure recovery](../tests/fixtures/buffered_writer.vro), [journal recovery](../tests/append_journal.rs) and [a multi-package server](../tests/kv_server.rs). |
| Hosted tasks | [Admission, cancellation and drain](../tests/scope_gate3.rs), [channels](../tests/mutex_channel.rs) and [socket readiness and blocked-I/O cancellation](../tests/net_io.rs) (UDP receive, close/reopen descriptor reuse, early scope exit, and mixed load) with kqueue on macOS and epoll on Linux. |
| Compute | [Packed SIMD storage, vectorized SSA operations and direct lane stores for stable in-place replacements](../tests/compute_foundation/simd.rs), [portable wrapping arithmetic and population counts](../tests/fixtures/integer_bits.vro), [compile-time subranges and checked index conversions](../tests/compute_foundation.rs), [portable operations](../tests/compute.rs), [kernel specialization](../tests/gpu_compute.rs) and [device completion](../tests/gpu_gate4.rs). |
| Native interfaces | [C layout, callbacks, linking and owner-backed spans](../tests/ffi.rs). Raw loads and stores of potentially view-bearing values are not supported. |
| Tools | [Formatting](../tests/fmt.rs), [CLI tooling and block-local imports](../tests/cli_tooling.rs), [target-scoped checks and inspection](../tests/incremental_cache.rs), [dependency edits, completion, workspace symbols, cross-file rename and LSP](../tests/incremental_lsp.rs), and [end-to-end applications](../tests/e2e_apps.rs). References cover loaded analyses. Rename supports plain `let` and `var` locals as well as unambiguously resolved package declarations and struct fields across participating files. |

Start a package with `vero init` or use [Ledger](../examples/ledger/README.md)
to try `vero check --all`, `vero test --list`, `vero test` and `vero build --opt 0`
across modules. Editors launch `vero lsp` over stdio. The [editor guide](../editors/README.md)
distinguishes grammar and language server checks from testing in an editor.

For a compiler change, start with a complete caller and an edit that should
fail. Check the diagnostic at the intended operation. Run valid programs
through the relevant [CLI commands](spec/09-representation-and-tooling.md#project-and-target-selection),
including cleanup and recovery paths. The [test guide](../tests/README.md)
explains how to reproduce the checks.

## Language design review

Four cross-module cases test whether the public contract supplies enough
information to check a caller without reading a dependency’s implementation.
Keep both sides of each case when changing a rule.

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
The [ledger scanner](../tests/fixtures/scan_cleanup/main.vro) and
[stack tests](../tests/drop.rs) exercise direct and mutually recursive calls
with a bounded stack. Preserve pending defers, caller-owned backing storage
and destruction order when optimizing. Indirect calls and other calling
conventions need separate evidence.

## Editing a dependency

The [CLI regression](../tests/incremental_cache.rs) checks a target that
imports 12 of 32 sibling modules. It records cold, warm and unrelated-edit
check times and compares diagnostics after a reachable edit with `--no-cache`.
Package discovery still visits the source tree. A [cache hit](spec/09-representation-and-tooling.md#local-caches)
skips parsing and type checking, not directory discovery.

```sh
cargo test --locked --release --test incremental_cache large_package -- --nocapture
```

The [editor regression](../tests/incremental_lsp/edit_latency.rs) opens three
packages and changes an unsaved helper so that a call from `Drop` can suspend.
The server must diagnose the caller even though the helper’s written signature
has not changed. Undo must clear the diagnostic and navigation must follow
the current source. Compare incremental results with a full check before
optimizing which open targets are rechecked.

To measure this workload, run:

```sh
cargo test --locked --release --test incremental_lsp measure_edit_latency -- --ignored --nocapture
```
