# Clean-Slate Vero roadmap

The [language specification](spec/README.md) and [library reference](stdlib.md)
define the selected design. The [constitution](constitution.md) governs
trade-offs. The original Clean-Slate design passed review against four cross-module
gates. The revised contracts below retain those gates; the earlier
sign-off does not qualify the revisions. The initial Clean-Slate delivery slices are
implemented and qualified on the [recorded routes](#native-implementation-checkpoints).
Library, compiler, and platform work continue. The [paused V1 prototype](language.md)
provides execution evidence for its own subset.

## Language design review

### Phase 1 — design finalization and adversarial sign-off (complete)

When revisiting a gate, review the same revision of the specification, library, and complete
[specimens](README.md#contract-topics-and-combined-programs). Track the exact
reviewed inputs if the checkout is dirty. Start from intended behavior and
trace the effects of a hostile but ordinary edit through every relevant
module interface.

| Gate | Cross-module control | Signed-off design outcome |
|---|---|---|
| [1. Refillable traversal](design-witnesses.md#gate-1-refillable-each-visits) | Extract a search helper, then try returning a matched line or stashing it in a capture. | `EachStream` preserves visit scope, checked stop, cursor position, and error ordering. Returning an owned projection works. A refillable view cannot escape. |
| [2. Yielded mutation](design-witnesses.md#gate-2-early-exit-through-a-yielded-map-entry) | Update a map entry and an imported user-defined accessor, then cross the body boundary with `?`, and log from both body and outer defers. | Completed writes survive. Body cleanup ends child access before accessor cleanup, which runs once before outer cleanup. |
| [3. Regional tasks](design-witnesses.md#gate-3-regional-access-through-task-drain) | Extract a method that reads policy, then race it with a policy write, refuse a later spawn, or forward an ordinary scoped callback. | Declared footprints cover direct and transitive reads. Disjoint work overlaps. Propagating a later spawn refusal out of the scope requests cancellation before crossed lexical cleanup, then drains admitted tasks and outstanding I/O with task loans protected. Callback forwarding cannot extend its lifetime. |
| [4. Direct GPU](design-witnesses.md#gate-4-gpu-access-through-quiescence) | Hide a cross-lane read or collective behind a helper, shrink a full-coverage grid, and try recycling host storage after dropping observation. | Admission enforces published coverage. Unordered read/write and write/write conflicts reject, sparse output stays initialized, collectives are uniform, and storage stays protected through quiescence. |

For each gate, record an accepted and a rejected edit and the precise rule
that decides them. Walk admission, refusal, normal completion, and early
exit where applicable. Require agreement between the owner contract and
the witness on outgoing payloads, preserved effects, and cleanup order.

Review the remaining controls for check-once generics, dependent views,
arena and pool exhaustion, typed errors, and the unsafe boundary.
Run `python3 tests/check_docs.py` and confirm each specimen is reachable
from the owner map. Use a focused reduction when the published interface
or cleanup order leaves a real ambiguity.

## Current priorities

### Revised baseline: delivery status

The specification describes intended behavior, not a list of implemented
features. Qualify changes through the [tooling routes](spec/09-representation-and-tooling.md#project-and-target-selection)
and [composition witnesses](design-witnesses.md#cross-module-composition).
Keep these implementation gaps distinct from the historical checkpoints:

1. Ownership: the macOS checker regressions cover imported shifted views,
   constructor-to-selector dependencies and convergence of an advancing
   slice. Imported helpers and scoped callbacks can advance a descriptor
   without changing its backing. The checker now accounts for both the
   original and shifted positions through mutable arguments, view fields
   and nested mutable spans. The paired cases in
   [the checker suite](../tests/checker.rs) reject reads that outlive the
   backing and accept the same reads with longer-lived storage. Imported
   split results retain their disjoint access even at unknown offsets.
   The scheduler probe exercises the corrected macOS process wait
   declaration. The stdio editor test checks removal of an unopened
   dependency's last diagnostic. These are focused results, not a proof.
2. The checker infers `Storable` from retaining signatures, including
   nested nominal fields and associated projections. Cross-module tests
   run an affine `Text` append, inspect exported predicates and reject
   borrowed storage and undeclared body-local requirements. Transparent
   aliases expand in their defining module. Tests cover exported storage
   predicates, generic and const arguments, constructors, view escapes,
   alias cycles and expanding substitutions. Imported `view enum` matches preserve
   borrowed tuple and record payloads and drop active owners once. JSON
   pull results coexist across advancement and cursor destruction, but
   invalidating their document or source still rejects. Refillable visits
   remain scoped. Imported tuple and wrapper results now keep separate
   backings through propagation, generic dispatch and `dyn` calls. The
   checker rejects swapped sources, and inspection shows each bound.
   Scoped callbacks and native function pointers bind return and
   writeback dependencies to invocation inputs. Tests cover renaming,
   closure captures, retaining an inferred pointer and rejecting effect
   erasure or invalidation of a published backing. Generic calls infer
   types from named callbacks, function pointers and annotated closures.
   A single annotation can supply the other parameter and result types
   of a callback such as `(T, T) -> T`. Generic enum constructors infer
   type arguments from named fields as well as positional payloads.
   Cross-module tests exercise both forms in `List.of`, including cleanup
   after a partial move and when a later field initializer fails.
3. Imported traversal tests cover cancellation before visit cleanup on
   `fail`, `?`, nested return and labeled break. The checker rejects
   ordinary producer work and loop backedges after observing `.Stop`.
   A loop can return an enclosing owner, a nested field or an independent
   view without consuming it on an empty traversal. The visitor can
   update an owner across visits before returning it. Deferred cleanup
   can read a sibling field, but cannot read or overwrite the transferred
   field. Native tests check cursor resumption and destruction order on
   early return, producer failure and empty input. If a deferred visit
   yields `.Stop`, the checker rejects further producer work in that
   defer and allows earlier cleanup to run. Previously registered cleanup
   cannot restart `EachStream` through a statically resolved helper, even
   when the visit result is being forwarded. Changing a private helper
   body invalidates cached checks that depend on this analysis. Indirect
   calls with unknown targets and custom cursor updates outside the
   traversal protocol remain open.
   The checker rejects overlapping `@from` cases at declaration. Cross-module tests
   reject competing inherent, trait and callable-field dot calls before
   checking arguments, and run the explicitly qualified alternatives.
4. Importing, binding and formatting contextual `read` and `test` now
   run through the CLI. Native tests cover `Text.try_from`, `try_append`,
   fallible stable sorting and in-place heapsort. Injected refusals check
   input reuse, preservation of both lists, no comparator call before
   scratch allocation and exact owner destruction. Imported operator
   tests run generic arithmetic on integers, floats and affine values,
   check all twelve fixed traits, and exercise unordered comparisons
   and the total-order adapter. Compound updates check index evaluation,
   exclusive access and destruction order. Compare stable sorts with
   stable sorts and verify the full output.

### Dependent-view composition qualification

At `17f19e2`, checker-only regressions closed the observed stale-descriptor
reads after indirect stores, including a copied element, generic and trait
writeback, and failure after the write. Full suites were reported as 338
passes on macOS arm64 and 340 on Linux x86-64 (one ignored each). This is
revision-specific evidence, not a general proof of dependent-view soundness.

Packet 1C reproduced the two suspected holes with checker-only probes
before changing semantics: a copy taken through a descriptor and then
overwritten in its slot escaped its backing's end, and a definite write
to one field or inner element erased a sibling cell's stored dependency
under a one-element root. The canonical correction separates descriptor
targets and authority, stored cell provenance, and independently loaded
value dependencies (`src/checked/ownership/analysis.rs`): indirect loads
materialize the landed cell's current facts (direct, `get`, non-place,
and element-returning `from` routes share the transfer), direct and
indirect stores share one exact-footprint rule (a definite store kills
only dependencies it fully covers, canonicalizing a one-element extent
only at that projection; may-writeback through `MutateArg` never kills),
and temporary access loans are not stored as value facts. Independently
backed copies now survive destruction of their former container, while
scalar copies carry no view dependency. Regression coverage is in
`copied_elements_retain_loaded_provenance_and_stores_only_kill_covered_cells`
(`tests/checker.rs`), including cross-module helper cases. The four
cross-module soundness gates still pass. Full suites at `8337fd6`
(1C, W1-2, and the 1A D2/D3/E discriminating controls): 342 passed on
macOS arm64 and 344 on Linux x86-64, one ignored each.

The modular dependency-effect contract (implementation `c0b6791`,
qualification record `21ed5de`) is implemented and qualified on macOS
arm64 and in focused Linux x86-64 container suites. The resolver now
translates descriptor-relative indices
through recorded span/split windows (exact constant slices and splits,
wildcard targets for dynamic offsets, completeness tracking so an
incomplete target set never strong-updates), and one transfer model
drives loads, stores, `get`, call results, and writeback effects.
Broad sources, inherited `value` sources with checked field/tuple/`[*]`
selectors, acquisition-time source semantics, and publication through
`mut` and `take` descriptors (including temporary descriptors) are
checked end to end across real module boundaries, with trait/generic
forwarding and callable-erasure refusals; inspect renders the checked
source terms so public summaries invalidate on effect changes. The
[modular publication witnesses](design-witnesses.md#modular-dependent-value-publication)
are regression-covered in
`sound_targets_and_modular_dependency_effects` (`tests/checker.rs`),
including the offset/split/nested/dynamic target controls. Full
macOS suite at `c0b6791`: 344 passed, one ignored; focused Linux
x86-64 suites (checker, frontend, generics, stress fixes) pass in the
LLVM 23 container at the same revision.

A follow-up audit (`cb4db04`, regression
`packet1d_audit_regressions`) closed four edges reproduced across real
module boundaries before editing: broad `from` transfers no longer
prune the container loan by result-type equality, call-site
`Array`/`List` to `Span`/`MutSpan` coercions retain their synthesized
backing loan under `value` sources, temporary `take` descriptors
wrapped in aggregates and shifted slices preserve writeback targets and
offsets (including failure-path writebacks), and `dyn` dispatch plus
`inspect --api` were verified to propagate and render `<=` writebacks
and `value` selectors. Full suites at `cb4db04`/`ab4f4c5`: 345 passed on
macOS arm64 and 347 passed on Linux x86-64 (LLVM 23 container), one
ignored each. The prior GPU/defer controls and specialized-representation
audit remain revision-specific evidence; CUDA/Vulkan hardware
qualification remains separate.

### Library and tooling priorities

1. The [config reader](../tests/fixtures/e2e_apps/json_config.vro),
   [route codec](../tests/fixtures/json_codec/codec.vro), and
   [configuration patch](../tests/fixtures/json_patch.vro) share
   [`Value.fields`](stdlib.md#reading-a-closed-set-of-object-fields) for
   decoded-name dispatch and duplicate rejection. Required-field checks
   belong with the typed output slots: an absent patch field isn't an error
   and isn't the same as a present `null`. Keep the ordinary codecs as the
   baseline for future serialization work.
2. Keep serialization derives out of the compiler for now. The route's
   `Forward` case is spelled `upstream` on the wire, and its endpoint must
   refuse port zero even though zero fits in the field. A structural derive
   alone cannot replace that codec. Reconsider a closed derive on a plain
   wire record once it can generate the equivalent of short, checked library
   calls. The [directory inventory](../tests/fixtures/inventory/README.md)
   now supplies the plain `{name, size}` case: field dispatch, output slots and
   object punctuation are mechanical; filename validation, integer syntax and
   duplicate rows are not. A derive still needs a way to compose with those
   checks. Don't choose a format-independent interface from JSON alone.
   The binary control now exists (`tests/fixtures/inventory/src/wire`):
   an ordinary handwritten length-prefixed codec (u32le count, u16le name
   length + bytes, i64le size) for the plain inventory case, with strict
   refusals matching the JSON manifest's invariants (name rules, row
   bound, duplicate detection) and byte-exact layout tests. The JSON
   baseline remains the shipped codec; a derive still does not replace
   either route until it can generate the invariant-bearing checks these
   two handwritten codecs perform.
3. Track bare `std` imports as the source bundle grows. At `3db62f5`,
   qualifying the same call through a bare alias instead of a direct import
   raised median uncached `vero check` time from 9.6 to 15.9 ms on the log
   aggregator and from 13.6 to 14.3 ms on the JSON summary. These were
   release binaries on macOS arm64, with 30 interleaved samples per form;
   the summary already needed `std.json`. Keep archive reachability tied to
   checked exports. Revisit loading when the measured cost merits a change.
   The W1-3 audit re-measured at `1bd906a` (release binary, Linux x86-64
   container, 30 interleaved uncached samples on a minimal package using
   `std.path`): direct qualified import median 5.82 ms, bare `import std as`
   alias 16.10 ms, and the bare alias unused 15.54 ms — the eager load of
   both bundled modules (`json`, `path`) costs roughly 10 ms uncached.
   Qualified imports already load on demand. The bare form stays eager:
   checker-side alias resolution (`bundled.json.x`) runs against the fully
   built HIR, so deferring would need the HIR builder to predict expression
   qualifiers. Revisit only if the bundle grows or that resolution moves.

The [single-writer journal](../tests/fixtures/journal/journal.vro) treats LF
as the commit marker for a JSON string. Replay reports the byte offset of an
unfinished tail, even if the tail is valid JSON. Append refuses that tail;
explicit repair uses `fs.write_bytes_atomic` to replace the file with the exact
committed prefix. A malformed **terminated** record blocks both operations.
The [native test](../tests/append_journal.rs) cuts the wire bytes at every
position in two records, repairs, and appends from a new process.

This caller keeps one snapshot of at most 64 KiB and scans it on each open.
It owns a regular file at a stable path; it does not coordinate other writers
or preserve inode identity on repair. LF is a framing rule, not a storage
barrier. The journal's `append-sync` command acknowledges a record only after
`File.sync_all` and `close` succeed. A missing acknowledgement does not mean
the append failed to write. The [file tests](../tests/io.rs) distinguish sync
from flush on a pipe. `fs.sync_dir` (`5459981`: directory `fsync` with typed errors) and the raw `entries_bytes` cursor for non-UTF-8 names now
exist; recovery after power loss has still not been qualified.

### Native tail-call optimization plan

Optimize ordinary calls without changing the [recursion contract](spec/04-control-and-errors.md#recursion-and-stack-bounds).
The [ledger scanner](../tests/fixtures/scan_cleanup/main.vro) transfers an
owner to its next step and returns the same `Result`. Native lowering forwards
that result for both `step(...)?` and `return step(...)?` when the checked
exits have the same ordinary cleanup. The numeric formatter does not retain
its scratch pointer. With both facts visible, LLVM can reuse the scanner
frame; no change to call semantics is needed.

Keep the [512 KiB stack test](../tests/drop.rs) as the baseline. It reads
runtime input, takes 65,536 recursive steps, and checks both the returned
owner and refusal. Short controls check the opposite case: a pending defer
runs on return, a caller-local array remains readable by its child, and each
still-owned local drops in order.

Mutually recursive parser states are qualified the same way. Both a
`?`-propagating pair and a direct-`Result` pair alternate per entry and
complete 65,536 steps under the 512 KiB limit on macOS arm64 and Linux
x86-64, including late refusal and the `return step(...)?` spelling. Cycle
members are emitted `noinline`: inlining one state into another replaced
the sibling call with a self-call behind a phi exit block and blocked frame
reuse, while outlined states take a sibling branch after ordinary epilogue
cleanup. An indirect call or a different ABI still needs its own evidence.
A source-level *required* tail call would be a separate language proposal,
not a prerequisite for this work.

## Baseline exclusions

Use shared validators with explicit read and edit projections instead of
parametric mutability. Use qualified calls instead of general overload
sets; fixed operator traits are separate. Keep [streaming display adapters](../tests/fixtures/inventory/README.md#formatting-workload)
instead of a formatting DSL, and ordinary checked codecs instead of
serialization derives. The baseline has neither caller-installed arena
hooks nor a general multi-send select. Retain owner-associated allocation
and explicit transfer or recovery of each refused item.

## Clean-Slate Vero implementation and qualification

### Phase 2 — Clean-Slate compiler and tooling architecture and implementation

Begin with compiler and tooling architecture for the first native slice.
Deliver dependency-closed slices. Each slice starts with its source
contract and rejection controls, then qualifies a real compiler entry
point and the target execution routes it claims.

1. **Unified checker and first native slice.** Resolve calls and track
   places, initialization, dependencies, regions, and cleanup in one
   checked program. Lower through MLIR and LLVM. Qualify a synchronous
   parser or CLI with typed failures, late-use cleanup, and useful
   diagnostics for bad transfers and escaping views.
2. **Scoped access and specialization.** Add yielding projections,
   the four traversal traits, scoped and owned callables, and check-once generic
   instantiation. Qualify Gates 1 and 2 in native execution. Inspect
   specialized loops for the promised absence of iterator allocation,
   virtual dispatch, clones, and intermediate collections.
3. **Memory and layout.** Deliver `Arena`, `Pool`/`Id`, and `Table`
   with explicit refusal and dependent views. Exercise arena cleanup
   before reclamation, slot retirement and identity exhaustion, disjoint
   column projections, and all-or-nothing table growth. Verify layout
   and optimized execution on the CPU.
4. **Hosted tasks and I/O.** Add the scoped stackful M:N fiber scheduler
   and `io_uring` and `kqueue` backends. Qualify partial admission,
   thread-confined state, cancellation, bounded channel admission races,
   early-exit cancellation before crossed cleanup, and scope drain before
   reuse for Gate 3. Measure scheduler scale on named hosts and workloads.
5. **GPU and tensor placement.** Lower explicit kernels through MLIR
   GPU operations. Portable tensor programs currently lower through the
   list-based synchronous-placement route (`src/backend/mlir/compute.rs`):
   `FromSpan` materializes an owned list, `MapToHost` builds a fresh
   output list, and `HistogramU8` allocates its counts; there is no
   `tensor`/`memref`/StableHLO dialect anywhere in the backend, so there
   are no bufferization copies to hide — the copies that exist are these
   explicit materializations, inherent to the ownership semantics.
   Whether a StableHLO-based route is worth adopting remains an open
   decision (audit at `33466f6`); do not describe it as implemented.
   Qualify address spaces, transfers, strict numeric policy, tiled
   scratch initialization, workgroup uniformity, and device retirement
   for Gate 4 on each admitted target.
6. **Explicit low-level boundary.** Qualify raw `Ptr` and `MutPtr` operations
   and `extern "C"` calls, callbacks, and layout. Exercise the safe wrapper
   and the corresponding rejection paths for missing access, type, or
   dependency guarantees. Verify foreign completion before storage reuse.

Use the [KV server](specimens/kv-server/README.md) as a combined design
witness for package and test discovery, hosted tasks and channels, erased
storage, and a safe wrapper over C FFI. Qualify the combined program once
those routes are available.

### Native implementation checkpoints

- The fixed-page parser runs natively via MLIR and LLVM. Its checker rejects
  returning a payload view backed by a local page array.
- The first specialization checkpoint adds check-once generics, static trait
  dispatch, and derived operations. Static calls on a generic parameter
  (`T.name(...)`) resolve associated trait functions through the declared
  bounds only, checked once and dispatched per instantiation (`902531c`). The
  [native regression suite](../tests/generics.rs) exercises imported generic
  calls, parameterized associated types, and the streaming processor's
  `ProgressWrite` retry and failure paths in isolation. It also checks that
  generic forwarding cannot return or write back a view of expired storage.
  This is not a run of the full streaming processor. These routes were tested
  on macOS arm64.
- Native specialization allows up to 32 new generic function instances on a
  first-discovery path and 4,096 type nodes in any one substitution. Reusing a
  known instance does not extend the path. A native build that exceeds either
  bound reports `implementation_limit` (`V0609`) at the requesting call;
  `vero check` still checks the generic body without instantiating it.
- Imported [private-field accessors](../tests/accessors.rs) and
  [nested generic accessors](../tests/nested_accessors.rs) lend receiver places
  directly to read or mutable `if let` bindings, including parameterized lookup
  and multi-level forwarding (`Tally[K]` over `MiniMap[K, V]`). Native runs
  cover misses, in-place mutation, `break`/`continue`, and early `?` with the
  original error payload preserved through nested body, accessor, and caller
  cleanup. The checker rejects overlapping receiver access, double-yield paths,
  and views that escape the continuation.
- [Scoped callback regressions](../tests/closures.rs) exercise cross-module
  forwarding, disjoint mutable captures, and early `?`, and
  [scoped method callbacks](../tests/callback_methods.rs) cover inherent and
  static trait methods. Concrete owned and once closures and safe native
  function pointers also run natively. Scoped specialization emits direct calls
  without heap allocation. Opaque owned returns and erased callables are not
  part of this checkpoint.
- [Native destruction regressions](../tests/drop.rs) exercise custom `Drop`
  glue interleaved with `defer`, `return`, `?`, `fail`, `break`, `continue`,
  `take` parameters, parameterized accessors, conditional moves, explicit
  `drop(take x)`, reassignment, abandoned temporaries, and owned/once closures
  capturing `Drop` values. The checker rejects `Copy`+`Drop` conflicts, partial
  moves out of custom-`Drop` types, and direct `Drop.drop` calls or function
  values. [Partial-field cleanup](../tests/fixtures/partial_fields.vro) tracks
  the live parts of owned record and tuple locals, parameters and temporaries
  along static field paths. After a conditional move, typed exit or failed
  replacement, only the remaining fields drop, in reverse declaration order.
  Unsplit owners keep their original representation and single cleanup flag.
  This does not admit moves through borrowed or indexed storage.
- [Gate 1 traversal regressions](../tests/each.rs) qualify `Control`, the four
  `std.collections` traversal traits (`Each`, `EachStream`, `EachMut`,
  `EachTake` with `E = never` defaults), scoped `for`-loop desugaring,
  captured outer scoped callbacks (`find_with`, `find_map`), pending body exit
  resumption after producer cleanup and before `catch`/`?`, unvisited owned
  suffix destruction with custom `Drop` on `EachTake`, and check-once `.Stop`
  protocol enforcement across extracted helpers. Lowered MLIR inspection
  confirms specialized traversal loops emit direct calls with no indirect
  dispatch or heap allocation.
- [Opaque return and traversal-search regressions](../tests/opaque.rs) exercise
  return-position `opaque Trait` and `opaque own` / `opaque own mut` /
  `opaque own once` closures (including `from` view dependencies, hidden-type
  abstraction in `vero inspect --api`, and unboxed direct-call MLIR with full
  `Drop` glue) alongside default `Each` and `EachStream` `.find` and `.find_map`
  helpers.
- [Gate 2 Map and hashing regressions](../tests/map_gate2.rs) and
  [allocation-refusal probes](../src/backend/map_tests.rs) qualify
  `std.collections.Hasher`, `std.ops.Hash` (built-in scalars, `Str`, tuples,
  arrays, and `@derive(Hash)`), `AllocationError`, and dynamic `Map[K, V]`
  (`new`, `len`, `contains`, `get`, `insert`, `try_insert`, `remove`,
  `accessor inspect`, `accessor entry`, and monomorphic `Drop` glue). Native
  runs verify the exact Gate 2 `Map.entry` early-`?` witness with derived and
  colliding custom `Hash` keys, tombstone saturation, injected allocation
  refusal preserving unaccepted `(AllocationError, K, V)` owners, and exact
  single-free ownership traces with direct `Hash`/`Equal` specialization.
- [SoA Table regressions](../tests/table.rs) and
  [rollback probes](../src/backend/table_tests.rs) qualify `Table[T]`,
  `TableSpan[T]`, and `MutTableSpan[T]` with per-field columnar buffers,
  `push`/`try_push`/`pop`/`len`/`is_empty`/`span`/`span_mut`, zero-width
  columns with no heap allocation, partial-growth rollback preserving owners,
  disjoint column projection loans, and cross-module column visibility.
- [Stress regressions](../tests/stress_fixes.rs) cover generic owned-array
  field assignment, integer range patterns, declared view writeback,
  variadic collection construction, inferred mutable table columns,
  affine swaps, Unicode whitespace traversal, and stable sorting with
  bounded comparisons and exact destruction of affine elements.
- [Arena and List regressions](../tests/arena_list.rs) and
  [cleanup ledger probes](../src/backend/container_tests.rs) qualify scoped
  `Arena`, `ArenaVal[T]` (lifetime-only shared reclamation loans, field
  projection, custom `Drop` retention across reset, and refusal returning
  `(AllocationError, T)`), and growable `List[T]` (`new`, `push`, `try_push`,
  `pop`, `len`, `span`, `span_mut`, indexing, and `Each`/`EachMut`/`EachTake`
  traversal).
- [Deque regressions](../tests/deque.rs) and the
  [allocation-refusal probe](../src/backend/deque_tests.rs) exercise wrapped
  growth, end-access loans, and front-to-back traversal through the native
  compiler. They verify that refusal preserves the deque and returns the
  item, and that taking traversal frees the buffer and drops the unvisited
  suffix exactly once on early exit.
- [Pool, Id, and request-arena regressions](../tests/pool.rs) and
  [allocation-refusal probes](../src/backend/pool_tests.rs) qualify `Pool[T]`,
  32-bit `Id[T]` (10-bit monotonic non-recycling pool identity, 8-bit
  non-wrapping generation with slot retirement, 14-bit index, `Copy`/`Clone`/
  `Equal`/`Hash`/`Debug` independent of `T`), read-only `PoolView[T]`,
  `PoolError`, `try_insert`/`get`/`inspect`/`entry`/`remove`, and the full
  [request-arena specimen](specimens/request-arena/main.vro) (including its
  early-reset rejection control) across `check`, `run`, and `build`.
- Slices 1, 2 (Gates 1 and 2), and 3 (`Arena`/`ArenaVal`, `List`, `Pool`/`Id`,
  `Table`, and `request-arena`) are qualified natively on macOS arm64.
- Slice 4's [file I/O regressions](../tests/io.rs) qualify synchronous
  `File` operations, affine cleanup, opaque `File.lines()` with the
  cross-module Gate 1 `measure` helper, and exact `write_all_progress`
  counts on macOS arm64.
- Slice 4's [named-region regressions](../tests/regions.rs) qualify struct
  `region` declarations, `mut(...) read(...) self` receiver footprints,
  transitive regional checking across fields, helpers, accessors, and sibling
  scoped closures, disjoint regional loans, and public `--api` footprints
  without exposing private fields.
- Slice 4's [concurrency-marker, time, and sync regressions](../tests/sync_time.rs)
  and [native refcount probes](../src/backend/sync_tests.rs) qualify structural
  `Send` and `Share` markers, transitive `may_suspend` checking (rejecting
  suspending `Drop` and exporting `may_suspend` in `vero inspect --api`),
  `std.time` (`Duration`, `Instant`, `Cancelled`, `sleep`, `sleep_until`), and
  `std.sync` (`Ordering`, `Atomic[T]`, `Shared[T]`/`Weak[T]`,
  `Arc[T]`/`ArcWeak[T]`).
- The [Gate 3 suite](../tests/scope_gate3.rs) qualifies lexical task admission
  and drain on macOS arm64. It checks disjoint regions across modules, forced
  admission refusal, cancellation before crossed cleanup, joined views, and
  destruction of abandoned results before reuse. Native runs cover nested
  deadlines, fresh cleanup deadlines, worker pinning across a park, and
  1,024 simultaneously live fibers on the stackful scheduler with `kqueue`
  timers. This is a concurrency test, not a scheduler scale measurement.
- Slice 4's [mutex and bounded-channel regressions](../tests/mutex_channel.rs)
  qualify `Mutex[T]` and its dependent, worker-confined guard, plus `Channel[T]`
  and its affine endpoints on macOS arm64. The native runs exercise FIFO,
  backpressure, returned owners on closure or deadline cancellation, and drop
  glue. A 520-producer test runs with both the default scheduler and one worker.
  Runtime probes verify guard pin counts across a park and per-item drop glue
  for zero-sized payloads. These are synchronization tests, not scale measurements.
- Scale qualification (`tests/bench.py --scale`, Linux x86-64 container at
  `715a05e`): 100,000 simultaneously live fibers and 512 concurrent loopback
  TCP clients complete under both the default worker pool and
  `VERO_WORKERS=1` (fibers 677/528 ms, TCP 1,218/1,341 ms; peak child RSS
  454 MB at `RLIMIT_NOFILE` 524,288). The Gate 3, mutex/channel, net,
  kv-server, and process-stream controls pass under both worker
  configurations, and no scheduler/poll bottleneck was exposed at this
  scale.  scale. Cross-language kernels (`tests/bench_compare.py`, same host,
  checksums cross-verified): naive substring search Vero 1.89 ms vs Rust
  3.25 ms (memchr library row 0.35 ms, Go `bytes.Index` loop 0.63 ms);
  JSON validate/parse 200k docs Vero 22.5 ms vs Go `json.Valid` 16.9 ms
  vs Rust serde_json-to-Value 42.2 ms (note: serde_json builds a DOM,
  the Vero/Go rows validate); 1M-element sort Vero 76.9 ms vs Go
  `slices.Sort` 51.9 ms vs Rust `sort_unstable` 9.8 ms — the comparator
  `sort_by` path is the outlier and the first optimization target. Process waits are readiness-driven (`pidfd` poll on Linux,
  one-shot kqueue `NOTE_EXIT` on macOS) instead of a 10 ms sleep poll;
  deadline and reap semantics are unchanged.
- The full [streaming processor](specimens/streaming-processor/README.md) passes
  package `check`, `run`, and `build` followed by native execution on macOS
  arm64. The EOF loop succeeds; retaining a line and overlapping the input
  region both reject at check time. Readiness-driven file and socket I/O
  remains ahead.
- The [erasure regressions](../tests/erasure.rs) run the KV server's erased
  storage pattern across module boundaries on macOS arm64 with LLVM 23:
  associated type bindings, mutable borrowed dispatch, a list of erased boxes,
  and moving a `+ Send` box into a scoped task. The
  [native allocation probe](../src/backend/erasure_tests.rs) checks refusal
  returns the unaccepted owner, each allocation is freed once, and zero-sized
  payloads are destroyed without allocation.
- The [FFI regressions](../tests/ffi.rs) qualify the KV server's
  [checksum package](specimens/kv-server/checksum/src/lib.vro) on macOS arm64:
  package `check`, `test`, and static-library `build`, plus a native build of
  a dependent executable that links zlib. Separate tests exercise checked
  raw-span loans, unsafe call diagnostics, the public interface, and C scalar,
  aggregate, and callback interoperability. Raw loads and stores of
  potentially view-bearing values are not implemented; construct a checked
  owner-backed span to access such storage.
- The [text, set, and environment regressions](../tests/text_set_env.rs) qualify
  `Text`, `TextBuilder`, `Bytes`, `std.fs.read_bytes`, `Set[T]`, `Map[K, V]`
  traversal (`Each`/`EachTake`/`.keys()`/`.values()`/`.values_mut()`/
  `.each_entry_mut`), `Str`/`Span[u8]` zero-copy splitting, trimming, and
  predicates, `T.parse`/`T.parse_radix` (`ParseIntError`), `Display`/`TextSink`/
  `print`/`try_print`/`print_to`, `f"..."` interpolation, `std.env.args()`,
  and the full [log aggregator](specimens/log-aggregator/README.md) (`check`,
  `run`, `build`, native execution, invalid-UTF-8 error path, and Gate 2
  projection cleanup) on macOS arm64.
- The [KV server qualification suite](../tests/kv_server.rs) qualifies all
  three packages of the [KV server](specimens/kv-server/README.md) (`checksum`,
  `storage`, and `server`) on macOS arm64 with LLVM 23 across `check`, `test`,
  `run`, and `build` (including native execution under default workers and
  `VERO_WORKERS=1`), verifies cancellation waking a worker parked in `recv`
  while an outer sender stays live, and checks all three KV server README
  rejection witnesses plus the log aggregator's Gate 2 overlapping-insert
  rejection witness.
- The [compute foundation](../tests/compute_foundation.rs),
  [compute](../tests/compute.rs), and [Gate 4 GPU](../tests/gpu_gate4.rs)
  suites qualify Slice 5 on macOS arm64 (Apple Silicon Metal + LLVM 23):
  const generics and bounded `const fn`, `Index[N]`, check-once `comptime if`/
  `comptime for`, structural `Transfer`/`Zeroable` and `@derive(Zeroable)`,
  IEEE 754 float conversions, `std.simd`, `portable fn` ceilings,
  `std.compute` (`Tensor`, `FixedTree`/`WrappingSum` `map_reduce`,
  `map_to_host`, `histogram_u8`), `kernel[gpu] fn` with `requires` admission
  metadata, workgroup uniformity, cross-lane race rejection, lexical
  quiescence, real Metal GPU execution, and full native qualification of
  [physics-table](specimens/physics-table/README.md) and
  [gpu-transpose](specimens/gpu-transpose/README.md) plus their README
  controls. All six delivery slices, all four cross-module soundness gates,
  and all seven Clean-Slate specimens are now qualified natively on macOS arm64.
- The [formatter regressions](../tests/fmt.rs) qualify canonical, idempotent
  `vero fmt` and `vero fmt --check` (preserving comments, statement boundaries,
  and tail expressions, with roundtrip checks on all seven specimens).
- The [ergonomics regressions](../tests/ergonomics.rs) and
  [stress-fix regressions](../tests/stress_fixes.rs) exercise `@from`
  propagation, borrowed text views (`Text` → `Str`, `.str()`, `.bytes()`),
  `print`/`try_print`, bounded `std.fs.read`/`read_bytes` defaults,
  `Map.entry_or_insert`, `List.of`/`Map.of`/`Set.of`, O(n log n) stable
  sorting, `swap`, `split_whitespace`, integer/byte range `match` patterns,
  `from (a, b)` and `<=` writeback dependencies, and `Table.span_mut()`.
- The [GPU compute regressions](../tests/gpu_compute.rs) qualify generic
  `kernel[gpu] fn` specialization and real Metal GPU execution of
  `std.compute.accelerators()`, `map_reduce` (`.FixedTree` bit-for-bit IEEE
  754 match against CPU including `f32` subnormals, plus `.WrappingSum`),
  `map_to_host`, `histogram_u8`, and the unchanged `physics-table`
  accelerator loop on macOS arm64 (Apple M3 Max). For Linux and non-Apple
  systems, dual GPU backends emit NVIDIA CUDA C (`src/backend/cuda.rs`,
  dynamic `dlopen` Driver API / NVRTC in `src/backend/runtime_cuda.rs`,
  compiling to SM89 PTX via NVRTC 13.3) and binary SPIR-V 1.3 for Vulkan
  Compute (`src/backend/spirv.rs`, dynamic `dlopen("libvulkan.so.1")` in
  `src/backend/runtime_vulkan.rs`, with strict IEEE 754 rounding/subnormals
  and automatic CUDA → Vulkan fallback). Both runtimes compile cleanly on
  Fedora 44 x86-64; generated dual-artifact Linux binaries passed live
  under Fedora Lavapipe with Khronos validation enabled (transpose, masked
  I/O, reductions, histogram, strict `f64`, dropped-ticket readback, and
  CUDA-to-Vulkan fallback). A later LLVM/MLIR 23.1.7 container build of the
  full transpose specimen also passed on bare Fedora 44 with the Lavapipe
  ICD forced. This exercises Vulkan software execution, not NVIDIA hardware.
  Live RTX 4090 execution still requires an available device.
- The [networking regressions](../tests/net_io.rs) qualify fiber-parking
  readiness I/O on `kqueue` (macOS) and `epoll` (Linux) with `std.net`
  (`SocketAddr`, `TcpListener`, `TcpStream`, `UdpSocket`), `ProgressWrite`
  exact byte counts, and scope/deadline cancellation waking parked `accept`,
  `read_into`, and partial writes under both default workers and
  `VERO_WORKERS=1`.
- The [incremental cache and LSP regressions](../tests/incremental_lsp.rs),
  [end-to-end application regressions](../tests/e2e_apps.rs), and
  [benchmark suite](../tests/bench.py) qualify versioned public-interface
  summary caching, native build-artifact caching with FFI support and LRU
  eviction, the stdio JSON-RPC `vero lsp` server (`hover`, `definition`
  including `@from` variants and cross-package targets, `documentSymbol`,
  `formatting`, live UTF-16 diagnostics, and unsaved multi-file overlays),
  and two native end-to-end apps (an 8-client TCP KV server and a zero-copy
  JSON summary CLI using the standard reader). On macOS arm64 (release `vero`, LLVM 23,
  medians of 5 runs): `kv-server` `vero check` takes 9.1 ms cold / 3.6 ms
  warm; `vero build` drops from 1,110 ms cold to 34.2 ms warm (32.5×);
  10,000 fiber spawns/joins complete in 29.8 ms (`VERO_WORKERS=1`) /
  64.2 ms (default); bounded channels reach 8.7–11.0M messages/s; and
  loopback TCP with 16 clients reaches 86.9k–124.9k requests/s.

### Hosted standard library and editors

The [stdlib module map](stdlib.md#module-map) makes `std.io` the owner of
streams and `std.fs` the owner of filesystem operations, retaining existing
file imports through `std.io`. The whole-file conveniences are text-first:
`fs.read` and `fs.write` handle UTF-8, and their `_bytes` counterparts handle
raw bytes. The [hosted library suite](../tests/stdlib_modules.rs) checks these
routes, recovery after malformed lines from files and stdin, standard streams,
closed pipes, bounded line and directory reads,
lexical path views, environment lookups, child output limits and deadlines,
scalar math, and affine List mutation. It also covers the existing endian
read and Table removal contracts. The [directory cursor suite](../tests/dir_entries.rs)
checks resumption across helpers, scoped names, and descriptor cleanup.
The [process stream suite](../tests/process_stream.rs) checks bounded buffers,
both output pipes, visitor failure, timeouts, and direct-child reaping.
The [path module](../stdlib/path.vro) is Vero source bundled with the compiler;
it uses the ordinary loading and checking route and is sealed by the compiler
fingerprint. [Reference libraries](../comparisons/README.md#standard-library-organization)
inform further work on stream composition, OS-name fidelity, and moving pure
utilities out of compiler primitives. The [native archive test](../tests/ffi.rs)
checks that a library follows the selected module's checked exports,
including facades and public methods, without emitting unused functions
from private imports. Explicit C exports remain available. The
[atomic-write witness](../tests/fs_atomic.rs) publishes snapshots through
an imported helper, checks old handles and concurrent readers, and forces
a partial staging write without changing the old destination. The
[JSON validation witness](../tests/json.rs) calls bundled Vero source through
a separate module and publishes only complete, valid input. It checks typed
byte offsets, UTF-8 separation, and exact nesting limits. The indexed reader
serves a summary and typed configuration reader. The [route codec
witness](../tests/json_codec.rs) reads the original wire names into renamed
record fields, checks a private invariant through its defining module,
and writes both enum cases without intermediate quoted strings.

The [Tree-sitter grammar](../editors/README.md) parses the complete specimens
and application fixtures and provides queries for editor syntax support.
The Zed extension has a buildable WebAssembly adapter for the optional
`vero lsp` server. Grammar and adapter builds do not qualify in-app behavior.

At `c9e8b4e`, the full Cargo test run reported 299 passes on macOS arm64
with LLVM 23 and 300 on Linux x86-64 with Rust 1.99 and LLVM/MLIR 23.1.7
in a Debian 13 container on Fedora 44. The Linux run did not enable GPU
hardware cases. The separate Lavapipe execution above qualifies the
transpose specimen on the software Vulkan route.

The streaming checkpoint `bbf0e1c` reported 306 passes on macOS arm64 and
308 in the same Linux x86-64 container route, with hardware GPU cases off
on Linux. Focused frontend, incremental/LSP, directory, and process checks
also passed on Linux at `7c123c5`, which fixes checked inspection of module
aliases exposed through wildcard re-exports.

### Tooling and incremental builds

Qualify `vero test` process isolation and `vero fmt --check` alongside
tests of formatting idempotence and statement and tail preservation.
Expose checked signatures, dependencies, regions, captures, and placement
facts with `vero inspect`. Version public summaries from the same checked
program used for lowering. Test changes in a dependency's public summary
and changes confined to its implementation. Measure checker and build
latency with pinned inputs and toolchains using the
[measurement protocol from the V1 record](conformance.md#development-cost-measurements).

Record source revision, configuration, target, and observed outcomes for
every implementation claim. Qualify failures and diagnostics independently
of success cases. Use measurements for speed, latency, and allocation claims.
The [comparison evidence](../comparisons/contracts.md) can supply controls
for a slice. Prototype runs and external ports qualify their recorded routes.

#### Editing a dependency

The [stdio edit regression](../tests/incremental_lsp/edit_latency.rs) opens one
file in each of the KV specimen's three packages. Its unsaved overlays extract
a checksum helper and call it from a `Drop` body in the server. Making the
helper's private callee sleep changes no written signature. The checksum and
storage packages stay valid, but the editor must report the now-suspending
call in the server. Undo clears that error. Go-to-definition must land on the
helper's *current* line, not the line where it first appeared in the editor.

Release `vero` at `eee696a`, 30 fresh servers per platform after one warmup.
Times are median / p90 in milliseconds. Each edit runs from sending the
full text to receiving hover for the new revision, including the diagnostic
notifications in between. Open covers three opens and the first hover after
initialization; definition is a separate round trip after repair.

| Operation | macOS arm64, M3 Max | Linux x86-64 container, i9-13900KF |
| --- | ---: | ---: |
| Open three documents | 18.39 / 19.58 | 23.25 / 37.17 |
| Insert a blank line | 10.43 / 11.46 | 11.12 / 15.77 |
| Edit a private body, same effect | 10.22 / 11.26 | 11.15 / 23.33 |
| Introduce suspension | 10.00 / 11.43 | 11.24 / 18.44 |
| Undo the suspension | 9.40 / 10.21 | 10.92 / 20.23 |
| Go to definition after repair | 0.085 / 0.107 | 0.141 / 0.262 |

Reproduce with `cargo test --locked --release --test incremental_lsp measure_edit_latency -- --ignored --nocapture`.
A separate trace of `check_package` showed three target checks per edit,
including `storage`, which does not depend on `checksum`; the final definition
query ran none. These numbers do not measure an editor UI or a large workspace.
Keep the full check as the reference. If a larger workload shows slow edits,
measure the cost of rechecking unrelated open targets first. Reusing a caller
just because the dependency's written signature is unchanged would be wrong.
