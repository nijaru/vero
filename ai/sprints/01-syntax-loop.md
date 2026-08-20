# Sprint 01: Syntax loop

> Historical planning artifact. `ai/PLAN.md` and the normative general-v0
> profile supersede scope and feature assumptions here. Prototype-only syntax
> remains migration coverage, not a current sprint commitment.

Goal: specify and then implement the parser/formatter/checker foundation that
accepts every checked-in example, rejects malformed layout and syntax fixtures
with stable source spans, and records canonical elaborations for conformance.
Exact public flags are not part of this sprint contract.

### Task 0: Workload and vertical-slice scoreboard

**Depends on:** none

**Criteria:** `tests/conformance/workloads/` contains representative CLI,
parser/compiler, service/concurrency, numerical/image, foreign-wrapper, and
generated/agent-edited cases. Each case names the semantic contracts it proves,
its expected diagnostic or deterministic run behavior, and the measurement
boundary used for later performance/ergonomics comparisons.

**Technical Notes:** Keep these source-first and backend-independent. This
scoreboard prevents grammar and semantic decisions from being optimized only
for isolated syntax fixtures; it does not require the opened Mojo compiler.

### Task 1: Normative lexical and grammar specification

**Depends on:** none

**Criteria:** `docs/grammar.md` defines tokens, indentation, continuation,
precedence, productions, ambiguity resolution, recovery boundaries, and the
canonical form of every committed syntax construct; every production links to
at least one fixture case.

**Technical Notes:** Treat `docs/grammar.md` as parser truth; semantic prose may
add checks but cannot introduce alternate syntax.

### Task 2: Syntax fixture corpus

**Depends on:** Task 1

**Criteria:** Positive and negative fixtures cover every production, layout
edge, precedence boundary, and ambiguity rule; examples are included as
positive fixtures; expected diagnostics include stable spans and codes.

**Technical Notes:** Follow `docs/conformance.md`; validate the manifest before
running compiler cases and avoid backend-specific snapshots.

### Task 3: Evaluate the opened Mojo compiler surface (deferred integration gate)

**Depends on:** Tasks 1 and 2; final Mojo 1.0 and compiler opening

**Criteria:** Probe documented parser, diagnostic, package, MLIR, embedding,
and output interfaces; compare generated-source and direct integration for one
source-mapped Kero semantic operation; record the selected boundaries and pinned
toolchain policy.

**Technical Notes:** Probe documented APIs only. Generated Mojo is the fallback
control; do not commit production integration during the probe.

### Task 4: Define the Kero semantic boundary and pass schemas

**Depends on:** Tasks 1 and 2

**Criteria:** Stable source IDs, lossless syntax nodes, symbols, Kero-specific
types/ownership/effect facts, diagnostics, minimal lowering operations,
deterministic serialization, and pass invariants are specified without exposing
compiler-private Mojo types or duplicating compatible Mojo compiler IR.

**Technical Notes:** Follow `docs/compiler-semantics.md`; schemas specify Kero
facts and invariants, not guessed Mojo object layouts.

### Task 5: Scaffold the source-only Mojo frontend

**Depends on:** Task 4

**Criteria:** One package-manager-owned Mojo workspace builds a source-only
`kero` executable; source files, UTF-8 byte offsets, line/column mapping,
indexed arenas, interned names, and diagnostic records have tests; no parser
library silently defines Kero's grammar. The executable does not depend on
opened compiler-private APIs.

**Technical Notes:** Use the repository package manager to pin Mojo. Keep dense
IDs distinct by type and make source offsets UTF-8 byte based. This task may
start before Task 3; generated-Mojo and direct compiler integration remain
separate adapter choices.

### Task 6: Layout lexer

**Depends on:** Tasks 2 and 5

**Criteria:** Emits explicit indent/dedent/newline tokens, handles delimiter
continuation and comments, rejects inconsistent indentation, preserves source
spans, and passes the lexical fixture subset.

**Technical Notes:** Blank/comment-only lines do not alter indentation; layout
state must recover deterministically after errors.

### Task 7: Parser and lossless syntax tree

**Depends on:** Task 6

**Criteria:** Parses every committed construct and checked-in example, retains
comments/trivia needed by formatting, recovers at specified boundaries, and
passes all syntax fixtures without backend or semantic dependencies.

**Technical Notes:** Preserve a neutral bracket-application node and explicit
missing/error nodes; the formatter must not require resolution.

### Task 8: Canonical formatter

**Depends on:** Task 7

**Criteria:** Formatting is idempotent, reparses to an equivalent syntax tree,
preserves comments, and rewrites every positive fixture to its checked-in
canonical form.

**Technical Notes:** Format from the lossless tree. Check format-parse-format
and comment attachment, not only textual snapshots.

### Task 9: Surface desugaring conformance

**Depends on:** Task 7

**Criteria:** The compiler's source-only conformance artifact records
source-mapped canonical rewrites for syntax-determined `?` propagation and
literal indexing, and emits stable origin kinds for optional forms, UFCS,
trailing closures, defaults, updates, and test headers. After Sprint 02 supplies
name/type facts, internal elaboration checks resolve those candidates without
performing ownership-sensitive rewrites prematurely.

**Technical Notes:** Every generated node retains an `OriginId`; unresolved
candidate nodes retain their source origin and are inspectable Kero, never
generated Mojo. Resolution-dependent materialization is a Sprint 02 gate. Do
not make an expansion CLI a prerequisite for language correctness.
