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
   resolving types/signatures. Copyability, cleanup requirements, and embedded
   borrowing are separate memoized nominal properties; every field is checked
   for unsupported recursion. Borrow-component enumeration consults the checked
   declarations, and supported-type validation runs against that resolved schema.
   `src/check/types.rs` resolves explicit/elided origins and declaration-owned
   field templates. `src/check/well_formed.rs` derives nominal application
   requirements and checks input assumptions versus output proofs.
4. `src/check/flow.rs` resolves lexical local IDs once and computes backward
   liveness at expression evaluation points, with binding/write kills and loop
   fixed points. `src/check/body.rs` owns types, initialization, retained loan
   identities, storage liveness, and continuing-path joins. `body/references.rs`
   checks referent authority and origin coercions. `src/check/inference.rs`
   owns inferred application equality, deferred outlives obligations, and their
   supplying-loan evidence, then
   canonicalizes checked types before publication. `body/functions.rs` substitutes
   function contracts and retains candidate loans. `body/calls.rs` prepares
   arguments and checks builtins. `body/memory.rs` owns canonical content reads,
   replacement/weak stores, transitive retention, and flow snapshots of local
   and abstract incoming storage. Local contents remain in the owning binding;
   reference descriptors do not cache their referents. All use
   `src/ir/loans.rs`, not parallel provenance tables.
5. `src/ir.rs` holds typed expressions, resolved IDs, logical pass kinds, lexical
   scopes, explicit copy/whole-move acquisition nodes, and prepared-value
   sequences ending in a nonreturning expression. Functions retain the checked
   loan graph; `src/ir/borrowing.rs` associates descriptor loan identities with
   stored-value component paths rather than owner-name guesses.
   `src/ir/incoming.rs` keeps typed incoming source routes distinct from those
   paths: loading a contained descriptor and borrowing its slot have different
   origins. Source routes are checked against declaration-owned types.
   Checked types retain symbolic origins from `src/ir/origins.rs`, signatures
   retain bounds, and calls retain their origin substitutions. Rigid identities
   distinguish function, record, and enum declarations. Nominal application
   vectors are preserved in types; field and payload access instantiate the
   declaration's templates. Effective nominal requirements combine explicit
   bounds with every field and variant's well-formedness, including nested and
   phantom applications. Their finite closure precedes function checking and
   does not depend on an active enum variant or stored loan. Constructors
   instantiate full origin vectors from context or local inference.
   `src/check/body/applications.rs` checks body well-formedness as obligations,
   not new header assumptions, and rejects unresolved phantom arguments.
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
owned value, including a snapshot when its representation is Copy. Affinity
controls logical acquisition; cleanup requirements control destruction, not
whether caller storage is borrowed. Exclusive descriptors are affine but dropless.

Read parameters borrow affine values; mutable parameters require exclusive
writable storage; take parameters consume. Taken binding writability is checked
separately (`move` versus `move mut`) and retained in the signature and locals.
Caller-backed View loans are distinct from their copied parameter slots;
descriptor replacement does not invalidate surviving copies or derived slices.
Copied/taken parameter slots are local to the function body; borrowed slots
remain caller storage. Local descriptor origins follow actual uses; assigning an
inner borrow is permitted only if it is not retained across its owner's scope exit.
Call loans remain active while later arguments are evaluated. Existing affine
values require `move` in bindings, take arguments, and constructors. Inherently
consuming return/block results, matches, and `?` acquire independent values.
The checker emits a Copy operation only when Copy is proved; affine whole-place
extraction emits a move after
checking ownership, availability, and conflicts. Field projections and list
element addresses remain storage access. Copy list-element acquisition is an
explicit checked operation, never a lowering-time copyability decision.

The loan graph distinguishes local storage, explicit incoming referents,
projected storage through capabilities, static storage, and expression temporaries.
Concrete projected provenance is distinct from retained parent dependencies;
borrowing one record field does not borrow every sibling. Derived descriptors
retain parent identities; replacing a slot never retargets surviving copies.
Implicit argument-storage loans use separate sites and remain call-local.
Symbolic origins describe validity constraints, not addresses or disjointness.

Owned/taken exclusive descriptors authorize referent access independently of
binding writability. Shared reads of exclusive descriptors do not. Access checks
account for the requesting holder's local and component path, strict acyclic
parent lineage, and conflicting live children. A holder exemption does not
exempt other descriptor components in the same local. A stable site ID summarizes loop instances; equality or cyclic
reachability cannot authorize another holder. Pure relocation and exercising
calls have different checks. Prepared shared reads of exclusive descriptors
retain shared call authority rather than granting the callee exclusivity.

Borrowing contents preserve component paths through acquisition, construction,
projection, conditionals, matches, assignments, and conservative loop joins.
Replacement changes only the selected component subtree; sibling obligations
remain retained. These contents identify holders, not referent addresses. Stable sites and monotone target/parent
sets bound graph growth; convergence includes local/incoming contents and graph
revision. Canonical precise local replacement is strong; wildcard, uncertain,
incoming, and opaque effects merge weakly. Descriptor retention follows current
referent contents separately from authority lineage. These internal foundations
do not yet lift the borrow-containing-reference source restriction below.
An initially empty/static output or store still follows real parents acquired
on later loop passes; a static alternative cannot hide their storage. A live
loan prevents conflicting access. Last use ends borrowing, not destruction.
Temporary and scope checks follow retained dependencies, not a temporary-view
flag. Scope exits verify live holders before marking local storage ended, so a
later loop binding cannot revive a previous instance's pointer.

Function origin parameters are rigid. Explicit bounds justify shortening; elided
inputs introduce distinct parameters and output elision needs one incoming
origin. Local inferred origins are checked against retained provenance and uses.
Rigid origin requirements are proved even when type spellings already agree.
Calls preserve mutable storage's origin requirements and validate declared
bounds for each borrowed component. Incoming, output, and stored loan sites
distinguish typed components, so sibling validity proofs do not mix. List/Result
applications are invariant: contextual inference does not erase rigid payload
arguments through copies, moves, or blocks. Inferred arguments become equal only
when invariant application constraints require it; one-way outlives bounds do
not equate rigid arguments. A rigid anchor must satisfy every borrow supplying
the inferred equivalence class, including earlier operands and later stores.
Instantiated call bounds remain obligations while their endpoints are inferred.
When a destination becomes rigid, transitive outlives demands check every
supplying loan without equating the regions. Coercion records the destination's
raw inference variables before application equality or later operands can fix
them; canonical types cannot erase earlier reference/view evidence.
Requested relations cannot prove
missing rigid header bounds; a static demand requires static supplier evidence.
Opening a standalone descriptor does not equate its source origin or reopen
invariant referent arguments. Borrowed outputs and stores
retain every compatible explicit input component; implicit slot loans are
excluded. Prepared arguments retain all embedded shared loans through later
operands, including when the source wrapper has moved. Body inspection is not a caller
contract. Header checking and provenance prevent local/owned parameter slots
from escaping. Nominal fields and payloads, Lists, and Results support shared
descriptors and nested aggregates; empty lists and inactive variants carry no
stored holders. Nominal requirements still constrain every type argument.
Record initialization retains completed fields through later operand effects;
field replacement preserves sibling loans and rechecks the whole application.
Assignments and signature-permitted stores resolve provenance addresses before
retaining roots: a destination cannot retain a loan of its own owner storage,
including a sibling or payload destroyed by whole replacement. List
insertion weakly merges inserted component loans under the any-element path;
projection selects that path before copying a copyable item. Direct insertion
and outgoing writable-store candidates reject temporary owners. A nonreturning
argument prevents both invocation and outgoing-store effects. Propagation validates the escaping error component
and coerces extracted success rather than shortening a rigid wrapper application.
References to borrowed referents and exclusive aggregate components remain
rejected pending aliased storage contents and outgoing capability relationships.
Rebinding a borrowed exclusive descriptor slot is also rejected until outgoing
stored capabilities have checked relationships. Such a slot can still lend
referent access and return children; its existing capability is not retargeted.

State joins include only actual continuing predecessors. Whole-local assignment
reinitializes writable storage and replaces view provenance; locating storage
is not a read of its old value. Replacement conflicts are checked after RHS
evaluation and revalidate partial-place initialization. A nonreturning RHS does
not replace storage; a nonreturning short-circuit RHS has no continuing edge.
Never-valued conditions elaborate to their evaluation, without branch/loop
execution. Loop headers join entry and backedges to a fixed point for
initialization, provenance, and inferred origin equality. A next-iteration read still requires an initialized
owner; reinitialization before use is permitted. Constant conditions do not
exempt invalid branches. The subset has no general effect calculus, callbacks,
or user-defined destruction.

## Lowering boundary

Typed errors remain explicit `Result` constructors, exhaustive matches, and
same-error-type propagation. Native storage distinguishes independently owned
slots from borrowed addresses; an optional initialization flag controls cleanup,
not transfer authority. Installing a prepared value requires an owned source.
Consuming a variant acquires its selected payload and retires the parent;
ordinary field/payload address calculation cannot transfer ownership.
Copy acquisition does not invalidate its source or the temporary aggregate
backing a projected field. Destructor selection still follows type cleanup
requirements, without changing checked acquisition or call access. Borrow nodes
materialize owned pointer descriptors; dereference nodes lend referent addresses.
Origin coercions preserve representation. Native layout erases origins only
after checking, without using physical equality to decide source access.

Numeric operations have checked fixed-width semantics. Lexical scopes and
resolved logical pass kinds retain the information needed for native borrows,
evaluation, ownership, and ordinary cleanup. When a mandatory operand does not return, a checked sequence retains completed
argument/initializer preparations with their access modes through that exit;
the enclosing operation is not invoked.

The in-process IR is not a serialization, cache, or public ABI commitment.
Host representations are not portable layouts. Future platform lowering must
add the facts its real boundary needs, not infer them from source names or
assume that a hosted function is device/freestanding eligible.

See [language](language.md), [backend](backend.md), and
[verification](conformance.md) for the current supported contract and evidence.
