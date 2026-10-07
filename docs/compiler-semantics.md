# Compiler semantic boundary

All executable behavior comes from one checked semantic program. This document
describes the current implementation. [core-design.md](core-design.md) owns the
next-core contract; its additional type/loan facts must be implemented explicitly,
not assumed to exist in the current IR.

## Pipeline and owners

1. `src/lib.rs` loads UTF-8 sources with byte spans. Relative imports form an
   explicit graph, canonical paths deduplicate files, and cycles are rejected.
2. `src/lexer.rs` and `src/parser.rs` construct a braced AST. Unsupported
   syntax diagnoses rather than selecting a legacy dialect.
3. `src/check/mod.rs` registers declaration identity and visibility before
   resolving types/signatures. Structural copyability is memoized by nominal
   declaration; every field is checked for unsupported recursive type graphs.
4. `src/check/flow.rs` resolves lexical local IDs once and computes backward
   liveness at expression evaluation points, with binding/write kills and loop
   fixed points. `src/check/body.rs` owns types, initialization, retained loan
   identities, and continuing-path state joins. `body/calls.rs` checks resolved
   calls and keeps prepared arguments' loans active through later evaluation.
   Both use the same function-owned loan graph in `src/ir/loans.rs`.
5. `src/ir.rs` holds typed expressions, resolved IDs, logical pass kinds, lexical
   scopes, explicit copy/whole-move acquisition nodes, and prepared-value
   sequences ending in a nonreturning expression. Functions retain the checked
   loan graph; expressions carry loan identities rather than owner-name guesses.
   Only the checker constructs the opaque public `CheckedProgram`.
6. `src/backend/mlir.rs` consumes that program for complete MLIR lowering,
   explicit initialization/cleanup regions, and the internal runtime ABI.
   `src/backend.rs` verifies, translates, links, and optimizes it with the
   standalone `src/runtime.rs`. Neither path reparses source, classifies token
   ranges, or supplies missing operation semantics.

`check`, `build`, and `run` share this pipeline. Unknown API-shaped names are
ordinary resolution errors, not names tolerated by a blacklist-based scanner.

## Access and flow

Copyability is structural: scalars and all-copy records/variants are copyable;
bytes, lists, and aggregates containing them are affine. The checker tracks
whole owners and field-disjoint places. Partial owner extraction and mutable
list-element access are deliberately unsupported.

At declaration checking, source modes resolve to four logical pass kinds:
read-copy, shared borrow, exclusive borrow, or taking a value. Signatures, locals,
calls, and prepared-operand sequences retain those facts. Native lowering does
not reclassify a read from concrete type copyability. Taking always prepares an
owned value, including a snapshot when its representation is Copy; affinity
determines cleanup rather than whether caller storage is borrowed.

Read parameters borrow affine values; mutable parameters require exclusive
writable storage; take parameters consume. Taken binding writability is checked
separately (`move` versus `move mut`) and retained in the signature and locals.
Caller-backed View loans are distinct from their copied parameter slots;
descriptor replacement does not invalidate surviving copies or derived slices.
Copied/taken parameter slots are local to the function body; borrowed slots
remain caller storage. View assignment still rejects nested-scope escapes.
Call loans remain active while later arguments are evaluated. Existing affine
values require `move` in bindings, take arguments, and constructors. Inherently
consuming return/block results, matches, and `?` acquire independent values. The checker emits a Copy operation
only when Copy is proved; affine whole-place extraction emits a move after
checking ownership, availability, and conflicts. Field projections and list
element addresses remain storage access. Copy list-element acquisition is an
explicit checked operation, never a lowering-time copyability decision.

The loan graph distinguishes owned-storage places, explicit incoming referents,
static storage, and expression temporaries. Derived slices retain parent loan
identities; copying or replacing a descriptor never retargets its descendants.
Implicit argument-storage loans use separate issuance sites and stay call-local.
This graph represents provenance and access, not symbolic validity regions.

Views retain their loan identities through conditionals, matches, assignments,
and conservative loop joins. Stable issuance sites and monotone parent sets
allow loop fixed points without creating a new identity on each checker pass.
Convergence includes both local state and the loan graph. A live view prevents
overlapping mutation or transfer. Last use can end a borrow, but it does not
destroy the owner. Temporary and ended-owner checks follow retained dependencies,
not a separate temporary-view flag. Borrowed returns and borrowed aggregate
fields remain rejected until typed origin contracts and component tracking land.

State joins include only actual continuing predecessors. Whole-local assignment
reinitializes writable storage and replaces view provenance; locating storage
is not a read of its old value. Replacement conflicts are checked after RHS
evaluation and revalidate partial-place initialization. A nonreturning RHS does
not replace storage; a nonreturning short-circuit RHS has no continuing edge.
Never-valued conditions elaborate to their evaluation, without branch/loop
execution. Loop headers join entry and backedges to a fixed point for both
initialization and provenance. A next-iteration read still requires an initialized
owner; reinitialization before use is permitted. Constant conditions do not
exempt invalid branches. The subset has no general effect calculus, lifetime
language, callbacks, or user-defined destruction.

## Lowering boundary

Typed errors remain explicit `Result` constructors, exhaustive matches, and
same-error-type propagation. Native storage distinguishes independently owned
slots from borrowed addresses; an optional initialization flag controls cleanup,
not transfer authority. Installing a prepared value requires an owned source.
Consuming a variant acquires its selected payload and retires the parent;
ordinary field/payload address calculation cannot transfer ownership.
Copy acquisition does not invalidate its source or the temporary aggregate
backing a projected field. Destructor selection still follows type cleanup
requirements, without changing checked acquisition or call access.

Numeric operations have checked fixed-width semantics. Lexical scopes and
resolved logical pass kinds retain the information needed for native borrows,
evaluation, ownership, and ordinary cleanup. When a
mandatory operand does not return, a checked sequence retains completed
argument/initializer preparations with their access modes through that exit;
the enclosing operation is not invoked.

The in-process IR is not a serialization, cache, or public ABI commitment.
Host representations are not portable layouts. Future platform lowering must
add the facts its real boundary needs, not infer them from source names or
assume that a hosted function is device/freestanding eligible.

See [language](language.md), [backend](backend.md), and
[verification](conformance.md) for the current supported contract and evidence.
