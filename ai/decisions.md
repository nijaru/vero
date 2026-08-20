---
type: DecisionLog
description: Canonical current language decisions
---

# Decisions

## Current general-program-v0 decisions

| Area | Decision |
|---|---|
| Profile | One portable, single-threaded general-program-v0 source profile; prototype-superset parser acceptance and later design catalogs are not language conformance |
| Blocks and flow | Colon + indentation; braces assemble data; expression-oriented blocks; trailing expression returns; `return` exits early; ordinary loops have no `nobreak` clause |
| Ownership | Shared borrow by default; explicit `mut`, ownership-taking parameters, and `consume`; no visible lifetimes; stored fields own by default and reject every ownership qualifier, including redundant `owned` |
| Borrow APIs | Borrowed returns anchor to `self` or one borrowed input; view provenance unions through aggregates; multi-anchor returns and user-defined borrowed fields/cursors remain deferred |
| Arrays and lists | Every literal `[a, b]` is fixed `[T; N]`; contextual typing never creates `List`; growable lists use `List.from(array)` and empty lists use `List[T].new()`; physical placement is backend-dependent |
| Destruction | RAII, `Drop`, and unconditional LIFO `defer`; no `errdefer`; traps have no cleanup guarantee |
| Allocation | Runtime-backed owning constructors carry a visible allocation effect; `@no_alloc` is verified; no implicit source allocator, `using alloc`, or user-visible region syntax in v0 |
| Errors | `T!E`, `T?`, `?`, explicit success, declared `From` conversions, and hard must-use for `Result`/`Optional`/`@must_use`; `let _ =` is explicit discard; no exceptions |
| Dependencies | Filesystems, clocks, loggers, test doubles, and authority are ordinary typed parameters or Kero stdlib values; no `using`/`with` lookup |
| Functions and closures | Synchronous `fn` boundaries with explicit ownership; free functions and methods remain distinct; no UFCS or pipe; concrete closure `Copy` is structural and erased `Closure` is affine |
| Protocols | Static coherent dispatch; orphan rule plus no overlapping conformances; marker protocols may be bodyless and unsafe conformances use `unsafe extend`; `dyn` is later |
| Compile time | Bounded const evaluation, const generics, fixed derives, `size_of`, and `align_of`; no source `comptime if`/`for`/`assert` or general reflection |
| Effects | Allocation summaries plus verified `@no_alloc`; unsafe obligations remain explicit; `blocking`, `nosuspend`, suspension, capabilities, and allocator provenance are not v0 source effects |
| Testing | `test` is discoverable source syntax; each body elaborates to an ordinary zero-argument KIR function; discovery, filtering, scheduling, and reporting remain tooling |
| Provider boundary | Portable source has no `try`/`catch`, `@inline`, foreign declarations, or provider exception semantics; versioned shims translate host failures/ABI details before Kero observes them |
| Canonical execution | The frontend emits validated canonical KIR once; `run`, test bodies, the interpreter, and native adapters consume it; no runtime/backend source scanner owns semantics |
| Later domains | User-selected allocation regions, async/tasks/channels, `blocking`, `Send`/`Sync`, `Shared`/`Weak`, `dyn`, public FFI, networking, SIMD/kernels, and broad targets require separate workload gates |
| Hosted platform | Kero is standalone for users; Mojo, C, MLIR/LLVM, and platform libraries may implement Kero APIs behind versioned adapters |
| Stable product scope | Narrow CPU-oriented core for CLI, parser, data processing, compiler/tooling, and systems programs; self-hosting, package registry, async networking, GPU, broad targets, and stable native ABI are later |
| Tooling priority | Language coherence and canonical KIR first; v0 centers on check/build/run/test/fmt; package, LSP, docs, and specialized tools follow demonstrated workloads |

Dated entries below preserve decision history. When an older entry conflicts
with the current table or a later entry, it is superseded rather than an
alternative active profile.

## 2026-08-20: Gate opened-compiler integration on a bounded audit

**Context:** Modular open-sourced the Mojo compiler (KGEN) and tooling on
2026-08-18 in `modular/modular` (Apache 2.0 with LLVM exceptions), with a
compiler walkthrough documenting the MLIR pipeline. `kero-7plt` was deferred
until the compiler surface was available; that condition is now met.

**Decision:** Keep the settled general-v0 language contract and the KIR
canonical artifact unchanged. Run the bounded `kero-7plt` audit (build
verification, integration-surface mapping, versioning policy, one-operation
comparison) before stage 3 native-lowering work. The audit selects the native
strategy: a versioned KGEN embedding (KGEN dialects as the lowering target,
with the existing direct-MLIR path as a parity oracle) or status-quo direct
MLIR (KGEN source for mapping and debugging only). Do not consume `main`-line
KGEN internals before the audit. The Rust frontend fallback is no longer a
default in any track; it remains a contingency only if the opened source
proves unbuildable or unusable.

**Rationale:** The opened source turns the integration surface from a guess
into something verifiable, but the repository is a `main`-line tree and no
compatibility policy is demonstrated yet. Coupling to unreleased compiler
internals would trade a known process boundary for unknown moving internals.
The audit is read-only with respect to Kero's semantic authority, and both
outcomes preserve KIR as the single canonical artifact.

## 2026-08-11: Freeze the language target before implementation migration

**Context:** An adversarial review found that the intended narrow
single-threaded product still inherited broad eventual-language syntax and two
executable semantic authorities. Portable grammar admitted provider
`try/catch`, backend `@inline`, contextual array-to-list allocation, redundant
stored-field ownership, and several unproven convenience/domain features.

**Decision:** Define one cohesive general-program-v0 source profile before
further compiler widening. Remove portable `try/catch` and `@inline`; give every
array literal the fixed type `[T; N]`; require `List.from` or `List[T].new()` for
growable storage; reject all stored-field ownership qualifiers; retain only
`Drop` plus unconditional `defer`; pass dependencies as ordinary typed values;
and defer source regions, allocator providers, capabilities, `errdefer`, UFCS,
`nobreak`, `nosuspend`, `blocking`, source `comptime` suites, dynamic dispatch,
concurrency, and public FFI. Test bodies elaborate to ordinary callable KIR.
The frontend-produced KIR is the sole future execution authority for run, test,
and native lowering.

The current parser, fixtures, runtime, and scalar backend remain an unstable
prototype superset until dedicated migration tasks change them. Historical
preview behavior stays documented as evidence but cannot define v0 semantics.

**Rationale:** The narrower profile preserves Kero's load-bearing ownership,
typed-failure, cleanup, explicit-allocation, module, and static-abstraction
contracts while removing overlapping mechanisms and hidden cost changes. It
also makes implementation work a migration toward one settled semantic owner
instead of allowing the current executors to shape the language independently.

## 2026-08-11: Adopt Mojo 1.0.0 as the pinned host baseline

**Context:** Mojo 1.0.0 released on August 11, 2026. Kero's manifests and
lockfile still selected 1.0.0b2, while the v1 compiler exposed interior-origin
errors in host code that sliced and reassigned the same `String` owner.

**Decision:** Pin the Mojo provider to `mojo==1.0.0` in Pixi, Kero's build
manifest, seed/self-host manifests, and compatibility tests. Fix host string
materialization by copying the source owner before reassignment. Keep Kero's
semantic, ownership, effect, diagnostic, and KIR contracts independent of Mojo;
the provider remains a versioned adapter.

**Rationale:** v1's stronger container-origin checking enforces the same
ownership boundary Kero needs at its host layer. The migration is therefore a
provider correctness update, not a language-design change. Kero currently does
not use v1-sensitive raw-pointer or accelerator package APIs, so those remain
future adapter work rather than speculative changes.

## 2026-08-11: Keep Kero in active pre-release semantic refinement

**Context:** Kero has no released v0 compatibility contract. The current
semantic documents are an executable design baseline, not a reason to defer
incompatibly better rules. Mojo 1.0's release also showed that names, defaults,
imports, safety boundaries, and fix-its deserve deliberate correction before a
stability promise.

**Decision:** Treat the current period as an active semantic audit. Every
keyword and semantic rule must either enforce an invariant libraries cannot
reliably provide, remove recurring source/compiler complexity, or open a
demonstrated performance/interop domain. Keep the human-readable source
contract and agent repair loop as joint requirements. Classify tooling,
compiler architecture, standard-library/runtime, and provider-boundary work
separately from portable language meaning.

The audit initially proposed context-free fixed-size defaults. The later
language-first resolution supersedes that weaker rule: every `[a, b, c]`
literal means `[T; 3]`, and dynamic `List[T]` construction always uses an
explicit constructor. Treat container view provenance,
constraint diagnostics, unsafe-operation reporting, and migration fix-its as
active refinement gates. Keep Mojo exception `try/catch` and backend `@inline`
outside portable Kero semantics.

**Rationale:** This reduces hidden allocation and semantic ambiguity while
preserving concise typed list construction. It also turns the most useful
Mojo 1.0 lessons into Kero-owned contracts without copying Mojo's syntax or
error model. No language surface is considered permanently closed until the
human/agent workload corpus, composition proofs, and diagnostic repair
evidence justify it.

## 2026-08-11: Make workflow support explicit and evidence-scoped

**Context:** The design used “agent-primary” language that could be read as
making agents the only intended users, while the user requirement is broader:
Kero must work for people who do not use AI, mixed human/agent teams, and fully
agent-led development. Some current claims about agent ergonomics were design
hypotheses rather than measured results.

**Decision:** Treat human-only, hybrid, and agent-led development as three
first-class product workflows over one Kero source and semantic contract. Put
workflow differences in docs, CLI/LSP integration, structured diagnostics,
fix-its, deterministic builds/tests, semantic inspection, and review controls.
Do not add agent-only syntax, hidden compiler state, or a second semantic model.
Label claims as observed, design decision, hypothesis, or deferred, and measure
agent repairability alongside human teachability and reviewability.

Reopen `nobreak` as a deferral/removal candidate pending search/parser workload
evidence. Keep `test` as a language/tooling bridge only if its declaration
semantics improve type-checking and discoverability; lower its body to ordinary
KIR and keep orchestration in the runner. Treat Mojo `try/catch` as provider-only and resolve the current
development-grammar reservation before stable-core review. Treat `@inline` as
a provider/compiler hint, not portable Kero meaning.

**Rationale:** This preserves a coherent language for non-AI users while giving
agents the properties that actually help automated development: canonical
source, explicit contracts, stable structured facts, local diagnostics, safe
fixes, and deterministic verification. It avoids claiming that any of those
properties are SOTA until a corpus measures them against simpler alternatives.

## 2026-07-20: Follow-up design adjudication

**Context:** The consolidated Claude review found apparent cohesion gaps around
blocking assertions, allocator visibility, borrowed iterator composition, and
missing channel forms. Sol's independent pass also found a real literal
grammar collision and an underspecified shared-iteration contract, while
rejecting the lock example as inconsistent with the existing callable rules.

**Decision:** Keep the v0 surface without `noblocking:`. The ordinary callable
families are synchronous, nonblocking, and capability-free, so
`Mutex.with_lock` cannot accept a blocking callback; `blocking` on the method
only describes mutex acquisition. Defer a dedicated blocking offload pool.
Make built-in borrowed cursors explicit for `Span`, fixed arrays, and standard
collections, and restrict user-defined v0 iteration to owned/value-level
`Item`; defer general borrowing iterators until cursor-tied associated-item and
return relations have an executable contract. Canonicalize literals as bare
Rune `'x'`, byte `b'x'`, and raw text `r"..."`. Keep `alloc` as a closed,
compiler-reserved provenance slot with an explicit stopping rule. Keep MPSC
channels and defer `select`/MPMC. Defer purity/totality annotations, implicit
laziness, HKTs, effect handlers, persistent ownership modes, and tail-call
guarantees.

**Rationale:** These choices resolve actual source/spec contradictions while
preserving Kero's small FP center (ADTs, exhaustive matches, immutable-by-
default values, closures, protocols, and explicit `Result`/`Optional`
composition). They expose the remaining limits as implementation/evidence gates
instead of inventing lifetime syntax, hidden effect state, or runtime promises.

## 2026-07-21: Reopen design review before permanent freeze

**Context:** The prior adjudication made the v0 prototype implementable, but it
described several load-bearing tradeoffs as if they were closed. A fresh audit
found no immediate ownership contradiction, yet identified three design areas
where implementation evidence alone must not decide the language: hidden
allocator provenance, multi-source borrowed values/iterators, and preservation
of the safety claim across backends and foreign code.

**Decision:** Treat the current v0 documents as a coherent implementation
baseline, not a final language freeze. Keep the existing nonblocking callback
rule and no `noblocking:` syntax. Make view provenance propagate through all
aggregate wrappers and reject returned values with multiple external anchors.
Require human-readable and machine-readable API summaries to expose allocation
and returned provider-bound storage. Require future unchecked kernel access to
carry an unsafe marker or a compiler-checked launch proof. Keep the general
borrowing-iterator design open until a corpus compares callback-style
zero-copy, compiler-known cursors, and a general hidden-provenance view
relation.

**Rationale:** This preserves the simple safe core while removing two ways to
hide obligations: an owning wrapper cannot erase a borrow anchor, and a target
profile cannot erase a kernel bounds obligation. It also prevents the current
callback escape hatch from being mistaken for a complete answer to fluent
zero-copy composition. No permanent design closure is claimed until the active
review lanes have evidence-backed outcomes.

## 2026-08-05: Define a provider-backed standalone product boundary

**Context:** The project goal is a complete, stable standalone language pursued by
one part-time developer, while Mojo has a substantially larger implementation
and ecosystem effort behind it. The language should participate in that
platform without requiring Kero to reimplement every runtime and library
component or making Mojo semantics the Kero contract.

**Decision:** Define standalone at the user-facing language and toolchain
boundary, not as implementation independence. Ordinary Kero users should use
Kero modules, APIs, diagnostics, package commands, and compatibility contracts
without writing Mojo. Mojo, C, MLIR/LLVM, and platform libraries may implement
Kero-facing facilities behind explicit, versioned adapters. Adapters must
preserve ownership, borrowing, allocation, failure, blocking/suspension,
destruction, transfer, and layout contracts. Direct Mojo interop remains
explicit and provider-specific.

Scope the first stable product to a complete CPU-oriented core for command-line,
parser, data-processing, compiler/tooling, and systems programs: core language
semantics, strings/bytes/collections, typed errors, ownership and cleanup,
modules, deterministic builds, tests, formatting, diagnostics, and provider-
backed paths/files/processes. Do not make self-hosting, Mojo-independent
compilation, a package registry, async networking, GPU language features,
broad target support, or a stable native ABI stable-core prerequisites.

**Rationale:** This keeps Kero serious and independently useful while using
Mojo where a solo project should not compete with a larger company-backed
compiler/runtime effort. It makes the stable boundary explicit and leaves
implementation replacement as a later, evidence-driven milestone rather than a
prerequisite for user value.

The intended ecosystem relationship is closer to Gleam participating in the
BEAM/Elixir ecosystem than to a thin Mojo syntax wrapper: Kero owns its source
semantics and user-facing contracts, while Mojo supplies a substantial host and
implementation ecosystem. The analogy does not imply that Mojo already
provides BEAM/OTP's runtime, supervision, or deployment model.

## 2026-07-21: Define a batteries-included standard-library boundary

**Context:** The repository had a broad standard-library philosophy but no
explicit scope separating the compiler bootstrap subset, portable everyday
batteries, and platform/domain extensions. Waiting until implementation would
make compiler dependencies and API boundaries accidental.

**Decision:** Ship a cohesive first-party library for ordinary systems work:
collections, text/Unicode, bytes/encoding, I/O/filesystems, processes,
time/randomness, synchronization/async, networking primitives, math basics,
testing, documentation, and profiling. Keep the prelude small; keep the
compiler-support subset narrower and deterministic; keep web frameworks, ORMs,
large ML frameworks, GUI toolkits, database drivers, and application policy in
external packages. Treat Mojo/MAX/MLIR and vendor runtimes as implementation or
interop providers behind explicit adapters, not as the portable stdlib
definition. Version `std` independently from language editions while pinning a
compatible release in the package graph.

**Rationale:** This gives Kero Go-like everyday coverage without importing a
large runtime or hidden effects. The scope is decided now, while individual
APIs remain workload- and contract-driven. A fresh Sol review is not required
for this boundary; request one when concrete view, networking/TLS, serialization,
or platform API contracts are ready for stabilization.

## 2026-07-15: Final surface closure

The final adversarial pass found and resolved grammar/spec collisions before
frontend migration. Assignment is statement-only (the RHS helper retains
right-associative chained assignment), `as` has a dedicated safe-cast level,
empty `[]` is a compiler-known owning dereference distinct from non-empty
generic/index brackets, and async nursery operands are postfix constructions so
their `as` binding cannot be confused with casts. `TaskGroup.join` is a
suspending callable and therefore appears as `await group.join()?`; cold tasks
may be explicitly `consume`d, but started tasks cannot be synchronously
discarded. Marker protocols and empty conformances may omit suites, while
`unsafe extend` records non-derivable invariants. The source-only parser and
manifest remain an earlier checkpoint; fixture migration is the next frontend
gate.

## 2026-07-10: Semantic-core simplification

**Context:** The first broad design set had good individual ideas but left
contradictions around region destruction, region/task interaction,
`@no_alloc` at FFI boundaries, callback representation, and capability
resolution. It also risked importing backend and concurrency complexity into
ordinary source code.

**Decision:** Rebuild v0 around a small explicit contract: affine ownership;
lexical allocation regions with RAII; verified compiler effect summaries;
named lexical capabilities; structured scoped tasks; `Send`/`Sync` transfer;
coherent protocols; and a hardware layer separate from the scalar core.

**Rationale:** Each rule has one source-level spelling and one lowering story.
The result is easier to read, generate, test, optimize, and diagnose than a
more expressive surface with hidden resolution or runtime exceptions.

**Deferred:** generalized borrowed-field relationships, transfer/disconnection
analysis, actors and supervision, detached tasks, automatic parallelism,
effect handlers, and GPU kernel types.

See [design revision research](research/design-revision-2026-07.md) and the
normative spec documents for detail.

## 2026-07-10: Pre-prototype closure audit

**Context:** A full initial-design audit found several production-critical
contracts that were present only as implication or had incompatible examples:
normal task completion could hide child errors; float comparison conflicted
with `Eq`/hashing; matching had no ownership rule; allocation failure, Unicode
scalars, atomics, C export, and comptime limits lacked complete contracts.

**Decision:** Keep Kero's core model and close those contracts explicitly.
Normal task groups require explicit `await join()?`; normal-path `async let`s
are awaited.
Patterns inspect named places by borrow and move only through `consume`. Floats
are `PartialEq`/`PartialOrd`, maps use keyed hashers, allocation has explicit
`try_*` forms, text distinguishes `Byte`/`Rune`/graphemes, atomics require
memory order, and C exports are synchronous non-unwinding ABI boundaries.

**Rationale:** These rules remove hidden failure, ownership, data-race, OOM,
Unicode, and ABI behavior while adding only explicit, composable mechanisms.
The remaining work is executable evidence gates, not further surface growth.

## 2026-07-11: Portability and pitfall closure

**Context:** An independent second pass found executor-dependent task capture,
cancellation masking a causal child error, an impossible region-promotion
example, incomplete channel backpressure, erased FFI span access contracts, and
examples that contradicted the normative grammar and type laws. A comparison
against documented Go, Rust, Zig, Odin, and Mojo failure modes showed related
footguns around loop capture, typed nils, task pinning, cancellation safety,
implicit context, and premature async stabilization.

**Decision:** `TaskGroup.spawn` may cross threads and therefore requires `Send`
owned captures and `Sync` borrowed referents; `async let` remains executor-local.
Group arbitration preserves the causal non-cancellation error and keeps
cancellation provenance outside converted `E`. Bounded channel sends suspend,
return ownership on failure or pre-commit cancellation, and expose `try_send`.
Started task frames are runtime-stable without user-visible pinning. Loop
bindings are fresh per iteration; `dyn` values are non-null. Shared and mutable
FFI spans carry distinct read/write/no-capture promises. API compatibility uses
declared guarantees and caller obligations, not incidental inferred effects.

**Rationale:** These rules make legality independent of scheduler choice,
prevent cleanup from hiding the real failure, preserve affine ownership across
cancellation, and keep optimization contracts valid at foreign boundaries.
They also avoid importing a local-task hierarchy, public pinning vocabulary, or
one monolithic implicit context into v0.

**Alternatives rejected for v0:** scheduler-dependent capture legality; a
separate `LocalTaskGroup`; lowest-index cancellation errors; blocking bounded
send; implicit closure erasure; nullable dynamic protocol values; and raw
foreign spans without access/capture promises.

## 2026-07-11: Whole-language composition closure

**Context:** The portability pass still evaluated several features mostly in
isolation. A stricter composition audit exposed ambiguous ownership at call
sites, implicit success construction, allocator provenance gaps, match-guard
moves, async teardown order, unsafe-wrapper leakage, recursive layout, const
default effects, text indexing, and source/ABI evolution boundaries.

**Decision:** Every committed v0 feature now needs a reference rule, canonical
elaboration, compiler contract, composition matrix entry, and executable proof
gate. Named non-`Copy` places use `consume(place)` at owned call boundaries;
temporaries and data assembly move naturally. `Ok`/`Some` construction is
explicit. Allocation uses one lexical provider with hidden result provenance.
Consuming matches borrow through guard selection and move only in the chosen
arm. Structured async joins before synchronous destruction and region release.
Safe wrappers may contain audited unsafe operations without making callers
unsafe. Recursive values require explicit indirection. Defaults are const in
v0, string slicing preserves UTF-8 validity, and source compatibility is
separate from stable C ABI.

**Subjective alternatives:** Rust-like declaration-only moves were terser but
made ownership transfer too easy to miss; a transfer marker on every temporary
was rejected as noise. Runtime defaults were more expressive but concealed
failure, allocation, and compatibility changes. Structured heterogeneous
templates were moved behind an evidence gate rather than pretending their
ownership and consumer contracts were complete.

**Rationale:** These choices make cost, control flow, and ownership visible at
the boundaries where readers need them while preserving ordinary expression
composition inside values. No committed feature relies on scheduler choice,
host semantics, hidden boxing, implicit allocation provenance, or a safe
wrapper leaking its implementation obligations into callers.

## 2026-07-12: Mojo-native compiler without an interim frontend

**Context:** Mojo 1.0 is in beta, final 1.0 and compiler opening are planned for
2026, and Kero is not schedule constrained. A Rust frontend would accelerate
the first parser but would likely become migration work once Kero adopts deeper
Mojo and MLIR integration.

**Decision:** Plan the first Kero compiler as a Mojo-native semantic frontend
over the opened Mojo/MLIR pipeline and do not build a temporary Rust
implementation. Before compiler code, finish grammar, conformance fixtures,
Kero-specific fact/pass schemas, and integration probes. Reuse Mojo compiler
representations wherever their contracts fit; do not prebuild a duplicate
general-purpose Kero IR. Public Kero artifacts never expose compiler-private
Mojo objects.

**Alternatives:** A Rust frontend provides mature compiler libraries now but
creates a probable replacement project. Coupling directly to undocumented Mojo
internals may reduce adapter code but makes Kero depend on unstable APIs. Doing
nothing until release wastes time that can close transferable specifications
and fixtures.

**Rationale:** Indexed arenas, explicit IDs, deterministic schemas, and stable
pass contracts make a Mojo-native compiler practical while preserving the
option to refactor individual adapters after source release. The work completed
before that gate remains useful regardless of Mojo's internal architecture.

## 2026-07-12: Self-hosting and Mojo independence

**Context:** Treating Mojo as merely one backend would discard much of the
reason Kero targets Mojo/MLIR, while making Mojo permanently mandatory would
leave the language strategically dependent on one compiler and runtime.

**Decision:** Kero first elaborates its stronger semantics into the smallest
compatible Mojo compiler representation. It later rewrites the frontend in
Kero and verifies stage-2/stage-3 bootstrap reproducibility. A direct MLIR
backend then permits ordinary builds without Mojo. Mojo remains an optional
backend for accelerators, MAX, packages, kernels, and hardware facilities.
MLIR/LLVM and platform toolchains remain acceptable external dependencies.

**Rationale:** Self-hosting and backend independence are separate. Owning Kero's
semantic facts, diagnostics, runtime ABI, and compatibility contract prevents
lock-in; reusing general compiler and hardware infrastructure prevents a
low-value rewrite of MLIR, LLVM, linkers, and mature Mojo libraries.

## 2026-07-13: Source-only frontend before compiler opening

**Context:** Waiting for Mojo's opened compiler surface gated all frontend work,
even though source files, arenas, diagnostics, and Kero semantic facts do not
need compiler-private APIs. A temporary Rust frontend would create avoidable
replacement work.

**Decision:** Begin a pinned, source-only Mojo frontend now. It may implement
Kero-owned source and semantic data structures using stable Mojo language and
runtime facilities, but it may not depend on guessed parser, elaborator,
package, or compiler-IR interfaces. Keep the opened-compiler probe as a
separate integration gate and retain generated Mojo as the fallback adapter.

**Rationale:** This produces executable feedback and reduces uncertainty while
keeping the likely refactoring surface—the backend/integration adapter—small
and replaceable.

## 2026-07-15: Normative surface closure after final Sol audit

**Decision:** Freeze the v0 source contract before migrating the source-only
parser. Assignment is statement-only with no chained assignment expression;
parameter ownership is written once in the type; `extern "C" fn(...)` is the
only ABI-qualified function pointer; safe `as` casts use a closed,
target-independent numeric widening table; empty `[]` dereferences `Box[T]`
only, with borrow/mutable-place/consume semantics stated explicitly. Regions
use `region name:` and the current legacy parser fixtures are listed as
pending migration rather than claimed coverage.

**Decision:** `Result`, `Optional`, `Task`, and fixed `@must_use` values are
hard must-use. `let _ =` is the general explicit discard; standalone
`consume(cold_task)` is the dedicated cold-task discard. `blocking` is a
public effect, `nosuspend:` is independent, and `Drop`/`defer`/`errdefer` are
nonblocking so cleanup cannot smuggle a caller effect. Structural `Send`/`Sync`
derivation remains safe even though the protocols are marked unsafe; only
non-derivable implementations require `unsafe extend`.

**Rationale:** These rules remove parse backtracking and hidden effect/ownership
contracts while keeping the high-value expressive forms. The next gate is
fixture/parser migration against this contract, not further surface invention.

## 2026-07-16: Final independent review and parser migration gate

**Context:** The final independent review checked the closed language surface
and its callable/closure wording after the 2026-07-15 normative pass. One
sentence still implied that all richer closures could use generic `Callable`,
which was too broad for the declared effect contract.

**Decision:** Treat `fb31483` as the final design-closure correction. Captured
effect-safe closures use the corresponding `Callable*` protocol, asynchronous
callbacks use `AsyncCallableOnce`, and `Closure.new` accepts only reusable
effect-safe callables in v0. Proceed now with `kero-fb0j`, migrating the frozen
grammar and conformance fixtures while keeping compiler-private Mojo/MLIR
integration deferred under `kero-7plt`.

**Rationale:** The source contract is now internally consistent and executable
work can reduce parser/fixture drift without creating backend migration debt.

## 2026-07-16: Close the frozen parser gate

**Context:** The source-only parser migration added canonical v0 statement
forms, fixture diagnostics, and downstream binding recognition. The complete
manifest now covers all 145 grammar productions with no staged rules, and the
full source-only suite passes.

**Decision:** Close `kero-fb0j` at commit `4fa0389`. Treat `kero-33h7` and
`kero-6rl3` as the next implementation gates, but require executable evidence:
the Kero frontend port needs a bootstrap compiler path, and direct MLIR needs
installed optimizer/translator/linker tools. Keep `kero-7plt` deferred until
the Mojo compiler surface is actually available.

**Rationale:** This separates completed source-contract work from backend and
self-host claims that cannot be verified in the current environment.

## 2026-07-17: Make the Mojo host source-driven before backend integration

**Context:** The repository had a working Mojo-built executable, but it only
ran a hardcoded source model. Treating that as a compiler would overclaim the
Mojo-hosted milestone and leave no executable path for the next frontend work.

**Decision:** Make the seed compiler accept source paths through `kero check`
and `kero build`, run the existing Kero-owned frontend passes, and emit a
deterministic, explicitly provisional `kero.seed.v0` artifact. Keep native
lowering, cryptographic source digests, complete ownership/effect facts,
compiler-private Mojo integration, self-hosting, and direct MLIR as separate
gates.

**Rationale:** This gives the source-only Mojo host a real, reproducible input /
output boundary without binding Kero semantics to unstable Mojo internals or
pretending that textual MLIR plans are executable backend evidence.

## 2026-07-17: Verify the first direct-MLIR CPU boundary

**Context:** The textual MLIR contract existed, and the environment initially
had no MLIR tools. The compiler goal requires executable evidence, not just a
plan or fake process response.

**Decision:** Pin conda-forge MLIR/LLVM/Clang 22.1.8 and make the checked scalar
pipeline explicit: Kero seed frontend -> textual MLIR with Kero locations ->
`mlir-opt` arithmetic/function lowering -> MLIR-to-LLVM translation -> Clang
link -> CPU execution. Keep this slice separate from Mojo compiler integration
and reject Mojo-named backend tools.

**Rationale:** MLIR is infrastructure, not a competing language host. This
proves Kero can have a replaceable direct backend while retaining the Mojo host
for frontend development and future accelerator support. The scalar boundary
is deliberately small enough to verify end-to-end without overclaiming language
coverage.

## 2026-07-20: Keep parser fact ports narrow and origin-bearing

**Context:** The Kero-authored syntax pass previously proved only function-header
counting and delimiter balance. The next self-host slice needed to cross a real
declaration boundary without pretending that the full lossless AST or semantic
parser had been ported.

**Decision:** Extend the existing `kero.syntax.facts.v0` pass with top-level
declaration kind/name/byte-origin records and per-kind counts. Keep it as a
source-level fact pass, and validate it against a struct-bearing compiler
module through both the seed runtime and generated stage-2 artifact.

**Rationale:** Declaration identity and origin are the smallest useful parser
fact beyond balance, and the same serialized evidence can feed later AST/name
passes. Keeping the schema and overlap boundary narrow avoids creating a second
IR or silently treating line recognition as a complete parser.

## 2026-07-20: Adjudicate practical language cohesion

**Decision:** Keep the current Kero core and close its contracts before adding
new paradigms. Adopt always-affine `Box`, explicit `Span`/`List` byte ownership,
consuming/error-operator semantics, contextual fixed arrays, suite layout inside
delimiters, statement-only assignment, explicit derive/default rules, bounded
comptime inspection, typed `dyn` erasure, static-generic cost guarantees, UFCS
compatibility classification, `Byte = U8`, and the narrow C ABI table. Remove
`priv`; module-private remains the unmarked form.

**Rationale:** These changes reduce ambiguity and hidden cost without imposing
strict FP or Rust-like lifetime/call-site annotation noise. Bitwise/shift syntax
and static byte strings are valuable but stay v0.1 gates until parser, protocol,
lowering, and diagnostic evidence is complete.

## 2026-07-20: Verify layout and ABI closure before frontend continuation

**Context:** The normative spec admitted suite bodies inside delimiters and
excluded `I128`/`U128` from C ABI, but the implementation audit found the layout
lexer and FFI checker did not yet preserve those contracts.

**Decision:** Implement a scoped suite-layout stack for delimiter-contained
closures, extend synchronization analysis across nested callback suites, and
reject `I128`/`U128` in C ABI declarations. Use declaration-level
`@default[Variant]` rather than a nested enum-variant attribute.

**Rationale:** This keeps the implementation and specification on one semantic
boundary before more frontend facts are ported; it avoids silently accepting a
non-portable ABI or losing safety diagnostics when readable closure syntax is
used.

## 2026-07-20: Keep operator facts lexical before expression parsing

**Context:** The executable Kero tree now preserves statement ownership and
conservative expression-root roles, but it still lacks a Kero expression
parser. The next useful handoff is operator source evidence without creating a
second precedence or AST implementation.

**Decision:** Emit `kero.syntax.operators.v0` from the existing Kero syntax
module. Record recognized symbol compounds and lexical `as`/`consume` words
with half-open byte spans and delimiter depth, while skipping strings and
comments. Leave precedence, contextual punctuation roles, operator legality,
and malformed-token recovery seed-owned.

**Rationale:** Operator spans are the smallest parser input that materially
advances expression ownership and can be compared byte-for-byte between the
seed runtime and generated stage-2 artifact. Keeping the facts lexical avoids
silently hard-coding precedence or treating numeric/member punctuation as
already-elaborated operators.

## 2026-07-20: Keep expression roots source-preserving before precedence

**Context:** The Kero syntax pass now has lexical operator candidates and
conservative statement-tree expression shapes, but it does not yet own a
precedence parser or lossless expression AST.

**Decision:** Emit `kero.syntax.expressions.v0` as a bounded ownership/input
record. For each non-empty logical statement, preserve a half-open expression
span, tree ID, logical line count, header role, and conservative root shape;
trim trailing whitespace/comments without rewriting source. Leave precedence,
contextual punctuation, names/types/ownership, malformed-input recovery, and
lossless AST construction seed-owned until a Kero parser can reproduce them.

**Rationale:** A stable source range lets later token and precedence passes
attach facts without a second parser implementation. The explicit boundary is
small enough for runtime/generated parity and avoids treating shallow shape
labels as semantic expression nodes.

## 2026-07-20: Attach lexical operators to roots before precedence

**Context:** Expression roots now preserve source ownership, while the lexical
operator pass independently preserves candidate spans and delimiter depth.

**Decision:** Emit `kero.syntax.expression-operators.v0` with each candidate's
half-open span, delimiter depth, and owning expression tree ID. Exclude binding
assignment tokens before the root span and suite-body tokens after a header
colon. Keep strings/comments skipped and leave precedence, contextual
punctuation roles, and AST construction seed-owned.

**Rationale:** Root-local operator ownership is the smallest useful handoff to
a future precedence parser. It lets later grouping facts join tokens to stable
source roots without silently changing lexical candidates into semantic nodes.

## 2026-07-20: Derive precedence candidates from owned operator facts

**Context:** Root-local operator facts now preserve the exact candidate spans
and tree ownership needed by a precedence pass, while the frozen v0 grammar
defines a fixed precedence ladder with non-associative comparison/range forms
and contextual `as`/`?` cases.

**Decision:** Emit `kero.syntax.expression-precedence.v0` by reclassifying the
existing root-local records. Record tier, rank, associativity, and explicit
context labels; preserve ambiguity for unary/binary `-`, postfix/contextual
`?`, and cast/binder `as`. Include reserved `is` and `await` word candidates.
Do not construct delimiter groups, precedence trees, or AST nodes yet.

**Rationale:** Derivation keeps one lexical source of truth and makes the
frozen grammar visible to the future parser without prematurely claiming
contextual classification or semantic ownership. The labels are independently
parity-checkable in the seed runtime and generated stage-2 artifact.

## 2026-07-20: Keep delimiter groups balanced and root-owned before AST

**Context:** Root spans, lexical operators, and precedence candidates now form
stable expression input facts, but malformed delimiter recovery and the
lossless expression AST remain seed-owned.

**Decision:** Emit `kero.syntax.expression-groups.v0` only for balanced
parenthesis, bracket, and brace groups whose spans fall inside an expression
root. Preserve root ID, parent group ID, and delimiter depth. Discard unmatched
or mismatched stack state at each logical-root boundary instead of inventing
recovery nodes.

**Rationale:** Balanced delimiter ownership is the smallest structural input
needed to build expression nodes and nested groups later. Keeping recovery out
of this pass prevents malformed source from acquiring speculative AST shape and
keeps seed diagnostics authoritative.

## 2026-07-20: Make root/group node envelopes the AST handoff

**Context:** Expression roots and balanced delimiter groups now have stable
source spans and ownership, but precedence trees, lossless token ownership,
recovery, and semantic expression nodes are not yet Kero-owned.

**Decision:** Emit `kero.syntax.expression-nodes.v0` by deriving root and group
records into explicit node envelopes. Preserve the embedded root/group facts and
parentage, but do not infer precedence, names, types, ownership, recovery, or
semantic graph edges.

**Rationale:** A deterministic node inventory gives the eventual AST builder a
single stable input surface while keeping syntax facts compositional. Deriving
it from existing records avoids a second source-span implementation and makes
seed/runtime/stage-2 parity straightforward.

## 2026-07-20: Preserve lexical expression atoms before name elaboration

**Context:** Root and balanced-group node envelopes now provide stable
expression ownership, but a Kero-authored AST/name pass still needs source-
located atom candidates without pretending to resolve semantics.

**Decision:** Emit `kero.syntax.expression-atoms.v0` from existing expression
roots. Preserve source-order word and decimal-leading literal candidates with
half-open byte spans and root IDs, assigning only coarse `word`, `literal`, or
`keyword` kinds. Skip strings, comments, and punctuation; leave literal
decoding, contextual keyword interpretation, name/reference resolution, type
inference, ownership, and semantic graph edges to later passes.

**Rationale:** This is the smallest AST-input slice that gives later
classification and name binding stable source origins while retaining one
root-ownership source of truth. Avoiding string decoding and semantic lookup
prevents lexical overlap from becoming a second, drifting parser.

## 2026-07-20: Keep atom context conservative and origin-bearing

**Context:** Root-local atoms now preserve words and literal candidates, but
the next parser step needs a little local context for call/member/argument
shape without making lexical adjacency into name or type semantics.

**Decision:** Emit `kero.syntax.expression-atom-context.v0` by rescanning the
existing expression-root boundary and preserving each atom's source span,
root ID, delimiter depth, and a conservative role. `primary`, `operand`,
`argument`, `callee`, and `member` are punctuation-adjacency hints; `literal`
and `keyword` remain lexical categories. Do not resolve references, decode
literals, infer types, or assign ownership.

**Rationale:** A separate schema keeps the earlier atom contract stable while
giving the future name/AST pass an inspectable local hint. Explicitly treating
the roles as hints prevents whitespace/punctuation heuristics from becoming a
second semantic parser and keeps malformed/recovered input seed-owned.

## 2026-07-20: Preserve unresolved expression reference candidates

**Context:** Atom context now gives the parser local shape hints, but name
elaboration still needs an origin-bearing list of word candidates that does
not pretend to know their lexical scope or binding mode.

**Decision:** Emit `kero.syntax.expression-references.v0` for word atoms inside
owned expression roots. Preserve deterministic source-order IDs, half-open
spans, and root IDs; exclude lexical keywords and literals. Leave module and
local scope construction, imports, binding-pattern ownership, duplicate
checking, captures, and unresolved-name diagnostics to later semantic passes.

**Rationale:** This gives a name resolver a stable, source-preserving input
without duplicating semantic lookup in a lexical overlap pass. Keeping the
candidate set explicit also makes later filtering and diagnostic ownership
auditable against the frozen expression-root boundary.

## 2026-07-20: Join reference candidates to syntax-tree scopes

**Context:** Unresolved expression reference candidates have stable roots and
origins, but a resolver needs deterministic enclosing scope ownership before it
can match bindings.

**Decision:** Add an additive `scope=` field to
`kero.syntax.expression-references.v0`, populated from the same indentation
stack and statement IDs used by `kero.syntax.tree.v0`. Preserve top-level and
nested function/closure ownership without performing lookup, binding-mode
inference, duplicate checking, capture analysis, or diagnostics.

**Rationale:** Reusing the tree's scope identity prevents two competing scope
models and gives later semantic passes a join key. Keeping the candidate
records unresolved preserves the lexical/semantic boundary and avoids
silently treating syntactic containment as successful name resolution.

## 2026-07-20: Keep binding-name candidates separate from pattern semantics

**Context:** Scoped unresolved references now have a deterministic join key,
but the existing binding pass only records statement kind, indentation, and
origin. A resolver needs explicit binding-name inputs without a speculative
pattern implementation.

**Decision:** Emit `kero.binding-candidates.v0` with one first
identifier-like candidate per binding statement. Preserve binding kind,
source span, and indentation; support the first candidate in tuple/variant
patterns as an input hint. Do not claim complete destructuring, aliases,
refutability, scope matching, ownership, or type inference.

**Rationale:** A separate schema prevents the stable `kero.bindings.v0`
statement facts from acquiring accidental semantic meaning. It gives the
future scope matcher a source-preserving candidate while keeping pattern
elaboration explicit and auditable.

## 2026-07-20: Make binding/reference scope joins explicit

**Context:** Binding candidates and unresolved expression references now both
preserve origins, but they need one shared scope identity before matching can
be implemented without a second scope model.

**Decision:** Reuse the syntax-tree logical-statement/suite stack for binding
candidates. Add enclosing `scope=` and deterministic `key=<scope>:<name>`
fields to binding and reference records. Top-level candidates use `-1`; nested
candidates use their enclosing suite statement ID. Do not infer lookup,
shadowing, captures, ownership, or unresolved-name diagnostics from key
equality yet.

**Rationale:** One scope source of truth makes the future resolver join
auditable and preserves source origins across passes. Keeping key equality as
an input rather than a resolution result prevents syntactic containment from
silently becoming semantic binding.

## 2026-07-20: Classify bounded reference/binding matches

**Context:** Binding and expression-reference candidates now share
source-origin scopes and deterministic `scope:name` keys, but the next pass
needs an executable join without claiming complete name semantics.

**Decision:** Emit `kero.names.matches.v0` with source-order reference records
classified as `local`, `outer`, `module`, or `unresolved`. Match only against
already-seen bounded binding candidates in active syntax-tree scopes and
top-level declaration names; retain the reference origin, root/scope key, and
binding candidate ID. Keep imports, parameters, complete patterns, shadowing,
captures, duplicate checking, ownership, types, and diagnostics outside this
pass.

**Rationale:** This creates a concrete, auditable resolver input while keeping
the frozen lexical/reference/binding schemas stable. Reusing the same scope
stack prevents a second scope model, and explicit status labels let later
semantic passes distinguish a syntactic candidate match from final lookup.

## 2026-07-20: Keep precedence attachment bounded and ambiguity-preserving

**Context:** Frozen root-local precedence candidates now have source origins,
balanced-group facts, conservative expression nodes, atom/context facts, and
bounded name-match inputs, but no executable operator tree exists yet.

**Decision:** Emit `kero.syntax.expression-precedence-tree.v0` as a bounded
operator attachment handoff. Use the frozen rank/associativity ladder to attach
tighter candidates beneath looser candidates, preserve root/depth/parent
relations and explicit delimiter roles, and mark contextual candidates
`ambiguous` rather than resolving them. Keep malformed recovery, lossless token
ownership, name/type resolution, ownership, and final semantic diagnostics out
of the pass.

**Rationale:** This gives the self-hosted frontend an executable structural
boundary without prematurely turning lexical overlap facts into a semantic AST.
Root/depth/parent data is sufficient for the next parser handoff, while
explicit ambiguity and delimiter boundaries prevent contextual syntax from
being silently guessed. The pass is required to match both the seed runtime and
generated stage-2 compiler, so source helpers must stay within the seed
runtime's supported operation subset.

## 2026-07-21: Compose a source-preserving expression forest

**Context:** Root, balanced-group, atom-context, and precedence-tree facts now
exist as separate executable handoffs. A later lossless parser needs one
joinable input without inferring operands or semantic ownership from lexical
adjacency.

**Decision:** Emit `kero.syntax.expression-forest.v0` by composing the existing
fact strings. Retain root/group/operator/atom records and source spans. Emit
only balanced-group containment edges and precedence-parent edges. Atom records
retain root, delimiter depth, and conservative context roles but receive no
speculative group or operand owner. In the driver, compute the constituent
facts once and pass them to `syntax_expression_forest_from_facts`; retain a
text-taking wrapper for direct source-level use.

**Rationale:** The forest is a useful parser boundary while remaining honest
about what the lexical overlap proves. Explicit composition avoids a second
source scanner and keeps seed/generated parity deterministic. Keeping atom
ownership and recovery out prevents the intermediate record from hardening a
wrong AST before the lossless parser and diagnostics contracts are ported.

## 2026-07-21: Preserve expression-root token slices before parsing

**Context:** The expression forest now joins roots, groups, precedence nodes,
and atom context, but the future lossless parser still needs source-ordered
token origins rather than only lexical words and operators.

**Decision:** Emit `kero.syntax.expression-tokens.v0` by joining
`kero.tokens.v0` records to expression-root spans. Retain token kind,
expression-local ID, root ID, and half-open byte origin. Compute the join from
already-produced root/token fact strings in the driver; do not duplicate the
source scanner. Leave exact spelling, whitespace/comments, malformed recovery,
delimiter inference, and AST ownership to later parser stages.

**Rationale:** Token slices create the minimum source-preserving input needed
for a lossless expression parser while keeping the existing seed-owned lexer
and diagnostics authoritative. Root-span containment is auditable and
deterministic, and no token-to-AST claim is made until grouping and recovery
contracts are executable in Kero.

## 2026-07-21: Keep memory safety invariant across backend profiles

**Context:** Current Rust discussion emphasizes that `unsafe` is a programmer
obligation rather than a proof; Zig offers useful runtime checks but disables
them in some release profiles; Fil-C provides comprehensive dynamic C/C++
safety through capabilities and GC; and Mojo combines ownership with explicit
unsafe pointer types and MLIR-native lowering.

**Decision:** Safe Kero has one memory-safety semantics across debug, release,
CPU, and accelerator profiles. Backends may remove checks only after proving
the access safe. Optional hardened instrumentation may add runtime evidence,
but unsafe operations, raw/foreign assumptions, and their obligations remain
explicit and machine-readable. Fil-C-style GC/capability pointers and Zig-style
release safety disabling are not Kero defaults.

**Rationale:** This preserves zero-cost static ownership, deterministic
destruction, and predictable accelerator semantics without losing a practical
testing path for unsafe boundaries. It also makes Kero's safety claim honest:
safe source is protected by the compiler contract, while unsafe/foreign code
still requires an auditable wrapper and backend proof.

## 2026-07-21: Use Mojo as the initial host, not the language definition

**Context:** Mojo currently provides the most direct executable path to MLIR,
heterogeneous targets, compile-time specialization, and ownership-oriented
host values, while the compiler source and a stable embedding boundary remain
unverified. Rust is a stronger mature fallback but would require a separate
MLIR integration and eventual frontend replacement.

**Decision:** Continue the source-only Mojo-hosted seed and Kero-authored
frontend path. Keep Kero's facts, diagnostics, origins, ownership, effects,
and source compatibility independent of Mojo representations. Re-evaluate a
direct integration only after an actual buildable, versionable Mojo compiler
source release; after Kero self-hosts, Mojo becomes optional while direct MLIR
remains the independence proof.

**Rationale:** This advances the requested compiler path without accruing an
interim Rust frontend that must be discarded, while preserving a clean escape
route if Mojo's source opening does not expose a usable integration seam.

## 2026-07-21: Adopt BoundaryML's agent ergonomics only in tooling

**Context:** BoundaryML's current language overview emphasizes inventing little,
canonical forms, invalid-state prevention, local edits, structural `describe`
queries, and deterministic traces. Its runtime validation, reflection, and
implicit green-thread features target agent/LLM workflows rather than native
memory-safe execution.

**Decision:** Plan compiler-backed `kero describe` and deterministic trace/
replay projections over existing Kero facts. Do not add dynamic `any`, runtime
type erasure, reflection-based evaluation, or implicit async propagation to
the language core.

**Rationale:** Agents benefit from the same stable facts and canonical
diagnostics as humans, but Kero must keep ownership, effects, allocation, and
concurrency visible and statically checkable.

## 2026-07-21: Use expression-local roots for parser joins

**Context:** The token/group pass used expression-local root IDs, while
operator and atom-context facts still carried logical-statement IDs. A direct
root-and-span parser-input join therefore produced no operator or atom
annotations for expressions following declaration headers.

**Decision:** All expression parser-input facts use the expression-root
sequence as their provenance key. Non-expression logical statements do not
advance that sequence. The parser-input pass joins token groups to groups,
precedence nodes, and atom context only when root and half-open span both match;
absence is explicit as `-1` or `none`.

**Rationale:** One provenance key makes source facts composable and auditable.
Exact joins prevent lexical adjacency from becoming implicit AST ownership and
leave recovery, operands, typing, names, and ownership for the lossless parser
and later semantic passes.

## 2026-07-21: Define standard-library scope

**Context:** Kero needs a batteries-included first-party library, but the
compiler-support subset must stay smaller and deterministic while the frontend
bootstraps.

**Decision:** Make collections, text/Unicode, bytes/encoding, I/O/filesystems,
processes, time/randomness, synchronization/async, networking primitives,
math basics, testing, documentation, and profiling first-party scope. Keep the
prelude small and the compiler-support subset narrower than the full library.
Keep web frameworks, ORMs, large ML frameworks, GUI toolkits, database drivers,
and application policy outside `std`; Mojo/MAX/MLIR and vendor runtimes remain
implementation or interop providers behind adapters. Version the library
independently from the language edition while pinning a compatible version in
the package graph.

**Rationale:** Defining the boundary now makes implementation sequencing and
portability explicit without pretending individual APIs are stabilized. The
concrete view, networking/TLS, serialization, platform, and self-host subset
contracts remain workload-driven review gates.

## 2026-07-21: Use Mojo-backed standard-library adapters during bootstrap

**Context:** The first compiler and `std` implementation need a short path to
working strings, collections, I/O, processes, concurrency, and MLIR/target
support. Reimplementing mature facilities in Kero before self-hosting would
create implementation debt without improving Kero's source contracts.

**Decision:** Use the pinned Mojo standard library and host/platform facilities
where they are the easiest correct providers during bootstrap. Expose them
through Kero-owned adapters: provider values, error conventions, allocation,
blocking/async behavior, ownership, view provenance, and unsafe/foreign effects
must not leak into portable Kero APIs. Wrap OS/network/TLS/crypto/hardware and
MLIR facilities rather than reimplementing them. Port algorithms or tests from
Go, Rust, or other languages only when their license/provenance is recorded and
their behavior passes fresh Kero contract tests; do not copy their public APIs
or semantic assumptions.

After frontend self-hosting and the direct-MLIR gate, move semantic cores and
profiled hot paths into Kero as evidence warrants. Keep mature compiler,
operating-system, linker, and hardware infrastructure as providers. Mojo is
then optional for ordinary portable builds, not something Kero must replace
wholesale.

**Rationale:** This preserves velocity and access to Mojo's MLIR-oriented path
without making Mojo the language definition. It also avoids importing Rust
lifetime/`unsafe`, Go GC/`nil`/context, or Mojo pointer/origin assumptions into
Kero by analogy. The standard-library scope document records this policy and
the bootstrap subset remains narrower than the full library.

## 2026-07-21: Keep source trivia separate from semantic parser facts

**Context:** A lossless parser needs comments and formatting spans, but the
current source/token and expression passes are intentionally conservative
overlap facts rather than an AST or recovery implementation.

**Decision:** Emit `kero.trivia.v0` as source-level whitespace and comment
spans, then expose `kero.syntax.expression-trivia.v0` only for trivia fully
contained by an existing expression root. Preserve byte origins and explicit
root IDs; do not assign trivia to AST nodes, operands, semantic expressions,
or malformed-input recovery yet.

**Rationale:** Keeping trivia lossless but orthogonal prevents formatting or
comments from acquiring accidental semantic ownership. Exact half-open span
joins are deterministic for the seed, runtime, and generated stage-2 paths,
while leaving the future parser free to define attachment and recovery rules
with complete source context.

## 2026-07-21: Use one ordered item stream for the lossless parser handoff

**Context:** The source-only frontend now has separate expression-token and
expression-trivia facts. A future lossless parser needs one deterministic
source-order stream, but merging them must not silently turn lexical input into
AST or recovery ownership.

**Decision:** Emit `kero.syntax.expression-items.v0` by merging the two owned
streams by half-open byte start. Preserve token IDs for token items and use
`token=-1` for trivia items, retaining kind, root, and origin. Keep AST
attachment, malformed recovery, and semantic interpretation out of this pass.

**Rationale:** One ordered input makes parser consumption and source mapping
simple while preserving the distinction between lexical tokens and trivia.
The explicit marker and deterministic tie rule (`token` first at equal starts)
make seed/runtime/stage-2 parity auditable without freezing future parser
attachment policy prematurely.

## 2026-07-21: Extend the ordered item stream to logical statements

**Context:** Expression-root items cover only expression spans. Declarations,
bindings, control flow, and multiline statements already have non-overlapping
logical spans, so the lossless parser would otherwise need a second source
reconstruction path.

**Decision:** Emit `kero.syntax.logical-items.v0` by merging all source tokens
and source trivia contained by each logical-statement span. Use a deterministic
source-token ordinal for token items and `token=-1` for trivia; retain logical
IDs, kinds, and half-open origins. Do not assign AST or malformed-recovery
ownership.

**Rationale:** One item contract across expression and statement boundaries
reduces parser special cases while preserving source fidelity. Logical spans
are non-overlapping, making ownership and parity deterministic without
inventing nested AST relationships.

## 2026-07-21: Tighten the middle-path ownership and effects contract

**Context:** A follow-up comparison of Mojo, Swift, Austral, Vale, Pony, Zig,
Odin, Gleam, Koka, Move, and Fil-C exposed several places where Kero's goal of
being easier than Rust could otherwise become ambiguous: local borrow liveness,
provider capture, Copy/consume propagation, arithmetic ownership, and async
callable storage.

**Decision:** Keep the sophisticated affine/borrowed semantic core, but make
the common path uniform. Local borrows end at last use per control-flow path,
with implicit call reborrows, two-phase mutable-call activation, field/tuple
disjointness, checked dynamic splitting, closure/task boundaries, and
lexical-region exit as hard bounds.
Lexical capabilities are ordinary explicit captures except injected
`Cancellation`. Owned uses of `Copy` values copy; `?` follows that rule and
`consume(copy_value)` is redundant. Arithmetic operators stay borrowed by
default, with explicit consuming/in-place methods for large affine values.
Heterogeneous stored async handlers remain deferred. V0 exposes no lifetime
syntax; any later addition must pass the six-workload corpus and feature-growth
ratchet in `docs/design-review.md`.

**Rationale:** This accepts complexity where it buys safety, predictable cost,
and high-performance escape hatches, while avoiding Rust-like call-site noise,
Pony-like capability vocabulary, Koka-like effect proliferation, or silent
runtime fallback. It also preserves a single source of truth for diagnostics,
lowering, and agent-readable API inspection.

Sol's follow-up review further narrowed the gate: safety invariants may be
justified by one severe failure class, while surface syntax must remove repeated
complexity and identify the competing form it replaces. Admission also requires
formatter, expansion, diagnostics, evolution, backend-preservation, and
comparative Kero/Rust measurements for annotations, restructuring, copies,
allocation, generated hot loops, and runtime. Consuming/in-place operator method
names remain unfrozen until library workloads choose them. Future low-level
safe views use the existing audited `unsafe` boundary to record provenance,
access mode, and disjointness rather than adding a new keyword.

## 2026-07-22: Attach lossless logical items to statement-tree nodes

**Context:** `kero.syntax.logical-items.v0` provided one ordered
source-preserving stream across declarations, bindings, control flow,
multiline statements, and comments, while `kero.syntax.tree.v0` already
provided deterministic statement nodes and ancestry. The parser still needed
one explicit attachment boundary.

**Decision:** Emit `kero.syntax.ast-items.v0` by joining each logical item to a
tree record only when the logical ID matches and the item span is contained by
the tree span. Preserve the item origin, token/trivia kind, tree kind,
parent/scope/clause, and suite marker; represent absence as `tree=-1` and
count orphans. Cache the tree facts in the driver and advance the stage by one.

**Rationale:** This gives the lossless parser a source-to-statement ownership
handoff without guessing expression operands or making malformed recovery and
semantic ownership authoritative. Exact ID/span agreement keeps seed, runtime,
and generated stage-2 behavior auditable and leaves later expression AST
attachment free to use the same explicit-absence rule.

## 2026-07-22: Fuse logical-item, tree, and AST attachment emission

**Context:** The first AST-item implementation reparsed the complete
`kero.syntax.logical-items.v0` output after the logical-item pass had already
constructed it. That redundant seed-runtime work made the large
`compiler/syntax.kero` parity fixture exceed a 15-minute bound even though no
parity mismatch occurred.

**Decision:** Keep the `kero.syntax.ast-items.v0` contract and output order,
but emit logical items, the cached tree facts, and AST attachment records from
one `syntax_logical_items_with_tree_from_facts` merge. Keep the existing
three-argument logical-item API as a wrapper with no tree attachment.

**Rationale:** The logical merge already has each item origin, logical ID, and
span at the point where attachment is decided. Reusing that state removes a
large reparse and preserves exact source fidelity, explicit absence, and
runtime/generated parity without widening expression or semantic ownership.

## 2026-07-22: Keep expression-tree attachment conservative

**Context:** The expression pipeline now has roots, balanced groups,
precedence nodes, parser tokens, and conservative term spans, but those facts
were still exposed as separate sections. The next parser/AST consumer needed a
single join boundary without silently upgrading lexical terms into operands.

**Decision:** Add `kero.syntax.expression-tree.v0` as a deterministic join of
the existing root, group, precedence-node, and term facts. Emit only exact
container, precedence, and term-span edges, preserve each source record, and
retain explicit ambiguity counts. Advance the driver to stage 38.

**Rationale:** A joined parser handoff makes the current source facts usable by
the next parser slice while keeping semantic ownership explicit. Terms retain
their root/group/span provenance but do not become operands, recovery nodes,
resolved references, typed expressions, or ownership facts before those
contracts have evidence and implementation.

## 2026-07-22: Keep CLI run on the validated host runtime

**Context:** The CLI already parsed and planned `run`, but the executable fell
through to a plan-only renderer. The repository already had a validated seed
semantic gate and an executable runtime subset capable of running zero-argument
compiler-style entrypoints.

**Decision:** Make `kero run <sources>` compile the source set through the seed
frontend and execute `main` through that runtime. Reject an explicit MLIR
backend on this command until a process-execution adapter can run the direct
MLIR binary without hiding backend selection.

**Rationale:** This gives the toolchain a real end-to-end host execution path
with semantic diagnostics and stable result reporting while preserving the
existing direct-MLIR boundary. The documented runtime subset is honest about
its limits; native CPU execution remains independently audited by
`tools/direct_mlir.sh`.

## 2026-07-22: Preserve deferred status in bounded name resolution

**Context:** The Kero-authored name pass exposed top-level definitions, binding
candidate facts, and lexical reference matches, but those records stopped before
an explicit target join. The reference stream intentionally contains keywords
and incomplete candidates because parameters, imports, and complete patterns are
not yet represented.

**Decision:** Add `kero.names.resolution.v0` as a bounded join. Resolve exact
local/outer binding IDs and unique module definition IDs. Keep unresolved source
matches as `deferred`; mark duplicate or inconsistent joins as `ambiguous` with
an explicit reason and no target.

**Rationale:** This gives the parser/semantic boundary a usable target identity
without converting known incompleteness into false diagnostics. Stable source
IDs, origins, status, target kind, target, and reason make the next semantic
pass auditable and preserve seed/runtime/generated parity.

## 2026-07-22: Attach resolution to atoms without claiming an AST

**Context:** `kero.names.resolution.v0` established target IDs and explicit
deferred status, but a future AST/lowering pass still had to rediscover which
parser atom and term owned each source reference.

**Decision:** Emit `kero.syntax.expression-resolution.v0` by joining resolution
records to exact atom spans/words and source-ordered containing terms. Preserve
the semantic status and target fields, use `atom=-1` or `term=-1` for explicit
absence, and keep parser/semantic ownership claims outside this boundary.

**Rationale:** This creates a stable source-located handoff from name facts to
the parser tree while retaining declaration/header references that have no term.
The join uses source-order cursors instead of repeated list scans so the large
compiler-source parity fixture remains within its established runtime profile.

## 2026-07-22: Attach lexical operand edges without claiming a typed AST

**Context:** Expression precedence facts classified operator tokens and term
facts exposed conservative lexical spans, but later semantic/backend slices
would otherwise need to rediscover adjacent operand ownership. Ambiguous
operators still cannot safely be assigned unary or infix meaning at this
boundary.

**Decision:** Emit `kero.syntax.expression-operands.v0` from parser-input,
precedence-tree, and term facts. Attach source-order adjacent terms to
classified infix, prefix, and primary operators; preserve left/right absence
explicitly; and leave both slots unattached for ambiguous operators. Carry the
operator word in parser-input facts as an additive field and use source-order
cursors for the join.

**Rationale:** This provides the next auditable parser/AST attachment seam and
preserves seed/runtime/generated parity without inventing nested expression
semantics, literal decoding, recovery ownership, typing, or backend IR. The
result is usable input for the next semantic/lowering slice while keeping the
remaining compiler work visible.

## 2026-07-22: Attach nested operator edges from precedence parents

**Context:** The expression precedence tree and lexical operand pass exposed
operator roles, parent IDs, and conservative term spans, but a later AST or
lowering pass would still need to rediscover the immediate child operator for
each side of a nested expression. Logical precedence also exposed a parentage
correction that needed to be fixed before using those IDs as structural edges.

**Decision:** Emit `kero.syntax.expression-operator-edges.v0` from cached
precedence facts, the corrected precedence tree, term facts, and atom-context
facts. Attach direct operator children first, use lexical term/atom fallbacks
only when a child is absent, attach member atoms for supported postfixes, and
keep ambiguous or unsupported sides explicit without attachment.

**Rationale:** This creates a stable nested parser/AST handoff while preserving
source spans, parent IDs, ambiguity, and absence. The bounded edge record is
useful to later typed/lowering passes but does not guess operator meaning,
decode literals, perform recovery, or assign semantic ownership. The focused
parity gate is green; the large compiler-source seed runtime still hits its
restricted B8114 call-depth boundary and therefore is not claimed as complete
stage-2 parity.

### 2026-07-25: Keep seed-runtime depth as an explicit gate

**Context:** Stage 42 focused parity and native generated stage-2 execution are
green, but executing the large `compiler/syntax.kero` source through the seed
Kero interpreter still reaches `B8114` after about 20m30s.

**Decision:** Keep full compiler-source seed/runtime/generated parity open in
the active usability goal. Do not close `kero-33h7` or describe stage 42 as a
complete bootstrap until the interpreter depth/copy boundary is repaired or
the runtime contract is deliberately changed and verified.

**Rationale:** This preserves the objective's end-to-end parity requirement and
separates the green parser-edge evidence from a known restricted-runtime limit.

### 2026-07-25: Keep direct MLIR scalar lowering precedence-aware and bounded

**Context:** The direct MLIR backend and Kero-authored stage-2 scalar pass
already lowered isolated integer literals and uniform `+`, `-`, and `*`
fixtures, but a mixed expression could not demonstrate normal expression
precedence or parenthesis handling.

**Decision:** Extend both lowering implementations with a small shunting-yard
pass for integer literals, `+`, `-`, `*`, and parentheses. Emit only the
corresponding source-located `arith.constant`, `arith.addi`, `arith.subi`, and
`arith.muli` operations, with a maximum of eight literals. Reject unary
operators, identifiers, non-integer values, malformed grouping, and unsupported
language features until their semantic and ownership contracts are ready.

**Rationale:** This adds a useful end-to-end CPU workload and a meaningful
seed/runtime/generated parity seam without presenting a scalar demo as general
Kero expression lowering. The same fixture, conformance case, native MLIR
runner, and generated-stage2 runner now share the expected result and explicit
limits.

### 2026-07-25: Make the supported stage-2 parity gate explicit

**Context:** The default stage-2 probe compared the large `compiler/syntax.kero`
source through the restricted seed runtime. That attempt can spend about
20 minutes before reaching `B8114` call-depth exhaustion, which obscured the
green supported v0 workflow.

**Decision:** Keep byte-for-byte runtime/generated parity for the supported
scalar, compiler-source, and conformance fixtures in the default
`pixi run stage2-probe`. Remove only the large syntax-source attempt from that
default set, report it as deferred, and run it explicitly with
`KERO_FULL_SOURCE_PARITY=1 pixi run stage2-probe`.

**Rationale:** The v0 command remains fast and testable without hiding the
bootstrap limit. The opt-in gate preserves a precise path for measuring the
remaining interpreter boundary and prevents a green supported subset from
being misreported as full compiler-source self-hosting.

### 2026-07-25: Use 0.0.1 for the first developer preview

**Context:** Kero has a reproducible but intentionally unstable v0 workflow,
not a compatibility-bearing release. The package manifests still reported
`0.1.0`, and the executable had no version-reporting command.

**Decision:** Treat the first public developer preview as `0.0.1`. Keep the
version synchronized in the Kero package manifest and Pixi project metadata;
make `kero version` and `kero --version` report the same unstable-preview
identity; and state that no compatibility promise is made at this version.

**Rationale:** `0.0.x` accurately communicates that language, compiler,
runtime, backend, and package contracts may still change. A reproducible
`0.0.1` snapshot is more useful to early users than an unversioned binary,
without implying v0.1 stability or full self-hosting.

### 2026-07-25: Make developer-preview readiness one reproducible command

**Context:** The supported v0 workflow was green, but release evidence was
spread across Pixi tasks, CLI smoke commands, conformance validation, and
documentation. A future user or maintainer could not run one named gate for
the preview identity and its current limits.

**Decision:** Add `pixi run release-check` as the v0.0.1 release gate. It
depends on `pixi run check`, verifies both project manifests and both version
commands, and is documented in `docs/release.md` alongside manual smoke
commands and explicit non-goals.

**Rationale:** One deterministic command improves handoff and prevents a
versioned developer snapshot from being described as ready without the
supported compiler, parity, MLIR, and conformance evidence.

### 2026-07-25: Reject planned CLI commands explicitly

**Context:** The CLI parser accepted planned commands such as `test`, `fmt`,
and `doc`, and `main` printed their pipeline plan with exit code zero even
though no execution service was wired.

**Decision:** Keep those commands in the command model for forward planning,
but gate execution through `command_is_implemented`. The binary returns `C5007`
with an exit code of 2 for planned commands; `release-check` verifies this
behavior for `kero test`.

**Rationale:** A developer preview must not turn an unimplemented operation
into a successful-looking result. This preserves the planned CLI shape while
making the current supported surface and future work unambiguous.

### 2026-07-25: Separate runnable and design-only examples

**Context:** The repository contained scalar fixtures that the preview executes
and larger router, JSON, and matrix examples that exercise intended language
shape but are not supported by the current runtime/backend. The release guide
listed scalar smoke commands without checking them directly.

**Decision:** Mark the four scalar examples as the v0.0.1 runnable set in
`examples/README.md`. Keep the larger examples as design/conformance inputs,
and extend `release-check` to run scalar check, seed execution, and
precedence-aware MLIR emission.

**Rationale:** Early users get an honest first success path and maintainers get
an executable example contract. The larger examples remain useful without
being mistaken for current backend coverage.

### 2026-07-25: Wire a bounded executable test command

**Context:** The developer-preview goal requires a usable testing workflow, but
the seed runtime is not a general Kero backend and the existing runner only
planned cases.

**Decision:** Implement `kero test <files>` for bare `test "name":` headers.
Transform each selected declaration into an isolated runtime entry, execute it
with the existing seed runtime and source-set helpers, and support assertion
statements with a stable `B8120` failure. Reject async, fallible,
capability-bearing, and other non-bare headers with `T7002`.

**Rationale:** This gives the preview a real end-to-end test command without
turning the restricted runtime into a false claim of full test-language or
backend coverage. The command, workflow gate, example fixture, and release
check now verify the supported slice directly.

### 2026-07-25: Make emitted seed artifacts obey the preview version contract

**Context:** The manifests and executable identified the developer preview as
`0.0.1`, but the generated `kero.seed.v0` manifest still contained the older
`0.1.0` package version.

**Decision:** Derive the seed manifest version from the shared `kero_version()`
function. Assert the value in the seed compiler test and require the release
gate to inspect an emitted seed artifact for `package.version=0.0.1`.

**Rationale:** A reproducible release identity must hold at the artifact
boundary, not only in source manifests and CLI output. Centralizing the value
prevents future version drift across the developer workflow.

### 2026-07-25: Make test backend limits explicit

**Context:** `kero test --backend=mlir` was accepted but still ran the seed
runtime. That behavior could be read as direct MLIR test support even though
the direct MLIR workflow is separate.

**Decision:** Reject any test backend selection with `C5006`, document that the
preview test runner is seed-runtime-only, and direct users to
`tools/direct_mlir.sh` for the supported scalar MLIR execution path.

**Rationale:** An explicit unsupported diagnostic is safer than silently
ignoring a backend request. It keeps the preview contract aligned with the
actual execution path while leaving room for a future test backend.

### 2026-07-25: Resolve function parameters as a bounded semantic join

**Context:** The Kero-authored name pass classified local bindings and module
definitions, but function-body references to parameters remained unresolved.
The full parameter grammar includes patterns, generic parameters, captures,
types, and ownership rules that are not ready for a Kero-owned semantic pass.

**Decision:** Add `kero.parameters.v0` with one flat identifier candidate per
function parameter and a function-scope ID. Let the existing name-match and
resolution passes classify and resolve only those source-located candidates;
preserve ambiguous or unsupported cases instead of inferring complete pattern
or shadowing semantics.

**Rationale:** This closes a real frontend semantic gap while keeping the
boundary auditable and source/runtime/generated-parity friendly. It provides
useful parameter identity for later type and ownership passes without claiming
that parameter syntax or lookup is complete.

### 2026-07-25: Keep parameter metadata spelling-level and non-semantic

**Context:** The stage-43 parameter candidate record identified names and
function scopes, but the preview fixture also contains default values and
ownership-marked parameters. Dropping those markers made the source handoff
less useful, while interpreting them would claim type or ownership semantics
that the Kero-authored pass does not implement.

**Decision:** Extend `kero.parameters.v0` with bounded `ownership`, `typed`, and
`default` fields. Derive them only from source spelling within each flat
parameter segment, and leave pattern expansion, type checking, ownership
legality, captures, and shadowing to later passes.

**Rationale:** The fields preserve information already visible in the source
without changing name resolution or inventing semantic conclusions. Exact
seed/runtime/generated parity and explicit release documentation keep the
developer-preview boundary auditable.

### 2026-07-25: Keep import alias joins path-based and non-semantic

**Context:** The import fact pass recorded only dependency paths, so simple
`from … import … as …` names remained unresolved even when their spelling was
unambiguous. Complete module loading, visibility, duplicate checks, and
definition identity still belong to the seed resolver.

**Decision:** Emit stable import-binding IDs with the source target path and
alias for simple module-root imports and named `from` imports. Let bounded name
matching classify those aliases as `import`, and let resolution join them to the
import-binding ID with `target-kind=import`.

**Rationale:** This closes a practical source-level gap without pretending that
an import path has been loaded or that its target is a verified `DefId`. The
path/alias record is inspectable, parity-testable, and leaves module-graph
semantics explicit for the next resolver boundary.

### 2026-07-25: Keep native binding lowering literal and ordered

**Context:** The direct scalar MLIR path had executable arithmetic but no
source-level bindings, while the seed runtime needed to distinguish `let`
declarations from expression lines. A general binding implementation would
overclaim typing, mutation, ownership, and expression lowering.

**Decision:** Support only `let name = integer` and `var name = integer` before
one final integer expression in the native scalar slice. Substitute names into
the textual MLIR lowering, preserve source locations from the use site, and
reject typed/computed bindings, late bindings, rebinding/mutation, unary and
non-integer forms with the existing bounded diagnostic.

**Rationale:** This closes a useful end-to-end workflow slice while keeping
seed, Kero-authored, generated-stage2, and direct CPU behavior auditable. The
explicit negative boundary prevents the unstable developer preview from
turning literal substitution into an accidental claim of general semantic or
native backend coverage.

### 2026-07-25: Expose the existing formatter through a narrow CLI command

**Context:** Kero already had a source-only formatter and fixed-point corpus,
but invoking `kero fmt` returned the generic planned-command diagnostic. That
left a basic developer-preview workflow operation unavailable despite having
an exercised implementation.

**Decision:** Implement `kero fmt <file>` for one source path. Print canonical
source when no output path is supplied; write canonical source with `--out`.
Reject backend selection and multiple source paths explicitly in the preview.

**Rationale:** This makes the tested formatter reachable from the practical
CLI without implying package graph, semantic, migration, or editor-service
support. The existing formatter corpus remains the fixed-point evidence, while
the release smoke verifies the executable write path.

### 2026-07-25: Keep unary scalar lowering limited to integer negation

**Context:** The seed runtime already accepted prefix `-` in the scalar
expression shape, but the direct MLIR lowerer and Kero-authored scalar pass
treated it as an unsupported binary/operator token. A small unary slice closes
an obvious workflow gap without requiring general operator semantics.

**Decision:** Support prefix `-` only when it directly precedes an integer
literal or a resolved simple literal binding. Normalize it to one negative
integer constant, then use the existing arithmetic lowering. Keep unary `+`,
typed or computed bindings, mutation, non-integer values, ownership, effects,
and general native lowering rejected.

**Rationale:** Negative-constant normalization keeps seed, Mojo-hosted,
Kero-authored, generated-stage2, and direct CPU behavior identical and avoids
claiming a separate unary operation contract before precedence and semantic
ownership rules are complete. The fixture, negative test, parity check, and
release gate make the boundary executable.

### 2026-07-25: Extend the scalar native slice with integer division and remainder

**Context:** The scalar grammar and seed runtime already recognized the
multiplicative operator boundary, but the direct MLIR and Kero-authored paths
stopped at multiplication. That left a common arithmetic expression outside
the otherwise executable preview.

**Decision:** Support integer `/` and `%` in the bounded scalar expression
subset, lowering them to `arith.divsi` and `arith.remsi` through the seed,
Mojo-hosted, Kero-authored, generated-stage2, and direct CPU paths. Reject zero
divisors in the seed runtime and keep zero-divisor behavior in direct MLIR
explicitly unsupported until it has a complete lowering contract.

**Rationale:** This adds a useful end-to-end arithmetic slice while keeping
execution parity and the native backend boundary auditable. The fixture,
runtime/MLIR tests, stage-2 probe, direct suites, conformance case, and release
gate prove the supported positive path without implying general expression,
error, or backend semantics.

### 2026-07-25: Reject statically known zero divisors in direct MLIR

**Context:** The seed runtime already diagnosed division and remainder by zero,
but direct MLIR could emit a native zero-divisor operation. That made an
otherwise bounded preview workload fail at execution rather than at a clear
lowering boundary.

**Decision:** Track conservative exact-zero facts through the scalar postfix
lowering and reject literal or proven constant-expression zero divisors with
`M9011`. Mirror the rejection in the Kero-authored scalar pass and generated
stage 2; retain the seed runtime's `B8116` diagnostic and leave unknown
zero-divisor expressions outside the direct contract.

**Rationale:** The direct backend must not turn a predictable source error into
a target-dependent trap. The negative fixture, Mojo lowerer tests, stage-2
parity, release smoke, and full release gate make the safety boundary
executable without claiming full constant evaluation or checked arithmetic.

### 2026-07-25: Keep scalar var rebinding ordered and literal

**Context:** The seed runtime already executed plain assignment, but the direct
MLIR and Kero-authored scalar paths only accepted declaration bindings. The
preview needed one practical mutation form without claiming general mutation,
type checking, or ownership semantics.

**Decision:** Accept one literal `name = integer` assignment only when a prior
`var name = integer` exists, before the final scalar expression. The Mojo
lowerer updates its binding table in place; the restricted Kero-authored pass
appends an ordered name/value pair so its string-only seed runtime preserves
last-binding lookup. Reject `let` rebinding, computed or compound assignment,
and broader mutation.

**Rationale:** This keeps seed/runtime, generated stage 2, direct MLIR, and CPU
results identical while respecting the seed interpreter's supported value
model. The mutation fixture, parity checks, native suites, conformance case,
and release smoke make the narrow boundary executable.

### 2026-07-25: Expose seed-to-native parity as one preview workflow

**Context:** `kero run` provides host execution and `tools/direct_mlir.sh`
provides native execution, but a user had to run both paths separately and
manually compare their results. The Mojo host still has no validated child
process runner, so integrating native execution into `kero run` would widen
the process boundary beyond current evidence.

**Decision:** Add `tools/preview.sh verify SOURCE [OUTPUT]` and the
`pixi run preview-suite` task. The workflow runs the seed runtime, extracts
its integer result, uses that value as the expected native process exit status,
then invokes the audited direct-MLIR adapter and rejects any mismatch. It
uses the checked-in Pixi tool paths when invoked outside an activated Pixi
shell. Keep `kero run --backend=mlir` explicitly rejected until a real,
validated host process adapter exists.

**Rationale:** This makes the supported path one command and turns parity into
executable evidence without pretending that Kero can execute external tools
in-process. Native process exit codes are limited to 0..255 by the wrapper;
that is a workflow constraint, not a new language or backend semantic claim.

### 2026-07-25: Carry one explicit scalar return through the native preview

**Context:** The seed runtime already executed explicit `return`, but the
direct MLIR lowerer and Kero-authored scalar pass only accepted a bare final
expression. That left a normal function-return form outside the otherwise
usable scalar preview.

**Decision:** Accept one explicit `return` carrying the supported integer
expression after optional literal bindings and assignment. Mirror it in the
Mojo lowerer, `compiler/scalar.kero`, generated stage 2, native suites,
conformance, and release smoke. Reject empty or multiple returns in the direct
scalar contract and keep general control-flow lowering outside the preview.

**Rationale:** This is a small, useful language boundary with end-to-end
parity evidence. The nine-workload preview suite, stage-2 probe, runtime/MLIR
tests, W-MLIR-009, and full release gate prove it without claiming multiple
returns, typed/computed return semantics, ownership/effects, or broad native
lowering.

### 2026-07-26: Separate the general-program v0 from the scalar preview and eventual language

**Context:** The unstable `0.0.1` scalar developer preview is now a verified,
documented milestone, but its evidence does not show that Kero can express
algorithms, data structures, compiler/tooling workloads, or ordinary general
programs. The earlier broad v0 framing also mixed first-release needs with
eventual async, dynamic protocol, FFI, GPU, and self-hosting work.

**Decision:** Freeze the scalar preview as an unstable development artifact and
make the next product direction a single-threaded general-program v0 on one
supported target, using a pinned non-self-hosted seed compiler. Prioritize a
Kero-owned typed KIR, core language semantics, owned collections/views,
`Result`/Optional, narrow filesystem/console capabilities, a stdlib kernel, and
check/build/run/test/fmt/module tooling. Use the Kero compiler and toolchain as
the first serious dogfooding workload; do not create random showcase apps or a
generic agent swarm as a proxy for language validation. Keep self-hosting,
concurrency, public FFI, GPU, registries, and cross-target support after this
v0 unless a demonstrated workload pulls one forward.

**Rationale:** This separates evidence from aspiration and keeps the language
focused on recurring implementation problems. It gives Kero a credible path to
useful programs without making every eventual feature a prerequisite, while
requiring the compiler and stdlib to exercise the concepts that matter.

### 2026-07-26: Treat typed KIR as the semantic convergence boundary

**Context:** The interpreter, direct MLIR work, generated-stage evidence, and
future self-hosting need one semantic contract. `docs/compiler-semantics.md`
currently says Kero does not define a second general-purpose control-flow or
SSA IR, which conflicts with using one inspectable representation across
execution paths.

**Decision:** Before broad native lowering, define and review one Kero-owned,
typed, control-flow-explicit KIR. The seed frontend and future generated
frontend produce it; the interpreter executes it; the native backend lowers it
to MLIR; source-preserving syntax facts and backend MLIR remain separate
layers. Preserve source origins, diagnostics, ownership facts, and deterministic
IDs at the boundary. Do not silently use a backend-specific source scanner as
the language implementation.

**Rationale:** A shared KIR makes interpreter/native/generated parity a real
semantic test instead of a collection of parallel scalar contracts. It also
keeps non-self-hosted development viable while leaving room for a later Kero
frontend and self-hosted compiler.

### 2026-07-26: Make general-program v0 single-threaded and workload-gated

**Context:** The language specifications describe a broad eventual core that
includes structured concurrency, channels, FFI, hardware, and a large stdlib,
while the first usable milestone is intended to support ordinary programs with
the least necessary runtime complexity.

**Decision:** Define general-program v0 as single-threaded on macOS arm64 with
the prelude, strings/bytes, collections, paths, synchronous console/filesystem
capabilities, diagnostics, tests, modules, and compiler/tooling workflows.
Treat async, tasks, channels, atomics, `Send`/`Sync`, networking/TLS, GPU/SIMD,
cross-target support, public FFI, and full self-hosting as eventual-language
gates. Keep their specifications as forward-looking contracts, but do not call
them v0 blockers.

**Rationale:** This makes the release promise match the evidence and the user's
actual priority. A language can become useful for algorithms, data structures,
compiler tools, and ordinary applications before it owns a concurrency or
hardware ecosystem. Each deferred feature must return through a real workload,
not a feature checklist.

### 2026-07-26: Close the KIR documentation contradiction provisionally

**Context:** `docs/compiler-semantics.md` and `docs/backend.md` previously
described Kero as a semantic-fact layer with no general-purpose IR, but the
interpreter/native parity direction requires one Kero-owned control-flow
representation.

**Decision:** Define `kero.kir.v0` as a typed, target-independent,
control-flow-explicit graph with explicit values, places, ownership actions,
cleanup edges, effects, and origins. It is not SSA, a target optimizer, or a
package ABI. The seed and future generated frontends produce it; the
interpreter and native MLIR adapter consume it. Require deterministic IDs,
canonical serialization, explicit `Result`/`Optional` propagation, explicit
cleanup, and validation against implicit moves, copies, allocations, borrows,
capabilities, or drops.

**Rationale:** This resolves the architecture without recreating MLIR. It gives
the next implementation slice a concrete boundary and turns parity into a
semantic test. The document contract is provisional until one real
compiler/tooling workload executes through KIR.

### 2026-07-26: Make the first KIR control-flow slice source-executable

**Context:** The scalar KIR slice proved a shared representation for constants
and arithmetic, but a scalar-only artifact could not test the control-flow
contract required by general-program v0.

**Decision:** Add only a three-block `if integer > integer` shape: explicit
comparison values, `branch` terminators, direct integer returns, canonical
block/result validation, bounded interpreter execution, and MLIR `cf`/`arith`
lowering. Exercise both branch outcomes through actual Kero source fixtures and
the existing seed/native preview workflow.

**Rationale:** This establishes real CFG and interpreter/native parity without
inventing a second source scanner or prematurely committing locals, calls,
loops, ownership, cleanup, or typed failure semantics. The next KIR slice must
be promoted by another compiler/tooling workload, not by the presence of an
abstract opcode list.

### 2026-07-26: Resolve one direct local into a KIR branch value

**Context:** The first CFG workload compared only integer literals. The scalar
binding path already recognized simple literal locals, but control flow did not
exercise a local name crossing the source-to-KIR boundary.

**Decision:** Permit exactly one preceding direct integer `let`/`var` binding to
provide an operand to the restricted `if integer > integer` branch. Resolve the
name before KIR construction, preserve the value as an ordinary KIR operation,
and require interpreter/native parity for the resulting branch.

**Rationale:** This tests the useful semantic direction—source locals become
KIR values—without introducing mutable places, computed binding evaluation,
shadowing policy, calls, loops, ownership, cleanup, or typed failure before a
workload requires them.

### 2026-07-26: Represent computed integer locals as KIR operations

**Context:** The branch-local workload proved that a source binding can feed a
KIR condition, but the binding was still a direct literal. A general-program
language needs local arithmetic to compose values without a separate constant
evaluator or backend-specific source scan.

**Decision:** Permit the bounded scalar slice to lower arithmetic expressions
in earlier integer `let`/`var` bindings over literals and earlier bindings.
Emit their constants and arithmetic as ordinary `kero.kir.v0` operations, then
use the same KIR for seed interpretation and native MLIR lowering. Keep typed
values, general assignment, computed branch conditions, calls, loops, and
ownership out of this slice.

**Rationale:** Real KIR operations test value identity and backend parity. The
scope is small enough to preserve the unstable preview boundary while proving
that local computation is not merely compile-time substitution.

### 2026-07-28: Generalize KIR loop edges to ordered carried values

**Context:** The first loop workload carried only one mutable integer, which
could not represent the index-plus-accumulator state needed by ordinary
compiler and algorithm workloads.

**Decision:** Represent jump-edge arguments as an ordered list and require
KIR validation to match that list against the target block's ordered
`block_arg` operations on every incoming edge. The interpreter and native MLIR
adapter consume the same list. Keep the source shape bounded to two mutable
integer bindings with positive literal increments.

**Rationale:** This extends the canonical representation instead of adding a
second loop-specific state path, while preserving explicit ownership of CFG
values and a bounded unstable preview. General places, computed conditions,
nested loops, cleanup, and typed failure remain evidence gates.

### 2026-07-29: Lower one owned integer collection through KIR

**Context:** The scalar and loop workloads proved canonical values and CFG
carried state, but did not exercise storage ownership or indexed data. The next
workload needed to test allocation, mutation during construction, reads, and
cleanup without introducing a general collection model prematurely.

**Decision:** Add one bounded, single-block `var List[I32]` source shape that
lowers to explicit KIR `alloc`, `store`, `load`, and `drop` operations. The KIR
validator owns the 64-element bound and requires every collection allocation to
be dropped linearly. The interpreter owns temporary list storage; the native
adapter lowers static memrefs with affine indexed accesses and finalizes
memrefs. Keep general collection mutation, implicit cleanup, collection CFG,
and generated-stage parity outside this gate.

**Rationale:** This tests real ownership and storage semantics at the shared
KIR boundary, with an executable interpreter/native proof, while avoiding a
second source scanner or an unbounded runtime collection contract. The next
gate should add typed failure or a broader owned-data workload only when its
semantics are specified.

### 2026-07-29: Lower bounded `Result[I32,I32]` propagation through KIR

**Context:** The v0 contract requires typed recoverable failure and `?`, but
KIR previously admitted only scalar values and had no normal error outcome.

**Decision:** Add a bounded `Result[I32,I32]` KIR representation with explicit
success/error payload operations and a tag branch. The seed runtime models
`Ok(integer)`, `Err(integer)`, and `?`; the native adapter lowers the result as
an `(i32, i1)` pair. Keep the source shape to one zero-argument `main` with one
`Ok` or `Err` propagation binding followed by `Ok(name)`.

**Rationale:** Both normal outcomes cross the same validated KIR and execute in
the interpreter and native backend. The pair is explicit rather than a hidden
status encoding; process exit uses the payload as the existing native result
contract. Error conversion, `Optional`, cleanup plans, must-use diagnostics,
general result calls, and generated-stage parity remain deferred.

### 2026-07-29: Reuse owned collection `store` for one indexed mutation

**Context:** The owned-list workload proved construction-time stores but not a
source-visible mutation after construction.

**Decision:** Accept one bounded `name[index] = integer` mutation between the
owned `List[I32]` literal and final indexed sum. Lower it to the existing KIR
`store` operation, with the same static index validation, interpreter storage,
and affine native access. Keep general collection mutation and implicit cleanup
outside the gate.

**Rationale:** This exercises mutation without creating a second collection
operation or hiding a write in the runtime. The KIR store remains the sole owner
of the native and interpreted update.

### 2026-07-29: Propagate one typed direct-call `Result`

**Context:** The first Result slice constructed `Ok`/`Err` in the entry function,
so it did not yet prove that a fallible call's normal outcome crosses KIR.

**Decision:** Permit one `I32` argument to one `I32!I32` helper. The helper's
`Result` pair is returned by `func.call`, then the caller uses the same explicit
tag/value/error operations and three-block propagation shape. Keep general
fallible calls, conversions, Optional, and cleanup plans outside the gate.

**Rationale:** This reuses the typed direct-call table and pair ABI rather than
adding a result-specific source path. The interpreter and MLIR adapter therefore
share the same call result and normal error outcome.

### 2026-07-29: Validate bounded cleanup on both Result paths

**Context:** Typed `?` propagation now has distinct normal success and error
successors, while owned collections were only validated in single-block
functions. A global drop flag would either reject the valid two-path case or
permit a missing path cleanup.

**Decision:** Allow one bounded entry allocation with construction stores in a
three-block Result function. Require exactly one `drop` of that allocation in
each terminal branch, reject duplicate/missing path drops, and lower both paths
to native `memref.dealloc`. Keep source `defer`/`errdefer` action scheduling,
nested cleanup, and arbitrary CFG ownership joins outside the gate.

**Rationale:** Path shape is the authoritative cleanup proof for this bounded
slice; both the interpreter and MLIR consume the same drop operations. The
validator does not pretend to provide general path-sensitive ownership until
that CFG contract is implemented.

### 2026-07-29: Lower one source cleanup schedule through KIR

**Decision:** Accept one top-level `defer collection.drop()` plus the fixed
non-fallible `errdefer rollback()` action in the bounded owned-collection
`Result` shape.
The existing cleanup analyzer remains the source-order authority. KIR reverses
that order on terminal paths, emits an explicit `drop` for the collection and a
`cleanup` marker for the non-resource action, and the interpreter/native MLIR
consume those path-local operations. The seed runtime treats this bounded form
as effect-neutral until a resource-call ABI exists; native MLIR emits a private
path-local call marker rather than claiming to implement arbitrary cleanup
calls.

**Rationale:** This proves source action selection, LIFO error scheduling, and
normal/error path preservation through the canonical KIR without adding a
parallel source scanner or pretending that arbitrary cleanup effects already
have a backend ABI. Nested scopes, general cleanup calls, cleanup effects, and
generated-stage KIR parity remain outside the gate.

### 2026-07-29: Integrate Bend2 evidence without changing Kero's v0 identity

**Context:** Pre-release Bend2 posts describe non-duplicable runtime closures,
unrestricted recursive types, `Type : Type`, readable specifications with
machine-produced proofs, automatic parallel evaluation, and HVM/C plus
JavaScript targets. The maintainer now describes the important language work as
complete, but the public Bend2 repository is empty and the claimed
formalization and workloads are not available as a versioned release. See
[PL research 2026](research/pl-2026.md#bend-and-bend2).

**Decision:** Complete Kero's existing affine model by making concrete closure
copyability structural and independent of `CallableOnce`/`CallableMut`/
`Callable`; the erased allocation-owning `Closure` remains affine. Do not add
dependent types, `Type : Type`, unrestricted stored recursion, theorem syntax,
automatic parallelism, or a JavaScript backend to general-program v0. Defer a
proof-certificate interface until a released implementation demonstrates one
auditable trusted checker for readable contracts over the same semantics the
compiler executes. Any future certificate must be keyed to Kero semantic
schema, source origins, target, and toolchain so stale evidence cannot become
authority.

**Rationale:** Closure duplication is already a Kero ownership question and can
be answered without adopting Bend2's calculus. The remaining ideas would add a
proof language, a second execution model, or another target before Kero's
single-threaded general-program path is established. Versioned source,
formalization, and reproducible workloads are the correct promotion gates.

### 2026-07-29: Put language correctness before toolchain breadth

**Context:** Kero's tooling plan listed a broad set of public commands and
specialized inspection surfaces before the core language, canonical KIR,
native lowering, modules, and ordinary program workflow were complete. Current
Go, Cargo, uv, Ruff, and ty practice supports a smaller normal path: one project
driver, fast checking, canonical formatting, reproducible dependency state,
shared batch/editor analysis, and structured standard integration formats. See
[toolchain UX research](research/toolchain-ux.md).

**Decision:** Keep the unstable v0 center to `check`, `build`, `run`, `test`,
`fmt`, and `version`. Core language semantics, KIR, source-mapped diagnostics,
and interpreter/native parity outrank additional tooling. Add package
creation/dependency commands only after modules and a locked graph are useful;
add documentation after the public API model is stable; stage LSP features from
the same semantic engine without letting editor breadth displace compiler work.
Use `check` for correctness and conservative semantic warnings rather than
adding a separate v0 lint command. Keep compiler fact/elaboration/lowering views
as internal conformance artifacts and prefer conventional emitted IR,
optimization remarks, LSP, JSON diagnostics, and standard profilers for public
integration. Publishing, fixes, REPLs, snapshots, benchmarks, tracing,
visualization, and environment diagnosis remain evidence-gated.

This supersedes the 2026-07-21 decision to plan public `kero describe` and
trace/replay surfaces. It preserves the underlying requirement that Kero facts
remain deterministic and inspectable inside compiler validation.

**Rationale:** These boundaries copy the durable parts of successful
toolchains without copying ecosystem-specific complexity. They keep scarce
implementation effort on making Kero compile and run useful programs, while
leaving straightforward promotion gates for later tooling when real workflows
justify it.

### 2026-07-29: Record Lisette and Lean as adjacent evidence, not new Kero semantics

**Context:** A review of `ivov/lisette` and the current Lean kernel soundness
incident added a practical near-neighbor and a trusted-checker caution to the
existing language comparison. Lisette's compiler/tooling and Go-boundary work
are concrete; Bend2's proof claims remain pre-release and the Lean report shows
that a checked proof artifact still depends on its checker implementation.

**Decision:** Keep Lisette as a brief influence note covering diagnostics,
formatter/LSP, ADT/`Option`/`Result` ergonomics, and explicit generated interop.
Do not add Lisette's Go/GC assumptions or another ownership mechanism. Keep
Bend2's proof-certificate interface evidence-gated and do not turn Kero into a
proof language; any future certificate must use a small auditable checker over
Kero-owned schemas with source/target/toolchain invalidation.

**Rationale:** Lisette largely recombines Rust, ML, and Go precedent, so a full
design section would duplicate existing analysis. The Lean incident reinforces
Kero's existing trusted-core and machine-checkable-facts discipline without
changing Kero's executable, non-total language identity.
