# Sprint 02: Static semantics

> Historical planning artifact. `ai/PLAN.md` and the normative general-v0
> profile supersede scope and feature assumptions here.

Goal: `kero check` resolves and type-checks scalar, single-process Kero programs
and produces stable diagnostics for all corresponding roadmap gates.

### Task 1: Modules, scopes, and name resolution

**Depends on:** Sprint 01

**Criteria:** Multi-file declaration order is irrelevant; imports, privacy,
duplicate names, generics, protocol members, and fixed derive names resolve
deterministically with positive and negative fixtures.

**Technical Notes:** File and import order cannot rank candidates. Use stable
`DefId` keys and poison definitions to suppress cascades after errors.

### Task 2: Type representation and unification

**Depends on:** Task 1

**Criteria:** Primitive, tuple, array, function, nominal, generic, `Optional`,
`Result`, `Never`, and finite-layout types check with source-traceable errors.

**Technical Notes:** Intern types by Kero meaning, not Mojo representation.
Reject recursive layout before backend handoff.

### Task 3: Expressions and control-flow typing

**Depends on:** Task 2

**Criteria:** Blocks, branches, matches, loops, returns, explicit success,
numeric literals, and left-to-right evaluation pass the composition-matrix
fixtures.

**Technical Notes:** Preserve source evaluation order in elaboration and record
`Never` coercion explicitly; do not insert optional/result/numeric conversions.

### Task 4: Protocol coherence and dispatch

**Depends on:** Tasks 1 and 2

**Criteria:** Generic bounds, orphan/overlap rules, associated types, fixed
operator protocols, object compatibility, and non-null `dyn` are checked.

**Technical Notes:** Build one candidate set for UFCS/method lookup. Coherence
is package-global and independent of import order.

### Task 5: Errors, defaults, tests, and API summaries

**Depends on:** Tasks 3 and 4

**Criteria:** `?` conversions, const defaults, test headers, declared caller
obligations, and compatibility fingerprints match the normative spec. The
semantic expansion view resolves Sprint 01 candidate origin kinds for optional
forms, UFCS, trailing closures, defaults, and test headers and emits canonical
Kero expansions with the same source-origin chain. Struct-update candidates
remain explicit until Sprint 03 proves the required move/copy fact; they must
not be rewritten into an implicit copy or move at this boundary.

**Technical Notes:** Separate declared public obligations from inferred
implementation metadata and source compatibility from C ABI compatibility.
The remaining expansion gate is tracked as `kero-2771`; its resolver consumes
the name/type/protocol/contract facts from the static-semantic report rather
than guessing from surface punctuation.
