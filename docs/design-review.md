# Design review matrix

This document records why Kero adopts, defers, or rejects ideas from other
languages. It is a decision tool, not an influence list: every entry must map
to a Kero goal, an implementation cost, and a source-level consequence.

## Evaluation criteria

Kero optimizes for all of the following at once:

1. readable, canonical source for humans, code review, and agents;
2. local reasoning and actionable diagnostics;
3. predictable memory, CPU, and accelerator cost;
4. memory safety and deterministic resource cleanup;
5. a small coherent compiler core and backend portability;
6. an upgrade path to serious systems, research, and hardware work;
7. equal support for human-only, hybrid, and agent-led development without
   changing source semantics between workflows.

A feature is not adopted because it is fashionable or expressive in isolation.
It must either establish a foundational invariant, replace recurring incidental
complexity with one inspectable rule, or open a required performance/interop
domain—without materially damaging the other criteria.

## 2026-08-11 language-first resolution

This resolution supersedes earlier rows in this document that called a broader
prototype feature “v0.” General-program v0 is one portable, single-threaded CPU
source profile. Prototype-superset parser fixtures remain migration evidence,
not language commitments.

| Area | General-program-v0 decision | Main simplification |
|---|---|---|
| Values and control | Expression-oriented blocks/functions, ADTs and exhaustive `match`, ordinary loops and labels | One value rule and ordinary CFG; no `nobreak` |
| Ownership | Affine values, shared-borrow parameters by default, `mut`, ownership-taking parameters, `consume`, constrained borrowed returns | No user lifetime syntax; stored fields own without `borrow`, `mut`, or redundant `owned` qualifiers |
| Cleanup | `Drop` plus unconditional `defer` | One normal-exit cleanup schedule; no `errdefer` |
| Failure | `Result`/`Optional`, explicit `Ok`/`Some`, must-use, `?`, and `From` | No exceptions or portable `try`/`catch` |
| Collections | Every `[a, b]` is fixed `[T; N]`; `List.from(array)` and `List[T].new()` allocate growable storage | Expected type never hides allocation |
| Allocation | Runtime-backed default allocation plus verified `@no_alloc` | No source allocator replacement or lexical allocation region |
| Dependencies | Ordinary typed parameters or standard-library handles backed by versioned providers | No implicit `using`/`with` capability lookup |
| Abstraction | Generics, monomorphized static protocols, methods, and free functions | No UFCS or dynamic `dyn` values |
| Const work | Bounded const expressions, const generics, `size_of`, and `align_of` | No source `comptime if`/`for`/`assert` suites |
| Tests | A test body lowers to an ordinary zero-argument KIR function; discovery/filtering/reporting remain tooling | No runner source rewrite or separate execution semantics |
| Execution | Frontend emits one validated canonical KIR artifact; run, test, interpreter, and native paths consume its digest | No runtime/backend source scanners |
| Later profiles | Concurrency, `blocking`, shared ownership, public FFI, custom allocators/regions, networking, SIMD/kernels, broad targets | Deferred domains cannot enlarge portable v0 by parser acceptance |

Mojo/C provider code may catch host exceptions, use foreign declarations, or
apply backend hints below the Kero source boundary. The shim must return an
explicit status and initialized output/handle before portable Kero observes the
operation.

The remainder of this document records both current decisions and historical
analysis. Where an older statement conflicts with the table above or the
normative grammar/specification, it is superseded rather than an alternative
profile.

## 2026-07-20 practical-language closure pass (historical)

A fresh Sol review compared the current design against the relevant families of
systems, functional, concurrent, and newer languages, including Go, Rust, Swift,
Zig, Odin, Mojo, Pony, Nim, D, Carbon, MoonBit, Roc, OCaml, F#, Haskell, Elm,
Gleam, Elixir/Erlang, Kotlin, C#, TypeScript, Ada/SPARK, and capability-oriented
and effect-oriented research languages. The result is a confirmation, not a
paradigm change: Kero's affine ownership, borrow-by-default APIs, explicit
`consume`, ADTs, exhaustive matching, named effects/capabilities, regions, and
structured concurrency compose into a practical systems language without
requiring strict purity, monadic syntax, implicit laziness, higher-kinded type
inference, actor-first execution, or algebraic effect handlers.

The review did identify contracts that were too permissive or contradictory.
They are now normative: `Box[T]` is always affine; bare `[T]` is removed in
favor of `Span[T]`/`List[T]` and `[T; N]`; `?` consumes affine operands;
`?.` maps one optional layer; `??` is right-associative; borrowed-return anchors
count only provenance-carrying inputs; contextual fixed-array literals and
repeat initialization have one rule; suite colons create layout boundaries even
inside delimiters; assignment has no expression precedence; `Default`,
`@must_use`, comptime inspection, `dyn` erasure, generic dispatch cost, UFCS
evolution, `Byte`, and the C-ABI widths are explicit. `priv` is removed from
the v0 grammar and implementation because module-private is the unmarked form.

Two useful surfaces remain explicitly gated rather than half-specified: the
conventional bitwise/shift operator family (`& | ^ ~ << >>`) with checked shift
laws, and non-allocating `b"..."` byte-string literals backed by static storage.
They are v0.1 candidates once parser, protocol, lowering, and diagnostics prove
the complete contract; their absence from v0 is intentional, not an accidental
hole. Likewise, the no-marker call syntax for `mut` parameters is retained:
the declaration/API carries the mutability obligation and the checker validates
the place, avoiding Rust-like call-site annotation noise.

The representative corpus was made semantically honest at the same boundary:
CLI argument indexing now has a missing-port case, the compiler workload parses
a nonempty source, the service workload uses a receiver and awaits its handler,
the numeric workload checks output length and states disjointness, the foreign
wrapper translates status to a typed error, the matrix example initializes its
storage, and the JSON example is labeled as a parser-shape contract rather than
claiming production validation. These remain parse/check workload contracts
until the corresponding runtime libraries are implemented.

The implementation audit then checked those normative choices against the
frontend rather than treating the prose as proof. Suite-introducing colons
inside delimiters now produce a scoped layout stack and are covered by lexer and
parser tests; synchronization analysis consumes the nested callback suite so
`await` and escaping lock views still produce diagnostics. The FFI checker now
rejects the deliberately non-portable `I128`/`U128` C boundary and has a
regression fixture for both widths.

## 2026-07-21 memory-safety and agent-ergonomics review (historical)

A current comparison of Rust, Zig, Fil-C, Mojo, and BoundaryML confirms the
existing Kero direction with two clarifications. Rust's static safe subset is
the strongest zero-cost baseline, but unsafe contracts and the aliasing model
still require disciplined review. Zig's checked development mode is useful,
but release profiles that disable safety checks are a footgun Kero must not
copy. Fil-C demonstrates that dynamic capability checks plus GC can retrofit
comprehensive C/C++ safety, but that runtime/compatibility tradeoff is not
Kero's deterministic ownership model. Mojo is the best initial host for Kero's
MLIR path, while its unsafe pointers, foreign origins, and closed compiler
surface remain explicit adapter boundaries.

The normative refinement is that safe Kero keeps the same memory-safety
semantics across optimization profiles; only a proof may remove a check.
Optional hardened instrumentation can add evidence but never turns unsafe
code into a static guarantee. Unsafe obligations must remain local,
machine-readable, and visible through safe wrappers. BoundaryML's useful
agent-oriented principles—one canonical way, local edits, structural
inspection, and deterministic traces—belong in compiler tooling, not in a
dynamic `any`, reflection, or implicit-green-thread language feature.

## 2026-07-21 broader ownership and effects comparison (historical)

A second pass widened the comparison beyond the languages in the earlier
review. The useful lessons are deliberately separated from the mechanisms that
carry them:

| Reference | Useful pressure | Kero decision |
|---|---|---|
| Mojo | Borrow-by-default calls, explicit `mut`/ownership, and exclusivity make the common path concise; origin parameters are an advanced boundary | Keep the ergonomic defaults, but make local last-use, disjointness, and provider capture normative in Kero rather than exposing origin syntax in v0 |
| Swift | `borrowing`/`consuming` plus explicit `copy` make performance intent reviewable; the language is still adding narrowly scoped exclusivity concepts | Keep `consume` and explicit in-place APIs; do not add a second “exclusive but read-only” mode until a corpus proves it is needed |
| Austral | Restricting borrowing and keeping checking close to variables simplifies the type checker | Prefer a conservative checked split API and explicit affine transfers over general borrowed associated items |
| Vale | Lexical regions and region escape rules can provide fast bulk cleanup and understandable lifetime bounds | Keep lexical `region` as an allocation/escape boundary; do not import region names or transmigration syntax into ordinary APIs |
| Pony | Reference capabilities make actor isolation powerful, but its own guide calls them a major learning hurdle | Keep `Send`/`Sync`, structured tasks, and explicit `Shared`/`Weak`; do not make a capability lattice the everyday type vocabulary |
| Zig and Odin | Explicit allocators and data-oriented control expose cost; Zig's profile-dependent safety is a portability footgun | Keep one visible active allocator plus explicit regions; safe Kero semantics do not change with optimization profile |
| Gleam | Immutable data plus actor concurrency makes concurrent application code easy to reason about, at GC/runtime cost | Keep immutable-by-default values and structured concurrency, but preserve deterministic destruction and explicit transfer for systems code |
| Koka | Row-polymorphic effects compose well and avoid bespoke effect syntax, at substantial type and runtime complexity | Keep named capabilities and closed effect summaries; revisit effect rows only after repeated real boilerplate survives library improvements |
| Move | `copy`, `drop`, `store`, and `key` abilities make resource authority explicit | Keep affine/resource defaults and explicit `Copy`/`Drop`; use nominal authority types rather than adding a general ability lattice in v0 |
| Fil-C | Dynamic capabilities plus GC can retrofit memory-safe C/C++ with broad compatibility | Treat runtime checking as an optional hardened/debug provider, never as a substitute for Kero's static ownership or deterministic cost contract |

This comparison supports a middle path: Kero accepts a sophisticated semantic
core, but each rule has one ordinary spelling, one ownership direction, and one
diagnostic story. We do not simplify by weakening guarantees or by adding a
second mechanism that users must choose between.

Primary references: [Mojo ownership](https://mojolang.org/docs/manual/values/ownership/),
[Mojo lifetimes](https://mojolang.org/docs/manual/values/lifetimes/),
[Swift parameter ownership](https://docs.swift.org/swift-book/documentation/the-swift-programming-language/declarations/),
[Austral specification](https://austral-lang.org/spec/spec.html),
[Vale regions](https://vale.dev/guide/regions),
[Pony reference capabilities](https://www.ponylang.io/learn/reference-capabilities/),
[Zig allocator guidance](https://ziglang.org/documentation/0.10.0/),
[Gleam concurrency model](https://gleam.run/),
[Koka effects](https://koka-lang.github.io/koka/doc/book.html),
[Move abilities](https://move-language.github.io/move/abilities.html), and
[Fil-C](https://fil-c.org/).

### Middle-path ratchet and acceptance corpus

Complexity is admitted only when it establishes an invariant that libraries
cannot enforce, or removes recurring complexity across representative uses. A
single severe safety failure class can justify a semantic-core rule; surface
syntax must show repeated benefit and identify the form it replaces. Every
admitted feature must elaborate to an existing semantic core before type
checking, avoid a second ownership/failure/concurrency/capability mechanism,
and provide source-visible cost, machine-readable facts, an expansion or
lowering view, and an actionable diagnostic. A feature that cannot meet those
conditions remains a library, tooling, or evidence-gated experiment.

Before admitting a memory/concurrency rule to a real v0 contract, the same rules must pass these
six workloads:

1. a mutable parser with nested ADTs, source spans, early exits, disjoint
   fields, and checked mutable splitting;
2. a zero-copy multi-source pipeline with zip/filter/map, early error, return,
   region escape, and heap promotion;
3. an affine container covering move-only values, fallible insertion, destructive
   matching, and exactly-once drop on every exit path;
4. an async service with stored-handler pressure, lexical capability capture,
   task groups, cancellation, channels, and teardown;
5. a numeric kernel with temporary and named operands, in-place arithmetic,
   bounds elimination, and `@no_alloc`; and
6. a foreign wrapper with `MaybeUninit`, out-pointers, callbacks, spans,
   no-unwind, allocator, and thread contracts.

Acceptance is not “it compiles”: common paths need no lifetime annotations;
disjoint/reborrow cases do not require arbitrary restructuring; rejected cases
name origin, last use, conflict, and one repair; emitted KIR/backend artifacts
show no hidden clone, allocation, boxing, reference counting, or dispatch on hot
paths; and allocation/drop behavior remains equal across success, error,
cancellation, and allocation-failure paths. The corpus also compares Kero and
Rust on ownership annotations, source restructuring, copies/moves, allocation
count, generated hot-loop code, and runtime for equivalent safe programs.
“Fewer checker fights” and “Rust-class performance” are measurements, not
slogans.

## Language-design closure method

Kero reviews language design as a system of interacting contracts, not a list
of attractive features. A committed proposal must contain:

1. **Problem and workloads:** the recurring failure or boilerplate, with at
   least one representative program that cannot be dismissed as syntax taste.
2. **Prior art and repair history:** relevant production languages, research,
   later revisions, and known failure modes—not merely the languages named in a
   discussion.
3. **Alternatives and drawbacks:** including doing nothing, a library solution,
   a tooling solution, and the simplest competing language rule.
4. **Reference rule:** static semantics, dynamic semantics, ownership, failure,
   effects, and behavior on every exit path.
5. **Composition audit:** interaction with generics, protocols, patterns,
   closures, allocation, regions, async, cancellation, unsafe, FFI, modules,
   and public evolution.
6. **Canonical elaboration:** the smaller semantic form captured by
   compiler conformance artifacts; surface sugar may not conceal a cost or
   control-flow boundary absent from that form. This does not require a
   permanent public expansion command.
7. **Compiler contract:** parser/name-resolution consequences, IR facts,
   optimization legality, backend requirements, and source-mapped diagnostics.
8. **Evolution contract:** compatibility classification, migration/fix-it path,
   and which adjacent features remain deliberately impossible.
9. **Executable evidence:** positive, negative, diagnostic, lowering, and
   generated-edit tests before stabilization.

This follows the strongest parts of mature language processes: Swift's staged
proposal review, Rust RFC requirements for motivation, drawbacks, alternatives,
and prior art, and Carbon's explicit goals/non-goals and tool-based evolution.
Kero additionally applies cognitive-dimensions checks to the notation:
visibility of dependencies and costs, consistency, error-proneness, premature
commitment, viscosity during refactors, role expressiveness, and the ability to
inspect partial programs through formatter/checker feedback.

The current v0 text is an implementation baseline, not a design closure. A
feature may have a provisional rule and executable proof gate while the
cross-feature design is still being pressure-tested. During pure development,
Kero should actively simplify, replace, or remove rules when better evidence
appears. We do not call the stable core ready until the active review lanes
have either been resolved or deliberately rejected with evidence. This is
stricter than implementation readiness: a green prototype test cannot turn an
unresolved source-level tradeoff into a permanent language rule. Self-hosting
and direct-MLIR independence are separate implementation goals and do not
define language stability.

## 2026-07-26 general-program v0 closure review (superseded baseline)

The earlier Sol review closed most surface-level syntax collisions and found a
coherent nucleus: value-oriented programming, affine ownership when resources
matter, explicit `Result`/`Optional`, and named capabilities. It did not close
the architecture or ergonomics needed for a usable general-program v0. The
previous v0 list mixed that milestone with eventual concurrency, dynamic
protocols, broad FFI, GPU, and self-hosting.

**Verdict:** conditional pass for the direction; no permanent language freeze.
The single-threaded v0 contract is now narrower and must be pressure-tested
through Kero compiler/tooling workloads. The first blocking design decision is
the Kero-owned typed KIR defined in
`docs/compiler-semantics.md#general-program-v0-kir`.

| Area | v0 decision | Closure gate |
| :-- | :-- | :-- |
| Semantic convergence | One typed, target-independent, control-flow-explicit KIR; not target SSA | Seed and future generated frontends emit the same canonical digest; interpreter and native adapter consume it |
| Surface control flow | Expression-oriented blocks, explicit early `return`, ordinary loops, `match`, and typed calls | KIR makes branches, jumps, returns, and cleanup edges explicit; no source scanner is a backend |
| Ownership and regions | Affine values, borrow-by-default parameters, explicit `mut`/`owned`, no user lifetime syntax, constrained borrowed returns | Parser/compiler and collection workloads prove borrowed-return anchors, region escape, reborrow, drop order, and actionable diagnostics |
| Failure | `Result`/`Optional`, explicit success, must-use, and `?` as branch plus return | Positive, negative, discard, nested propagation, and cleanup goldens agree in interpreter/native paths |
| Generics and protocols | Monomorphized generic functions/structs and a small static protocol set (`Eq`, `Ord`, `Hash`, `Clone`, `Drop`) | Sorting/searching and collection workloads compile without associated types, dynamic dispatch, or specialization |
| Capabilities | Narrow lexical console/filesystem requirements; no effect rows or type-directed authority search | Missing providers, `@no_alloc`, and capability propagation produce stable local diagnostics |
| Modules and packages | Directory modules, explicit imports, public/module-private visibility, acyclic deterministic graphs | Multi-module compiler/tooling fixture proves resolution, duplicate checking, and reproducible artifacts |
| Stdlib | Prelude, strings/bytes, collections, paths, synchronous console/filesystem, diagnostics, and tests | The compiler/tooling dogfood set can be implemented behind Kero-owned contracts without requiring async or networking |
| Concurrency and dynamic features | Async, tasks, channels, atomics, `Send`/`Sync`, `Shared`/`Weak`, and `dyn` are post-v0 | Do not make them prerequisites; reopen only when a v0 workload demonstrates a blocking gap |
| FFI and hardware | Public C/Mojo FFI, GPU/SIMD, networking/TLS, and cross-target support are post-v0 | Keep provider/adapter contracts explicit; no stable-core claim from scalar MLIR evidence |

The review corpus is intentionally concrete:

1. Kero source indexing and diagnostic rendering;
2. the source formatter and fixed-point formatter checks;
3. a collection/algorithm workload over owned values and borrowed views;
4. typed failure and cleanup through `Result`/`Optional`;
5. deterministic multi-module resolution and package checking; and
6. interpreter/native KIR parity, including origins, diagnostics, and the KIR
   digest.

The corpus fails if a backend scans source instead of consuming KIR, if a
borrow or cleanup action is implicit, if a capability appears ambient, if
native and interpreter semantics diverge, or if the compiler-support subset
cannot be implemented in Kero without adding an unreviewed language feature.
These are implementation and ergonomics gates, not reasons to add a random
showcase application.

## 2026-08-11 active pre-release semantic audit

Kero is still pure development. The purpose of this review is therefore not to
freeze the current surface, but to spend the pre-release period finding and
removing accidental complexity. A rule may change incompatibly while Kero has
no real v0 release or compatibility promise. The burden is still high: a
change must improve a real workload, make the semantic owner clearer, or
remove a recurring diagnostic/tooling failure.

The language must support three workflows without creating three dialects:

| Workflow | Required experience | What is not allowed |
|---|---|---|
| Human-only | A person can learn, write, check, test, format, build, and review Kero using the source, CLI, docs, and ordinary editor support | An AI service, IDE-only semantic rule, or machine-only source form as a prerequisite |
| Hybrid | A person can delegate bounded exploration or edits, inspect a canonical diff, understand the same diagnostics, and approve or reject the result | Agent-specific syntax, hidden generated state, or an unreviewable semantic rewrite |
| Agent-led | An agent can discover contracts, make local edits, consume structured diagnostics/fix-its, run tests, and converge through deterministic tools; a human can still inspect the resulting source and evidence | A second agent-only language, undocumented compiler heuristics, or success claims without workload measurements |

Humans remain the reference for whether a rule is teachable, reviewable, and
semantically coherent. Agent usability is a design hypothesis until measured;
the relevant measures are discovery steps, edit locality, diagnostic-to-pass
iterations, test/review outcomes, and the rate of unsafe or cost-contract
mistakes on representative workloads. None of those measurements exists yet
for Kero, so this document records acceptance criteria rather than claiming an
agent advantage.

Use these evidence labels consistently:

- **Observed:** reproduced in the current compiler, tests, or an authoritative
  external source.
- **Design decision:** a deliberate Kero rule with a stated rationale, not a
  claim that the rule is already optimal.
- **Hypothesis:** a proposal that needs a workload or user study.
- **Deferred:** intentionally outside the current milestone, not evidence that
  the feature is bad or impossible.

### Semantic versus tooling boundary

Language semantics owns anything that changes which programs are valid, what
they do, or what safety, cost, or ABI guarantee they provide. Tooling owns how
those facts are discovered, explained, migrated, and integrated into a
workflow.

| Layer | Kero examples | Promotion test |
|---|---|---|
| Language semantics | evaluation order, types, ADTs, ownership, borrows, `Result`/`Optional`, cleanup, allocation provenance, effects, async suspension, unsafe/FFI contracts, modules, numeric/text laws | a program's legality or behavior changes, or a safety/cost/ABI invariant cannot be enforced by a library |
| Compiler architecture | typed KIR, origins, arenas, pass boundaries, interpreter/native parity | all frontends and backends consume one authoritative semantic representation; no source scanner becomes a second semantic owner |
| Standard library/runtime | `List`, `Map`, `FileSystem`, `TaskGroup`, `Channel`, `Mutex`, Unicode, allocators | the API can express the behavior without changing general source meaning; only the necessary protocol or intrinsic belongs in the language |
| Tooling contract | formatter, diagnostics, fix-its, LSP, test runner, package/build graph, API reports, migrations, docs, profiling | it improves discovery, repair, reproducibility, or observability without adding a second source semantics |
| Provider boundary | Mojo/C/MLIR adapters, foreign exception translation, target layouts, device launch details | the provider can change without changing ordinary Kero source meaning |

This classification identifies two current pressure points. `test` is useful
first-party workflow syntax: its body lowers to an ordinary callable KIR
function, while discovery, filtering, scheduling, and reporting stay outside
KIR.
`try/catch` is a provider-boundary adapter for Mojo exceptions, not portable
Kero failure semantics; it should not become a second general error model.
Likewise, `@inline` is a backend hint rather than a Kero semantic contract and
should eventually live with target/compiler controls unless a source-level
guarantee is added.

### Keyword and concept audit

The following is the active disposition, not a permanent freeze list.

| Disposition | Concepts | Reason |
|---|---|---|
| General-v0 semantic core | `let`, `var`, `fn`, expression blocks, ADTs/match, `Result`/`Optional`/`?`, `mut`/ownership-taking parameters/`consume`, `Drop`/`defer`, modules/imports, checked numeric/text rules, static protocols, verified `@no_alloc` | These remove recurring ambiguity or enforce safety, failure, ownership, cleanup, cost, or source-meaning invariants that libraries cannot reliably supply |
| General-v0 canonical library surface | `List.from`, `List[T].new`, `Box.new`, `Span`, `HashMap`/`HashSet`/`SortedMap`/`SortedSet`, explicit dependency parameters | Allocation and dependency flow remain ordinary, searchable, and reviewable without extra language lookup rules |
| Removed from portable v0 | `errdefer`, `nobreak`, UFCS, source `using`/`with`, source allocator selection, `region`, `comptime` suites | Each duplicates ordinary control flow, calls, parameters, or const evaluation and raises composition/diagnostic cost before a workload proves the need |
| Later semantic profiles | `async`, `await`, `blocking`, `nosuspend`, task groups, channels, `Send`/`Sync`, `Shared`/`Weak`, `dyn`, public FFI, SIMD, kernels, broad targets | They have real systems value but should not raise everyday vocabulary or constrain v0 before a representative workload needs them |
| Language/tooling bridge | `test` declarations and doc tests | The body is an ordinary zero-argument KIR function; discovery, execution policy, reporting, filtering, and snapshots belong to the test tool |
| Tooling and compatibility metadata | migration aliases, API stability markers | They report or migrate public contracts; they must not create a second source meaning or be required to understand ordinary execution |
| Provider-only, not portable Kero semantics | Mojo `try/catch`, foreign declarations, `@inline` | They integrate a provider or backend below the Kero-facing adapter and must not be taught as portable execution or safety rules |
| Do not add without new evidence | effect rows/handlers, dependent types, implicit parallelism, general reflection/macros, user-visible lifetimes, hidden reference counting | They add a second semantic mechanism or non-local proof burden without a demonstrated gap in the current model |

The next audit should count concepts per task, not keywords per grammar. A
parser workload that needs ownership, views, regions, `Result`, capabilities,
and formatting is a better complexity test than a language-tour example. The
same workload should be written by humans and agents, with failures classified
as language-rule confusion, missing library capability, diagnostic failure, or
tooling failure.

The language-first resolution closes two earlier cleanup issues. `try`/`catch`
is absent from portable Kero and may occur only in provider implementation code;
the shim translates host failure before entering KIR. `@inline` is likewise not
a portable attribute. The prototype parser may retain either spelling only to
produce a feature-unavailable migration diagnostic.

### Mojo 1.0 lessons for Kero

Mojo 1.0 is useful evidence because its release deliberately consolidated
names, defaults, safety boundaries, import behavior, and collection lifetime
rules. Kero should take the principles, not copy Mojo's syntax:

| Mojo lesson | Kero consequence |
|---|---|
| Interior origins reject references that outlive container storage changes | Kero's compiler-known `Str`, `Span`, and collection views need an explicit interior-provenance/invalidation rule in KIR, with negative tests across append, reallocation, removal, and mutation |
| List literals default to fixed `Array` values to avoid silent heap allocation | Every Kero `[a, b, c]` literal is `[T; 3]`; growable storage is explicit with `List.from([a, b, c])` or `List[T].new()` |
| Unsafe pointers are unified while unsafe operations are individually named | Kero should keep safe values and unsafe obligations separate, and diagnostics/API facts should identify the exact unsafe operation rather than treating an unsafe type as a blanket exemption |
| One name and one type per concept reduces migration and search ambiguity | Kero should resist aliases such as multiple ownership markers, duplicate view types, or parallel error mechanisms; migrations should be mechanical while pre-v0 changes remain allowed |
| Correct-by-default collection slices, ranges, text iteration, and device widths | Kero should keep invalid safe slices explicit/fallible or trapping by operation, distinguish bytes/runes/graphemes, and keep platform-sized indices separate from future fixed-width device values |
| Constraint messages, import provenance, cheat sheets, and compiler fix-its improve repair | These belong in diagnostics and documentation tooling before adding new semantic syntax; generated diagnostics should be stable, structured, and actionable |
| A small explicitly marked stable library subset is more credible than a blanket promise | Kero can mark APIs and semantic areas as experimental in generated docs and compatibility reports long before a release, without pretending the whole language is stable |

The strongest new semantic work is therefore not another headline feature. It
is making views, collection mutation, allocation, unsafe operations, and
device boundaries impossible to misunderstand or silently miscompile.

### Evidence-gated research candidates (not SOTA claims)

No Kero candidate is called state of the art merely because it has a modern
name. These are research lanes, not additions. Each must first survive the same
workload, composition, diagnostic, and lowering tests as existing features and
must beat a simpler baseline on a stated measure.

| Candidate | Likely home | Why it may earn a place | Current disposition |
|---|---|---|---|
| Receiver-anchored borrowed iterators/views | Language semantics plus KIR provenance | Removes the current compiler-known-only restriction from zero-copy parser and data pipelines without exposing lifetime syntax | Highest-priority semantic research lane |
| Structured pre/postconditions | Tooling first, semantics only if statically enforced | Could make unsafe adapters, indexing, and API contracts more discoverable; ordinary `assert` may be enough for the first workloads | Do not add syntax until diagnostics and unsafe-wrapper workloads show a gap |
| Effect-polymorphic generic summaries | Language semantics | Could remove boilerplate from generic libraries that preserve allocation, suspension, or blocking facts | Defer; explicit dependencies and closed summaries are simpler until real generic code repeats the problem |
| Deterministic bulk `map`/`reduce`/`scan` | Library plus compiler/backend contract | Gives CPU/GPU data parallelism a higher-level, auditable model without changing ordinary `for` semantics | Investigate after scalar collection workloads; never infer a schedule in general code |
| Distinct `Index`/`Size` or device-width types | Type/stdlib boundary | Could prevent host-width values from crossing a future device boundary and make negative indexing impossible by construction | Measure conversion friction first; explicit fixed-width kernel signatures may be sufficient |
| Semantic artifacts for agent repair | Tooling/compiler architecture | Stable facts, ownership graphs, constraint explanations, and fix-its can reduce agent retry loops without adding source keywords | Add only to the shared checker/LSP/JSON boundary, not as a second language |
| Proof-carrying compile artifacts | Compiler/tooling boundary | Could make generated or optimized code auditable while preserving one executable semantic authority | Evidence-gated; never create a second source or proof language prematurely |

The audit should prefer a missing capability in the current model over a new
feature with a fashionable name. In particular, effect handlers, dependent
types, implicit parallelism, general reflection, and a large macro system do
not currently clear that bar.

### Quality bar for future decisions

Every proposed change should be judged on the same dimensions, with no claim
that one audience compensates for a failure in another:

1. **Semantic density:** does one rule remove repeated boilerplate or enforce
   an invariant that a library cannot enforce?
2. **Teachability and review:** can a human explain the rule from source and
   docs, including its failure and cost behavior?
3. **Agent repairability:** can tools expose the exact rule, affected spans,
   valid repairs, and a deterministic check/test result without hidden state?
4. **Composability:** does it compose with ownership, errors, generics,
   protocols, cleanup, modules, effects, and future providers?
5. **Cost and safety:** are allocation, mutation, suspension, failure, layout,
   and unsafe obligations explicit and preserved by every backend?
6. **Evolution:** can the rule be migrated mechanically and can its public
   contract be reported before it becomes stable?
7. **Evidence:** does a representative workload show a measurable gain over
   the simplest alternative, including human-only and agent-edited variants?

“Agents write code more easily” and “humans understand it” are hypotheses to
test against this bar, not evidence by themselves.

For each load-bearing rule, the corpus should compare the current proposal with
the simplest plausible alternative in three lanes: a human-written solution
without AI assistance, a human-reviewed hybrid edit, and an agent-generated
edit using only the published tool interfaces. Record completion, source
changes, diagnostic-to-pass iterations, allocation/unsafe/cost violations,
formatter churn, and human review findings. A green compiler gate proves
implementation consistency; it does not prove teachability, agent advantage,
or optimality. Those claims remain open until the corresponding lane has
evidence.

### Active design lanes before a stable-core release review

The stable-core boundary is user-facing and provider-backed. It does not wait for
self-hosting or direct-MLIR independence, but it does require Kero-facing
provider contracts, reproducible builds, and evidence that the supported Mojo
path preserves Kero meaning.


1. **Borrow-carrying values and iterators.** The v0 callback-style combinator
   escape hatch is safe and implementable, but it does not settle fluent,
   lazy, zero-copy composition over multiple borrowed sources. The design must
   compare callback protocols, compiler-known borrowed cursors, and a general
   hidden-provenance view relation against the same corpus before choosing a
   permanent user-facing model.
2. **Allocation visibility.** General-program v0 uses one runtime-backed
   allocation policy and explicit owning constructors. Compiler summaries,
   diagnostics, KIR, and `@no_alloc` checks must expose allocation without
   adding source allocator selection or hidden expected-type allocation.
3. **Safety preservation at backend and provider boundaries.** Kero's safe
   guarantee is conditional on checked Kero code and audited unsafe/foreign
   wrappers. The direct-MLIR, Mojo, GPU, and C-ABI designs still need
   adversarial preservation tests for initialization, aliasing, provenance,
   atomics, traps, and unwinding before the guarantee is implementation-proven.

The `blocking` concern from the earlier review is deferred with concurrency.
The synchronous v0 has no scheduler-progress invariant for a source `blocking`
effect to protect. APIs still document waiting behavior; a later concurrency
profile must define callable composition before reserving the syntax.

### Semantic composition matrix

This matrix covers the current core and later design domains. A row does not
promote its syntax into general-program v0; the profile is determined by the
language-first resolution and normative grammar.

| Interaction | Rule under review | Remaining proof or profile |
|---|---|---|
| Expression bodies × `Result`/`Optional` | The tail expression has exactly the declared return type; success uses explicit `Ok`/`Some` | Type and diagnostic goldens |
| Assignment × expression grammar | Assignment is statement-only; chained forms such as `a = b = c` are rejected rather than given a hidden value | Parse ambiguity and statement/value diagnostics |
| Must-use values × expression statements | `Result`, `Optional`, `Task`, and type-level `@must_use` values cannot disappear silently; `let _ =` is the explicit discard and pointer calls cannot erase the type bit | Must-use diagnostics, nested expression, and intentional-discard goldens |
| Expression control flow × typing | Empty/effect-only constructs yield unit; value branches unify explicitly; loops do not smuggle result values | Branch/loop/Never type tests |
| `await` × `?` precedence | `await expr?` means `(await expr)?`; propagation before awaiting requires parentheses | Await/propagation expansion and nested-error diagnostics |
| Casts × async-nursery binders | `as` casts have a dedicated expression level; `async with` accepts a postfix construction and reserves its final `as name` binder | Cast/nursery parse fixtures and malformed-header diagnostics |
| Evaluation order × effects × ownership | Receiver/callee and operands/arguments/fields evaluate left-to-right once; backend reordering must be unobservable | Side-effect/order lowering tests |
| Initialization × ownership × FFI | Safe values are fully initialized; staged storage uses `MaybeUninit`; `Copy` requires trivial destruction | Definite-init and out-pointer tests |
| Nominal types × authority × `Copy` | User structs/enums are affine by default; checked `@derive[Copy]` is explicit; structural tuples/arrays remain convenient | Authority-token and derive tests |
| Recursive types × allocation × layout | Stored layouts are finite; recursion uses explicit `Box`/collection/shared indirection; no hidden boxing | Layout-cycle diagnostics |
| Generic APIs × affine values | Conversions and owning mutators mark consumed inputs; each failure contract states return versus deterministic drop | Move-only container/error tests |
| Owned calls × readability | Named non-`Copy` places use `consume` at call boundaries; temporaries and structurally obvious moves remain concise | Generated-edit and move-diagnostic tests |
| Consuming expressions × postfix syntax | `consume(place)` is a primary expression, so owned transfers can continue as `consume(node).into_inner()` without widening the operand to an arbitrary expression | Place, postfix, and invalid-temporary parse/type tests |
| Owning indirection × bracket syntax | Non-empty `[...]` remains neutral generic/index syntax; `Box.value` is the named accessor and empty `[]` is removed | Box access, indexing, and removed-syntax parse tests |
| Patterns × ownership × guards | Named places borrow; `consume` transfers the whole scrutinee; guards borrow before the selected arm moves | Exhaustiveness and partial-move compile tests |
| Refutable bindings × scope × ownership | `let pattern = expr else:` binds successful names in the outer scope; the `else` suite must diverge and destructive forms follow `consume` rules | Let-else expansion, divergence, and destructive-failure tests |
| Closures × callable arity × storage | Zero/one/many inputs map to unit/direct/tuple `Input`; generic calls stay inline; `Closure.new` is explicit allocation | General-v0 monomorphization, capture, and borrowed-escape diagnostics; async callable families are later |
| Closure parameters × capture modes | Inferred parameters have independent ownership markers; explicit captures require `copy`, `borrow`, `mut`, or `owned` | Contextual typing, capture-mode, and duplicate-marker diagnostics |
| Allocation × ownership | One runtime-backed allocation policy; fixed arrays never allocate by expected type; owning constructors and KIR expose allocation; `@no_alloc` is transitive | General-v0 constructor, effect, and lowering tests; custom allocators/regions are later |
| Async syntax × task ownership | `async let` starts one scoped child; `async with TaskGroup[...]() as group` owns a nursery; cold calls remain unstarted until `await` or structured start | Grammar, start/drop, and structured-epilogue tests |
| Async frames × allocation | Statically known task frames are opaque inline values; started frames are stable; dynamic task-group storage may allocate | Frame layout and allocation instrumentation |
| Async scopes × cleanup × regions | Structured cancel/join epilogue runs first; synchronous `defer`/`Drop` follows; region storage releases last | Exit-path state-machine tests |
| Dependencies × task transfer | Explicit dependency parameters/captures satisfy the same `Send`/`Sync` rules as other task-frame inputs | Cross-executor compile tests |
| Cancellation × tasks × errors | Every task has a token; await inherits it; `async let` and groups derive linked child tokens; causal errors outrank teardown | Adversarial cancellation schedules |
| Channels × ownership × shutdown | Sender cloning is explicit; last-sender drop closes production; receiver close rejects sends; commit points preserve affine values | Backpressure, drain, and shutdown schedules |
| Shared mutation × suspension × blocking | Atomics name order; `Mutex.with_lock` is `blocking`, cannot suspend, and cannot leak its `mut` view | Borrow/effect tests and memory-model litmus tests |
| Public effects × local assertions | General v0 checks allocation and unsafe/provider obligations; `blocking`, suspension, and `nosuspend` belong to a later concurrency profile | General-v0 effect tests; later concurrency composition tests |
| Defaults × effects × evolution | Defaults are const, callee-boundary values fingerprinted as behavioral API; runtime defaults use constructors | Default-change compatibility tests |
| Borrowed views × FFI × optimization | Shared spans are read-only/non-capturing; mutable spans are exclusive/non-capturing; retaining APIs use raw handles; aggregate view provenance is preserved | ABI, alias-metadata, multi-anchor-return, and backend-preservation tests |
| Unsafe × ownership × diagnostics | Unsafe enables enumerated operations, never disables ordinary checking; `unsafe implement Protocol for Type` records protocol invariants the compiler cannot derive; obligations are tracked through safe-wrapper boundaries | Raw-pointer/provenance, unsafe-conformance, and wrapper audits |
| Marker protocols × extensions | Marker/inherited protocols and no-member conformances may omit suites; a bare `extend Type` remains a semantic error | Bodyless protocol/conformance and declaration recovery tests |
| `dyn` × ownership × ABI | Dynamic values are non-null and explicitly borrowed/boxed/shared; no stable C or vtable ABI is implied | Object-compatibility and layout tests |
| Numeric laws × derives × collections | Floats remain partial; `Eq`/`Hash` laws gate hash keys; `HashMap`/`HashSet` order is unspecified while `SortedMap`/`SortedSet` order is deterministic | IEEE edges, collision, and reproducibility tests |
| Float semantics × optimization × hardware | Scalar math is strict; fusion/reassociation/subnormal relaxation is explicit and reported | Cross-backend numerical corpus |
| Modules × effects × evolution | Public caller obligations and declared guarantees are fingerprinted; inferred implementation effects are metadata | Downstream compatibility corpus |
| Multi-file modules × initialization | File/declaration order has no semantic effect; top-level execution is forbidden; duplicate names are deterministic errors | Shuffled-file build tests |
| Backend neutrality × ABI evolution | Kero source compatibility is distinct from stable C exports/layouts; native ABI is toolchain-versioned | Cross-version source/C-ABI reports |
| Language evolution × tooling | Packages select an edition; migrations are formatter/checker-aware; backend versions cannot change source meaning | Mixed-edition and upgrade fixtures |
| Tests × errors × dependencies | A test body lowers to an ordinary zero-argument KIR function with an explicit result contract; the body constructs test values and passes them to ordinary helpers, while tooling supplies no hidden dependency | General-v0 KIR digest, runner invocation, and explicit test-double cases; async tests are later |
| Hardware × ordinary semantics | Scalar meaning never changes by target; SIMD/bulk/kernel domains preserve explicit placement and lowering facts | Representative CPU/GPU workloads |

## Complexity discipline

Kero has a **complexity budget**, not a feature-count budget. A language that
omits a useful abstraction does not eliminate its complexity; it often pushes
that complexity into repeated boilerplate, conventions, frameworks, or
reviewer folklore. Conversely, an abstraction that needs special cases in the
parser, type checker, optimizer, and diagnostics without eliminating a
recurring problem is not a simplification.

Every retained feature belongs to one of these classes:

| Class | Meaning | Required proof |
|---|---|---|
| Semantic core | Establishes a safety, resource, failure, concurrency, or abstraction invariant that libraries cannot reliably supply | Normative static rule, diagnostic story, and IR representation |
| Canonical surface | Makes a common operation clearer while elaborating to an existing core construct | One specified expansion, formatter form, expansion diagnostic, and no hidden cost boundary |
| Evidence-gated domain | Opens a substantial new implementation domain such as generic compile-time evaluation or heterogeneous kernels | Representative workload corpus, portable lowering, and explainable fallback |

The default is **retain when a feature earns its place**. Kero may replace a
form only when another committed form subsumes it with lower total cognitive,
tooling, and optimization cost. It must never remove a feature merely to make
the reference manual shorter.

### Feature scorecard

The following is a working v0 scorecard. “Retain” is an affirmative design
choice, not an accidental inheritance. A prototype gate means the feature is
valuable enough to preserve as a planned direction, but its full contract must
be proved before it becomes part of the stable core.

| Feature | Class | Complexity it removes | Contract that keeps it clear | Status |
|---|---|---|---|---|
| Expression-oriented blocks, `Never`, early `return` | Semantic core | Split statement/expression rules and tail-return ceremony | Every block has one result rule; `return` only exits early | Retain v0 |
| One statement per source line | Canonical surface | Semicolon insertion rules, dense generated edits, and source-map ambiguity | Multi-line expressions continue only inside delimiters; formatter is authoritative | Retain v0; same-line `;` stays intentionally absent |
| ADTs, exhaustive `match`, destructuring, guards | Semantic core | Ad-hoc tags, nullable states, and incomplete branching | Exhaustiveness and ownership of each bound value are checked | Retain v0 |
| Borrow-by-default patterns and explicit `consume` matches | Semantic core | Surprise destructive inspection and partial-move diagnostics | Named places are inspected through borrows; moving a payload is spelled `consume` | Retain v0 |
| `T?`, `T!E`, `?`, `if let`, `?.`, `??`, `is` | Canonical surface over ADTs | Repeated unwrap/error branches while retaining explicit failure types | Each form expands to `match`; `is` narrows but never binds | Retain v0; require expansion tests |
| `let-else` | Canonical surface over `match` | Temporary bindings and repeated refutable-match boilerplate | Scrutinee once; successful names escape to the enclosing scope; `else` must diverge | Retain v0; require expansion and divergence tests |
| Category-sensitive must-use | Semantic core diagnostic | Dropped failure, absence, and authority results | Built-in `Result`/`Optional` plus fixed `@must_use`; `let _ =` is explicit discard | Retain v0; later task types may adopt the same rule |
| Unconditional `defer` plus `Drop` | Semantic core | Fragile cleanup ladders and duplicated exit cleanup | One LIFO schedule for every normal return; traps make no cleanup guarantee | Retain v0; remove `errdefer` |
| `consume(place)` as a primary expression | Canonical ownership surface | Prefix/postfix ambiguity around owned transfers | Operand is a checked place; postfixes may follow the transfer | Retain v0; require parse and ownership tests |
| Named/default arguments; field defaults and `..base` updates | Canonical surface | Configuration constructors, positional-argument mistakes, and copy-and-edit boilerplate | Declaration-order calls; updates move or copy the base explicitly | Retain v0; test API evolution and moves |
| `@derive` for a fixed standard set | Canonical surface | Repeated structural equality, hashing, debug, clone, and default code | Fixed compiler-recognized derives with inspectable generated implementation | Retain v0 |
| Distinct methods and free functions | Semantic simplification | Ambiguous cross-namespace candidate sets and invisible call rewriting | `value.method()` resolves methods; `function(value)` resolves free functions | Retain v0; UFCS removed |
| Trailing closures and explicit non-copy/mutable captures | Canonical surface plus ownership rule | Callback nesting and invisible capture/alias behavior | `fn` marks the closure; capture mode is visible when it affects ownership | Retain v0 |
| Inferred closure parameters with explicit ownership | Canonical surface plus ownership rule | Type-annotation noise without hiding mutability or transfer | Context supplies types; `mut`/`owned` markers remain visible; `copy` is capture-only | Retain v0 |
| Loop labels | Canonical control surface | Deeply nested loop escape plumbing | Labels target lexical loops only; no special no-break clause | Retain v0; `nobreak` removed |
| Fixed operator protocol set | Semantic core | Unreadable named arithmetic/indexing APIs in numeric and container code | No user-defined tokens; fixed precedence and coherent protocols | Retain v0 |
| Checked integer arithmetic with explicit wrapping | Semantic core | Build-profile-dependent arithmetic and accidental overflow contracts | Safe `+`/`-`/`*` always trap; wrapping, saturating, and fallible forms state intent | Retain v0 |
| IEEE floats with partial comparison | Semantic core | `NaN` violating equality/hash/order contracts | `F32`/`F64` are `PartialEq`/`PartialOrd`, while total order remains explicit | Retain v0 |
| Keyed maps and explicit ordered collections | Standard-library core | Hash-flooding exposure and accidental reliance on hash iteration order | `Map` is keyed and unordered; `OrderedMap` is the stable-order choice | Retain v0 |
| Formatted and structured templates | Canonical surface | Concatenation and unsafe ad-hoc query/log/markup interpolation | Formatting is eager; structured templates retain segments and values for a typed consumer | Retain direction; specify consumer contracts before stabilizing `t` |
| Callable modes and non-escaping closure values | Semantic core plus canonical surface | Hidden closure allocation and unclear one-shot versus reusable callback behavior | Generic bounds declare once/mutable/reusable calls; only erased stored callbacks allocate | Retain v0 |
| Bounded const expressions, const generics, `size_of`, `align_of` | Semantic core | Repeated target-shape constants and unsafe layout guesses | Deterministic target-aware evaluation with no I/O | Retain v0; source `comptime` suites deferred |
| `Span` and `split_at_mut` | Semantic core | Unsafe view arithmetic and disjointness assertions | Lexical borrow bounds and library-created disjoint views | Retain v0; allocation regions deferred |
| `Box[T]` | Semantic core library type | Recursive data and explicit single-owner indirection | Uses runtime-backed allocation; borrow versus consume is explicit | Retain v0 |
| `Shared[T]` and `Weak[T]` | Later concurrency/library domain | Forced deep clones or unsafe global lifetime sharing | Atomic reference counting must remain opt-in and explicit | Deferred beyond v0 |
| Checked built-in indexing and explicit `get` | Semantic core | Ad-hoc bounds conventions and unsafe sentinel values | `[]` lowers through distinct `index` hooks and traps at the caller; `get` is unambiguously fallible; negative indexing has no special meaning | Retain v0 |
| Explicit `dyn` protocol values | Later dynamic-dispatch domain | Ad-hoc callback registries and hidden virtual dispatch | Erasure, ownership, and dispatch cost must be explicit | Deferred beyond v0 |
| `const`, immutable `static`, and no hidden module initialization | Semantic core | Ambient initialization order and mutable-global state | Static initialization is const-only, immutable, and compiler-proven trivial-drop | Retain v0; shared mutation/synchronization are later |
| Infallible and fallible allocation forms | Semantic core | Unannounced OOM paths or null-based allocation failures | Ordinary allocation aborts; `try_*` exposes `AllocError`; `@no_alloc` proves neither | Retain v0 |
| `Rune`, scalar iteration, and explicit grapheme iteration | Standard-library core | Treating UTF-8 bytes as user-visible characters | Bytes, Unicode scalars, and grapheme clusters remain distinct operations | Retain v0 |
| Scoped task groups, `async let`, `async with`, and `await` | Later concurrency domain | Unstructured spawn/join/cancellation conventions and scheduler-dependent safety | Start, transfer, join, cancellation, and frame allocation must compose before syntax is admitted | Deferred beyond v0 |
| Cooperative cancellation and ownership channels | Later concurrency/library domain | Hidden cancellation, lost affine values, and ambiguous handoff | Explicit observation and commit points | Deferred beyond v0 |
| `Mutex`, atomics, `blocking`, and `nosuspend` | Later concurrency/effect domain | Data races, scheduler stalls, and accidental suspension in critical sections | Memory ordering and callable effects require one concurrency profile | Deferred beyond v0 |
| `assert` plus side-effect-free `debug_assert` | Semantic core | Profile-dependent program behavior disguised as an invariant | `assert` always checks; only explicitly debug assertions are elided | Retain v0 |
| SIMD, bulk combinators, placement, kernels | Evidence-gated domain | Backend-specific parallel loops and opaque accelerator APIs | Deterministic laws, explicit transfer/placement where relevant, inspectable emitted artifacts | Preserve direction; admit by workload gates |

## Remaining profile closure gates

General-program v0 must prove globals, public evolution, modules, patterns,
iteration, text, numeric/collection behavior, allocation, and provider safety.
The async, dynamic-dispatch, shared-ownership, public-FFI, cross-target, and
broader comptime rows below are later-profile gates; they do not block v0 or
reserve portable syntax.

| Area | Required proof | Do not paper over it with |
|---|---|---|
| Async runtime | Cold task creation, async-callable `spawn`, start points, cancellation, frame allocation, and task-drop diagnostics have executable tests | Backend-specific scheduler behavior or sync/async overload guessing |
| Dynamic dispatch | Object compatibility diagnostics, vtable lowering, and no accidental C ABI exposure | Implicit protocol erasure |
| Shared ownership | `Shared`/`Weak` atomic-target gating, cycle behavior, and `Send`/`Sync` derivation tests | An implicit reference-counting fallback |
| Globals | Const-only initialization, no `static mut`, trivial drop, and deterministic rejection diagnostics | Module initialization order or hidden synchronization |
| Public evolution | API fingerprint and `@non_exhaustive` downstream compile tests | SemVer prose without a checker |
| Build targets | Declared target/profile inputs, reproducible cross-builds, and lower-report tests | Host-machine probes or ambient compiler configuration |
| Patterns and iteration | Borrow versus consume matches, `for` ownership, guard exhaustiveness, and custom iterator tests | Rust-style implicit binding-mode inference or implicit collection copies; multi-source borrowed iterators remain an active design lane |
| Numeric and collections | IEEE float edge cases, `PartialEq`/`Eq` derivation failures, keyed-map collision tests, and ordered-map determinism | Raw `U64` hashes or iteration-order assumptions |
| Allocation and provider boundary | General-v0 infallible versus `try_*` allocation and provider status/initialization tests; public C import/export and no-unwind tests only in a later FFI profile | Null allocation results or implicit foreign failure conversion |
| Text | UTF-8 validation, scalar/grapheme iteration, and toolchain-pinned Unicode data tests | Treating bytes, scalars, and graphemes as interchangeable |
| Const evaluation / later comptime | General-v0 target-aware bounded const evaluation; expansion-size and statement-comptime tests only in a later profile | Ambient host state or an unrestricted build-script escape hatch |

A later async proof includes executor-independent `Send`/`Sync` capture
checking, address-stable frames after start, causal-error preservation during
sibling cancellation, and channel cancellation commit points. A later public-
FFI proof includes shared/read-only versus mutable/exclusive spans and rejection
of borrowed-view imports that may retain their pointer. The v0 provider adapter
must already prove equivalent ownership and initialization preservation without
exposing foreign declarations in Kero source.

## Pitfall-driven language rules

Kero treats widely repaired mistakes as design evidence. The lesson is not to
copy another language's latest syntax; it is to prevent the invalid state or
make the cost visible from the start.

| Evidence | Failure or later correction | Kero rule |
|---|---|---|
| Go | Pre-1.22 loop variables reused one binding, so closures and goroutines routinely captured the wrong iteration | Every iteration creates fresh bindings; capture and borrow checking operate on that iteration's place |
| Go | An interface can contain a concrete typed nil while the interface itself compares non-nil | `dyn` values are non-null; absence is always an explicit `Optional` |
| Odin | One implicit runtime context reduces plumbing but can hide allocation, logging, and other dependencies | Dependencies are ordinary typed parameters; runtime allocation remains compiler-reported without a source context object |
| Odin | Map lookup returns the value type's zero value when a key is absent unless the caller uses the separate `ok` result | Kero's non-trapping lookup returns `Optional`; absence never masquerades as a stored zero value |
| Rust | Async frame self-references require `Pin`, whose projection and drop rules can leak into advanced user code | Started task frames are runtime-stable; ordinary Kero source never manipulates task-frame pinning |
| Rust | Dropping a future is cancellation, making partial-progress and ownership behavior an API-by-API concern | Cancellation-aware operations declare commit points and may not lose affine values |
| Zig | Async was removed from a release path while implementation and semantic problems remained unresolved | Kero freezes async only after frame, cancellation, source-map, and executor-portability tests pass |
| Zig | Explicit allocators and error unions expose costs, but manual lifetime/free discipline remains pervasive | Kero keeps typed errors and visible allocation while ownership, RAII, and runtime-backed storage discharge routine cleanup; custom allocators/regions are later |
| Mojo | Hardware lowering is mature enough to reuse while compiler extension and native ABI contracts are still emerging | Kero begins as a Mojo/MLIR semantic frontend, pins the toolchain, owns Kero-specific facts, and preserves a later direct-MLIR path |

### Required scenario corpus

A feature is evaluated against small programs, not aesthetic preference alone.
The general-v0 corpus must include:

1. a CLI/configuration path with defaults, named settings, updates, and typed
   errors;
2. a parser/compiler path with ADTs, borrowed spans, explicit dependency
   parameters, and early exits;
3. an owned-data path with fixed arrays, `List.from`, mutation, typed failure,
   and deterministic cleanup;
4. a numerical/image path with fixed arrays, disjoint slices, vector-friendly
   scalar loops, and verified `@no_alloc`;
5. a provider-backed file/process path that proves status translation,
   initialized outputs, ownership, and allocation contracts without public FFI
   source; and
6. generated and agent-edited variants of each example, checked with the
   formatter, compiler elaboration conformance, and stable diagnostics.

Service cancellation, public foreign wrappers, custom regions, and parallel
counterparts belong to later-profile corpora.

For every canonical surface feature, compiler conformance artifacts must record
the semantic form used by type checking. Ordinary users receive source-mapped
diagnostics and fix-its; compiler developers can inspect deterministic internal
artifacts without turning each representation into a permanent public command.

## Historical language matrix

This matrix records prior-art pressure and contains older mechanism choices.
The 2026-08-11 resolution at the top of this document supersedes any row that
mentions lexical capabilities/allocators, regions, scoped tasks in v0, or
portable async/FFI.

| Source | Strong idea | Cost or failure mode | Historical Kero response |
|---|---|---|---|
| Rust | Affine ownership, explicit transfer, `Send`/`Sync`, orphan coherence | Visible lifetimes and difficult cross-boundary diagnostics | Adopt ownership, transfer, thread-safety markers, and coherence; keep lifetimes internal and constrain v0 borrow APIs |
| Zig | Explicit control, `defer`/`errdefer`, compact toolchain | Manual lifetime/resource discipline and allocator plumbing everywhere | Adopt normal-error cleanup and cost visibility; use checked ownership, regions, and lexical allocators |
| Odin | Context-provided allocators/logging and data-oriented APIs | One implicit context can become invisible ambient authority | Adopt lexical named provisioning; forbid type-search resolution and distinguish dependency injection from authority |
| Swift | Move-only values, structured tasks, region/disconnection analysis | Actor/isolation inference and transfer rules are substantial language surface | Adopt scoped tasks now; retain disconnection analysis as an evidence-gated future extension |
| Hylo | Ownership-preserving projections and exclusive subobject access | More access-mode vocabulary and unfamiliar syntax | Adopt the useful library consequence: explicit disjoint mutable views such as `split_at_mut`; do not import a larger access-mode system |
| Austral | Linear capability tokens can express authority and safe resource protocols | Fully linear APIs impose a high ergonomic tax | Keep affine ownership; use explicit owned authority tokens only where authority/revocation is actually needed |
| Vale | Regions plus reference permissions can preserve safety and optimization facts | Permission vocabulary and region types are too heavy for ordinary Kero | Keep lexical regions and no-alias views; defer richer region permissions |
| Bend/Bend2 | Backend-selected parallelism over recursive immutable work; pre-release Bend2 also separates readable specifications from machine-produced proofs | Bend documents lower single-core performance and backend limits; Bend2 source and its claimed formalization are not released, and its non-duplicable-closure calculus solves a different proof-language problem | Keep structured tasks and later bulk-parallel intent; make Kero closure duplicability explicit; defer proof certificates until released source and formal evidence can be audited |
| Futhark | `map`, `reduce`, `scan`, and uniqueness make bulk parallelism optimizable | Restricted data model; irregular/nested workloads have limits | Adopt deterministic bulk combinators as a future library layer, not as the general concurrency model |
| Koka | Effect rows and handlers make effects composable and allocation visible | Effects/handlers become part of every function type and need runtime semantics | Keep compiler effect summaries and lexical provision; defer effect rows/handlers until they remove proven v0 friction |
| Unison | Abilities make effectful computations explicit while preserving a compact immutable functional core | Handlers/continuations and a distributed runtime introduce a different execution and tooling model | Keep abilities as prior art for a future effects gate; do not replace named capabilities or explicit `async`/`await` in v0 |
| Roc | Host platform separates application semantics from runtime implementation | Platform boundary is a product/ecosystem concept, not a substitute for systems semantics | Keep backend and foreign boundaries explicit; consider platforms only once packaging has real hosts |
| Gleam | Constrained surface, `Result`-first APIs, excellent tooling ergonomics | GC/runtime model does not meet Kero's cost goals | Adopt explicit results, exhaustive ADTs, and product-quality tooling |
| Elixir/Erlang | Supervision and bounded concurrent streams | Process runtime and failure semantics do not provide deterministic local RAII | Defer supervision above the language core; retain it as a runtime/library design option |
| MoonBit | Fast integrated toolchain, snapshots, explicit top-level API boundaries | IDE-only effect/suspension visibility and GC-based memory model | Adopt unified tooling, snapshots, and API summaries; keep `await` and effects visible in source |
| Mojo/MLIR | Hardware lowering, layout-aware code generation, progressive vector/GPU layers | Mojo 1.0.0 is stable, but the opened compiler boundary and full library stability surface are not yet known | Use it as Kero's first compiler substrate; own only Kero-specific semantic facts, then add self-hosting and direct MLIR lowering |

## Functional-programming follow-up (2026-07, historical)

The follow-up review does not justify adding another FP abstraction to v0.
Kero already adopts the FP mechanisms that improve local reasoning without
requiring a tracing runtime or a second control-flow model: algebraic data
types, exhaustive pattern matching, immutable-by-default bindings,
expression-oriented blocks, first-class closures, protocol-based parametric
abstraction, and explicit `Optional`/`Result` composition. `?` is the small
fail-fast sequencing form for those data types; Kero does not need a general
monad or `do` notation to make ordinary error paths readable.

The remaining FP ideas are deliberately classified rather than left as
unexamined omissions:

| Idea | v0 disposition | Reason and evidence gate |
|---|---|---|
| Purity / `pure` annotation | Defer | `@no_alloc` does not imply purity: mutation, blocking, foreign calls, global state, traps, and termination are separate facts. Admit only if optimization, deterministic testing, or bulk-parallel workloads need a source-level promise with a complete contract. |
| Effect rows and algebraic handlers | Defer | Explicit dependency parameters, typed errors, and a later explicit task API cover resource provision and suspension without continuation/runtime semantics. Revisit only when a corpus shows repeated dependency/result/task boilerplate that libraries cannot remove. |
| HKTs / `Functor` / `Monad` / generic `do` | Defer | Associated types, protocols, UFCS, and built-in collection combinators cover the systems use cases; higher-kinded inference would add type and diagnostic complexity before a demonstrated workload needs container-polymorphic code. |
| Lazy evaluation and lazy streams | Defer as a language feature | Ordinary expressions are eager and cost-visible. A future `Lazy`/stream library must specify allocation, cancellation, borrow retention, and scheduler behavior; implicit laziness is rejected. |
| Applicative/error accumulation | Library-level | `Result` and `?` intentionally preserve causal fail-fast control flow. A validation ADT can accumulate errors without changing the core typing or propagation rules. |
| Persistent/structurally shared data | Library-level | `Shared`, `Clone`, affine values, and protocols provide the ownership surface. A persistent collection is admitted when its allocation and mutation-sharing costs are measurable, not as a new ownership mode. |
| Totality, termination, and guaranteed tail calls | Defer | `Never` models divergence, but a systems compiler cannot promise termination or tail-call elimination across cleanup, FFI, and resource boundaries without a separate proof contract. |
| Borrowing iterator combinators | Evidence-gated | Built-in views may yield borrowed payloads; the v0 user protocol has a value-level `Item`. General cursor-tied borrowed items need a specified relation for associated types and returns. Callback combinators are the canonical zero-copy form until the corpus proves the restriction is a material bottleneck. |

This keeps Kero's functional center coherent: pure-style data modeling and
composition are ordinary, while effectful resource and ownership facts remain
visible in the existing systems-oriented contracts. It also prevents importing
Haskell/Koka abstractions merely because they are expressive in isolation.

### Bend2 pre-release delta

The 2026-07 Bend2 posts justify one immediate clarification, not a new language
subsystem. Concrete Kero closures now have an explicit structural `Copy` rule,
separate from their `Callable*` mode, while the allocation-owning erased
`Closure` remains affine. This completes Kero's existing ownership model
without adopting Bend2's blanket runtime-closure restriction.

Kero does not add dependent types, `Type : Type`, unrestricted stored
recursion, theorem syntax, or a second proof checker to v0. A future
proof-certificate boundary is evidence-gated: it must validate Kero-owned
semantic facts and stable origins, use an auditable trusted core, reject stale
or mismatched certificates, and preserve the compiler as the sole authority
for executable semantics. Bend2's released source and formalization are needed
before that boundary can be designed rather than guessed.

The parallelism and backend decisions do not change. Tooling may later report
pure KIR regions as parallel candidates, but ordinary Kero does not gain an
implicit schedule, and a JavaScript target remains outside general-program v0.

The review makes two adjacent omissions explicit. First, v0 channel semantics
are intentionally MPSC with one receiver; `select` and MPMC are deferred until
winner selection, cancellation commit points, fairness, and receiver
ownership are specified. Second, the `blocking` axis is not missing a lock
assertion: all checked callables are nonblocking by default, and
`Mutex.with_lock` accepts only the effect-safe `CallableOnce` family. A future
blocking offload pool is a runtime contract, not an unmarked task escape hatch.

## Adopted refinements

### Dependency is not authority

A `FileSystem`, clock, or logger parameter is an ordinary typed dependency. It
is intentionally testable and is not a security claim. General-program v0 has
no implicit dependency lookup and one runtime-backed allocation policy;
allocation remains visible through owning constructors, effect summaries, and
verified `@no_alloc`. An unforgeable right—such as exclusive device control, a
transaction, or a revocable permit—is an affine value passed as `owned` and
returned or consumed explicitly. This avoids pretending that dependency
injection is capability security.

### Disjointness is the bridge from safety to performance

Borrow checking should expose useful optimization facts, not merely reject
programs. `Span[T].split_at_mut` creates two provably disjoint mutable views.
That enables independent SIMD loops and scoped parallel tasks without unsafe
alias assertions or user-visible lifetimes.

### Parallelism has two surfaces

Kero keeps both, but does not conflate them:

- `TaskGroup[E]` handles irregular, latency-oriented concurrent work;
- future `parallel.map`, `parallel.reduce`, `parallel.scan`, and chunked views
  express bulk work with deterministic reduction laws.

The compiler may recognize more parallelism, as Bend demonstrates, but it must
report rather than silently promise a schedule. Futhark's bulk combinators are
the correct high-level vocabulary when Kero reaches that layer.

### Effects have a compatibility gate

Kero's current capability requirements and effect summaries are deliberately
chosen so a future effect system can elaborate to the same resource, task, and
foreign boundaries. Kero does not add effect rows or handlers until a corpus
shows repeated boilerplate that cannot be solved by named lexical provisioning.

## Evidence gates before feature expansion

| Candidate | Admit only if evidence shows | Reject or defer if |
|---|---|---|
| General borrowed-return inference | v0 anchor rule blocks common zero-copy libraries | errors become non-local or require visible lifetime syntax |
| Disconnection/transfer analysis | `Send` cloning materially harms real task pipelines | diagnostics cannot explain alias paths clearly |
| Bulk parallel library | repeated CPU and GPU workloads benefit from one deterministic API and its schedule/cost contract is inspectable | it becomes a thin, backend-specific loop annotation or the workload benefit is isolated to one example |
| `Simd[T, N]` | IR preserves lane operations and emitted backend artifacts or reliable optimization remarks expose them | it merely exposes unstable backend vector types |
| Effect rows/handlers | repeated dependency/result/task boilerplate survives library improvements | handlers require hidden allocation, unclear control flow, or backend-specific runtime behavior |
| Purity/totality promises | optimization, testing, or bulk parallelism needs a source-level guarantee beyond effect summaries | the promise conflates allocation with mutation, foreign behavior, blocking, or termination |
| Proof-certificate interface | released Bend2 or another primary implementation shows a small trusted checker validating readable contracts against the same semantics Kero executes | certificates become a second semantic authority, require dependent types in ordinary source, or cannot be invalidated by schema/source/target changes |
| Borrowing iterators | parser/numerical corpus needs user-defined lazy views over one or more borrowed sources | associated-item/return relations remain non-local or force lifetime syntax |
| Channel `select` / MPMC | at least one workload cannot be expressed clearly with explicit task coordination and MPSC ownership | fairness, cancellation, receiver ownership, or deterministic arbitration is underspecified |
| Actors/supervision | a runtime workload needs restart/isolation beyond scoped tasks | it weakens local RAII or transfer guarantees |

## Hardware and compiler systems matrix

| Source | Strong idea | Kero consequence |
|---|---|---|
| JAX | Global-array code can compose with explicit device meshes, sharding, and collectives when automatic partitioning is insufficient | Keep host code global and portable; introduce placement/sharding only in a future data-parallel domain, with explicit mesh axes and inspectable collectives |
| Pallas | A custom-kernel escape hatch belongs below high-level array transforms | Add kernels only after the bulk API; they must be a restricted language domain with explicit buffers and launch contracts |
| Triton | Blocked programs, masked memory access, and compile-time tile parameters make locality visible while preserving compiler freedom | Treat layout and tile shape as compile-time kernel facts, not general-purpose container types or implicit optimizer guesses |
| Taichi | A distinct kernel entry domain can make parallel execution approachable across CPU/GPU backends | Keep a distinct future kernel entry domain, but do not let an ordinary `for` silently change meaning solely because it was moved into a kernel |
| PTX/CUDA | Address spaces, asynchronous copies, barriers, alignment, and cooperative groups have independent correctness rules | Model device transfer completion separately from host `async`; make address space, alignment, and synchronization available to kernel checking/lowering |
| Halide | Algorithm/schedule separation makes optimization inspectable and tunable | Separate algorithm, placement, and schedule in the hardware layer; use versioned profiles/artifacts for tuning rather than changing ordinary Kero semantics |
| Futhark | A small set of bulk combinators provides a compiler-visible parallel dependency graph | Prefer `parallel.map`/`reduce`/`scan` before inventing a general parallel-loop syntax |
| Bend/Bend2 | Automatic execution can exploit pure divide-and-conquer work across CPU/GPU backends | Offer analysis and schedule selection, but never promise automatic parallelism for mutable/irregular general systems code; require released workloads before treating Bend2 performance claims as evidence |
| Chapel | Task parallelism and data parallelism have distinct constructs; data-parallel iteration must be serializable but need not use one task per item | Keep task groups and bulk combinators distinct; require order-independent bulk closures and leave worker count to the runtime |
| Regent/Legion | Task privileges and coherence describe the data a task may touch | Treat this as a future distributed-memory/kernel inspiration; do not add privilege syntax until Kero has real partitioned data APIs |

### Hardware rules that follow

1. Host `async` is for suspension; device asynchronous copy is a separate,
   explicitly waited transfer state.
2. The optimizer may choose a schedule. Conventional emitted backend artifacts
   and any future opt-in optimization remarks must preserve enough evidence to
   audit vector width, tiling, placement, fusion, and fallback behavior.
3. Data placement is explicit only when it changes semantics or cost. A global
   portable view remains the default.
4. Tuning is versioned input to a build, not hidden mutable compiler state.
5. Kernel code cannot silently allocate, dynamically dispatch, capture host
   borrows, or use host task groups.

## Sources

- Swift evolution process: https://www.swift.org/swift-evolution/
- Rust RFC process and prior-art requirement: https://rust-lang.github.io/rfcs/ and https://rust-lang.github.io/rfcs/2333-prior-art.html
- Carbon goals, non-goals, evolution, and toolchain posture: https://github.com/carbon-language/carbon-lang
- Cognitive Dimensions applied to language evaluation: https://www.ppig.org/files/2001-PPIG-13th-clarke.pdf and https://www.cl.cam.ac.uk/~afb21/CognitiveDimensions/papers/Green1989.pdf
- Rust coherence and callable distinctions: https://doc.rust-lang.org/reference/items/implementations.html and https://doc.rust-lang.org/stable/core/ops/function/trait.Fn.html
- Swift region isolation: https://github.com/swiftlang/swift-evolution/blob/main/proposals/0414-region-based-isolation.md
- Bend: https://github.com/HigherOrderCO/Bend
- Bend2 status and proof claims: https://x.com/VictorTaelin/status/2082513245856821518 and https://x.com/VictorTaelin/status/2074190998394052926
- Futhark: https://futhark-book.readthedocs.io/en/latest/language.html
- Koka: https://koka-lang.github.io/koka/doc/book.html
- Unison abilities: https://www.unison-lang.org/docs/fundamentals/abilities/
- Odin context system: https://github.com/odin-lang/odin-lang.org/blob/master/content/docs/faq.md
- Austral linear capabilities: https://austral-lang.org/spec/spec.html
- Hylo bindings: https://hylo-lang.org/docs/user/language-tour/bindings/
- Roc platforms: https://www.roc-lang.org/platforms
- Mojo releases: https://mojolang.org/releases/
- Go loop-variable correction and interface nil semantics: https://go.dev/blog/loopvar-preview and https://go.dev/doc/faq
- Rust async pinning and structured cancellation: https://rust-lang.github.io/async-book/part-reference/pinning.html and https://rust-lang.github.io/async-book/part-reference/structured.html
- Zig language reference and async implementation history: https://ziglang.org/documentation/master/ and https://ziglang.org/news/0.11.0-postponed-again/
- Odin context, allocation, and map semantics: https://odin-lang.org/docs/overview/
- Mojo ownership and evolving language surface: https://docs.modular.com/mojo/manual/values/ownership and https://docs.modular.com/mojo/changelog
- JAX sharding and Pallas: https://docs.jax.dev/en/latest/notebooks/shard_map.html and https://docs.jax.dev/en/latest/pallas/quickstart.html
- Triton and Taichi kernel models: https://triton-lang.org/main/programming-guide/chapter-1/introduction.html and https://docs.taichi-lang.org/docs/hello_world
- PTX and CUDA asynchronous copies: https://docs.nvidia.com/cuda/parallel-thread-execution/ and https://docs.nvidia.com/cuda/cuda-programming-guide/03-advanced/advanced-kernel-programming.html
- Halide: https://halide-lang.org/docs/
- Chapel and Regent: https://chapel-lang.org/docs/language/spec/data-parallelism.html and https://regent-lang.org/reference/
