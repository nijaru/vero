# Conformance corpus

This document defines how Kero turns language claims into executable evidence.
It is normative for fixture organization, diagnostic stability, and acceptance
of compiler changes. The language rules remain in `docs/spec/` and
`docs/grammar.md`; fixtures prove those rules rather than redefining them.

## Corpus layout

The source-only frontend creates this tree as conformance work begins:

```text
tests/conformance/
  manifest.toml
  syntax/
    pass/
    fail/
    format/
    expand/
  semantics/
    pass/
    fail/
    diagnostics/
  ownership/
  effects/
  concurrency/
  ffi/
  lowering/
  compatibility/
  workloads/
```

Each case has one `.kero` input and, where applicable, adjacent expected
artifacts:

| Suffix | Meaning |
| :-- | :-- |
| `.tokens` | layout/token stream with byte spans |
| `.tree` | normalized lossless syntax tree |
| `.fmt.kero` | canonical formatted source |
| `.expand.kero` | source-mapped canonical elaboration |
| `.diag.json` | ordered diagnostics and fix-its |
| `.facts.json` | Kero semantic facts at a named pass boundary |
| `.kir.json` | canonical validated KIR plus profile/source digest envelope |
| `.lower.json` | backend-independent lowering assertions |
| `.run.txt` | deterministic stdout/stderr/exit result |

Generated artifacts are checked in only when humans need to review them. Large
or backend-version-specific dumps are reduced to stable assertions rather than
snapshotted wholesale.

## Manifest

`manifest.toml` contains one record per case:

```toml
[[case]]
id = "G-EXPR-001"
source = "syntax/pass/expression-precedence.kero"
profile = "general-v0"
phase = "parse"
expect = "pass"
artifacts = ["tree", "format"]
rules = ["expression", "additive_expression", "multiplicative_expression"]
```

Required fields are stable case ID, source, language profile, earliest phase
under test, expected outcome, reviewed artifacts, and normative grammar/spec
rules. `profile` is `general-v0` for portable language evidence or
`prototype-superset` for migration/catalog coverage. Optional fields name
target requirements, backend adapters, runtime schedule seeds, related cases,
and a reason for intentional nondeterminism.

Until the manifest migration is complete, a missing `profile` is interpreted as
`prototype-superset`. Such a case may preserve parser and diagnostic coverage,
but it cannot count toward general-program-v0 grammar, semantics, or product
gates. The validator must reject an unknown profile and any general-v0 case that
uses a production marked unavailable by `docs/grammar.md`.

Once the source-only parser migration is complete, every normative general-v0
grammar production must appear in at least one `general-v0` manifest `rules`
entry. During a staged
surface change, `pending_rules` in the manifest is an explicit allowlist for
productions whose fixtures are not yet migrated; the validator rejects any
unlisted gap, unknown rule, duplicate ID, missing artifact, or orphan fixture.
Every semantic-composition row in `docs/design-review.md` maps to at least one
passing and one failing case before that row is promoted to a compiler gate.
The manifest validator publishes separate reachable-production totals per
profile; only `general-v0` coverage counts toward language conformance, and
catalog productions count only toward `prototype-superset` coverage.

Manifest `source` paths are relative to `tests/conformance/`. Checked-in
examples use `../../examples/…`; this keeps the manifest portable when the
corpus is invoked from a package or workspace runner. A failing `.kero` case
has an adjacent `.diag.json` artifact, a formatter case has `.fmt.kero`, and
an expansion case has `.expand.kero`. Byte-level lexical boundaries may use a
`.hex` source fixture; the runner decodes its bytes before lexing. The
source-first validator is available at
`tests/conformance/validate_manifest.py` and has no compiler dependency.

## Stable identifiers

Case IDs use these namespaces:

| Prefix | Domain |
| :-- | :-- |
| `G-` | lexical, layout, grammar, recovery, formatting |
| `N-` | modules, names, visibility, coherence |
| `T-` | types, inference, patterns, generics |
| `O-` | ownership, initialization, borrows, destruction |
| `E-` | errors, effects, allocation, capabilities, regions |
| `C-` | tasks, cancellation, channels, atomics |
| `U-` | unsafe obligations and provenance |
| `F-` | foreign ABI and interoperability |
| `B-` | lowering, target, source-map, bootstrap, compatibility |
| `W-` | representative whole-program workloads |

Diagnostic codes use `Lxxxx` for lexical/layout errors, `Pxxxx` for parsing,
then the corresponding semantic domain letter (`N`, `T`, `O`, `E`, `C`, `U`,
`F`, or `B`) plus four digits. A code denotes one invariant violation, not one
wording template. Message prose may improve compatibly; code, primary-span
selection, related-span roles, and machine-readable fix kind are stable.

## Fixture contract

A failing case declares exactly which diagnostics are required and which
additional diagnostic categories are forbidden. Cascaded errors are permitted
only when their parent diagnostic ID is recorded. Ordering is deterministic by
source file, primary byte offset, diagnostic severity, then diagnostic code.

A passing case must also state what it proves. Compilation success alone is not
evidence for evaluation order, ownership transfer, allocation, or lowering.
Those cases inspect expansion, facts, canonical KIR, runtime traces, or lowering
assertions.

Executable general-v0 cases record one canonical KIR digest computed from the
`kero.kir.v0` envelope and procedure in `docs/compiler-semantics.md`. The interpreter,
test runner, and native adapter must report that exact digest together with
result, diagnostics, exit status, and origins. Independently reparsing source or
constructing a command-specific KIR is a conformance failure even when results
happen to match. A `test` case's body appears as an ordinary zero-argument KIR
function; only discovery/filter/report metadata remains runner-specific.

`W-MLIR-001` through `W-MLIR-019` are the initial scalar, owned-data,
typed-result, and cleanup executable backend cases, and `W-KIR-001` through
`W-KIR-016` cover
the first executable KIR control-flow, call, loop, owned-collection,
typed-failure, and cleanup cases. They run the scalar
arithmetic, precedence, and simple-literal-binding examples
through the pinned direct-MLIR scalar pipeline, including unary integer
negation, division, and remainder, and expect the native CPU results recorded
in the adjacent `.run.txt` artifacts. The cases prove source-located
arithmetic, binding substitution, one simple `var` reassignment, unary
negation, division/remainder, explicit return, a literal binding used in a
branch condition, direct calls, positive-step loops, one bounded legacy owned `List[I32]` literal with explicit
allocation/store/load/drop plus one indexed mutation,
and `Result[I32,I32]`
`?` propagation on both `Ok` and `Err` paths, including one typed direct call,
plus one bounded owned collection with a path-sensitive `drop` in each normal
and error successor. The former `errdefer` fixtures now use an unconditional
`defer rollback()` and prove the cleanup call on both exits; the current
bare-list fixtures remain prototype-superset migration evidence until they
become `List.from([...])` before counting for
general-v0. These cases also prove the tool boundary
and source-level facts sidecars, not full ownership/effect lowering, error
conversion, or target debug metadata.

The negative `examples/scalar_zero_division.kero` fixture is outside the
positive W-MLIR workload range. Release and stage-2 probes require the seed
runtime diagnostic and the direct lowerer rejection for a statically known
zero divisor; the conformance manifest does not treat a backend rejection as a
general source-parser failure.

Formatter cases must satisfy:

1. formatting is idempotent;
2. formatted text reparses without diagnostics;
3. its lossless tree differs only in trivia and normalized literal spelling;
4. comments retain attachment and relative order;
5. formatting never requires name or type resolution.

Expansion cases preserve a source-origin chain for every generated node. A
diagnostic produced after expansion points to Kero source and may display the
expanded form as related information; it never reports generated Mojo as the
primary location.

The source-only frontend may materialize only syntax-determined rewrites (for
example, literal indexing and postfix `?`). Resolution-dependent forms remain
inspectable candidate nodes with their origin kind until name, type, and
ownership facts are available; an expansion view must never guess a move,
allocation, or dispatch target.

## Product-gate evidence

Conformance evidence is grouped by the product gate it supports:

- **Hosted preview:** syntax, seed facts, bounded KIR, interpreter execution,
  and current native adapter evidence.
- **General-program v0:** general semantic checking, ownership/cleanup,
  interpreter/native KIR parity, module graphs, provider-backed synchronous
  stdlib contracts, and real compiler/tooling workloads.
- **Provider-backed beta:** clean-checkout project builds, locked provider and
  toolchain inputs, Kero-facing adapter behavior, reproducible native output,
  and projects that do not require users to write Mojo.
- **Stable core:** frozen source/API contracts, compatibility diagnostics,
  declared CPU-target support, release artifacts, and maintained regression
  workloads.
- **Implementation independence:** stage-2/stage-3 bootstrap, generated-stage
  parity, direct MLIR, and backend replacement evidence. These remain valuable
  but are not prerequisites for the provider-backed stable core.

A claim must name its gate. Passing a direct-MLIR scalar fixture does not prove
stable Kero package support; passing a generated stage-2 probe does not prove
self-hosting; passing a provider-backed release does not prove Mojo-independent
compilation.

## Determinism and schedules

All compiler artifacts are byte-for-byte deterministic for fixed source,
manifest, target, edition, and pinned toolchain inputs. Paths are workspace-
relative and timestamps, addresses, thread IDs, hash seeds, host features, and
environment iteration order cannot enter goldens.

Concurrency cases enumerate or seed adversarial schedules at semantic commit
points. A case passes only when every required schedule preserves ownership,
causal-error precedence, cancellation provenance, and cleanup order. A random
stress run may supplement but never replace the deterministic schedule set.

## Stable-core and provider conformance

Kero semantic cases run before backend selection. The stable user-facing core
requires at least one supported provider/backend path—initially Mojo-backed—
that preserves the Kero contracts below. For general-v0 the shared lowering
suite proves preservation of:

- source-origin chains;
- ownership and destruction order;
- no-alias and access facts for spans, including aggregate view-provenance
  anchors and rejection of multi-anchor returns;
- allocation/effect summaries and `@no_alloc` guarantees;
- strict scalar numerical semantics; and
- Kero-facing provider contracts, including failure translation and initialized
  outputs.

A later-profile suite adds its own task/synchronization, C ABI, hardware, or
kernel proof requirements only when an adapter claims that profile. Those cases
are not stable-core prerequisites.

The supported Mojo/provider adapter must pass the stable-core shared cases for
every profile it claims. A later direct-MLIR adapter should pass the same cases
when it claims the same profile, but its absence does not block general-program
v0 or a provider-backed stable core. A backend-specific extension may add cases
but cannot weaken the common suite.

Safety-profile cases must compare debug, optimized, CPU, and accelerator
variants for identical safe-language meaning. A backend may report a proven
check elimination, but a profile that merely disables a safety check is not a
passing safe Kero build. Hardened instrumentation is additive evidence and
must preserve the same source/ABI contract. Unsafe and foreign cases record
their obligation IDs, wrapper boundary, and source origins so a runtime panic
or sanitizer result cannot be mistaken for a static safety proof.

## Compatibility and bootstrap

Compatibility fixtures compile a producer and consumer under specified
editions/toolchains and compare typed public interfaces, migration diagnostics,
provider/toolchain inputs, and C ABI reports separately. A backend or provider
version may alter lowering or implementation, but cannot alter Kero source
meaning or silently change a Kero-facing contract.

Self-hosting and direct-MLIR fixtures are later implementation-independence
work, not stable-core prerequisites. When enabled, they verify:

1. the archived seed builds the stage-2 Kero compiler;
2. stage 2 builds stage 3;
3. stage-2 and stage-3 observable compiler artifacts satisfy the declared
   reproducibility policy;
4. both compilers pass the same conformance manifest;
5. the direct-MLIR path can build a minimal program without invoking Mojo.

A provider-backed stable release may continue to use Mojo for compilation and
standard-library implementation. Its release evidence instead requires pinned
provider inputs, clean-checkout builds, Kero-facing adapter contract tests,
reproducible artifacts, and real multi-module workloads. The direct-MLIR and
stage-2/stage-3 checks remain valuable independent tracks and must not be
reported as completed merely because a provider-backed release passes.

The seed manifest is `kero.bootstrap.v0`. It must include the source archive
and SHA-256, seed compiler provenance and SHA-256, dependency-lock hash,
pinned toolchain, declared target, and exact commands for the seed, stage 2,
and stage 3. The reproducibility policy is
`semantic-byte-equal+object-metadata-normalized`: semantic compiler artifacts
and normalized object artifacts are byte-identical, while only explicitly
documented object metadata may be normalized. Every stage artifact must report
`host.metadata=none`; ambient host values are a failure, not an ignored field.

The pre-bootstrap port ledger is `kero.selfhost.v0`. It must enumerate Kero
compiler source modules, the source/arena/interning/collections/diagnostics/
process/build-graph stdlib surfaces, and the ordered frontend pass boundaries
through cleanup. Each pass declares fact schemas and must preserve IDs,
diagnostics, and origins. This ledger is checked as coverage evidence; it does
not waive the later requirement to build and compare stage 2 and stage 3.

The committed source-gate command `pixi run selfhost` binds that ledger to the
Kero files under `compiler/` and runs the complete seed semantic scope over
them. It also executes the Kero-authored functions through the seed runtime and
records the `stage` result in `kero.selfhost.execution.v0`. The runtime compiler
entrypoint is available with `kero selfhost --runtime <input.kero>` and the
stage-2 probe compares its `compile_source` facts with the generated artifact
for the addition, subtraction, and multiplication fixtures.
These artifacts prove executable Kero pass semantics and source parity, but
they are not stage-2 or stage-3 bootstrap evidence because the parser, semantic
passes, and runtime host are still Mojo implementations.

The `pixi run stage2-probe` command is the next evidence rung. It generates a
Mojo source file from the stable Kero/host overlap, compiles it, and executes
the Kero-authored `compile_source` driver, which composes normalization,
lexical, layout, origin, diagnostic, declaration, signature, module/import,
definition/name, and local-binding facts
(`normalized=compiler/source.kero`, `source-words=1529`, `source-tokens=2106`,
`source-lines=467`, `source-indent=20`, the `kero.declarations.v0` record,
the `kero.origin.v0` span-validity record, valid and invalid
`kero.diagnostics.v0` records, the `kero.signatures.v0` record, and the
`kero.imports.v0` dependency-path record (including source byte origins and
stable simple-import binding IDs), the
`kero.names.v0` definition record (including source-order IDs, visibility, and
byte origins), the `kero.bindings.v0` local-binding record (including kind,
indentation, and byte origins), the `kero.tokens.v0` record (including word,
string, punctuation, and newline spans), the `kero.source.facts.v0` record,
the `kero.layout.lines.v0` line-transition record (including significant-line
indent, dedent, and EOF-dedent facts), and `stage=45` for the current source).
The `kero.binding-candidates.v0` record preserves six first pattern-name
candidates on the bindings fixture, including destructuring and `async let`,
with enclosing suite scopes and deterministic `scope:name` join keys, without
claiming complete pattern elaboration or semantic scope matching. The import
fixture additionally proves four simple bindings: two module-root bindings and
the `Map`/`MapEntry` names from `from collections.map import Map, Entry as
MapEntry`. The
`kero.parameters.v0` record preserves six flat function-parameter candidates
on the functions fixture, including default and ownership-marked parameters,
with source spans, function names, deterministic function-scope IDs, and
bounded `ownership`, `typed`, and `default` source-marker fields. It does not
claim tuple/struct pattern expansion, capture handling, or parameter
type/ownership semantics. The
`kero.names.matches.v0` record then classifies the fixture's twelve
expression-reference candidates into local, module, import, and unresolved statuses,
retaining each candidate's source origin, root/scope join key, and matched
binding ID where one is available. On the functions fixture it additionally
classifies body references as `parameter` with the candidate ID. This is a
bounded join input, not final name resolution: complete patterns, captures,
shadowing, module-graph lookup, visibility, ownership, types, and diagnostics
remain seed-owned. The import fixture resolves its `MapEntry` candidates to
the stable import-binding ID for `collections.map.Entry`.
The `kero.names.resolution.v0` record joins those twelve matches to the three
top-level definitions and six binding candidates. The fixture resolves five
references to stable binding or definition IDs and retains seven lexical
candidates as `deferred`; the functions fixture separately resolves its
parameter matches to `target-kind=parameter`. This is a bounded semantic join,
not complete module-graph resolution or unresolved-name diagnostics.
The `kero.syntax.expression-resolution.v0` record attaches all twelve fixture
matches to exact atoms and five to containing parser terms. Declaration/header
references retain an explicit `term=-1`; target status and IDs remain unchanged
from the semantic resolution record.
The `kero.syntax.expression-operands.v0` record agrees across the seed runtime
and generated stage-2 executable. On the arithmetic fixture it sees ten
precedence nodes and eight exact operator tokens, attaches six operators with
four left and six right term links, and retains two ambiguous operators plus
two unmatched precedence nodes as explicit non-attachments.
The `kero.syntax.expression-operator-edges.v0` record then agrees across seed
and generated stage 2: arithmetic emits 10 precedence nodes and 14 structural
edges, including four operator-child edges and four atom-child range/member
edges; logical expressions preserve the `> -> && -> || -> ??` child-to-parent
chain; postfix expressions attach the `.`/`?.` chain to receiver/member atoms;
and closure `=>` nodes remain explicit unsupported delimiters.
The `kero.syntax.expression-precedence-tree.v0` record also agrees between the
seed runtime and generated stage-2 executable: arithmetic proves additive and
multiplicative parent attachments plus retained ambiguity, logical expressions
prove coalescing roots and boolean attachments, and postfix expressions prove
contextual ambiguity without guessing. Closure separators remain explicit
delimiter-role nodes.
The `kero.syntax.statements.v0` record also classifies 439 statement starters,
148 suite headers, and 164 expression-shaped lines with indentation and byte
origins. The `kero.syntax.logical.v0` record groups these into 429 logical
statements, including two continued statements and ten continued physical
lines, with deterministic source-order node IDs, first-line indentation,
nearest-suite parent IDs (`parent=-1` for roots), and maximum delimiter depth
one. The
`kero.syntax.tree.v0` record turns these into 429 bounded statement-tree nodes
with 148 suites and 23 attached clauses, retaining enclosing scope and
reporting zero orphan clauses. Tree records also carry conservative expression
root shapes for binding, call, binary, comparison, closure, and header roles;
precedence, name resolution, malformed-input recovery, and the lossless AST
remain seed-owned.
The `kero.syntax.diagnostics.v0` record adds only bounded structural checks for
delimiter balance, missing binding initializers, and missing suite colons;
detailed parser and semantic diagnostics remain seed-owned.
The `kero.syntax.operators.v0` record preserves recognized symbol and lexical
operator occurrences (`as`, `consume`, `is`, and `await`) with byte spans and
delimiter depth. It is a token-fact
boundary: precedence, contextual punctuation classification, and malformed
operator recovery remain seed-owned.
The `kero.syntax.expressions.v0` record associates non-empty logical
statement expressions with source spans, tree IDs, logical line counts, header
roles, and conservative root shapes; precedence and AST construction remain
seed-owned.
The `kero.syntax.expression-operators.v0` record associates lexical operator
candidates inside those spans with expression-local root IDs and delimiter depth; it does
not assign precedence or contextual punctuation roles.
The `kero.syntax.expression-precedence.v0` record classifies those owned
candidates against the frozen precedence ladder with tier, rank,
associativity, and context labels; it preserves ambiguity and does not build
groups or AST nodes.
The `kero.syntax.expression-precedence-tree.v0` record adds a bounded
source-located attachment tree over those candidates. Each node retains its
root, depth, parent operator ID, role, precedence classification, and explicit
ambiguity status; each root reports operator, node, attachment, and ambiguity
counts. It is a parser handoff only: balanced groups, malformed recovery,
name/type resolution, and ownership remain seed-owned.
The `kero.syntax.expression-forest.v0` record composes the root, balanced-group,
precedence-node, and atom-context records with source-preserving spans. Its
edges are limited to balanced-group containment and precedence parentage;
atoms retain root/depth/context but are not assigned speculative owners or
operands. Seed/runtime/stage-2 parity covers arithmetic, logical, closure, and
postfix fixtures, while recovery, lossless token ownership, names/types, and
semantic ownership remain seed-owned.
The `kero.syntax.expression-tokens.v0` record joins source token kinds and
half-open spans to expression roots with deterministic expression-local IDs.
It preserves punctuation, words, strings, and owned newline tokens without
guessing whitespace/comment recovery or AST ownership. Seed/runtime/stage-2
parity covers arithmetic, logical, closure, and postfix fixtures; the record
is a parser input slice, not the lossless tree itself.
The `kero.syntax.expression-groups.v0` record preserves balanced parenthesis,
bracket, and brace groups with root IDs, parent IDs, and delimiter depth;
unmatched/mismatched delimiters remain seed-owned.
The `kero.syntax.expression-nodes.v0` record derives root and group node
envelopes from those facts; it is an AST handoff and does not claim a lossless
AST, precedence tree, recovery nodes, or semantic expression graph.
The `kero.syntax.expression-tree.v0` record joins those envelopes to
precedence nodes and conservative term spans. It retains exact container,
precedence, and term-span edges with deterministic counts; terms remain
lexical parser spans, and recovery, names/types, ownership, and semantic AST
construction remain seed-owned.
The `kero.syntax.expression-atoms.v0` record preserves root-local word and
decimal-leading literal atoms with spans and coarse lexical kinds; name/type
resolution and literal decoding remain seed-owned.
The `kero.syntax.expression-atom-context.v0` record derives conservative
punctuation-adjacency roles and delimiter depth for the same atoms, preserving
source order without resolving names, types, literals, or ownership. Parity
covers arithmetic, logical, closure, and postfix fixtures.
The `kero.syntax.expression-parser-input.v0` record joins expression tokens to
balanced-group metadata, exact-span precedence nodes, and exact-span
atom-context roles using expression-local root IDs. Each token retains its
source origin and receives explicit group/operator/context annotations or
`-1`/`none` when no exact join exists. Seed/runtime/stage-2 parity must cover
arithmetic, logical, closure, postfix, and compiler-source fixtures; malformed
recovery, operand ownership, names/types, and semantic ownership remain
seed-owned.
The `kero.syntax.expression-terms.v0` record partitions those parser tokens
into source-order runs separated by owned operators. It retains first/last
token IDs, spans, root, conservative group agreement, and explicit leading /
trailing operator role/status; conflicting lexical context is `mixed`. A run
is only a parser input span, not an operand, precedence result, recovery node,
or semantic ownership claim. The same fixtures must prove deterministic
seed/runtime/stage-2 output before a later parser port consumes the runs.
The `kero.trivia.v0` source facts preserve whitespace codepoint spans and
comment spans without decoding strings or claiming malformed recovery.
`kero.syntax.expression-trivia.v0` joins only complete trivia spans contained
by expression roots and retains kind, origin, and root ID. Trivia outside a
root remains source-level lossless input; no AST or semantic owner is inferred.
The compiler, arithmetic, logical, closure, postfix, and comment fixtures must
retain deterministic seed/runtime/stage-2 parity for the source-trivia
schemas.
The same fixtures must also preserve the merged
`kero.syntax.expression-items.v0` source order, token IDs, trivia markers, and
half-open origins. The merged stream is not allowed to infer AST ownership or
recovery behavior.
Logical, declaration, binding, control-flow, multiline, and comment fixtures
must also retain deterministic seed/runtime/stage-2 parity for
`kero.syntax.logical-items.v0`, including source-token ordinals, trivia
markers, logical IDs, and half-open origins. Neither item stream may infer AST
ownership or malformed recovery.
The `kero.syntax.expression-references.v0` record preserves unresolved word
candidates inside expression roots with source spans, root IDs, and enclosing
syntax-tree suite scopes, excluding keywords and literals. It does not claim
scope lookup, binding ownership, duplicate checking, captures, or
unresolved-name diagnostics.
declaration record preserves the names and byte origins of the 19 top-level
functions. The Kero-authored `kero.syntax.facts.v0` record classifies
top-level declarations, preserves their names and byte origins, and retains
the delimiter-balance result. The probe also runs that record over
`compiler/source_model.kero`, proving that the Kero pass distinguishes its two
struct declarations from its four functions. The generated executable accepts
one source path and the probe exercises compiler, example, and import-fixture
inputs,
proving that the pass body consumes external source input as well as the
embedded fixture.
The lexical/layout facts and canonical serialization consume real compiler
source. It proves generated-source execution, not general Kero pass semantics
or stage-2/stage-3 reproducibility; those remain separate gates.
The probe's `kero.stage2.probe.v0` manifest separately proves that generated
source and seed facts are byte-reproducible from the ten committed compiler
inputs; it does not compare a self-hosted stage 2 with stage 3. Default
runtime/generated parity covers the supported source and fixture subset. The
large `compiler/syntax.kero` attempt is deferred because the restricted seed
runtime can reach B8114 call-depth exhaustion; run
`KERO_FULL_SOURCE_PARITY=1 pixi run stage2-probe` to exercise that explicit
bootstrap gate.

`pixi run stage2-mlir-suite` exercises the Kero-authored scalar lowering from
the generated stage-2 executable, then uses the same direct MLIR optimizer,
translator, and linker boundary as the Mojo-hosted scalar suite. It verifies
the same 42/38/42/7/42/1/6 results, including unary integer negation and
division/remainder, and source locations, but remains a hosted-stage parity gate
rather than Mojo-independent
self-hosting evidence.

The direct-MLIR fixture set begins with the scalar subset: integer literals,
simple literal `let`/`var` bindings, unary `-`, and `+`/`-`/`*` expressions with ordinary precedence and parentheses,
source-located textual MLIR, and an explicit optimizer / translation / linker
command plan. A valid run must be complete, return the fixture's expected
result, and prove that no Mojo compiler command was invoked. Generating a plan
without the tools installed is not counted as a CPU execution result.

## Updating evidence

Golden updates are never blind bulk rewrites. A change must name the language
rule or diagnostic contract that changed, show the reviewed before/after
artifact, and update compatibility/migration evidence when public meaning
changes. Formatter-only changes cannot update semantic facts; backend-only
changes cannot update Kero diagnostics.

Before a feature becomes stable, it needs:

- at least one representative positive case;
- one boundary or negative case;
- one stable diagnostic when rejection is possible;
- one expansion case for surface sugar;
- one lowering assertion when cost, layout, aliasing, or hardware behavior is
  part of the contract;
- a whole-program workload when interactions cannot be proved locally.
