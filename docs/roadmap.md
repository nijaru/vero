# Roadmap

Kero is developing a coherent safe core before broader language experiments;
the design remains under active review until the load-bearing tradeoffs below
are pressure-tested. It uses a complexity budget, not a feature-count budget:
high-leverage surface features remain when they have a canonical expansion and
reduce recurring boilerplate.
A feature is committed only when it has a grammar rule, static contract,
lowering story, diagnostic plan, and executable examples. See the
[feature scorecard](design-review.md#complexity-discipline).

## General-program v0 contract (provisional)

This is the first usable language milestone, not the complete eventual Kero
language. The current `0.0.1` developer preview is not this release and does
not establish a v0 compatibility contract. The provisional milestone targets
single-threaded programs on macOS arm64 with a pinned,
non-self-hosted seed compiler. The semantic convergence boundary is the
Kero-owned typed control-flow representation defined in
[compiler-semantics.md](compiler-semantics.md#general-program-v0-kir).

### Surface

- colon + indentation blocks; braces for data; no brace blocks or `end`
- expression-oriented blocks and functions; `return` is early exit
- `let` / `var` / `const` / immutable `static`, functions, calls, structs,
  enums, tuples, exhaustive `match`, and ordinary loops
- monomorphized generic functions/structs and a small static protocol set;
  dynamic `dyn` values, associated types, specialization, and HKTs are later
- `T?`, `T!E`, explicit success construction, `?`, and no user-defined operators
- one statement per line, canonical formatter, stable diagnostics, and explicit
  named-argument order
- non-capturing `fn` pointers and inferred captured closures where the KIR
  ownership contract is executable
- every `[a, b]` literal is fixed `[T; N]`; growable storage uses
  `List.from(array)` or `List[T].new()`

### Ownership and memory

- affine ownership: shared borrow by default, explicit `mut` and `owned`
- conditional `Copy` for `Result`/`Optional` when all components are copyable
- no user-visible lifetimes; constrained borrowed-return anchors and explicit
  diagnostics for ambiguous or escaping borrows
- `String` / `Str` / `Rune` / `Byte`, `Span[T]`, `List[T]`, `Box[T]`, maps,
  sets, and fixed arrays
- one runtime-backed allocation policy; allocation, borrow, move, copy, and
  drop facts are explicit in KIR
- explicit owning constructors, allocation summaries, and verified `@no_alloc`;
  no source allocator replacement or lexical allocation regions
- explicit unsafe and foreign-contract boundaries, without making public FFI a
  v0 prerequisite

### Errors, APIs, and modules

- typed `Result`/`Optional`; `?` with same-error or explicit `From` conversion
- `Drop` and unconditional `defer`, lowered to one explicit normal-exit cleanup
  schedule
- ordinary typed parameters for filesystem, console, clocks, logging, test
  doubles, and authority; no implicit capability lookup or generalized effect
  calculus
- directory-based modules, imports, public/module-private visibility, acyclic
  package graphs, deterministic builds, and compatibility-checked APIs
- static protocol dispatch only in v0; public `dyn`, C/Mojo FFI, and package
  registries remain later gates

### Single-threaded runtime boundary

- synchronous execution, explicit `main`, console/filesystem/path operations,
  process execution through an explicit provider boundary, and typed failures
- no `async`, tasks, channels, atomics, `Send`/`Sync`, networking/TLS, GPU, or
  cross-target contract is required for this milestone
- structured concurrency remains a planned later language/platform layer; its
  current design and fixtures do not block general-program v0

### Stdlib and tooling

- prelude types and `Result`/`Optional`
- strings/bytes, collections, sorting/searching, paths, synchronous filesystem
  and console APIs with explicit dependencies, diagnostics, and test support
- `check`, `build`, `run`, `test`, `fmt`, module/package validation, and
  machine-readable diagnostics; deterministic compiler/KIR/backend artifacts
  remain internal conformance evidence unless a standard public emission
  workflow is later justified
- dogfood the Kero compiler, formatter, diagnostics, source indexer, and
  conformance runner; do not use random showcase applications as a proxy for
  language validation

The first implementation may remain Mojo-native and use pinned providers. A
future generated/self-hosted frontend and direct MLIR backend must still
produce and consume the same KIR. The broader concurrency, FFI, hardware, and
self-hosting contracts below remain eventual-language work, not v0 blockers.

## Implementation environment

The host baseline is the pinned `mojo==1.0.0` release wheel; provider and
bootstrap inputs lock to declared versions in `kero.toml`, `mojoproject.toml`,
and `pixi.lock`.

Modular opened the Mojo compiler (KGEN) source on 2026-08-18 in
`modular/modular` under Apache 2.0 with LLVM exceptions. The bounded
integration audit (2026-08-20) found no versioned compiler tree (the
`mojo/v1.0.0` tag ships no compiler source; KGEN exists only on `main`, a
read-only mirror with no stability policy and internal-only library
visibility), so the stage 3 native path stays on the direct-MLIR lowering
with KIR canonical. KGEN serves as a design reference, a parity-debug
tooling lane at a pinned commit, and a future lowering option if a versioned
tree, embedding contract, or visibility change lands. Watch items: new
`mojo/v*` tags containing `KGEN/`, a published embedding or plugin contract,
and `//KGEN/...` visibility changes.

### Target set decision

The single declared CPU target for general-program v0 is pinned in
`kero.toml` (`[build].target`) and is a build input, never an ambient host
fact (`docs/backend.md`, "Build target contract"). Backend targets beyond it
follow two settled positions:

- **No JavaScript codegen emitter.** Kero's fixed-width trapping numerics,
affine ownership with deterministic destruction, and visible-cost model have
no faithful JS mapping; a JS backend would either emulate or silently break
the core bargain per target (see the Gleam dual-target footnoting costs).
- **WebAssembly is the first expansion target**, reached through the existing
KIR → MLIR → LLVM pipeline (`wasm32` triple plus ABI/runtime shims), added
only after the native direct-MLIR path passes its parity gates. Web
use-cases such as a docs playground run the WASM artifact; JavaScript is an
embedding host, never a codegen destination.

## Product strategy and stable-release boundary

Kero's goal is a complete, stable, user-facing language that participates in
the Mojo ecosystem without being defined by Mojo. The useful relationship
analogy is closer to Gleam and the BEAM/Elixir ecosystem than to a compiler
wrapper: Kero owns its source language and user-facing contracts, while Mojo
and its libraries provide a substantial host and implementation ecosystem.
This is only an ecosystem analogy. Mojo is not assumed to provide BEAM/OTP's
application runtime, scheduler, supervision model, or deployment ecosystem.

For users, standalone means that ordinary projects use the Kero command,
modules, standard-library APIs, diagnostics, and package contracts without
requiring Mojo source knowledge. Internally, the compiler, runtime, and
standard library may use Mojo, C, MLIR/LLVM, and platform libraries behind
explicit, versioned Kero adapters.

Kero owns source meaning, ownership, failure, effects, allocation contracts,
diagnostics, KIR, and compatibility. Providers supply implementations. Direct
Mojo interop is explicit and should not leak provider semantics into portable
Kero APIs. An adapter must preserve ownership, borrowing, allocation, failure,
blocking/suspension, destruction, transfer, and layout contracts before a
provider facility becomes ordinary Kero library surface.

### Product gates

| Gate | User-visible outcome | Mojo allowed? | Required evidence |
|---|---|:---:|---|
| Hosted preview | Kero-owned source facts and a bounded KIR execute through the seed and native adapter | Yes | Source, KIR, interpreter, native, and diagnostic tests |
| General-program v0 | Real single-threaded CPU programs compile through modules, ownership, typed errors, and the Kero stdlib kernel | Yes | General parser/type/ownership gates, KIR parity, provider contracts, and whole-program workloads |
| Provider-backed beta | Users build ordinary Kero projects with Kero APIs and do not need to write Mojo | Yes | Clean-checkout builds, locked providers, real programs, stable diagnostics, and package workflow |
| Stable core | A narrow CPU-oriented Kero language/toolchain has frozen source and API contracts | Yes | Compatibility, reproducibility, target/provider support, release, and regression gates |
| Platform expansion | Async, networking, richer FFI, WASM as the first non-native target via the existing MLIR→LLVM pipeline, and hardware providers are useful additions | Yes | Feature-specific workload, ownership/effect, portability, and backend evidence |
| Implementation independence | Self-hosting and/or direct MLIR reduce implementation dependence on Mojo | Optional | Seed/stage reproducibility and shared backend conformance |

The first stable product is deliberately narrow but complete within its
boundary. It includes functions, structs, enums, patterns, generics, static
protocols, strings, bytes, collections, typed errors, ownership, deterministic
cleanup, multi-file modules, local/path dependencies,
deterministic builds, tests, formatting, source-mapped diagnostics, and
provider-backed paths, files, processes, console, and related CPU facilities.
It initially targets one declared CPU platform and may remain Mojo-hosted.

Stable core does not require self-hosting, a Mojo-independent compiler, a
package registry, async networking, GPU language features, broad cross-target
support, or a stable native ABI. Those are later platform or implementation-
independence milestones. Stable means the declared language, provider
contracts, diagnostics, KIR, backend behavior, and real-program corpus are
coherent and maintained; it does not mean the eventual Kero design is finished.

The critical path is therefore:

```text
hosted core
  -> general-program v0
  -> provider-backed beta
  -> stable CPU core
  -> platform/ecosystem expansion and optional implementation independence
```

## General-program v0 validation gates

The v0 gate is a vertical language/tooling corpus, not a collection of
invented application ideas. Each workload must pass through source checking,
KIR validation, interpreter execution, and the native adapter when the target
contract supports it.

1. Compiler source indexing and diagnostics: parse real compiler modules,
   preserve origins, render stable diagnostics, and reject malformed input
   without fabricating semantic facts.
2. Formatter: format a source module, preserve meaning, reach a fixed point,
   and expose a deterministic diff.
3. Collections and algorithms: implement sorting/searching and one mutable
   parser or index over owned values and borrowed views, with no hidden clone or
   allocation in canonical KIR and emitted backend evidence.
4. Typed failure: implement an operation returning `Result` or `Optional`, use
   `?`, exercise explicit discard, and verify cleanup on every normal error
   return.
5. Module graph: compile multiple directory modules with imports, private
   helpers, public definitions, duplicate detection, and deterministic path
   resolution.
6. Runtime/native parity: compare interpreter and native KIR results,
   diagnostics, exit status, source origins, and canonical KIR digest.
7. Dependency/provider boundary: compile console/filesystem operations through
   explicit typed dependencies and Kero-facing provider contracts; `@no_alloc`
   and unsupported provider obligations must fail with actionable diagnostics.
8. Kero dogfood: at least one compiler/tooling component must be authored in
   Kero and execute through the same KIR path used by ordinary programs.

The v0 review passes only when these workloads are executable with predictable
diagnostics and the implementation does not bypass KIR. A missing KIR digest,
source-scanning backend, hidden ownership operation, or unbounded runtime
fallback is a failure, not a deferred warning.

### Implementation preparation sequence

Language alignment precedes new execution features:

1. [done 2026-08-20] add explicit `[package].profile = "general-v0"` to projects and `profile`
   to conformance cases; classify current fixtures as general-v0 or
   prototype-superset;
2. [partial 2026-08-20: profile gate, fixed arrays, owning stored fields,
   unconditional defer done; explicit dependency parameters remain] reject
   unavailable productions—including associated-type branches—before
   name/type checking and migrate source
   to fixed array literals, `List.from`, owning stored fields, explicit
   dependency parameters, and unconditional cleanup;
3. lower every test body to an ordinary zero-argument KIR function and keep
   only discovery/filter/reporting in the runner;
4. make checking emit one canonical validated `kero.kir.v0` artifact with
   source/profile digests;
5. make run, test, interpreter, and native compilation consume that exact
   artifact; delete source-reparse and source-shape dispatch paths; and
6. require interpreter/native results, diagnostics, origins, exit status, and
   KIR digest parity before widening the semantic core.

Each step needs positive, negative, migration, and diagnostic fixtures. The
prototype catalog and the manifest's per-profile coverage totals are
implementation inventory, not general-v0 conformance.

## Later-profile validation gates

1. A normative grammar and desugaring tests for every committed syntax form.
2. Compile/pass-fail examples for moves, borrowed returns, regions, callbacks,
   error conversions, task captures, cancellation, and channels.
3. Golden diagnostics for each safety boundary.
4. Lowering tests proving that `@no_alloc`, no-alias spans, and source locations
   survive backend translation.
5. Compile/pass-fail tests for `await TaskGroup.join`, `async let` awaits,
   pattern ownership, float comparison laws, and map iteration. Cleanup tests
   use `Drop` and unconditional `defer`; `errdefer` remains migration-only.
6. ABI tests for C imports and exports, plus allocation-failure and
   Unicode-scalar/grapheme behavior tests, including `@align`, `@c_layout`, and
   packed-record rejection, UTF-8 slice-boundary checks, and unsafe reconstruction.
7. Executor-portability tests proving `TaskGroup.spawn` requires `Send`/`Sync`
   while executor-local `async let` does not, plus address-stable started task
   frames, async-callable-only `spawn`, and cancellation-provenance arbitration.
8. Callable-effect tests proving ordinary generic callbacks reject `async`,
   `blocking`, and named-capability requirements, while structured child starts
   propagate a blocking child requirement to the enclosing callable.
9. Channel tests for bounded/rendezvous backpressure, cancellation commit
   points, explicit sender cloning, last-sender/receiver shutdown, draining, and
   ownership return on failed or cancelled sends, plus `try_spawn`/`try_new`
   allocation-failure ownership.
10. FFI lowering tests for shared versus mutable spans and no-capture promises;
   fresh loop-binding capture tests; non-null `dyn` representation tests; and
   parse/typecheck tests for every checked-in example, with source versus C-ABI
   compatibility reports kept distinct.
11. Explicit-success tests rejecting an unwrapped `T` at a `T!E` boundary,
    fallible/async test-header elaboration, and callable zero/one/many-argument
    adapters, plus observable left-to-right evaluation-order goldens; await
    propagation must bind outside the awaited operand.
12. Consuming-pattern guard tests proving moves occur only after guard success,
    plus destructive `if let` failure and or-pattern ownership diagnostics.
13. Exit-order tests proving structured async epilogues finish before
    synchronous cleanup and region release, including capability `Send`/`Sync`
    checks, returned active-allocator provenance, and allocation instrumentation
    for inline tasks versus task groups.
14. Definite-initialization, `MaybeUninit`, FFI out-pointer, field drop-order,
    nominal `@derive[Copy]`, authority-token non-copyability, and
    `Copy`-versus-custom-`Drop` and direct-recursive-layout compile/pass-fail tests.
15. Unsafe-operation and unsafe-protocol-conformance tests proving ordinary
    borrow/move/init checks remain active, with obligation diagnostics for
    provenance, retention, and safe wrapper boundaries.
16. Call-boundary transfer tests requiring `consume` for named affine owned
    arguments while accepting temporaries and structurally visible moves.
17. Grammar and semantic tests for `let-else`, `async let`, `async with`,
    `nosuspend`, `blocking`, explicit capture modes, final-call capability
    overrides, conditional `Copy` for `Result`/`Optional`, the closed `as`
    cast relation, statement-only assignment, `Box.value` access, and general-v0
    rejection of `borrow`, `mut`, and redundant `owned` on both struct fields
    and enum payloads.
18. ABI-qualified `extern "C" fn(...)` callback fixtures proving C-layout
    restrictions, unsafe invocation, and effect propagation.
19. Edition-selection, mixed-edition dependency, and automated migration tests
    proving a toolchain/backend update cannot silently change source meaning.
20. Iterator and channel composition fixtures proving compiler-known borrowed
    views, the value-level v0 user `Iterator` contract, callback-style
    zero-copy combinators, MPSC shutdown/commit behavior, and explicit rejection
    of unscoped `select`/MPMC assumptions.
21. Kero-authored syntax facts classify top-level function and record-like
    declarations, preserve names and byte origins, and agree between the seed
    runtime and generated stage-2 artifact on a struct-bearing source module.
22. Kero-authored module/import facts classify top-level `import` and `from`
    dependency paths with byte origins, and agree between the seed runtime and
    generated stage-2 artifact on the three-import conformance fixture.
23. Kero-authored definition/name facts assign source-order IDs, visibility,
    and byte origins to top-level declarations, and agree between the seed
    runtime and generated stage-2 artifact on compiler and import fixtures.
24. Kero-authored local-binding facts classify `let`, `var`, `const`, `static`,
    and `async let` statements with indentation and byte origins, and agree
    between the seed runtime and generated stage-2 artifact on the bindings
    fixture.
25. Kero-authored binding-candidate facts preserve one first identifier-like
    pattern candidate per binding with kind, source origin, enclosing suite
    scope, and a deterministic `scope:name` join key, including destructuring
    and `async let`, with seed/runtime/stage-2 parity. Complete pattern
    elaboration, scope matching, ownership, and type inference remain
    seed-owned.
26. Kero-authored lexical token facts classify the stable word, string,
    punctuation, and newline overlap with byte spans, and agree between the
    seed runtime and generated stage-2 artifact on compiler and conformance
    inputs. Malformed-token diagnostics and complete parser authority remain
    seed-owned until the Kero lexer/parser boundary is executable.
27. Kero-authored line-layout facts classify significant-line indentation
    transitions and EOF dedent with byte spans, and agree between the seed
    runtime and generated stage-2 artifact. Delimiter-aware continuation,
    mixed-indentation diagnostics, and authoritative virtual layout tokens
    remain seed-owned until the complete Kero layout port is executable.
27. Kero-authored statement facts classify declaration, binding, control-flow,
    and expression-shaped line starters, recognize optional loop labels, mark
    suite headers, and preserve indentation and byte origins with
    seed/runtime/stage-2 parity. Expression parsing, recovery, clause
    attachment, and the lossless AST remain seed-owned until their Kero ports
    are executable.
28. Kero-authored logical syntax facts group delimiter-continued physical lines
    into source-located records with deterministic source-order IDs, first-line
    kind, indentation, nearest-suite parent ID, suite marker, line count, and
    delimiter depth, with seed/runtime/stage-2 parity. The bounded ancestry
    stack is a parser input boundary, not a lossless AST. Full layout recovery,
    malformed-input synchronization, expression parsing, and the lossless AST
    remain seed-owned.
29. Kero-authored syntax-tree facts turn logical statements into a bounded
    source-ordered statement tree with suite parents and compatible
    `else`/`elif`/`nobreak`/`catch` clause parents, retaining enclosing scope,
    source spans, and zero-orphan validation with seed/runtime/stage-2 parity.
    Expression parsing, malformed-input recovery, and the lossless AST remain
    seed-owned until their Kero ports are executable.
30. Kero-authored tree records annotate conservative expression-root shapes
    and header roles with source spans and seed/runtime/stage-2 parity across
    arithmetic, logical, closure, branch, and layout fixtures. Precedence,
    name resolution, malformed-input recovery, and lossless expression nodes
    remain seed-owned until the Kero expression parser is executable.
31. Kero-authored operator facts preserve recognized symbol compounds and
    lexical `as`/`consume`/`is`/`await` occurrences with source spans and delimiter depth,
    with seed/runtime/stage-2 parity across arithmetic, logical, closure,
    comment, literal, and compiler-source fixtures. Precedence, contextual
    punctuation roles, and malformed operator recovery remain seed-owned.
32. Kero-authored expression-root facts associate non-empty logical statements
    with source spans, tree IDs, logical line counts, header roles, and
    conservative root shapes, with seed/runtime/stage-2 parity across
    arithmetic, logical, branch, closure, and multiline layout fixtures.
    Precedence, name resolution, semantic typing, and lossless AST construction
    remain seed-owned.
33. Kero-authored root-local operator facts associate lexical candidates with
    expression tree IDs while retaining source spans and delimiter depth, with
    seed/runtime/stage-2 parity across arithmetic, logical, branch, closure,
    and multiline layout fixtures. Precedence, contextual punctuation roles,
    and AST ownership remain seed-owned.
34. Kero-authored precedence-candidate facts classify root-owned operators
    against the frozen v0 ladder with tier, rank, associativity, and explicit
    ambiguity/context labels, with seed/runtime/stage-2 parity across
    arithmetic, logical, postfix, and closure fixtures. Delimiter grouping,
    precedence parsing, and AST construction remain seed-owned.
35. Kero-authored expression-group facts preserve balanced parenthesis,
    bracket, and brace spans with root IDs, parent IDs, and delimiter depth,
    with seed/runtime/stage-2 parity across postfix, closure, and multiline
    layout fixtures. Malformed recovery, precedence trees, and AST construction
    remain seed-owned.
36. Kero-authored expression-node envelopes derive root and balanced-group
    records into a stable source-preserving node inventory with seed/runtime/
    stage-2 parity on postfix and group fixtures. Lossless token ownership,
    precedence trees, recovery nodes, and semantic expression graphs remain
    seed-owned.
37. Kero-authored expression-atom facts preserve root-local words and
    decimal-leading literals with spans, root IDs, and coarse lexical kinds,
    with seed/runtime/stage-2 parity across arithmetic, logical, closure, and
    postfix fixtures. Name/type resolution, literal decoding, and semantic
    ownership remain seed-owned.
38. Kero-authored expression-atom-context facts derive conservative lexical
    roles and delimiter depth from root-local atoms, with seed/runtime/stage-2
    parity across arithmetic, logical, closure, and postfix fixtures. They are
    parser inputs only; name/reference resolution, type inference, literal
    decoding, and semantic ownership remain seed-owned.
39. Kero-authored expression-reference facts preserve unresolved word
    candidates inside expression roots with spans, root IDs, and enclosing
    syntax-tree suite scopes, excluding keywords and literals, with
    seed/runtime/stage-2 parity across arithmetic, logical, closure, and
    postfix fixtures. Scope lookup, binding ownership, duplicate checking,
    captures, and unresolved-name diagnostics remain seed-owned.
40. Kero-authored name-match facts join expression-reference candidates to
    bounded local/outer binding and top-level declaration candidates, classify
    `local`, `outer`, `module`, `import`, and `unresolved` statuses, and retain source
    origins, scope keys, and binding IDs with seed/runtime/stage-2 parity on the
    bindings and imports fixtures. Complete pattern elaboration, module-graph
    lookup, visibility, parameters, shadowing, captures, ownership, type
    inference, and diagnostics remain seed-owned.
41. Kero-authored precedence-tree facts attach frozen precedence candidates into
    bounded, source-located operator trees with root/depth/parent relations,
    explicit delimiter boundaries, and retained contextual ambiguity, with
    seed/runtime/stage-2 parity across arithmetic, logical, closure, postfix,
    and compiler-source fixtures. This is a parser handoff only; lossless
    recovery, name/type resolution, ownership, and semantic AST construction
    remain seed-owned.
42. Kero-authored expression-forest facts compose expression roots, balanced
    groups, precedence nodes, and atom-context records into one bounded parser
    input with source-preserving spans. Emit only group-containment and
    precedence-parent edges; preserve atom root/depth/context without guessing
    operand ownership. Require seed/runtime/stage-2 parity across arithmetic,
    logical, closure, postfix, and compiler-source fixtures. Lossless token
    ownership, malformed recovery, names/types, and semantic ownership remain
    seed-owned.
43. Kero-authored expression-token facts join source token kinds and
    half-open spans to expression roots in deterministic source order, retaining
    punctuation, words, strings, and owned newlines for the lossless parser
    handoff. Require seed/runtime/stage-2 parity across arithmetic, logical,
    closure, postfix, and compiler-source fixtures. Exact spelling,
    whitespace/comment recovery, malformed-token handling, and AST ownership
    remain seed-owned.
44. Preserve one safe-memory-safety contract across debug, release, CPU, and
    accelerator profiles: backend checks may be removed only by proof, and an
    optional hardened profile may add instrumentation without changing source
    or ABI semantics. Carry explicit unsafe/raw/foreign obligations through
    lowering and diagnostics.
45. Preserve deterministic compiler facts for conformance and debugging without
    committing to an agent-specific public command. Use stable diagnostics,
    machine-readable messages, LSP, and conventional emitted artifacts first;
    admit another inspection surface only when a demonstrated workflow cannot
    be served by those standards. Do not add dynamic `any`, reflection, or
    implicit async semantics to the language.
46. Compose a lossless-parser input from source-order expression tokens using
    exact expression-root/span joins to balanced groups, precedence nodes, and
    atom context. Require explicit absence values and seed/runtime/stage-2
    parity before the parser port claims operand ownership or recovery.
47. Partition the parser-token stream into conservative source-order term runs
    separated by owned operator tokens. Preserve first/last token IDs, spans,
    root/group agreement, leading/trailing operator role/status, and explicit
    mixed lexical context. Require seed/runtime/stage-2 parity while keeping
    operand ownership, precedence, recovery, names/types, and semantic
    ownership seed-owned.
48. Preserve source trivia as a separate lossless-parser input: whitespace
    codepoint spans and comment spans remain source-located, while an exact
    root-span join exposes only trivia fully contained by expression roots.
    Require parity across compiler, arithmetic, logical, closure, postfix, and
    comment fixtures without assigning trivia to AST or semantic ownership.
49. Merge owned expression tokens and expression trivia into one deterministic
    source-order lossless-parser item stream. Retain token IDs, mark trivia as
    unowned (`token=-1`), and require seed/runtime/stage-2 parity without
    inferring AST ownership or malformed-input recovery.
50. Extend the lossless item stream across non-overlapping logical statements
    so declarations, bindings, control flow, and multiline syntax have the
    same source-order token/trivia input. Use deterministic source-token
    ordinals and explicit trivia markers; keep AST and recovery ownership
    parser-owned.
51. Attach bounded name-resolution targets to exact expression atoms and their
    containing parser terms where one exists, preserving source status, target
    IDs, explicit `term=-1` absence, and seed/runtime/stage-2 parity. Keep
    operand ownership, precedence meaning, recovery, typing, and ownership
    outside this parser/semantic handoff.
52. Attach source-order lexical terms to recognized expression operators,
    preserving precedence parent IDs, operator roles, classified versus
    ambiguous status, and explicit left/right absence. Require arithmetic
    seed/runtime/stage-2 parity while keeping nested operator semantics,
    recovery, typing, and ownership outside the leaf operand handoff.
53. Attach immediate nested operator children from corrected precedence parent
    chains, with lexical term/atom fallbacks for absent children and explicit
    ambiguity or unsupported delimiter status. Require arithmetic, logical,
    postfix, closure, and compiler-source seed/runtime/stage-2 parity while
    keeping typed AST construction, recovery, name/type checking, and ownership
    outside the structural parser handoff.
54. Preserve one flat identifier candidate per function parameter with source
    spans, function names, function-scope IDs, and bounded source-marker
    metadata for ownership spelling, type separators, and default initializers.
    Require seed/runtime/stage-2 parity on default and ownership-marked
    parameter fixtures, and let bounded name matching/resolution classify and
    resolve parameter references. Keep tuple/struct pattern expansion, generic
    parameters, captures, shadowing, types, ownership, and final
    unresolved-name diagnostics outside this handoff.
55. Extend the Kero import fact boundary with stable binding IDs for simple
    module-root imports and `from … import … [as …]` aliases. Classify and join
    those aliases in bounded name matching/resolution, and require
    seed/runtime/stage-2 parity on the imports fixture. Keep module-graph
    loading, visibility, duplicate checking, and imported-definition lookup
    seed-owned.
56. Extend the direct MLIR CPU slice with simple literal `let`/`var` bindings
    before one final integer expression, and carry the same behavior through
    the Mojo seed, Kero-authored scalar lowering, generated stage-2 probe,
    native execution, and conformance fixtures. Keep typed or computed
    bindings, general mutation, unary `+`/non-integer expressions, ownership,
    effects, and general native lowering outside this unstable preview gate.
57. Make the source-only formatter part of the executable preview workflow:
    `kero fmt <file>` prints canonical source and `--out` writes it, with a
    fixed-point formatter corpus and an explicit one-file/source-only limit.
    Keep package-wide formatting, semantic formatting, and formatter-aware
    migrations outside this unstable command gate.
58. Extend the direct MLIR CPU scalar slice with unary integer negation for
    literals and simple literal bindings, and require seed/runtime/generated
    parity, native execution, and conformance coverage. Keep unary `+`, typed
    or computed bindings or assignments, compound assignment, non-integer expressions, ownership,
    effects, and general native lowering outside this unstable preview gate.
59. Extend the direct MLIR CPU scalar slice with integer division and
    remainder, carrying the operators through the seed runtime, Kero-authored
    lowering, generated stage-2, native execution, and conformance. Keep
    zero-divisor behavior in the direct backend, typed/computed bindings,
    non-integer expressions, ownership, effects, and general native lowering
    outside this unstable preview gate.
60. Reject statically known zero divisors during direct MLIR scalar lowering
    and preserve the same rejection in the Kero-authored stage-2 pass. Keep
    runtime diagnostics, unknown divisor evaluation, and broader checked
    arithmetic semantics outside this narrow preview boundary.
61. Carry one explicit `return` of the supported integer scalar expression
    through the seed runtime, Mojo-hosted and Kero-authored scalar lowering,
    generated stage 2, native execution, and conformance. Keep general
    control-flow lowering, multiple returns, typed/computed return values,
    ownership, effects, and broader native lowering outside this preview gate.
62. Widen the Kero-owned KIR and native MLIR adapter with a three-block
    `if integer > integer` workload, including true/false interpreter/native
    parity, canonical block/branch validation, source origins, and direct CPU
    execution. Keep locals, calls, loops, computed conditions, ownership,
    cleanup, and typed failure outside this first control-flow slice.
63. Carry one direct integer `let`/`var` binding into the KIR branch condition,
    preserving source-to-value resolution and interpreter/native parity for the
    bound workload. Keep computed bindings, shadowing, mutation in KIR, calls,
    loops, ownership, cleanup, and typed failure outside this local value
    slice.
64. Carry arithmetic expressions in earlier integer `let`/`var` bindings into
    one ordered KIR operation stream, and require seed/interpreter/native MLIR
    parity for the computed-local workload. Keep typed values, general
    assignment, computed branch conditions, calls, loops, ownership, cleanup,
    typed failure, and generated-stage KIR parity outside this slice.
65. Carry one bounded direct integer call through a typed KIR function table,
    seed execution, native MLIR lowering, CPU execution, and conformance. The
    slice permits one `I32` parameter, one direct integer argument, and one
    `I32` result; keep general calls, overloads, closures, loops, ownership,
    cleanup, typed failure, and generated-stage KIR parity outside this gate.
66. Carry one positive-step `while` over non-negative integer literals through
    a loop-carried KIR block argument, explicit backedge, seed execution, native
    MLIR lowering, CPU execution, and conformance. Keep nested loops, computed
    conditions, general mutation, ownership, cleanup, typed failure, and
    generated-stage KIR parity outside this gate.
67. Carry an index and accumulator through two loop-carried KIR block
    arguments, explicit multi-value backedges, seed/interpreter/native MLIR
    parity, CPU execution, and conformance. Keep nested loops, computed
    conditions, arbitrary mutation, ownership, cleanup, typed failure, and
    generated-stage KIR parity outside this gate.
68. Migrate the bounded legacy owned `List[I32]` literal to
    `List.from([…])`, then carry one explicit indexed mutation through KIR
    allocation, stores, indexed loads, and drop, with
    seed/interpreter/native MLIR parity, static memref lowering, CPU execution,
    and conformance. Keep general collections, broader mutation, implicit
    cleanup, collection control flow, error conversion, and generated-stage
    KIR parity outside this gate.
69. Carry one bounded `Result[I32,I32]` propagation workload through explicit
    KIR result-tag/payload operations and a three-block `?` branch, covering
    both `Ok` and `Err` normal returns in the interpreter and native MLIR,
    including one typed direct call. Keep error conversion, `Optional`, cleanup
    plans, must-use diagnostics, calls returning general results, and
    generated-stage KIR parity outside this gate.
70. Carry one bounded owned collection through a three-block `Result` branch,
    with explicit KIR `drop` operations in both normal and error successors.
    Validate the exactly-once path invariant, execute both outcomes in the
    interpreter, lower both deallocations through native MLIR, and cover the
    source/runtime/native/conformance gates. Keep nested cleanup, arbitrary CFG
    ownership joins, and generated-stage KIR parity outside this gate.
71. Done: the prototype cleanup fixture migrated from `errdefer rollback()` to
    an unconditional `defer`, and the resulting normal-exit schedule runs
    through the cleanup analyzer, explicit KIR
    `drop`/`cleanup` operations, seed execution, native action markers, and both
    `Ok`/`Err` workloads. Arbitrary cleanup calls, nested scopes, and
    generated-stage KIR parity remain outside this bounded gate.

The source-only parser still classifies a prototype-superset catalog for
recovery, and the general-v0 profile gate now rejects `region`,
`async let`/`async with`, `blocking`/`nosuspend`, capability overrides, and
ABI-qualified callback pointers with `P1012` before semantic analysis.
Catalog coverage is migration inventory only. Parser acceptance is never
language conformance.

## Active design work and deferred features

The following are not accidental omissions. They are active design work or
explicitly deferred domains, and no permanent language freeze should be
claimed until the active design work has a result:

- local borrow/access model and multi-source borrowed views: implement the
  normative last-use, call-reborrow, field/tuple disjointness, checked dynamic
  splitting, closure storage, and lexical-owner bounds first; then compare
  callback-style zero-copy, compiler-known cursors, and a general hidden-
  provenance relation using zip/map/filter/collect, mutable disjoint views,
  early exit, and error propagation. No lifetime syntax is in v0; adding it
  requires the corpus and ratchet in `docs/design-review.md`;
- later concurrency dependency capture and async storage: ordinary dependency
  values follow the same capture and transfer rules as any typed value;
  heterogeneous stored async handlers remain deferred until task ownership,
  cancellation, `Send`, and teardown are fully specified;
- Copy/consume and operator cost: prove conditional Copy semantics for owned
  uses and `?`, and provide explicit consuming/in-place arithmetic APIs (with
  names tested at the library boundary) rather than ownership-overloaded
  operators;
- allocation visibility: verify that compiler interface metadata, diagnostics,
  and emitted KIR/backend artifacts expose allocation clearly enough for code
  review; do not add source allocator selection or make a bespoke public
  inspection command a prerequisite;
- backend safety preservation: exercise initialization, aliasing, provenance,
  atomics, traps, and unwind boundaries through Mojo, direct MLIR, C ABI, and
  the future kernel domain.

The remaining items are deferred until real programs demand them:

- user-defined borrowed-field types and more general borrow-return relations
- effect-polymorphic generic callbacks and package-private visibility
  (`pub(package)`) until their API and compatibility contracts are explicit
- list/slice rest patterns beyond fixed tuple/struct/enum destructuring
- runtime type identity and downcasting from `dyn`
- structured `t"..."` templates pending ownership, storage, and typed-consumer contracts
- bitwise and shift operators (`& | ^ ~ << >>`) pending checked-shift laws,
  protocol mappings, and backend parity fixtures
- static byte-string literals (`b"..."`) pending static-storage, escape, and
  `Span[Byte]` provenance contracts
- transfer/disconnection analysis beyond `Send`/`Sync`
- actors, supervision, detached/distributed tasks, and automatic parallelism
- algebraic effect handlers, macros, richer comptime, HKTs, and variadics
- purity/totality annotations, implicit laziness, general borrowed-yielding
  iterators, channel `select`, MPMC endpoints, and blocking offload pools
- explicit `Simd[T, N]`, deterministic `parallel.map`/`reduce`/`scan`, and GPU kernels
- typed GPU execution granularity, device address spaces, and tensor layouts
- refinement types and verification-oriented extensions

The bar for a deferred feature is strict: it must reduce a demonstrated v0
pain without weakening source readability, local reasoning, compiler
diagnostics, or backend portability.
