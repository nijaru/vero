# Backend, Interop, and Roadmap

## Backend and interop stance

The language may target a Mojo/MLIR-style backend, but the backend strategy should remain separate from the language identity. Kero's product relationship to Mojo is closer to an independent language participating in a host ecosystem than to a syntax wrapper: Kero owns source meaning and user-facing contracts, while Mojo and its libraries can provide implementation and platform leverage.

## Hosted-platform product strategy

Kero's product goal is a complete, stable, user-facing language that can
participate in a broader Mojo ecosystem without making Mojo knowledge a
requirement for ordinary Kero programs. This is similar to how an independent
language can use an established host ecosystem while preserving its own source
semantics and APIs; it is not a claim that Mojo currently supplies a complete
application platform comparable to BEAM/OTP.

Kero is therefore standalone at the language and toolchain boundary, while its
early implementation may be hosted on Mojo and backed by Mojo, C, MLIR/LLVM,
and platform libraries. A Kero user should normally see Kero modules,
contracts, diagnostics, and package commands. Direct Mojo use belongs behind
an explicit interop/provider boundary. The boundary is:

```text
Kero-owned API and semantic contract
        -> versioned Kero adapter/provider
        -> Mojo, C, MLIR/LLVM, or platform implementation
```

Reuse of an implementation does not automatically reuse its semantics. An
adapter must define ownership, copying, borrowing, allocation, failure,
blocking/suspension, destruction, thread transfer, and layout behavior before a
provider type becomes part of a Kero-facing API. Provider implementation can
change without changing Kero source meaning when the adapter contract remains
compatible.

The first stable product is intentionally narrower than the eventual language:
a CPU-oriented Kero core for ordinary command-line, parser, data-processing,
compiler/tooling, and systems programs. It does not require self-hosting,
Mojo-independent compilation, a package registry, async networking, GPU
language features, or a stable native ABI. Those are later platform or
independence milestones.

This document covers:

- frontend/runtime boundaries
- lowering strategy
- early interop priorities
- implementation phases
- open questions and next actions

## Initial architecture

- **First implementation:** A source-only Mojo-native Kero frontend can begin
  against pinned Mojo language facilities. Its compiler-private integration
  with the opened Mojo compiler and MLIR pipeline is a separate gate. There is
  no disposable Rust frontend by default.
- **Kero-owned layer:** Layout parsing, Kero types, ownership, local borrows,
  allocation/unsafe/provider effects, diagnostics, source compatibility, and
  the general-program-v0 KIR.
- **Delegated layer:** Reuse Mojo elaboration and compiler IR where contracts
  align, then reuse MLIR/LLVM layout, specialization, optimization, target, GPU,
  object, linker, and debug infrastructure.
- **Provider-backed product path:** Ordinary Kero projects eventually build
  through Kero APIs without requiring users to write Mojo; the compiler and
  standard library may remain Mojo-backed behind versioned adapters.
- **Independence path:** The frontend may later self-host in Kero. A direct
  MLIR adapter can make Mojo optional for ordinary builds without forcing Kero
  to replace MLIR, LLVM, platform linkers, or useful Mojo libraries.

Kero owns the facts that define its language and the target-independent KIR
that connects elaboration to interpretation and native lowering. KIR is not a
second target optimizer or SSA stack: MLIR/LLVM remains responsible for target
layout, specialization, optimization, scheduling, and hardware lowering.

### Mojo status

Mojo 1.0.0 is stable as of August 11, 2026. The release begins a stability
policy for a deliberately small subset of the standard library and includes
stronger origin, pointer, import, and explicit-declaration rules. That
strengthens Mojo as Kero's first high-performance backend and interop target,
but it does not make Mojo the definition of Kero semantics. Mojo 1.0 is scoped
primarily around CPU/GPU compute; capabilities such as a robust async model,
dynamic traits, ADTs/pattern matching, and private members remain later
roadmap work. Kero therefore still owns its frontend, ownership, failure, effect, visibility,
and any later-profile concurrency/allocation contracts.

Kero pins a tested Mojo compiler/runtime version in its build manifest and
treats source, package, and lowering mappings as versioned adapter code. Do not
put temporary Mojo syntax or current device lists in the Kero language
specification. Re-check the official release notes, roadmap, and changelog when
updating the adapter. The current provider pin is `mojo==1.0.0`; see
`ai/research/mojo.md` and the [Mojo 1.0.0 release notes](https://mojolang.org/releases/v1.0.0/).

## Compiler architecture and bootstrap

Kero is initially a language layer over Mojo/MLIR:

```text
Kero source
    -> Kero syntax and semantic elaboration
       - layout and lossless source tree
       - Kero types and protocol coherence
       - ownership, local borrows, effects, and diagnostics
    -> typed Kero KIR (`kero.kir.v0`)
       - seed interpreter and `explain-lower`
       - native MLIR adapter
    -> Mojo and MLIR optimization/lowering
    -> CPU, GPU, accelerator, object, and debug outputs
```

The Kero boundary is the semantic facts plus KIR, not a duplicate target
optimizer. Kero defines stable source IDs, syntax nodes, symbols, types,
ownership/effect facts, diagnostics, and the small typed control-flow operation
set required for one interpreter/native semantic contract. Checking emits one
canonical validated artifact; run, test, interpreter, and native compilation
must consume that exact artifact and report its digest. No executable adapter
may reparse source or dispatch on source shape. It reuses Mojo and
MLIR control-flow, generic, layout, and hardware representations only after
KIR validation. The detailed pass boundary is specified in
[Compiler semantic boundary](compiler-semantics.md).

Compiler data uses indexed arenas, explicit tags, stable IDs, deterministic
serialization, and pass invariants. No public Kero artifact exposes a
compiler-private Mojo object. This permits individual passes to move across an
API or process boundary without changing language meaning, while avoiding a
premature large Kero IR that merely recreates Mojo.

### Verified Mojo-hosted seed frontend

The repository now has a source-driven Mojo-hosted seed compiler. It uses only
the pinned Mojo language/runtime and Kero-owned modules; it does not call
compiler-private Mojo or MLIR APIs. The executable accepts the first CLI slice:

```text
kero check path/to/module.kero
kero check --message-format=json path/to/module.kero
kero run path/to/module.kero
kero build --out=.kero-build/module.seed.json path/to/module.kero
kero build --backend=mlir --out=.kero-build/module.mlir path/to/module.kero
```

The `kero.seed.v0` artifact is deterministic and records the declared manifest,
graph cache key, ordered modules, frontend scope, semantic summaries, and
diagnostics. It is deliberately not the final `kero.facts.v0` envelope: source
digests and lowering output are still open gates. The CLI does return nonzero
status for invalid commands or frontend
diagnostics; that status is not evidence of native object generation. This
distinction keeps the working Mojo host useful without implying that the
frontend is already a complete compiler.
`kero run` now checks its source set and executes a zero-argument `main` through
the seed runtime subset, returning the runtime result and diagnostics. It is a
real host execution path for the supported subset, not native CPU execution.
The current runtime and test runner still re-enter source-specific logic, so
this path must be replaced by consumption of the frontend-produced KIR before
it can claim general-v0 conformance;
direct MLIR execution remains the explicit `tools/direct_mlir.sh` workflow.
For an end-to-end parity check, `tools/preview.sh verify SOURCE [OUTPUT]`
derives the expected process exit status from `kero run` and checks the same
source through direct MLIR. The wrapper is a workflow adapter, not a claim that
the Mojo host can execute child processes in-process.

### Verified direct-MLIR scalar and control-flow slice

The repository now pins conda-forge MLIR/LLVM/Clang 22.1.8 and exercises a
Mojo-hosted frontend to direct textual MLIR, then `mlir-opt`, MLIR-to-LLVM
translation, Clang linking, and CPU execution:

```text
pixi run direct-mlir-suite
```

The workloads are intentionally small (`40 + 2`, `40 - 2`, `6 * 7`,
`1 + 2 * 3`, literal bindings for `40 + 2`, a computed `40 + 2` binding,
`-1 + 2`, `40 / 2 % 7`, one literal `var` rebinding, `return 42`, true/false
integer branches, one literal binding used in a branch condition,
`increment(41)`, and a loop from `0` to `42`) but real: they produce native CPU
executables and verify exit statuses 42, 38, 42, 7, 42, 42, 1, 6, 42, 42,
42, 38, 38, 42, and 42. The scalar
lowering applies ordinary precedence (`*` before `+`/`-`), accepts parenthesized
integer expressions, substitutes simple literal `let`/`var` bindings, applies
one literal assignment to a prior `var`, and accepts one explicit `return`;
unary `-`, integer division, and integer remainder are supported for the
scalar subset. The tool
protocol records the exact executable paths and source, rejects Mojo compiler
tools, and retains the pre-translation MLIR plus `kero.seed.v0` facts sidecars.
This proves source-located direct-MLIR scalar and first-control-flow slices,
not full Kero backend coverage; typed bindings or assignments beyond the
existing literal `var` case, `let` rebinding, compound assignment, unary `+`, zero
divisors that are not proven statically, non-integer values, ownership,
effects, and target debug metadata still need
preservation tests beyond these workloads.

### Integration gate after compiler opening

Before production compiler-integration code:

1. inventory stable parser, elaborator, diagnostic, package, compiler-IR, MLIR,
   embedding, and output APIs;
2. lower one source-mapped Kero semantic operation through generated Mojo and
   every supported direct interface;
3. measure diagnostic fidelity, incremental behavior, compile time, target
   coverage, distribution, and version pinning;
4. choose the narrowest boundary independently for parsing, semantics,
   lowering, and library interop.

Generated Mojo is the fallback, not the assumed permanent architecture. Direct
integration is accepted only when it preserves Kero facts and source locations
without binding language evolution to unstable Mojo internals.

The source-only frontend is intentionally allowed before this gate. It may
compile Kero-owned source, syntax, arenas, diagnostics, and semantic facts with
the pinned Mojo language/runtime, but it must not depend on guessed parser,
elaborator, package, or compiler-IR APIs.

### Verified Kero-authored source gate

The first compiler source boundary is now committed in `compiler/` and checked
through the seed:

```text
pixi run selfhost
```

This compiles `compiler/source.kero`, `compiler/source_model.kero`,
`compiler/diagnostics.kero`, `compiler/imports.kero`, `compiler/names.kero`,
`compiler/bindings.kero`, `compiler/scalar.kero`,
`compiler/syntax.kero`, `compiler/passes.kero`, and `compiler/driver.kero` with the complete seed
semantic scope, verifies that
the declared `kero.selfhost.v0` pass ledger names real source modules, and
emits a `kero.selfhost.check.v0` artifact plus seed-facts sidecar. It is
deliberately a pre-stage-2 source gate. The seed now executes the committed
Kero functions through an executable runtime subset (indentation blocks,
branching, `for`/`while` loops, `break`/`continue`, calls, string methods,
legacy prototype string-valued list literals, list indexing, append/pop
mutation, and the
operators used by the compiler sources), recording `result=26` for `stage` in a
`kero.selfhost.execution.v0` section. The same runtime can execute
`compile_source` directly:

```text
kero selfhost --runtime examples/scalar_add.kero
```

The canonical compiler payloads from the runtime and generated stage-2
compiler are compared byte-for-byte for the supported scalar, compiler-source,
and conformance fixtures by `pixi run stage2-probe`; only the generated
driver's `stage` line and final `print` separator are removed. The large
`compiler/syntax.kero` parity attempt is an explicit deferred gate rather than
part of the default v0 workflow: set `KERO_FULL_SOURCE_PARITY=1` to run it.
The current restricted seed runtime can reach B8114 call-depth exhaustion on
that input. This is executable Kero-authored pass semantics, but it is still
seed-hosted: parsing, semantic validation, and the runtime implementation
remain Mojo code, so it is not yet stage-2/stage-3 self-hosting evidence.

### Verified seed-built stage-2 overlap probe

The first executable generated stage-2 probe is now available:

```text
pixi run stage2-probe
```

The seed reads the ten committed Kero compiler modules, translates only the
stable overlap (`fn`/visibility to `def`, compiler-local imports, and `Str` to
`String`), writes
`.kero-build/kero-stage2.mojo`, and compiles/runs that generated Mojo program.
The probe executes the Kero-authored normalization, lexical, and layout fact
bodies plus the driver, printing `normalized=compiler/source.kero`,
`source-words=1529`, `source-tokens=2106`, `source-lines=467`,
`source-indent=20`, the Kero-owned `kero.declarations.v0` record with 19
function declarations and byte origins, the `kero.origin.v0` span-validity
record, the `kero.diagnostics.v0` valid and invalid origin records, the
`kero.signatures.v0` record with parameter/effect markers, and the
`kero.source.facts.v0` record
(`words=1529`, `tokens=2106`, `lines=467`, `indent-max=20`) for the current
committed source. The Kero-authored `kero.tokens.v0` record adds source-located
`word`, `string`, `punct`, and `newline` spans with deterministic counts
(`tokens=2572`, `words=1041`, `strings=140`, `punctuation=925`,
`newlines=466`). The Kero-authored `kero.layout.lines.v0` record adds
significant-line indentation transitions and EOF dedent facts
(`significant=439`, `indents=150`, `dedents=138`). It deliberately does not
replace the seed's delimiter-aware layout lexer. The Kero-authored
`kero.syntax.facts.v0` record confirms 19 top-level declarations (all
functions), their byte origins, and balanced delimiters. The
`kero.syntax.statements.v0` record then classifies 439 line-level statement
starters, 148 suite headers, and 164 expression-shaped lines while preserving
indentation and byte spans. It is a parser input boundary, not a lossless AST:
recovery, expression parsing, and semantic legality remain seed-owned. The
`kero.syntax.logical.v0` record then groups those physical lines into 429
logical statements, including two delimiter-continued statements spanning ten
extra physical lines at a maximum delimiter depth of one. It preserves the
logical record's deterministic source-order node ID, first-line kind, full
byte span, and first-line indentation. Each record also names the nearest
enclosing suite's node ID (`parent=-1` for a root statement). The ancestry
stack is intentionally bounded and indentation-based; malformed delimiter
recovery, mixed-indentation diagnostics, and authoritative layout tokens
remain seed-owned. The
same pass is exercised over `compiler/source_model.kero`,
where it reports two `struct` and four `function` declarations. The source
text is embedded deterministically in the
generated driver, so the lexical/layout facts and their serialization are
computed over real compiler input. The generated executable defaults to that
embedded fixture but accepts one source path argument; the probe verifies both
the default, `compiler/source_model.kero`, and `examples/scalar_add.kero` input
paths. This is stronger than a
source ledger but intentionally remains a probe: the generated file is not a
general Kero compiler, the seed still owns parsing and semantic passes, and no
stage-2/stage-3 bootstrap claim is made.

The `kero.syntax.tree.v0` pass turns the same logical sequence into a bounded
statement tree: nested suite bodies point to their introducing suite, and
portable `else`/`elif` plus prototype-catalog `nobreak`/`catch` clauses point to
compatible preceding control statements while retaining the enclosing scope. The default compiler source
reports 429 tree statements, 148 suites, and 23 attached clauses with zero
orphan clauses. This is still not expression parsing, malformed-input recovery,
or the lossless AST; those remain seed-owned until their Kero implementations
are executable. Each tree record also carries a conservative expression-root
shape (`literal`, `binding`, `call`, `binary`, `comparison`, `conditional`,
`closure`, `range`, `cast`, `consume`, and related header roles). These labels
give later ownership/type passes a stable handoff without pretending to parse
precedence or resolve names.

The generated driver now calls the Kero-authored `compile_source` entrypoint,
which imports and composes the source, origin, diagnostic, declaration,
signature, parameter, module/import, top-level declaration/syntax, and lexical,
layout, and operator fact modules. The module/import pass emits `kero.imports.v0`
dependency-path records with source byte origins and stable binding IDs for
simple module imports and `from … import … [as …]` aliases; it is intentionally
a fact boundary while the seed continues to own complete module-graph
resolution. The stage-2 script
checks the three-import conformance fixture and compares its seed-runtime and
generated-artifact facts. The name pass emits `kero.names.v0` definition
records with source-order IDs, visibility, and byte origins; it consumes the
syntax recognizer but does not yet perform duplicate checking or reference
resolution. The binding pass emits `kero.bindings.v0` records for binding kind,
indentation, and byte origin; its companion `kero.binding-candidates.v0` pass
preserves one first pattern-name candidate per binding with the same source
origin, enclosing suite scope, and deterministic `scope:name` join key.
Complex pattern elaboration, type inference, ownership checking, and semantic
matching remain seed-owned. The `kero.parameters.v0` pass adds one flat,
source-located candidate per function parameter with a function-scope ID. It
also preserves bounded source markers for ownership spelling, type-separator
presence, and default initializers; it does not expand patterns or infer
parameter types or ownership. The companion
`kero.names.matches.v0` pass classifies reference candidates as local, outer,
parameter, module, import, or unresolved against those bounded facts; it does
not perform final lookup, shadowing, capture, module-graph, visibility,
ownership, or type checking.
The generated driver now also emits the `kero.names.resolution.v0` bounded
join: exact local/outer matches point to binding IDs, parameter matches point
to parameter IDs, unique module matches point to definition IDs, simple import
matches point to import-binding IDs, and unresolved or inconsistent candidates
retain deferred or ambiguous status for later semantic passes. The token pass emits `kero.tokens.v0`
records with source byte spans for the stable word/string/punctuation/newline
overlap; malformed-token diagnostics remain seed-owned. The stage-2 script
verifies the binding fixture and compares its generated and runtime facts. The
`kero.syntax.expression-resolution.v0` record then attaches those target facts
to exact expression atoms and containing term runs, with `term=-1` when the
parser has no enclosing term. It remains a source-located handoff; it does not
claim typed operands, recovery ownership, or backend-ready expression IR. The
`kero.syntax.expression-operands.v0` record then attaches adjacent lexical term
spans to recognized operator tokens, preserving precedence parent IDs and
explicit ambiguous/unattached slots. It is the first leaf-level operand edge,
not a typed AST or backend-ready expression IR; mixed precedence, recovery,
literal semantics, and ownership remain open. The
`kero.syntax.expression-operator-edges.v0` record then preserves the nested
operator chain from corrected precedence parentage. It attaches direct operator
children where available, falls back to lexical term/atom leaves, and keeps
ambiguous operators and closure delimiters explicit without edges. This is a
structural parser handoff, not typed lowering or backend IR; call meaning,
literal decoding, recovery, and ownership remain later passes. The
layout pass emits `kero.layout.lines.v0` line-transition records; delimiter
continuation, mixed-indentation diagnostics, and authoritative virtual layout
tokens remain seed-owned until the complete Kero layout port is executable.
The statement pass emits `kero.syntax.statements.v0` starter records for
declarations, bindings, control-flow starters, and expression-shaped lines;
keyword matching is boundary-aware and recognizes optional loop labels. It
does not resolve clauses, parse expressions, recover malformed input, or
construct the eventual lossless tree.
The logical pass emits `kero.syntax.logical.v0` records that join physical lines
while delimiters remain open and retain continuation spans. Records carry
deterministic IDs, indentation, and nearest-suite parent IDs so later passes can
attach work to a stable shallow tree without inventing an AST. The pass does
not claim the seed's full newline/indentation recovery or lossless AST
construction.
The tree pass then records clause ownership and nested-suite parent links over
that logical sequence; it validates zero orphan clauses but deliberately leaves
expression parsing, precedence, recovery, and lossless token ownership to the
seed. Its expression-shape annotation is intentionally conservative and
source-preserving.
The companion `kero.syntax.diagnostics.v0` pass emits only three bounded,
source-preserving structural diagnostics: unbalanced delimiters (`P1001`), a
binding without an initializer (`P1002`), and a suite header without its colon
(`P1003`). Detailed parser diagnostics, malformed-token recovery, and semantic
diagnostics remain seed-owned.
The `kero.syntax.operators.v0` pass adds source-preserving operator-token
records with half-open byte spans and delimiter depth. It recognizes the
committed symbol compounds (`=>`, comparisons, logical/coalescing operators,
ranges, postfix/error forms, and assignment compounds) plus the lexical words
`as`, `consume`, `is`, and `await`; it deliberately does not decide precedence,
legality, or whether a punctuation token is an operator in context.
The companion `kero.syntax.expressions.v0` pass associates each non-empty
logical statement expression with a source span, a role (`binding`, `condition`,
`iterable`, `scrutinee`, `resource`, `value`, or `statement`), and the existing
conservative root shape. Multiline spans retain their logical line count; the
pass does not parse precedence, bind names, or construct the lossless AST.
The `kero.syntax.expression-operators.v0` pass then associates each lexical
operator candidate that falls inside a root span with that root's expression-local ID and
delimiter depth. It remains a source-range ownership record, not precedence or
contextual operator classification.
The `kero.syntax.expression-precedence.v0` pass classifies those owned
candidates against the frozen precedence ladder (postfix, unary, cast,
multiplicative, additive, range, comparison, boolean, and coalescing tiers).
Unary/binary `-`, postfix/contextual `?`, and cast/binder `as` retain explicit
ambiguity labels; no grouping tree or AST is constructed.
Each line embeds its root-local operator fact so the classification remains
origin-bearing rather than becoming a detached operator summary.
The `kero.syntax.expression-precedence-tree.v0` pass then attaches those
classified candidates with a bounded precedence stack. Its operator records
retain source spans, root/depth, parent IDs, role, and ambiguity status; root
records expose operator/node/attachment/ambiguity counts. It does not recover
malformed syntax, consume balanced groups as AST nodes, resolve names, infer
types, or model ownership. The seed/runtime and generated stage-2 outputs are
required to agree on this handoff before a lossless parser port consumes it.
The `kero.syntax.expression-forest.v0` pass then composes the root, balanced
group, precedence-node, and atom-context records into one parser input. It
retains source spans and emits only balanced-group containment and precedence
parent edges; atom depth/context remains an unowned lexical hint. This is a
join boundary for the eventual lossless parser, not operand ownership,
recovery, name/type resolution, or semantic ownership.
The `kero.syntax.expression-tokens.v0` pass joins source token kinds and
half-open spans to expression roots in source order, preserving punctuation,
words, strings, and owned newlines for the next lossless-parser step. Exact
spelling remains source-span data; malformed-token recovery and AST ownership
remain outside this pass.
The `kero.syntax.expression-token-groups.v0` pass then assigns each token the
innermost balanced group containing its complete span, or `group=-1` when it is
outside a balanced group. It retains token kind, root, and source origin and
does not infer recovery, operand ownership, or semantic AST nodes. Its group
roots use expression-local IDs, keeping provenance joinable with the expression
root facts rather than the logical-statement sequence.
The `kero.syntax.expression-parser-input.v0` pass composes those token/group
records with exact root-and-span joins to precedence nodes and atom-context
records. Each source-order `parser-token` retains group parent/depth and
operator parent/role/status annotations, with explicit `-1`/`none` values when
there is no exact join. It is the input contract for the eventual lossless
expression parser, not operand ownership, recovery, name/type resolution, or
semantic ownership.
The `kero.syntax.expression-terms.v0` pass then partitions each root's
parser-token stream into conservative token runs separated by owned operator
tokens. Runs retain first/last token IDs, spans, root, explicit leading and
trailing operator metadata, and a uniform-or-`mixed` lexical context hint. A
run is not declared to be an operand or AST node; precedence, recovery,
names/types, and ownership remain later contracts.
The `kero.trivia.v0` source facts preserve whitespace and comment spans, and
`kero.syntax.expression-trivia.v0` joins only complete spans contained by an
expression root. These records supply lossless-parser input without changing
token ownership or assigning trivia to AST/semantic nodes; malformed strings
and comment recovery remain seed-owned.
`kero.syntax.expression-items.v0` merges the owned token and expression-trivia
records in source order, retaining token IDs and using `token=-1` for trivia.
It is still a parser handoff stream, not an AST, recovery result, or backend
semantic input.
`kero.syntax.logical-items.v0` performs the corresponding merge over
non-overlapping logical-statement spans, including declarations and control
flow. It retains a deterministic source-token ordinal and uses `token=-1` for
trivia without assigning AST or recovery ownership.
The `kero.syntax.expression-groups.v0` pass records balanced parenthesis,
bracket, and brace spans with root IDs, parent group IDs, and delimiter depth.
Unmatched or mismatched delimiters are omitted and remain seed-owned
diagnostics.
The `kero.syntax.expression-nodes.v0` pass derives a source-preserving node
inventory from root and balanced-group facts. Root and group records retain
their embedded spans and parentage; this is an AST handoff, not a lossless AST,
precedence tree, recovery tree, or semantic expression graph.
The `kero.syntax.expression-tree.v0` pass then joins those envelopes to the
precedence-node and conservative term facts. Its exact container,
precedence, and term-span edges make one deterministic parser/AST handoff;
terms remain lexical spans and do not become operands. Recovery,
name/type resolution, ownership, and semantic AST construction remain outside
this boundary.
The `kero.syntax.expression-atoms.v0` pass preserves root-local word and
decimal-leading literal atoms with half-open spans and root IDs. It skips
strings, comments, and punctuation; atom kinds are lexical (`word`, `literal`,
or `keyword`) and do not resolve names or types.
The `kero.syntax.expression-atom-context.v0` pass derives conservative lexical
roles (`primary`, `operand`, `argument`, `callee`, `member`, `literal`, or
`keyword`) plus delimiter depth from those root-local atoms. These roles are
parser inputs only: they do not resolve names, infer types, decode literals, or
claim semantic ownership.
The `kero.syntax.expression-references.v0` pass preserves unresolved word
candidates inside expression roots with source spans, root IDs, and the
enclosing syntax-tree suite scope. Keywords and literals are excluded, while
scope lookup, binding-pattern ownership, duplicate checking, and reference
resolution remain seed-owned.
Compiler-local Kero imports are removed only at the generated Mojo boundary;
the seed still validates their module and visibility relationships.

The probe also regenerates the stage-2 source and seed-facts sidecar into a
fresh temporary directory and requires byte equality before building the
executable. It writes `.kero-build/kero-stage2.manifest` with schema
`kero.stage2.probe.v0`, canonical compiler-source inputs, generated-source and
facts hashes, the executable hash, and `reproducible=true`. This is a stage-2
reproducibility gate, not stage-2/stage-3 equivalence evidence.

The `pixi run stage2-mlir-suite` gate invokes the same generated executable in
`--emit-mlir` mode. The Kero-authored scalar lowering emits source-located
MLIR for the committed addition, subtraction, multiplication, mixed-
precedence, and simple-binding fixtures; `mlir-opt`, `mlir-translate`, and
Clang then produce and run CPU executables with results 42, 38, 42, 7, and 42.
This proves Kero-authored
lowering output, while the stage-2 executable itself remains Mojo-hosted until
frontend self-hosting.

### Bootstrap and independence

Implementation independence is incremental and is not the same as product
readiness:

1. **Hosted core:** the first Kero compiler is written in Mojo, uses stable
   Mojo language/runtime facilities, and lowers through Mojo or direct MLIR
   adapters. Kero owns the source semantics and KIR.
2. **User-facing standalone language:** ordinary Kero projects build through
   `kero` and Kero-facing standard-library/provider APIs. Users do not need to
   write Mojo. The compiler may still be Mojo-hosted and the standard library
   may still be provider-backed.
3. **Self-hosted frontend:** Kero compiler source is rewritten in Kero. The
   archived Mojo-built compiler is the bootstrap seed; stage 2 and stage 3
   compiler outputs must be reproducible under the declared policy.
4. **Direct MLIR backend:** Kero emits standard/custom MLIR through a stable C
   API, supported library boundary, or deterministic external tool protocol.
5. **Stdlib kernel in Kero:** the standard-library kernel (collections,
   text, `Result`/`Optional` composition) is authored in Kero over the small
   compiler-known intrinsic floor and provider adapters, following the
   Gleam-model evidence: every mature language moves its stdlib into itself;
   only the intrinsic floor stays implementation-level.
6. **Bootstrap decision point:** the Mojo seed and the Kero-authored mirror
   are staged replacement tracks, not a permanent duality. When mirror parity
   holds (byte-reproducible stage-2 output and workload-corpus KIR/parity
   evidence), either retire the Mojo source paths or adopt the explicit
   single-implementation position; both outcomes are legitimate, drifting
   between them is not.
   Ordinary Kero builds may then no longer require the Mojo compiler.
5. **Optional Mojo backend:** Mojo remains available for superior accelerator
   support, MAX integration, packages, kernels, and hardware facilities not yet
   matched by direct lowering.

Self-hosting and backend independence are separate gates, and neither is a
prerequisite for a stable user-facing core. A compiler written in Kero may
still use Mojo, just as a self-hosted compiler may use LLVM. The goal is a
replaceable implementation dependency, not a mandatory rewrite of useful
infrastructure.

The bootstrap seed is frozen as a `kero.bootstrap.v0` manifest. It records the
source archive and SHA-256, archived compiler binary and SHA-256, pinned Mojo
toolchain, dependency-lock hash, declared target, exact seed/stage-2/stage-3
commands, and the comparison policy. A reproducibility report must contain
exactly `seed`, `stage-2`, and `stage-3` artifacts. Each artifact repeats the
source, dependency, target, toolchain, command, semantic-artifact hash, and
normalized object hash; host metadata must be the literal value `none`.

The v0 comparison policy is semantic-byte-equal with documented object-metadata
normalization. Stage 2 and stage 3 must therefore have identical semantic and
normalized object hashes; timestamps, addresses, host features, and ambient
environment values are never comparison inputs. A missing provenance field,
wrong stage command, input mismatch, host metadata, or stage-2/stage-3 hash
difference is a bootstrap diagnostic rather than a warning. This freezes the
evidence format before an actual self-hosting build exists.

Before those stages exist, the port is tracked by a `kero.selfhost.v0` pass
ledger. It names Kero source modules, the required compiler stdlib surfaces,
the conformance manifest, and the ordered `source`/`layout`/`parse` through
`cleanup` pass boundaries. Every pass must declare its input/output fact
schemas and preserve IDs, diagnostics, and origins. The ledger is a prerequisite
and review artifact; it is not evidence that a compiler has already been
self-hosted. The compiler-support subset is deliberately narrower than the
full standard library; see [standard-library scope](ecosystem/stdlib.md).

The direct-MLIR preview boundary is executable for the pinned scalar/control-
flow suite. The
scalar subset emits textual `func`/`arith` operations with
`loc("kero:...")` source locations. A plan runs only declared `mlir-opt`, MLIR
translation, and linker commands in an explicit working directory and target;
command text is rejected if it contains the Mojo compiler. A complete response
must report the exit code and captured streams, and nonzero, incomplete, or
Mojo-invoking responses are failures. The suite proves this boundary for the
sixteen integer scalar, control-flow, direct-call, and loop workloads,
including computed integer locals, a bounded `I32` call, and one- and two-value
loop-carried block arguments represented by real KIR operations; it does not
prove general Kero lowering.

Kero should continue to depend on mature MLIR/LLVM, object, linker, debugger,
Unicode, and operating-system standards unless evidence justifies replacing
them. It should not make Mojo implementations of strings, tasks, regions,
errors, or collections part of the language contract. Mojo SIMD, tensor,
device, kernel, and package libraries may implement optional Kero platform APIs.
The initial compiler and standard-library implementation may use those Mojo
facilities directly behind Kero-owned adapters; the reuse, wrapping, and later
native-port policy is defined in [standard-library scope](ecosystem/stdlib.md).

### Mojo library and ABI boundary

Mojo documents C-ABI functions, exported symbols, C FFI, and native
shared/object emission. Provider implementation may use those facilities behind
a generated checked shim. General-program-v0 Kero source has no `extern
"mojo"` declaration; the Kero-facing function receives only initialized values
or an explicit status/handle translated to `Result`. Managed strings,
ownership, errors, tasks, and device buffers cross later-profile provider
boundaries as generated handles or descriptors whose adapter restores Kero
invariants.

### Work before the integration gate

- finish the grammar, canonical expansions, and production-to-fixture map;
- specify stable syntax, semantic-fact, diagnostic, and minimal lowering
  schemas without fixing their Mojo representation;
- define pass inputs, outputs, invariants, and deterministic serialization;
- specify Mojo/C-ABI shim contracts and bootstrap reproducibility criteria;
- prepare small probes for the opened compiler rather than production adapter
  code against assumptions.

Fixture organization, diagnostic stability, backend preservation, and
bootstrap evidence are specified in [Conformance corpus](conformance.md).

## Backend feature boundary

A backend may provide C ABI calls, layout controls, vector operations, GPU
dispatch, reflection, and compile-time specialization. Kero exposes a feature
only after its source contract is stable across the backends Kero supports.

Backend adapters are responsible for:

- C ABI layout and calling-convention lowering;
- mapping Kero ownership, borrows, and deterministic destruction to backend
  storage;
- retaining source locations and effect summaries;
- lowering explicit `Simd`, layout, and device operations when those language
  features ship;
- rejecting a Kero contract the selected backend cannot preserve.

## Build target contract

A build manifest declares the target triple, portable CPU baseline, optional
target features, optimization profile, backend adapter version, and any
versioned hardware schedule/profile. These are build inputs, not ambient facts
about the machine running the compiler. Cross-compilation therefore has the
same source semantics as a native build.

Ordinary source cannot silently branch on the host CPU, installed GPU, or
environment variables. A future compile-time target-query surface may expose
only the declared build target. When public optimization remarks or emitted
backend artifacts become justified, they must identify the selected
specialization. Target-specific intrinsic modules remain explicit
unsafe/platform boundaries; portable source receives runtime dispatch only when
the build configuration asks for it.

## Kero frontend responsibilities

These are language-level semantics Kero must define and enforce before lowering to the backend:

| Feature | Mojo | General-program-v0 Kero |
|---------|------|-------------------------|
| Ownership | Borrowed by default; `owned`/`inout` explicit | Borrow-by-default parameters, explicit `mut`/ownership-taking parameters/`consume`, invisible lifetimes |
| Allocation | Implementation-defined | Explicit owning constructors, runtime-backed policy, verified `@no_alloc` summaries |
| Pattern matching | Basic `match` | Exhaustive ADT destructuring and guards |
| Error handling | Exceptions | `Result[T, E]` / `T!E` plus `?`; provider shims translate exceptions before KIR |
| Dependencies | Host/library values | Ordinary typed parameters or Kero stdlib handles |
| Source maps | MLIR source locations and target debug metadata | Kero spans and origins preserved through every lowering pass |
| Later profiles | Tasks, FFI, device facilities | Separate concurrency, public-FFI, allocator, and hardware profile contracts |

### Backend safety invariant

Safe Kero semantics are invariant across optimization profiles. A backend may
prove away a checked access, but it may not disable safety checks merely because
it is compiling a release or accelerator target. Mojo's safe pointer/origin
types are useful implementation tools; `UnsafePointer`, untracked origins,
Python pointers, and opaque foreign calls remain adapter-level unsafe
operations. A future hardened profile may add instrumentation, but no backend
may claim that runtime instrumentation substitutes for Kero's static ownership,
initialization, alias, and borrow-scope proofs.

This remains a design and conformance gate, not an implementation assumption:
the general-v0 backend suite must preserve aggregate view-provenance anchors,
allocation summaries, cleanup, provider failure translation, and trap
boundaries. Later profile suites add atomic ordering, public ABI, custom
allocator, or kernel launch/bounds proofs only when claimed.

## Mojo provider stance

General-program-v0 source calls Kero APIs, not Mojo declarations. A versioned
provider shim may call ordinary Mojo code that allocates, raises, retains
references, mutates global state, or follows semantics Kero does not model. The
shim contains those behaviors, validates initialized outputs and ownership, and
returns an explicit status or handle to the Kero adapter. Only then does the
frontend/runtime expose an ordinary typed Kero result.

Kero guarantees apply to checked Kero code, generated code emitted from
validated KIR, and provider operations whose adapter contracts the compiler and
backend preserve. An unknown provider operation cannot satisfy `@no_alloc`.
There is no general-v0 source `@assume_no_alloc`, `@assume_no_block`, `extern
"mojo"`, or `blocking` effect.

A later public-interop profile may expose audited Mojo declarations and
assumption annotations. That profile must keep the boundary visible and may not
turn foreign-source analysis into a prerequisite for ordinary portable code.
The same model applies to a later C ABI profile.

## Later-profile C ABI boundary

Public foreign declarations are not general-program-v0 source. This section is
a later-profile design catalog; provider shims may use these rules internally
only after translating status, ownership, and initialized outputs at the Kero
adapter boundary.

An `extern "C"` declaration uses only explicitly ABI-stable types. `Int`,
`UInt`, `String`, `List`, `Box`, `Shared`, `Weak`, regions, tasks, protocols,
and captured closures are not C ABI types. Use fixed-width scalars and explicit
wrappers instead.

| Kero C-ABI type | C representation |
|---|---|
| `I8`, `I16`, `I32`, `I64`, `U8`, `U16`, `U32`, `U64` | corresponding `stdint.h` type |
| `F32`, `F64`, `Bool` | `float`, `double`, `_Bool` |
| `RawPtr[T]`, `RawPtr[T]?` | non-null or nullable `T*` |
| `Str` | `KeroStr { const uint8_t *ptr; size_t len; }` |
| shared `Span[T]` | `{ const T *ptr; size_t len; }` |
| `mut Span[T]` | `{ T *ptr; size_t len; }` |
| `extern "C" fn(...)` | C-compatible function pointer |
| `@c_layout` struct | C-compatible fields, alignment, and padding |

`I128` and `U128` remain source-level fixed-width integers but are not v0
C-ABI types; a target-specific wrapper must expose them as an explicit byte
layout or status/result structure instead of assuming a platform ABI.

`Str` is validated UTF-8 on the Kero side but C need not preserve that
invariant. A shared `Span[T]` is read-only for the duration of the call; a
`mut Span[T]` grants exclusive element access for that duration. Neither form
may be retained after the call. Declaring one is an unsafe promise that the C
implementation respects its access and no-capture contract. A C API that
retains a pointer, transfers ownership, aliases a mutable buffer, or cannot make
that promise uses `RawPtr` plus an explicit safe Kero wrapper and lifetime or
handle protocol instead. Invoking an `extern "C" fn(...)` pointer is itself an
`unsafe:` operation; its optional Kero `blocking` marker is preserved in effect
checking. An opaque, unannotated foreign declaration remains conservatively
blocking and cannot be coerced to an unmarked pointer without
`@assume_no_block`.

Backend lowering must preserve these distinctions as `readonly`, alias, and
capture facts where the target IR supports them. An unknown raw-pointer import
is conservatively treated according to its explicit wrapper contract. All
foreign calls remain unsafe until a checked Kero API restores the language
guarantees. Backend adapters map these ABI types to their interop surface; the
adapter mapping is not a second source-language contract.

Plain C imports are no-unwind boundaries. C++ exceptions, `longjmp`, foreign
panics, or backend exceptions require a foreign shim that catches them before
entering Kero and returns an explicit status or handle that a safe wrapper can
translate.

Kero-to-C exports use `export "C" fn`. They are synchronous, nonblocking by
contract, and use only the
same table of ABI-stable types. An export cannot be generic, `async`, dependent
on non-ABI Kero values or hidden runtime context, dynamically dispatched, or
return `Result`, a general `Optional`,
or borrowed values. Nullable `RawPtr[T]?` keeps its defined C pointer
representation. Other recoverable failure crosses the boundary through a
status code and explicit out-parameter or C-layout result structure. A Kero trap or unwind may
not cross this boundary; the runtime aborts if one reaches it. `@c_layout`
structs may contain only C-ABI fields, have no generic parameters or managed
fields, and use compiler-controlled C field order, alignment, and padding.
Packed C records are not ordinary Kero structs; wrappers use byte storage and
explicit unsafe unaligned access so safe field references remain aligned.

## Keep implementation scope narrow at first

Start with:

- lexer, layout tokenizer, parser, formatter, and AST;
- grammar/desugaring and compile-fail specification tests;
- name resolution, ADTs, pattern matching, `Result` / `Optional`;
- ownership, constrained borrowed returns, allocation, and effect summaries;
- source-mapped diagnostics for allocation, moves, borrow conflicts, and
  provider obligations;
- the Kero-owned typed KIR plus one Mojo/MLIR lowering slice;
- basic CLI build/run/test/fmt/check.

Do not start with:

- full macro system
- full actor runtime
- giant package ecosystem
- advanced compile-time metaprogramming
- complicated capability/effect calculus

## Open questions to resolve early

1. ~~How visible should allocation be?~~ → Resolved for general v0: explicit
   owning constructors, compiler/KIR summaries, one runtime-backed policy, and
   verified `@no_alloc`; source allocator replacement is deferred.
2. ~~How tightly coupled is Kero to Mojo/MLIR?~~ → Resolved: Kero begins as a
   Mojo/MLIR semantic frontend and may remain provider-backed for a stable
   user-facing release. It owns its language facts and Kero-facing contracts;
   self-hosting and direct MLIR lowering are later independence options while
   Mojo remains supported.
3. What is the v0 concurrency boundary? → General-program v0 is
   single-threaded; scoped tasks, cooperative cancellation, `Send`/`Sync`, and
   channels remain an eventual-language design and implementation gate.
4. ~~What syntax choices are fixed?~~ → Resolved in `docs/spec/`; grammar and
   desugaring tests are the next validation gate.
5. ~~How much type inference?~~ → Resolved: local inference plus explicit API
   contracts; no visible lifetimes.

## Historical targeted research plan

These tracks supplied prototype input. Their old “completed” labels do not
override the 2026-08-11 language-first resolution or promote later-profile
syntax. See `ai/research/` for the underlying analysis.

### Track A: ownership ergonomics ✅
- Decision: borrow-by-default, Morphic-inspired local inference

### Track B: concurrency ✅
- Decision: scoped task groups, explicit await, cancellation, `Send`/`Sync`, channels

### Track C: effects (superseded v0 conclusion)
- Current decision: explicit dependency parameters and allocation/unsafe/provider
  summaries in v0; capability syntax and effect handlers are deferred.

### Track D: toolchain UX ✅
- Decision: Go-style CLI, MoonBit-inspired testing, Elm-style diagnostics

### Track E: diagnostics ✅
- Decision: Elm/Rust model, stable diagnostic codes, fix-its

## Product-oriented implementation phases

The implementation order follows user value, not implementation prestige. A
Mojo-hosted compiler and Mojo-backed standard library can support a stable
Kero release. Self-hosting and direct MLIR are later independence work.

### Phase 1: design foundation — complete baseline

Maintain the constitution, grammar, memory/effect contracts, conformance
corpus, KIR boundary, provider policy, and a small representative workload
set. Treat the current preview as an implementation baseline, not a stable
language promise.

### Phase 2: hosted semantic core — current critical path

Deliver the general compiler path through Kero-owned KIR:

- lossless parser, AST, name resolution, and type checking;
- structs, enums, patterns, generics, and static protocols;
- `Result`/`Optional`, defaults, must-use, and evaluation order;
- ownership, local borrows, runtime-backed allocation effects, and one
  `Drop`/`defer` cleanup schedule;
- source-mapped diagnostics and interpreter/native parity; and
- a supported Mojo-backed native path that consumes KIR rather than scanning
  source.

The seed compiler may remain Mojo-hosted. Direct MLIR scalar evidence remains
useful, but it is not a reason to divert the general semantic path.

### Phase 3: general-program v0 — first useful language

Deliver a complete single-threaded CPU-oriented language on one declared
platform:

- `String`/`Str`/`Rune`/`Byte`, bytes, lists, maps, sets, sorting, and views;
- multiple allocations and ownership across general control-flow joins;
- general `Result`/`Optional` propagation and cleanup;
- directory modules, imports, visibility, duplicate/cycle checks, and local
  package graph resolution;
- Kero-facing synchronous console, paths, filesystem, environment, and
  process APIs; and
- `check`, `build`, `run`, `test`, `fmt`, deterministic artifacts, and one
  compiler/tooling component dogfooded in Kero.

The demo is a real multi-module command-line or compiler/tooling program,
not another isolated scalar fixture.

### Phase 4: provider-backed beta — first ordinary-user milestone

Deliver a clean-checkout workflow in which users write Kero, use Kero APIs, and
build native projects without writing Mojo. Provider adapters must pin their
implementation/toolchain inputs and preserve Kero ownership, allocation,
failure, effect, destruction, transfer, source, and layout contracts.

The first provider slice should be concrete and small: paths/files,
strings/bytes, or process execution. Do not create a generic provider framework
before a real adapter demonstrates the need.

### Phase 5: stable CPU core

Freeze only the surface that the previous phases actually exercise. Stabilize
Kero source compatibility, Kero-facing standard-library APIs, diagnostic
codes, provider/toolchain compatibility, reproducible builds, and the declared
CPU target set. Stable core does not require self-hosting, a registry, async,
networking, GPU language features, broad cross-target support, or stable native
ABI.

### Phase 6: platform and ecosystem expansion

Add features from real Kero workloads: async I/O, structured concurrency,
channels, richer C/Mojo interop, networking/TLS, more targets, LSP/debugger
integration, and SIMD/GPU provider APIs. Each feature gets its own ownership,
effect, portability, and backend evidence gate.

### Phase 7: implementation independence — later strategic track

See [Sprint 07](../ai/sprints/07-implementation-independence.md). Deliver,
when justified:

- Kero compiler source built by the archived Mojo-hosted seed;
- stage-2/stage-3 reproducibility;
- a direct MLIR CPU path from canonical KIR without invoking the Mojo compiler;
- shared backend conformance between Mojo and direct-MLIR adapters; and
- a maintained optional Mojo backend for hardware and ecosystem facilities.

None of these is a prerequisite for the stable user-facing core.

## Immediate planning actions

1. Add general-v0 profile metadata and reject prototype-only forms before
   semantic checking.
2. Migrate source to fixed arrays/`List.from`, owning stored fields, explicit
   dependency parameters, and unconditional cleanup.
3. Lower tests to ordinary KIR functions and make run/test/native consume the
   frontend-produced artifact and digest.
4. Define one concrete Kero-facing provider adapter and its contract tests.
5. Build the multi-module, locked-project workflow and real compiler/tooling
   corpus around that provider.
6. Keep concurrency, publication, broad targets, GPU language features,
   self-hosting, and direct-MLIR independence outside the critical path until
   a workload or stability milestone justifies them.

## Most important design bets so far

See `docs/constitution.md` for the authoritative list.
