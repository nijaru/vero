# Compiler semantic boundary

This document specifies the Kero-owned information that must survive regardless
of how the opened Mojo compiler is integrated. It is intentionally not a full
Kero IR design. Kero reuses compatible Mojo compiler and MLIR representations
instead of duplicating control-flow, generic, layout, or hardware machinery.

## Pipeline

```text
Source bytes
  -> physical tokens and source spans
  -> layout tokens
  -> lossless syntax tree
  -> lowered Kero AST
  -> modules, scopes, and definitions
  -> Kero types and protocol selections
  -> ownership, initialization, region, and effect facts
  -> canonical elaboration
  -> selected Mojo compiler representation
  -> Mojo/MLIR lowering
```

Each arrow is a pass boundary with explicit inputs, outputs, diagnostics, and
invariants. A pass may be fused for performance after equivalence tests prove
that the inspectable boundary remains available through tooling.

## Stable identities

Compiler-local structures use dense typed IDs rather than object identity or
raw pointers:

| ID | Identifies | Stability |
| :-- | :-- | :-- |
| `SourceId` | one normalized source input | stable within a compilation graph |
| `SyntaxId` | one lossless syntax node | stable while its green subtree is reused |
| `AstId` | one canonical Kero syntax construct | stable for one source revision |
| `ModuleId` | one package-relative module | stable from normalized module path |
| `DefId` | one declaration | stable from package/module identity plus declaration key |
| `ScopeId` | one lexical/name-resolution scope | compilation-local |
| `TypeId` | one interned Kero semantic type | compilation-graph-local |
| `ProtocolImplId` | one selected conformance | stable from defining declarations |
| `PlaceId` | one ownership-analysis place/projection | pass-local but inspectable |
| `RegionId` | one inferred storage/borrow region | pass-local but inspectable |
| `EffectId` | one interned effect summary | compilation-graph-local |
| `OriginId` | one source-to-expansion/lowering chain | stable through backend handoff |

Serialized public artifacts use stable declaration keys rather than ephemeral
dense numbers. Compiler caches include schema, edition, target, toolchain, and
backend-adapter versions in their key.

## Source and origin model

A source span is `(SourceId, start_byte, end_byte)` over normalized UTF-8 source
while retaining a mapping to original line endings. Offsets are half-open and
validated at construction. Line and display-column information is derived,
never stored as competing truth.

Every AST, semantic fact, expansion, and lowering operation carries an
`OriginId`. An origin is a bounded chain containing a primary user span plus
zero or more expansion/call/default/derive/backend frames. Cycles and unbounded
chains are invalid. Diagnostics select the nearest actionable Kero span and use
other frames as related information.

## Lossless syntax boundary

The syntax tree retains every token, comment, whitespace range, missing-token
recovery marker, and parse error. It is immutable and structurally shareable.
The formatter consumes syntax plus comments, not semantic symbols. The Kero AST
then removes trivia and normalizes syntactic alternatives while preserving
origin chains and syntax back-pointers.

Postfix `[...]` remains a neutral bracket-application syntax node until name
and type resolution classifies it as generic arguments or indexing. Recovery
nodes never silently become valid semantic constructs.

## Semantic facts

Kero owns these facts even when their final representation is a Mojo compiler
type, attribute, operation, or MLIR construct.

### Names and APIs

- normalized package, module, import, visibility, and edition identity;
- deterministic scopes, definitions, overload candidates, and selected calls;
- orphan/overlap protocol coherence and selected conformance;
- typed public interface, declared caller obligations, guarantees, normalized
  defaults, non-exhaustive status, and C ABI fingerprint.

### Types and values

- Kero nominal identity and generic arguments;
- primitive, tuple, fixed-array, function, closure, optional/result, owner,
  borrow, dynamic-protocol, raw-pointer, and never types;
- finite-layout requirement and explicit indirection points;
- `Copy`, `TrivialDrop`, custom `Drop`, `Send`, and `Sync` conclusions;
- const value evaluated under declared target semantics.

### Ownership and storage

- place/projection graph and initialization state;
- borrow kind and anchor, exclusivity, and escape relation;
- explicit and implicit moves, including call-boundary `consume` requirements;
- destruction schedule and field initialization/drop order;
- active allocator provenance for owning storage and returned components;
- lexical region containment, promotion, and escape conclusions;
- no-alias/read/write/no-capture facts for safe views and FFI spans.

### Effects and control

- allocation, suspension, host blocking, unsafe containment, caller-unsafe
  requirement, and named capability requirements;
- explicit `Result`/`Optional` propagation and causal exit reason;
- closure call mode, capture mode, and escape/storage classification;
- task domain, cancellation token relation, `Send`/`Sync` transfer, channel
  commit points, and structured teardown ordering;
- strict numerical requirements and explicit relaxed/hardware operations.

## Pass contracts

| Pass | Requires | Produces | Must not do |
| :-- | :-- | :-- | :-- |
| Source ingest | bytes, path identity | normalized source and line map | inspect host locale or environment |
| Lex/layout | normalized source | tokens, `NEWLINE`/`INDENT`/`DEDENT`, lexical diagnostics | resolve names or types |
| Parse | layout tokens | lossless tree and recovery diagnostics | consult a symbol table |
| AST lowering | lossless tree | canonical Kero AST and origins | perform ownership-sensitive moves |
| Module/name | AST, package graph | scopes, definitions, candidates | use file/import order as priority |
| Type/protocol | names, AST | types, selected conformances/calls, const values | infer public boundary types or hidden conversions |
| Ownership/init | typed AST | place graph, moves, borrows, drops | depend on backend scheduling |
| Effects/regions | typed ownership facts | summaries, allocator provenance, region/task constraints | trust unknown foreign behavior |
| Elaboration | all checked facts | canonical inspectable Kero form | erase source origins or cost boundaries |
| Mojo handoff | elaboration and selected integration API | compatible Mojo/compiler facts plus minimal Kero extensions | weaken a Kero guarantee silently |
| Backend verify | lowered program | preservation report and explanations | accept unsupported semantics by approximation |

Each pass is deterministic and total over recovered input: it may emit
diagnostics and poison dependent facts, but it does not crash or read invalid
state. Poison facts retain the originating diagnostic to suppress cascades.

## Diagnostics

A diagnostic record contains:

- stable code and severity;
- primary Kero span and origin;
- ordered related spans with semantic roles;
- structured arguments separate from localized prose;
- zero or more machine-applicable, maybe-applicable, or explanatory fixes;
- parent diagnostic for an intentional cascade;
- pass and invariant that produced it.

The compiler sorts diagnostics according to `docs/conformance.md`. Mojo or MLIR
diagnostics are translated through origin maps; untranslated generated-source
locations are a backend integration failure, not user-facing output.

## Inspectability

The frontend exposes stable debug views, initially as deterministic JSON or
canonical text:

```text
kero check --tokens
kero check --tree
kero check --expand
kero check --facts=types,ownership,effects
kero build --explain-lower
```

These views are test interfaces but not all are permanent public serialization
formats. Each output declares a schema version. Tooling consumes supported
machine APIs rather than scraping human diagnostics.

## Mojo integration choices left open

The opened-compiler gate decides, with probes rather than preference:

- whether Kero uses or bypasses Mojo's parser infrastructure;
- which Kero types map directly to Mojo types;
- whether Kero facts attach as compiler attributes, a small dialect, side
  tables, or a combination;
- whether the boundary is an in-process API, package, plugin, generated source,
  serialized compiler IR, or child process;
- which Mojo runtime and libraries implement optional Kero platform APIs;
- how incremental caches and source origins cross the boundary.

The decision must not change Kero source semantics or the conformance corpus.
If no stable direct API exists, generated Mojo plus machine diagnostics is the
fallback while the same Kero-owned facts remain inspectable.

## Self-hosting constraints

The semantic boundary is expressible using Kero's committed v0 features. The
seed compiler may be written in Mojo, but no pass may require a Mojo-only
language feature without a specified Kero replacement. Self-hosting begins only
after Kero supports the compiler's own source, collections, diagnostics, file
IO, and deterministic build graph.

Stage-2/stage-3 comparison, archived seed inputs, and direct-MLIR independence
follow `docs/conformance.md`. Self-hosting is not complete merely because the
compiler source parses as Kero.
