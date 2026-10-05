# Compiler semantic boundary

All executable behavior comes from one checked semantic program.

## Pipeline and owners

1. `src/lib.rs` loads UTF-8 sources with byte spans. Relative imports form an
   explicit graph, canonical paths deduplicate files, and cycles are rejected.
2. `src/lexer.rs` and `src/parser.rs` construct a braced AST. Unsupported
   syntax diagnoses rather than selecting a legacy dialect.
3. `src/check/mod.rs` registers declarations, resolves types/names/privacy,
   validates signatures, and rejects unsupported recursive or borrowed layouts.
4. `src/check/body.rs` owns per-function bindings, move state, view origins,
   last-use constraints, and branch/loop joins. `body/calls.rs` checks resolved
   functions, constructors, builtins, and argument loans against that same state.
5. `src/ir.rs` holds typed expressions, resolved IDs, access modes, lexical
   scopes, and explicit extraction/move nodes. Only the checker constructs the
   opaque public `CheckedProgram`.
6. `src/backend.rs` consumes that program for native emission. It never reparses
   source, classifies token ranges, or supplies missing operation semantics.

`check`, `build`, and `run` share this pipeline. Unknown API-shaped names are
ordinary resolution errors, not names tolerated by a blacklist-based scanner.

## Access and flow

Copyability is structural: scalars and all-copy records/variants are copyable;
bytes, lists, and aggregates containing them are affine. The checker tracks
whole owners and field-disjoint places. Partial owner extraction and mutable
list-element access are deliberately unsupported.

Read parameters borrow affine values; mutable parameters require exclusive
writable storage; take parameters consume. Call loans remain active while later
arguments are evaluated. Existing affine values require `move` in bindings,
take arguments, and constructors. Inherently consuming return/block results,
matches, and `?` elaborate to the same IR move operation.

Views retain owner/field origins through conditionals, matches, assignments,
and conservative loop joins. A live view prevents overlapping mutation or
transfer. Last use can end a borrow, but it does not destroy the owner.
Views cannot escape temporary or ended owner scopes. Borrowed returns and
borrowed aggregate fields are rejected instead of approximated.

Conditional and loop state joins preserve possible transfers and view origins;
constant conditions do not exempt invalid branches. The subset has no general
effect calculus, lifetime language, callbacks, or user-defined destruction.

## Lowering boundary

Typed errors remain explicit `Result` constructors, exhaustive matches, and
same-error-type propagation. Numeric operations have checked fixed-width
semantics. Lexical scopes and resolved argument modes retain the information
needed for native borrows, evaluation, ownership, and ordinary cleanup.

The in-process IR is not a serialization, cache, or public ABI commitment.
Host representations are not portable layouts. Future platform lowering must
add the facts its real boundary needs, not infer them from source names or
assume that a hosted function is device/freestanding eligible.

See [language](language.md), [backend](backend.md), and
[verification](conformance.md) for the current supported contract and evidence.
