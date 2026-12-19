# Vero roadmap

Vero is experimental and unreleased. Start with the [active sprint](#active-sprint--days).
For today's compiler, see [implementation and qualification](#implementation-and-qualification)
and [release criteria](#what-would-make-v001-ready).

## Current priorities

The [language redesign](design/README.md) is the active project. Start
from the [constitution](constitution.md), not the compiler's grammar.
The current specification still governs programs built with this checkout.
**[Design 10](design/candidate.md#language-boundary) is adopted.** Implement it
across complete programs. Revise a rule when an actual program exposes
a problem, not to accommodate the current compiler.

### Engineering roadmap · months

| Stage | Exit decision |
| --- | --- |
| I. Alternatives | Compare the same command, library and service across [three language designs](design/README.md). |
| II. Synthesis | Choose one set of rules for ordinary code and explicit control. |
| III. Language finalization | Review the [language baseline](design/candidate.md#language-boundary) as a unit. Each public operation must explain access, failure, retention and cost without relying on its implementation. |
| **IV. Implementation (active)** | Migrate the compiler, specification, standard library and callers together. Qualify the [same programs](design/README.md#same-work-same-observations) and their failure paths. |

### Language simplification · weeks

Start each sprint with code a Vero programmer should no longer have
to write, or a rule they should no longer have to learn. Show the
complete caller before and after an edit across modules. Preserve
observable ownership, failure, cleanup and cost. A smaller example
doesn't count if the same complexity moved into a helper or compiler
exception.

1. **Errors and cleanup.** Remove repeated translation at command and
   library boundaries. Keep context that changes how a caller recovers.
2. **Ownership.** Check which annotations communicate a real transfer
   or retained dependency. Eliminate ones the interface already settles.
3. **Generics and traits.** Use the same operation directly and through
   a bound. Remove special cases that make callers spell it differently.
4. **Standard library.** Consolidate operations with the same ownership,
   allocation and failure contract. Keep materially different choices.
5. **Syntax.** Reread the resulting applications together. Prefer
   removing a rule over adding a shorter spelling for a workaround.

Use the [qualification criteria](#current-compiler-evidence-to-retain)
to check each change. Tooling, installation and benchmarks support these
decisions; they don't set the next sprint unless a real caller is blocked
or a correctness, safety or material performance regression is found.

### Active sprint · days

**Make borrowed data usable across library boundaries.** A module
should be able to hide the storage of a record without forcing callers
to copy it or leaking a borrow. Prioritize correctness of the published
interface over shorter syntax or more special collection methods.

1. **Shared projections (implemented).** Check the same field as a concrete
   and a generic view. Reject escapes through success, failure, a saved
   copy or an indirect field. See [read accessors](#read-accessors).
2. **Independent mutable regions (implemented).** An imported page
   lends its counter while a generic callback reads the payload. On
   failure the caller's deferred increment precedes the provider's
   doubling. Replacing the disjoint payload frees its old backing;
   leaving the descriptor in place keeps the backing borrowed.
3. **Shared descriptor replacement (implemented).** A generic helper
   replaces a route name during failure cleanup. Provider cleanup copies
   it into another private field. Swapping those fields preserves the
   caller contract. An indexed span edit checks that the actual record
   retains the replacement, not just the temporary span.
4. **Regional writeback (implemented).** A single named grant confines
   replacement to that region. Later use of the other field does not
   retain the replacement. Provider cleanup cannot copy it outside the
   grant.
5. **Multiple destinations.** Check how a provider could publish a
   replacement through a second mutable argument or writable referent
   during cleanup. Keep those cases unsupported until callers can
   account for every surviving destination from the interface.

### Read accessors

A [generic field and a borrowed page](../tests/accessors.rs) can now
expose read-only places without copying their contents. The checker
tracks every view in the projected type as it does incoming parameters,
but ends the loan at the accessor boundary. A snapshot survives;
returning the descriptor or keeping it in an outer binding does not.
The provider's private field paths are not part of the proof.

[Associated bounds](../tests/generics.rs) also use one rule: a reader,
writer and application trait declaring `type Error: Storable` reject the
same unconstrained projection at the binding. The checker no longer
needs a list of special I/O traits.

### Exact reads

One [checked loop](../stdlib/read_exact.vro) now serves all readers.
[An imported frame reader](../tests/stdlib_breadth.rs) accepts stdin,
a buffer, TCP and a custom source. A short frame yields `UnexpectedEof`;
a source error with that name yields `Read(UnexpectedEof)`. The removed
native methods flattened those outcomes. Standard wildcard imports now
find traits in module exports rather than a list of three output traits.
This makes `import std.io.*` bring `Read` into scope for a buffered
reader unless an explicit name shadows it.

### Buffered progress

The [writer](../stdlib/buffer.vro) uses [the same retry loop](../stdlib/write_all_progress.vro)
as other progress-aware callers. A short write advances a view rather
than shifting the remaining bytes. Only an interrupted drain can require
one suffix move. [Tests](../tests/fixtures/buffered_writer.vro) distinguish
a stall, an error on the last accepted byte and a retry, including a
switch to ordinary flush with a different error type.

A Darwin arm64 stress case drained 64 full 8 KiB buffers into a sink
that checked and accepted one byte at a time. Median process time fell
from 27.3 to 2.9 ms over eight alternating pairs after two warmups.
This isolates short writes, not file or socket throughput.

### Word counting and buffered output

[Frequency](../examples/frequency/src/lib.vro) borrows an existing count
once. On a miss, copying the word and calling `try_insert` directly cuts
three hashes to two. A rebuild can still probe multiple buckets. The
[allocation tests](../src/backend/map_tests.rs) refuse both key storage
and table growth. No new map operation was needed.

Output mattered more. [`buffer.stdout()?`](stdlib.md#writer) returns
only an allocation error on refusal because it acquires the handle itself.
Frequency, Ledger, Logscope and Inventory explicitly flush the result.

On Darwin arm64, 12 alternating pairs after two warmups read 150,000
distinct words from a file and wrote identical ordered counts to a file.
Direct insertion alone changed median elapsed time from 691 to 686 ms.
In a separate comparison against the original command, direct insertion
plus buffering changed 766 ms (705–917) to 37 ms (33–50). For 250,000
lines of `red blue red tea`, both medians were about 23 ms. These are
whole commands, not map timings or durable writes.

### Consuming receivers

[Logscope](../examples/logscope/src/main/main.vro) merges each pair
in argument order without assigning the first result back to the batch.
A failed first merge wins even if the worker also fails. The batch owns
its summary: a merge may consume it without returning a replacement.
Changing the receiver to `mut self` would leave a borrowed field empty
on that exit. The checker now points to the borrowing parameter as well
as the move and explains why ownership matters.

### Generic error conversions

[Ledger's input source](../examples/ledger/src/main/main_test.vro) can
report the same `LedgerError.BalanceOverflow` as a posting. Both failures
roll back the batch. The caller can still tell them apart because
`post_batch` explicitly wraps input errors and only posting errors use
`@from`. Marking both variants is rejected in either order. The diagnostic
names the conflicting types and points to both variants.

### Discarding rejected owners

A [Logscope scan](../examples/logscope/src/main/main.vro) now returns
counts or one text buffer. Only the batch needs a list. Reserving a slot
before moving a nonempty result removes the per-file list allocation and
the handler that discarded a rejected buffer. The command still reports
the path and line on bad input. When an operation really does return an
unaccepted owner, `catch (e, _)` makes the discard explicit. A generic
provider returning a drop-counted owner alongside an error dropped it
once before the handler's failure reached the caller.

### Report ownership

[Logscope](../examples/logscope/src/output/lib.vro) borrows a table sink
or a JSON writer. The JSON helper writes one array, not necessarily a
whole document. Its caller can nest the report, finish the document or
recover the sink after failure. [Output tests](../examples/logscope/src/output/output_test.vro)
distinguish a failed drain during rendering from a failed flush after
completion. Both attempt the write once. The standard writer now uses
one `Display` path for punctuation, booleans and numbers; strings still
need JSON escaping.

### Generic output

An imported Ledger statement needed only `S: TextSink` and returned
`S.Error`. A builder, a buffered writer, stdout and a file accepted the
same helper. Removing the buffer previously broke the latter two calls.
[Native outputs](stdlib.md#printing) now use the same write operation
for text and bytes. Default printing no longer needs a private stdout
type. A provider checked against [`Write` alone](../tests/variadic_packs.rs)
still uses the byte contract even if the concrete type also accepts text.

### Ownership at constructors

[Parenthesized variant arguments](spec/02-ownership-and-borrowing.md#three-parameter-intents)
follow the same transfer rule as consuming functions. Extracting
`.Input(take e)` into `wrap(take e)` does not change who owns the error.
The [constructor tests](../tests/ergonomics.rs) check generic and concrete
payloads, result inference across branches, reuse after transfer and
cleanup when a later argument fails.

### Batch errors and borrowing

[Ledger](../examples/ledger/README.md#retry-a-batch) now reports batch and
output errors directly from `fn main()`. Only usage belongs to the command.
The library can still return a private, owned input failure without making
it printable. A typed helper that tries to propagate the wrong error now
gets both type names, not a request for a “compatible Result or Option”.

The public API still exposes `E: Storable` through `BatchError[E]` and
`from self` on both view accessors. None needs a repeated annotation.
The [caller checks](../tests/e2e_apps.rs) cover the live label conflict,
repair and command failures.

### Reduction order checks

The [momentum edit and integer control](design/compute.md#can-an-imported-helper-promise-the-same-total)
matched adjacent pairing on CPU and Metal on macOS arm64, and on CPU
and software Vulkan (Lavapipe) in a Linux amd64 container. Both runs used
LLVM 23, optimization levels 0 and 2, and `VERO_WORKERS` set to 1 and 4.
The integer control checked 0, 1, 2, 3, 5, 7, 15, each power of two
from 32 through 1024 and its two neighbors, and 8195 elements.

This checks the current implementations, not CUDA or physical Vulkan
hardware. The [CPU](../tests/compute.rs) and [device](../tests/gpu_compute.rs)
suites also check empty inputs, seed handling and floating-point cases.
The exact cross-target grouping rule remains a proposal.

### Input recovery

The [warning policy](../tests/stdlib_modules.rs) takes `Stdin` and
creates its own cursor. It can skip malformed records and preserve the
first longest match across them. An oversized record stops the command
without output, even if it also contains invalid text. A generic
`LineSource` doesn't guarantee progress on error. Repeating `max_by`
would also discard the earlier winner. Neither caller needs a new error
type or a generic retry operation.

On macOS arm64 a nonblocking socket delivered a complete record and a
prefix before a read fault. Only the complete record was ranked. The
cursor repeated the fault rather than treating the prefix as a final
line. [Frequency](../examples/frequency/src/main/main.vro) stopped without
output on either a late decoding error or a read fault. Both standard
library suites and the counter ran under ASan and UBSan, without leak
detection. The [buffered byte tests](../tests/stdlib_breadth.rs) check
a different contract: deliver the copied prefix before reporting the
deferred error once.

### Independent use

The [source install check](../tests/README.md#verify-a-checkout) passed
on macOS arm64 and in a clean Linux amd64 container with Rust 1.100.1
and LLVM 23. Both ran the generated package, Ledger and Logscope outside
the checkout. Extracting the greeting into a submodule and adding a
required parameter produced V1010 at the call with the parameter as a
related location. Restoring the signature cleared the error.

On macOS the installed language server agreed with the CLI on the edit
and repair. With an explicit missing LLVM directory, checking and
formatting still worked and native build reported V0606 with tool setup
instructions. These editor and missing-tool checks were not repeated on
Linux. This is local qualification, not an independent user study.

### Service cleanup comparison

The [KV server](specimens/kv-server/README.md) uses channels, not TCP.
Moving dispatch into a submodule preserved the original value after a
bad checksum. Closing the reply receiver after a successful write returned
the unaccepted acknowledgement without rolling back storage. The owned
lookup result survived store destruction. The [integration tests](../tests/kv_server.rs)
also cover cancellation of a parked worker and rejection of a borrowed
command payload.

Against `e9ef7c0`, borrowing the existing request key removed both
arena allocations and frees in the four-request flow (instrumented runtime).
This does not count text or channel allocations. On macOS arm64, LLVM 23,
opt 2, two workers, 12 alternating samples after two warmups:

| Median ms (min–max) | Same module with arena | Imported handler without arena |
| --- | --- | --- |
| CLI check after checksum expression edit | 142 (135–180) | 139 (134–162) |
| Build after check | 422 (355–634) | 428 (341–721) |
| Process with 10,000 additional sequential hit round trips | 371 (190–509) | 357 (285–488) |

Each hit checked the returned value. Process times include startup and
drain, not individual request percentiles. The ranges overlap and the two
changes were measured together; there is no isolated latency claim.

### Key update measurements

Compared `732a2a4` with `20b2484` on macOS arm64, LLVM 23, `--opt 2`,
in separate application roots. Alternated revisions and checked exact
output. Times below are median milliseconds, baseline → changed.

| Application | Warm check (9) | Warm build (9) | Rebuild after repeated helper edit (6) | Process (40, min–max) |
| --- | --- | --- | --- | --- |
| Frequency | 5.43 → 5.11 | 52.19 → 55.10 | 49.48 → 49.06 | 29.62 (28.24–31.37) → 24.46 (23.47–27.87) |
| Logscope | 5.80 → 5.74 | 52.52 → 52.57 | 56.02 → 55.87 | 3.88 (3.41–5.54) → 4.01 (3.13–4.75) |

Frequency read 250,000 lines of `red blue red tea` from redirected
file input. Repeated words now use one lookup. Pipe-fed timings reversed
direction between runs, so the file result is not a general speedup claim.
Logscope summarized the bundled east and west logs. Edits doubled the
counter's updates or changed the error threshold to 504, then restored
the original helper. These are cached edits, not cold builds. Late invalid
UTF-8 and invalid latency both failed without partial output before and
after the edits. The [allocation ledger](../src/backend/map_tests.rs)
checks that 99 repeated updates need no new text key; it does not measure
whole-process allocations.

### Implemented baseline

The warning query and counter now use the same pull operation. The
[reader design](design/reader.md#what-a-failed-read-leaves-behind) goes further.
File and stdin cursors accept an optional byte limit without a preset cap.
Line readers preserve CR unless given `crlf: true`. A buffered read reports
copied bytes before a deferred fault. The [recovery checks](#input-recovery)
distinguish a delivered prefix from a consumed record.

For reporting, generic `Display` accepts named formats across modules and
`text(line)?` makes an independent snapshot. A single non-generic `Format`
type remains a design target, not part of this sprint.

The [API audit](design/api-audit.md) records the library review.
Borrowed map entries work through arrays and spans, including writes
before failure. [Fold steps](stdlib.md#stdcollections) can forward the
accumulator’s backing, not the visited item’s storage. [Task results](spec/08-concurrency-and-compute.md#structured-concurrency)
can be abandoned on the producing worker; joining requires `Send`.
These are controls for the sprint, not a reason to reopen all three areas.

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
the current source. The ordinary test compares each edit against
`vero check --no-cache` in a separate copy, including the caller's file,
diagnostic code, message and starting location. It repeats with two
intermediate packages forwarding the call.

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

On an M3 Max, the expanded benchmark kept three documents open and added
0, 9 or 29 forwarding packages between the destructor and the edited
helper. The server still imports the checksum package directly for CRC.
Each size had one warmup and 30 fresh release-server sessions. Times run
from sending the change through receipt of the subsequent synchronous
hover response. They include diagnostics and local pipe traffic, not
editor debounce or rendering.

| Packages | Body median / p90 (ms) | Inferred suspension p90 (ms) | Undo p90 (ms) |
| --- | --- | --- | --- |
| 3 | 11.90 / 12.55 | 12.79 | 12.40 |
| 12 | 12.84 / 14.25 | 13.61 | 13.33 |
| 32 | 15.72 / 16.52 | 16.55 | 16.74 |

An earlier three-package run on the same compiler had a body-edit p90 of
14.19 ms. Both met the 16 ms goal; the difference is not a speedup claim.
In a separate instrumented run, median time loading the caller’s package
graph on a body edit was 0.40, 1.22 and 3.12 ms respectively. The rest
of caller analysis also grew (5.51, 6.11 and 7.36 ms). These timings
exclude analysis of the edited package and delivery. This measures deeper
dependencies, not more open files or larger function bodies.

### Package discovery

For the small forwarding packages, reading a manifest took a median
13.4 µs, parsing TOML 1.6 µs, validating and resolving paths 40.6 µs and
discovering sources 26.8 µs (5,890 instrumented loads across the 12- and
32-package runs). [Source discovery](../src/pkg.rs) now checks directory
ownership on entry. Ordinary files inherit the directory's canonical
path and owner. Symlinks still require checking the resolved file.
No discovery state survives the refresh.

On the same M3 Max, 60 alternating pairs of fresh release sessions per
size compared `8716c4b` with `98f67ef` after one warmup pair. These are
body edits through the same hover barrier, not instrumented timings.

| Packages | Before median / p90 (ms) | After median / p90 (ms) | Median paired change (ms) |
| --- | --- | --- | --- |
| 3 | 10.97 / 11.56 | 10.94 / 11.76 | +0.01 |
| 12 | 12.71 / 14.50 | 12.32 / 13.95 | −0.28 |
| 32 | 15.29 / 17.11 | 14.78 / 16.08 | −0.66 |

The three-package result was effectively unchanged. At 32 packages
the median improved but the p90 still exceeded 16 ms. The
[watcher regression](../tests/incremental_lsp/project.rs) compares
adding and removing a nested manifest with fresh CLI checks.
