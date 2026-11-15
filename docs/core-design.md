# CPU-core language contract

**Status: accepted CPU-core design, under active refinement; not implemented or
qualified in full.**
This document owns intended syntax and semantics, including breaking changes;
[language.md](language.md) describes the current compiler instead.
[Constitution](constitution.md) owns goals, [roadmap](roadmap.md) delivery, and
[conformance](conformance.md) evidence.
Examples below use the accepted language and are design examples until the
language reference explicitly declares their support. Acceptance of this design
is not a soundness proof or a stability milestone. The
[documentation routes](README.md#start-with-the-readers-task) separate contract review
from compiler migration; [open evaluations](roadmap.md#open-design-evaluations)
identify unchosen alternatives without amending this baseline.

## Contents

0. [Semantic invariants and design choices](#0-semantic-invariants-and-design-choices)
1. [Scope and source conventions](#1-scope-and-source-conventions)
2. [Values, storage, and copyability](#2-values-storage-and-copyability)
3. [Borrow types, origins, and loans](#3-borrow-types-origins-and-loans)
4. [Nominal data and ordinary containers](#4-nominal-data-and-ordinary-containers)
5. [Matching, destructuring, and control flow](#5-matching-destructuring-and-control-flow)
6. [Generics, methods, and requirements](#6-generics-methods-and-requirements)
7. [Callables and closure environments](#7-callables-and-closure-environments)
8. [Cleanup and fallible completion](#8-cleanup-and-fallible-completion)
9. [Numbers and bit operations](#9-numbers-and-bit-operations)
10. [Bytes and validated text](#10-bytes-and-validated-text)
11. [Errors, hosted entry, and I/O](#11-errors-hosted-entry-and-io)
12. [Checked representation and validation](#12-checked-representation-and-validation)

## 0. Semantic invariants and design choices

The semantic model is shared by bindings, calls, patterns, operators, closures,
iteration, and cleanup. Their detailed contracts below select one language, not
independent mechanisms that may repair each other. The invariants in this section
state what those contracts must preserve; they are not a complete operational
semantics or a proof that every interaction has been qualified.

### State that source operations must preserve

Reason about distinct facts rather than treating a live variable as proof of all
of them:

| Fact | Meaning | Detailed owner |
|---|---|---|
| Storage and initialization | Identity of a place and which owned components are present | [Acquisition](#acquisition-and-binding-permissions), [field transfers](#owned-record-field-transfers) |
| Ownership and duplication | Which value is acquired, retained, transferred, or destroyed; whether Copy is proved | [Copy](#copy-and-must-use) |
| Access | Which reads, writes, borrows, or acquisitions are currently usable, including suspended parent access | [References](#3-borrow-types-origins-and-loans), [acquisition and recovery](#acquisition-retention-and-recovery) |
| Dependencies | Actual borrowing retained by values, derivatives, continuing storage, and cleanup; data validity and descriptor-storage leases | [Origins](#origin-syntax-and-inference), [modular calls](#modular-call-and-destruction-boundary) |
| Pending execution | Already evaluated operands, acquired owners, call reservations, and control destinations | [Call preparation](#call-preparation-and-exclusive-activation), [interruption](#interrupted-preparation-and-destruction) |
| Cleanup and completion | Ordered destruction obligations versus an API's promised external progress or completion | [Cleanup](#8-cleanup-and-fallible-completion), [I/O completion](#buffered-writers-and-explicit-completion) |

These are semantic facts, not required runtime fields or a public checker protocol.
An initialized owner may have temporarily suspended access. A valid origin alone
proves neither current exclusive access nor initialization. A destroyed carrier may
have transferred its borrowed resource to another owner.

### Invariants

1. **Acquisition preserves value identity and authority.** An owning position uses
   the same declared-context Copy-or-Move rule throughout the language. Copy creates
   another value, not another referent; transfer preserves embedded dependencies.
   Neither operation acquires an unusable capability merely because relocating bits
   would be physically safe. Unknown owned T remains ordinary ownership, not a demand
   for Copy, static, or absence of contained borrowing.
2. **Binding permissions and referent permissions are independent.** Slot writability
   does not grant access through a shared reference; an immutable exclusive-descriptor
   slot does not make its referent immutable. Borrowed access does not confer ownership
   of the referent. Consuming a callback environment does not permit moving an affine
   value out of borrowed capture storage.
3. **Conflicting access cannot be simultaneously usable.** Parent and child descriptors
   may coexist, and disjoint regions may be usable together. Their mere number is not
   the rule: incompatible accesses to the same region must be excluded. Derivation,
   projection, matching, and descriptor movement preserve actual ancestry and storage
   leases. Origins do not prove disjointness; initialized exchange is not arbitrary
   lifetime reset.
4. **Initialization and cleanup follow the actual path.** No read or acquisition uses
   an absent component. Partial ownership is not whole-value readiness. Each normal
   exit transfers the outgoing values and cleans the remaining initialized ownership
   exactly once in the specified order. Cleanup is a possible use and must remain
   compatible with those outgoing values. Its transfers retain their loans; ending a
   scope or carrier is not a universal release. Traps have the separate no-unwind rule.
5. **Public interfaces govern abstraction.** Calls use declared contracts, published
   type properties, and the caller's local state, not favorable private implementations.
   Generic bodies are checked under their declared symbolic facts and are not rechecked
   under concrete substitutions. The same checked input contract and operand form use
   the same acquisition rule through direct, qualified, generic, and function-value
   calls. A helper may require more access or introduce cleanup than an inline operation;
   that difference must be explained by its contract or scope, not hidden permission.
6. **Inference resolves facts; it does not invent a repair policy.** A binding and an
   anonymous function each have one checked contract. Expected types may supply omitted
   information; they do not select new captures, cloning, allocation, lifetime extension,
   or error conversion to escape a conflict. Syntactic elaboration must specify its
   operations, evaluation positions, and access requirements before permission checking;
   failure does not retry a more permissive interpretation.
7. **Evaluation and failure have stable meaning.** Each specified operand and initializer
   executes once in the specified order, with conditional execution where the construct
   requires it. An interrupted preparation cancels abandoned reservations, not completed
   effects or ownership transfers. Typed failures carry the actual state and progress
   promised by the API, which need not return every input. Destruction alone does not
   establish flush, commit, cancellation, or external completion.
8. **Representation does not choose semantics.** Lowering, optimization, and build mode
   preserve source acceptance, defined numeric behavior, evaluation, and observable
   cleanup. Reference bits, backend tags, and physical by-address passing do not prove
   source permission. Allocation, copying, dispatch, validation, and scanning may be
   ordinary library work under stated contracts; they are not implicit repairs for
   an ownership error.

### Chosen policies, not universal necessities

The invariants constrain a design without uniquely selecting every spelling or
convenience rule. The following policies remain binding parts of this baseline;
changing one requires replacing its affected contracts and callers coherently, not
adding an alternative interpretation beside it.

| Design choice | Selected policy and interaction |
|---|---|
| Values and references | Ordinary values copy or move; `ref T` and `mut T` are compositional reference values, including when stored or returned |
| Binding syntax | `let`/`var` control owned slots; `ref name`/`mut name` bind borrowed places; plain reference-typed bindings retain descriptor values |
| Reference operands | Value inputs preserve types; declared shared-reference inputs admit bounded borrowing; target binders avoid repeated dereferencing; fresh exclusive borrowing is explicit |
| Capture construction | Omission or final .. acquires inferred owned field paths by value; explicit entries select forced transfer, borrowed targets or private writable state |
| Invocation inference | A plain literal infers required shared, exclusive or owning environment access; explicit consume forces owning cleanup; capture acquisition stays independent |
| Origin inference | Public symbolic inputs and independently available expected contracts supply elision; private returned provenance does not strengthen an interface |
| Generic completion | Local constraints precede joint declared fallback defaults; named interfaces fix their applications independently of bodies |
| Destruction | Owners have specified lexical/temporary cleanup regions; last use of a borrow is not last-use destruction of its owner |
| Failure and numerics | Recoverable outcomes are ordinary Result values; propagation is explicit and recovery lexical; traps and numeric policies remain explicit |

The [place-binding leaf](#place-binding-leaves) is one such design choice: a body
can name the target without changing the reference input or adding a calling
convention. First-class references remain necessary for storing, replacing, and
transferring descriptors. Invocation inference, capture defaults, reference inspection,
and parameter defaults are separate policies, not consequences of place binding.
[Qualification paths](roadmap.md#qualification-paths-through-existing-programs) connect
their implementation dependencies; [design witnesses](design-witnesses.md#cohesive-surface-refactors) own the
required complete-program observations.


### Why this surface and acquisition model

Ordinary data should compose without making every owner duplicable. Positive Copy
combines scalar copying and managed retains; affine builders, buffers and resources
keep controlled ownership. Generic bodies acquire under declared evidence once.
True move relinquishes a named Copy owner, including for unique recovery. Fresh
values flow without an artificial second owner.

Borrowed-place binders name targets directly; plain reference-valued bindings keep
descriptors for storage and transport. Shared-reference inputs can borrow without
a repeated ref argument marker. These are complementary roles, not two ownership
models: a value position preserves its operand's type, a shared input requests a
view, and a target binder exposes that view's target. Fresh exclusive borrowing
requires a visible request. Ordinary binding and capture never guess between a
target snapshot and reference transport. Explicit deref remains useful when the
operation genuinely selects a descriptor's target, particularly in metadata code;
it is not required in routine target-bound function bodies.

Value captures make returned ordinary callbacks useful without routine capture
choreography. Large inline snapshots and affine transfers remain real costs.
Fixed-shape callables and declaration-only defaults replace omission-indexed type
selection. Naming a producer is a real API restructure, not lossless reflection.

Result-first failure keeps immediate, stored and retained outcomes in the same
ordinary value and ownership model. Explicit propagation keeps sequential code
direct; lexical recovery need not introduce a callback or capture. Independent
errors use ordinary domain types and explicit mapping. Pure callbacks sometimes
need Result wrappers or separate adapters; that cost does not introduce a second
callable channel or implicit output lifting.

These are whole-model trade-offs, not usability or performance measurements.
[Comparative evidence](../comparisons/contracts.md#syntax-and-authoring-evidence)
owns outside observations. The [report application](specimens/numeric-report/application/README.md),
[resource loader](specimens/error-composition/README.md) and
[generic algorithms](specimens/stdlib/README.md) own combined source outcomes.

## 1. Scope and source conventions

The practical CPU core covers owned values, explicit references, nominal and
structural data, generic functions/traits, associated types and origin-indexed
families, closures, concrete opaque returns, iteration, synchronous resources,
text/bytes, and defined numerics. This is the complete chosen scope of this baseline,
not a claim to include every future systems facility. The roadmap stages implementation,
not selection between competing meanings. Foreign/raw source APIs, custom allocator
interfaces, dynamic erasure, concurrency, address-stable self-reference, and hardware
execution are excluded from this baseline, not partially specified source features.
Their later probes do not block these CPU facilities. No facility is delivered merely
by appearing here; the current reference continues to describe actual support.

Source is UTF-8; identifiers are case-sensitive ASCII letters, digits, and
underscores, not starting with a digit. Space/tab and LF or CRLF separate tokens;
CRLF is one newline. There are no block comments. Braces delimit blocks; indentation is formatting. Keep
`#` line comments and closed `@name` attributes. The retired `#[...]` spelling
must diagnose rather than disappear as a comment. Unknown, malformed, duplicate,

or misplaced attributes diagnose. Nominal structs/enums accept
`@derive(Copy, Equal, Debug)` with any nonempty, distinct subset of these resolved
standard identities, in any order. Each property must check. `@must_use` is separate;
attributes precede pub when present. Aliases cannot introduce them. These are closed
compiler-supported derives, not arbitrary attribute execution, user macros or a
general derive system. The old individual marker spellings are not aliases.
[Equality](#specialization-operators-and-interface-identity) and
[diagnostic formatting](#diagnostic-formatting) own their generated implementations.

Newlines or semicolons separate statements. A newline ends a completed expression.
Line breaking is formatting: the formatter prefers operators at the end of the
preceding line and may parenthesize a multiline expression. These choices do not
change evaluation, ownership, or destruction. A final newline before `}`
preserves the tail value; a semicolon discards it subject to must-use and
unused-value diagnostics.
Headers allow newlines until their required body/signature terminator. An alias
ends after its complete target and bounds. A newline may precede a required body
or its immediately associated `else`, not an intervening statement.

Calls, ordinary operands, captures, and written initializers evaluate once in
specified order. Boolean `and` and `or` short-circuit; `not` is Boolean negation.
Bitwise operations keep their distinct mathematical symbols. Ref/mut/deref are
word-delimited prefix operations, so `ref ref T` expresses two reference layers
without overloading logical-and tokens. Group record
constructors in control-flow conditions/scrutinees when their braces would
otherwise open the control-flow body.

Named functions declare parameter types and any non-void result type. An omitted
result annotation declares `void` before checking the body; it is not a result
inference hole. A [trait implementation method](#implementation-method-signatures)
instead inherits omitted parts of its already selected requirement. Plain `name: T` and
`var name: T` receive owned values. `ref name: T` and `mut name: T` receive shared
and exclusive references to T and expose the target as name. A plain `name: ref T`
or `name: mut T` instead binds the reference value itself. These are fixed binding
forms, not body-selected parameter conventions. Declaration labels are the bound
names; trait implementation methods inherit public labels by parameter position,
independently of body-local names. Each body is a local
inference region: initializers, later uses, and declared interfaces can resolve
holes, but cannot retype a binding, invent a default element/error type, or repair
ownership. Only unconstrained numeric literals receive implicit fallback types;
declared generic defaults are explicit interface choices governed by section 6.
Conflicting constraints diagnose with their causes. Expected callable contracts
may type an anonymous function; they cannot recheck a named function or change captures.

`let name` introduces an immutable binding; `var name` a writable binding.
Destructuring and pattern-binding permissions follow section 5. Sequential
shadowing creates a new identity after evaluating the initializer using the old
scope. Shadowing does not replace or destroy the old owner. Names in a parameter
list or pattern are distinct except `_`. `return` without an operand returns void;
`()` is the sole void value. The empty-tuple type `()` and the named type `void`
are identical, zero-sized and Copy. `void` is the canonical name in interfaces and
diagnostics; structural tuple notation remains valid. It is an ordinary value type
in arguments, fields, containers and Results, not a C-style absence of a value.
In particular, `fnptr(void) -> void` takes one argument, whereas `fnptr() -> void`
takes none. Neither type is `never`, which has no values. Local `const` and const parameters use the bounded
constant-expression rules in section 6, not arbitrary compile-time execution.

### Declarations, modules, and lookup

A canonical directory is one module. Its immediate .vro files share declarations,
nominal ownership and privacy; subdirectories are separate modules. File splitting
within that directory changes neither identity nor visibility. Source filenames/spans
are diagnostic locations, not another nominal owner; derived anonymous identities
remain associated with their canonical enclosing declaration. There is no part
declaration, required index filename, executable top-level code or file-order
initialization. A file build target selects its containing module, not a second
file-scoped identity. Separate program roots require separate directories/targets.

Use import for dependencies and aliases:

```vero
import std.io
import std.collections.{Map, Set}
import .records.Document as RecordDocument
pub import .records.{Document, Rejected}
import std.{io, io.Output}
import "../text-records/document" as records
```

Unprefixed paths start at a declared logical root (std or a dependency) or an
already bound module alias. One leading dot selects this module; each further dot
selects its parent. Quoted relative paths select source DIRECTORIES relative to
the importing module directory, not the working directory or filename. They must
resolve to directories, not .vro files. Their default alias is the final directory
component, requiring a valid identifier unless as supplies one. This accommodates
non-identifier filesystem names without inventing logical identifier spellings.
Child directories are not implicitly bound names in ordinary code. A relative dotted
path must have a unique source-module/member interpretation before kind/access
checking; ambiguity diagnoses rather than using argument types or retrying after
failure. A quoted directory import followed by member imports through its alias
makes that boundary explicit. Logical-root/alias paths use declared module members.

A path binds a module or accessible member; as changes only the local spelling.
Groups prefix each listed path, without implicitly binding the prefix module.
Aliases preserve canonical type/trait ownership, callable binders/labels/defaults
and opaque identity. Ordinary imports are file-local; imports inside blocks have
that lexical scope. Module-level pub import declares exported aliases visible
throughout the module. An alias target must be accessible to its author. Public
routes may hide implementation paths, not grant private fields/constructors or
new implementation rights. Type aliases obey the same access principle.

Explicit wildcard imports/re-exports are allowed, not the ordinary default.
Explicit declarations/imports beat wildcard/prelude bindings. Conflicting explicit
bindings diagnose unless they denote the same canonical declaration; equal identities
deduplicate. Conflicting wildcard/prelude candidates diagnose on use, not by import
order. Imports never reinterpret a bare pattern binding as a constant test.

Register/canonicalize the dependency graph, including block imports, before body
checking. Imports execute no initialization or macros. Module cycles are allowed;
pure alias cycles with no canonical declaration diagnose. Recursive layouts and
type normalization are checked separately. Dependency distribution and arbitrary
build scripts are not part of this source contract.

Lexical lookup selects the nearest name, then checks its kind; wrong-kind lookup
does not fall back. Module declarations and file-local aliases use ordinary names.
Origins have their own explicit namespace: origin a in binders/applications and a
in ref[a] T/mut[a] T. Runtime names do not shadow origins. Capitalization has no
lookup meaning; primitive spellings and keywords are reserved.

A shadowable fixed prelude supplies resolved standard identities: Copy/Drop/Sized/
Uninhabited, Array/Box/List/Shared/Weak/Seq, Slice, Bytes/ByteView/ByteViewMut,
Text/TextBuilder/TextView/Utf8Error/SliceError/NumericError,
Option/Some/None, Result/Ok/Err, Iterator/IntoIterator/Lender,
and drop/replace/swap/assert/print/try_print. Operator traits live
in std.ops; other library names require imports. There are no executable top-level
owner initializers, mutable globals or source static-owner declarations. Only
literal text/byte backing is implicitly static; constants are values, not owner slots.

Public interfaces publish reachable checked type identities/properties even when
the original declaration name is private. Clients may infer/carry the type and use
its public interface, without gaining private name lookup, fields or constructors.
Construction checks canonical constructor visibility AND supplied field access:
a private empty capability is not forgeable through a public alias or inferred type.
Exporting a record does not export its fields. Patterns need access to selected
fields; .. can omit private ones with ordinary cleanup. Public requirements cannot
expose private field paths. Explicit opaque returns, not inaccessible spelling,
provide representation abstraction.

```vero
pub struct Packet[T, const N: int] where T: Piece { pub data: Array[T, N] }
pub enum Event[T] { Empty, One(T), Pair(T, T), Named { item: T } }
pub type Ref[origin a, T] = ref[a] T where T: origin a
pub trait Source: Parent where Self: Requirement {
    # requirements
}
impl[origin d, T] Source for Cursor[origin d, T] where T: Piece {
    # members
}
impl[origin d, T] Cursor[origin d, T] where T: Piece {
    # inherent members
}
fn apply[T: Piece](value: T) -> void where T: Other {}
const CAPACITY: int = 32
```

pub is optional. Struct fields have individual visibility; enum variants/payloads
inherit enum visibility. Commas separate fields, variants, arguments, generic entries
and tuples, with optional trailing commas. Trait members inherit trait visibility;
implementations preserve public labels/visibility. Self is the lexical implementing
type; Env is the concrete callable environment, not another Self. Bounds combine
with +; independent where predicates are comma-separated.

All ordinary value types are sized. Tuple/unit structs, associated constants,
overloads, nested named items and user-defined unsized values remain outside this
baseline. Associated type/family defaults are checked type definitions under their
trait's declared domain; implementations may inherit or replace them with a
conforming type. They execute no code or invocation-time type selection.
Local const/import are allowed; blocks otherwise contain initialized let/var
patterns, assignments and expressions/control flow. No uninitialized-local or
record-update spread is included. Record construction supplies each field once;
Record { field } abbreviates Record { field: field } with ordinary preparation.

For value.name(args), a named inherent method wins, then a field called as a value,
then an in-scope trait method. Plain value.name projects a field, not a bound method;
(value.name)(args) explicitly calls that field. Resolve names before argument/access
checking, without retry. Trait candidates come from the prelude, current module,
trait names brought into scope by selected or explicit wildcard imports, and declared
bounds/supertraits. A module alias alone activates
neither its traits nor transitive imports. Receiver types select coherent
implementations; other arguments do not select overloads. Ambiguity needs
qualification. Missing-trait diagnostics name an import or qualified call; a trait
selected through a method counts as used.

## 2. Values, storage, and copyability

### Acquisition and binding permissions


An owning position reading a place duplicates when Copy is proved in the declaration
context, otherwise transfers ownership. This applies to bindings, parameters,
fields, results, consuming patterns and captures. A fresh constructed or returned
value already owns its contents and flows onward without another duplicate.
Grouping, try and pipe delivery do not reacquire an already prepared value.

Inference freezes the acquisition before execution. A rigid T without Copy evidence
transfers even when a later substitution is duplicable; specialization cannot change
that plan. Value inputs retain their operands' types: an int destination cannot
silently read through a reference. Independently known shared-reference inputs use
the bounded borrowing rules below. They create views, not copied targets. Unknown
T is not a borrowing convention; operand inference cannot turn its value acquisition
into a borrow after discovering a reference-shaped substitution.

Every acquisition requires the usable capabilities its type promises, including
embedded owners and references. This applies equally to a local binding, literal
aggregate, capture, consuming pattern, call, and result. A suspended exclusive
descriptor cannot be parked, regrouped, or moved through an identity helper until
its required access resumes. Copy checks shared usability; it copies no referent.
Physically safe relocation can therefore reject. This deliberate restriction buys
one compositional rule rather than local transport exceptions and recovery clauses.
Completed aggregates and closure environments must also be jointly usable: later
component evaluation cannot invalidate an earlier prepared component and bypass the
check merely because the result is immediately projected instead of bound whole.

| Parameter | Contract |
|---|---|
| `x: T` | Own T, in an immutable local binding |
| `var x: T` | Own T, in a writable local binding |
| `x: ref T` | Own a Copy shared descriptor, not its referent |
| `x: mut T` | Own an affine exclusive descriptor, not its referent |
| `ref x: T` | Acquire a shared descriptor and bind x to its read-only target place |
| `mut x: T` | Acquire an exclusive descriptor and bind x to its target place |

`var` affects the callee's slot only and is not part of callable compatibility.
An immutable binding containing `mut T` may modify T through that descriptor;
replacing the descriptor itself requires a writable slot. `let` is not deep
immutability. Unmarked T parameters do not read-borrow. There are no separate read/mut/take ownership conventions.

`move place` forces transfer and invalidates its source even when Copy. It requires
owned storage: it cannot invalidate a borrowed target, including a Copy target.
Ordinary target acquisition may duplicate; initialized exchange can return its old
owner while leaving borrowed storage initialized. Move bypasses neither readiness,
field-transfer restrictions nor actual loans. Moving a computed owned value forwards
that value. consume fn controls environment invocation, not capture construction.

```vero
fn identity[T](value: T) -> T { value }
fn inspect(data: ref Bytes) { let _ = data.len() }
fn append(data: mut Bytes, byte: u8) { data.push(byte) }
fn normalize(var data: Bytes) -> Bytes { data }
```

### Place-binding leaves

`ref name` and `mut name` bind shared and exclusive target places. Their annotation,
when present, describes the target type: `mut count: int` receives a value of type
mut int and exposes its int target as count. A plain `count: mut int` instead binds
the descriptor. This deliberate distinction puts the access role before the name
and leaves ordinary mutation bodies free of dereference operators.

```vero
fn increment(mut count: int) { count += 1 }
fn relay[origin a, T](mut[a] target: T) -> mut[a] T { mut target }
fn install[T](mut target: T, value: T) -> T { replace(mut target, value) }

var count: int = 0
increment(mut count)
let mut alias: int = count
alias += 1
```

Normalize a borrowed parameter to its reference input before checking its interface,
receiver kind, intrinsic layout requirements or result-origin defaults. The example
increment has the same interface as `fnptr(mut int) -> void`; a wrapper or indirect
call uses the same ordinary value acquisition. The prefix fixes reference kind;
ordinary type inference resolves omitted anonymous target types. It cannot change
shared to exclusive access to satisfy the body.

A single borrowed leaf in a local declaration fixes its initializer's reference
input. `let ref alias = owner` uses ordinary shared-input borrowing. The explicit
mut leaf also requests exclusive borrowing: `let mut alias: T = item` may borrow
writable item:T without repeating mut on the initializer. An already matching
reference initializer is acquired ordinarily; an affine descriptor transfers rather
than silently reborrowing. Otherwise the mut leaf may borrow its written initializer
place only at the requested target type; it does not peel a reference-valued
initializer to invent an exclusive reborrow. Write
`let mut alias = mut deref descriptor` to retain
that parent descriptor. An explicit `ref owner` or `mut owner` initializer remains
valid and keeps its ordinary meaning.

In a pattern, establish leaf inputs after reference-matching adjustment. A ref leaf
requires a shared reference, a mut leaf an exclusive one; acquire it ordinarily and
expose exactly one target layer. Nested pattern leaves do not insert fresh borrows
of consumed head-owned fields. A symbolic unknown T is not reference-shaped because
of later specialization. Prefixes fix access kind; neither inference nor failed
access checking changes a shared leaf into an exclusive one.

The hidden backing descriptor has the leaf's ordinary ownership and cleanup
position, but no replaceable slot is exposed by name. No target storage, temporary
extension or independent lifetime is created. Referents may be unsized because
the reference input is sized. Selection preserves custom-Drop/field-transfer
restrictions: an alias cannot extract an affine reference from an owned Drop
ancestor, but borrowed decomposition can alias its actual continuing slot.

`ref alias` and `mut alias` borrow that target. Plain alias acquires the target
value, not the hidden descriptor: Copy may copy it; affine extraction from borrowed
storage rejects. Assignment replaces initialized target contents; use initialized
exchange to extract an affine value. Shared access clamps nested exclusives, and
all actual readiness, parentage and data/storage dependencies remain in force.
A `var` declaration covering a borrowed leaf rejects. Mixed patterns use let with
var on owned leaves. Ref/mut are leaf modifiers, not arbitrary subtree modifiers;
records write `field: ref name` or `field: mut name`, not additional shorthand.

Targets are selected once. Rebinding the original descriptor, when permitted,
does not retarget an alias. `mut[slot] slot: mut[data] T` exposes the descriptor
slot of type mut[data] T, not T. `mut deref slot` remains bounded by slot; only
initialized exchange can detach the original data reference. Access through a
borrowed closure environment likewise retains its real receiver/storage lease;
consuming an environment does not make borrowed targets owned.

Plain descriptor bindings remain useful for transport, cursor remainders and
reference replacement. Keep them where that is the operation, rather than forcing
every reference into a place binding. An explicit ref/mut self has the same
normalized borrowed receiver kind, not owning-Self or private capture-field privileges.

### Copy and must-use

Copy permits ordinary value copying, not necessarily bitwise copying or independent
storage. Its compiler-defined structural operations are:

- Duplicate scalar bits.
- Duplicate shared reference descriptors without erasing their loans.
- Retain managed backing.
- Compose those operations through fields.

It does not invoke arbitrary user-defined copy constructors or recursively clone
pointed-to objects. Duplication can still copy a large inline representation; it
is not a universal cheapness guarantee.

User records opt in through a checked derive. A custom Drop implementation excludes
structural Copy. An explicit shared wrapper can deliberately share one resource and
release it when the last owning handle ends.

Keep duplicability, shared identity, thread safety, and representation distinct.
Do not require an everyday data/copyability hierarchy. A public conditional Copy promise
is checked against the representation, not assumed because duplication would be
convenient at a call site.

The closed derives are `@derive(Copy, Equal, Debug)`, with any nonempty subset in
that order or another order. Each requested identity must be distinct and supported;
unknown entries reject. `@must_use` remains separate. Copy is compiler-known evidence,
not a user-implementable copying method. A conditional derive follows the stored
field types rather than requiring every phantom parameter to be Copy.

For a rigid T without Copy evidence, two uses that acquire T reject even when every
current caller happens to supply an int. A public `(T: Copy => Copy)` output promise
can expose an existing structural fact; it cannot change an earlier transfer into
an implicit duplication. Explicit deep copying remains an ordinary named operation.

Scalars, shared descriptors/views, function items and pointers are Copy. Exclusive
descriptors and affine List/Box/builders are not. Tuples/arrays compose element Copy.
Option/Result opt in conditionally; anonymous environments compose captures. Opaque
returns expose Copy only through a checked published bound.

`@must_use` is independent of affinity and cleanup. Result is marked. An unused
expression statement whose type is a marked nominal type, or an alias of one, diagnoses;
explicit binding, propagation, return, or discard acknowledges it. The marker does
not propagate through aggregate fields, payloads, or generic substitution: ignoring
a value that merely contains a marked field is not diagnosed, and generic code is
not required to acknowledge an unused value for must-use merely because some
instantiation would mark it.
Affinity alone does not require an otherwise useless binding. Must-use is not proof
of successful finalization or exactly-once use. This leaves an unused aggregate that
contains a marked value undiagnosed by must-use; the separate general unused-value
warning in section 12 covers that expression without propagating the marker.

### Owned record-field transfers

Permit acquisition of an initialized field through statically resolved owned
record/tuple-field edges, rooted in owned local/parameter/temporary/capture
storage. Strict ancestors made partial must have no custom Drop. A whole leaf
with its own Drop may transfer. Copying a Copy field leaves no hole.
Reference, Box, collection-index, variant-payload, or unknown-representation
edges are not owned field edges concealed by automatic dereferencing. Consuming
a variant can first produce an owned record payload. Unknown T may transfer whole,
not be projected without an appropriate declared operation.

A partial owned record retains initialized sibling places, not a usable whole
value. Do not read, borrow, pass, or move the whole until all required fields are
initialized on every continuing path. Moving a subtree removes its ownership;
only whole-subtree replacement restores it. Projecting into a missing ancestor
cannot rebuild it. Moving a zero-field affine record does not restore it vacuously.

Repair requires writable retained storage. Evaluate the RHS first, then resolve
the destination once, check its access and displaced cleanup, destroy the old
initialized contents, and install. No replacement occurs on a noncontinuing
preparation path; completed RHS effects and moves are not rolled back. Conditional
presence is not absence: overwrite destroys an old value exactly on paths where
it exists. Joins and loop backedges preserve initialization and loan alternatives;
repeated extraction without proved repair rejects.

Disjoint fields are disjoint storage, not automatically independent referents or
destructor effects. An extracted result must remain compatible with cleanup of
remaining siblings, including a guard that can write externally borrowed storage.
Fresh temporaries allow owning extraction, not lifetime extension of a borrowed
field. Repeated closure invocation cannot leave environment holes; consuming
invocation may extract genuinely owned captures.

`replace[T](target: mut T, value: T) -> T` replaces initialized storage and returns
its old owner without destroying it. `swap[T](left: mut T, right: mut T) -> void`
exchanges nonoverlapping initialized places. They allocate/clone nothing and
preserve embedded obligations. Both displaced and incoming values must satisfy
ordinary readiness; there is no storage-only exchange entitlement. Embedded origins
remain invariant through continuing mutable slots. A Drop wrapper may replace an
optional field with None before consuming the ready old resource; neither operation
permits borrowed holes. Direct overwrite is different: it destroys the old value,
rather than acquiring it, under that value's actual cleanup requirements.


### Reference inspection

**Value inputs preserve values; shared-reference inputs request views.** Ordinary
binding, value captures and generic identity preserve reference type and identity.
`identity(reference)` transports its descriptor; `identity[int](reference)` rejects
instead of copying its referent. An int annotation cannot select a snapshot. Use
a target binder for routine target access, or deref for an explicit target read.
A Copy target may be acquired ordinarily; an affine borrowed target cannot be
extracted. There is no implicit clone, target-value conversion or exclusive reborrow.

A shared-reference input `ref[a] U` admits the following bounded adjustment. Its
reference constructor must be independently exposed by the declared interface,
explicit type arguments, annotation or expected contract, not discovered by first
inferring an otherwise unknown value input from this operand. Establish independently
known target constraints for the whole inference region first. If U is still an
inference hole, each operand supplies its immediate reference target, or its own
storage type when it is not reference-shaped. Unify those choices jointly; an earlier
operand must not select a deeper view for a later one. Conflicting choices diagnose
in either argument order. With an independently known U, select the first
type-compatible plan in this order, before checking access:

1. Acquire an already matching shared reference ordinarily. Its data dependencies
   are preserved; a new target borrow is unnecessary.
2. For an operand with known safe-reference shells, form a shared view of the
   nearest reachable target whose type matches U. Follow only the shells needed
   for that match; shared shells clamp all nested access. With U still an inference
   hole, use the immediate referent, not a speculative deeper target.
3. Otherwise borrow the operand's own storage if its type matches U. A non-place
   result first occupies its normal anonymous owning temporary. The borrow does
   not extend that owner's cleanup region.

Match types under public equalities and ordinary origin constraints, not desired
trait implementations, Copy eligibility or failed permissions. Once selected, a
plan cannot retry a deeper target or storage borrow after an access error. If no
plan matches, diagnose the type mismatch. Box, managed handles and arbitrary user
protocols are not safe-reference shells.

This applies to independently known shared inputs in calls, function values,
constructors, fields, results and local initializers. A single ref binding leaf
provides such an input; it then names the resulting target. It does not make every
reference-valued expression a target value. Inferred plain `let p = reference`
still binds a reference, and value capture still acquires that reference. A rigid
unknown T keeps its checked plan under specialization. Operand-driven inference
and generic fallback do not reopen a value input to insert borrowing.

```vero
fn inspect(ref data: Bytes) -> int { data.len() }
var data = Bytes.new()
let length = inspect(data)          # Shared input borrows data; no transfer.
let ref view = data                 # Shared target alias, not a Bytes snapshot.
let other = view                   # Reject: Bytes is affine and view is borrowed.
let descriptor = ref data           # Ordinary reference value.
let same = identity(descriptor)     # Preserves the reference type.
```

A named exclusive descriptor transfers in a matching value input. Write
`helper(mut deref descriptor)` to retain it; mut descriptor borrows its metadata
slot and requires that slot writable. Borrowed target names avoid this plumbing:
`fn relay(mut data: Bytes) { helper(mut data) }` names Bytes, not its descriptor.
An explicit move always performs its promised source acquisition before any shared
view of the acquired value; adjustment cannot cancel invalidation or move a target
out of borrowed storage.

Field selection may follow safe-reference shells to a nominal field, not extract
its whole referent. Dot receivers have bounded adjustment; pattern decomposition
follows the tested shape and stops at binding leaves. ref/mut/deref expressions each
select one layer; shared-input adjustment is a separate, declared-input rule.
Every operation evaluates once and preserves shared clamping, actual ancestry,
descriptor-storage leases and backing loans. No adjustment grants affine extraction,
host/device transfer or lifetime extension.

### Call preparation and exclusive activation

Ordinary calls evaluate the callable expression/receiver first, then arguments
left-to-right in written order. Named arguments change positional mapping, not
evaluation order. A pipe instead prepares its explicitly marked argument before
any RHS evaluation, under the same direct-borrow eligibility below. The marker
selects its receiving call; that call need not be the last call in the stage.
An exclusive dot-receiver adjustment or direct outer `mut place` argument
(ignoring parentheses) may reserve for this immediate call. This applies equally to direct and indirect calls, replace/swap, and the implicit
direct target borrow of compound assignment (section 6).

An explicit mut argument requests an exclusive borrow; it does not assert that
its callee actually writes. Requiring that request at a non-receiver borrow site
makes the access change reviewable instead of relying only on signature inspection.
A single mut leaf likewise explicitly requests a local exclusive alias. Shared-input
adjustment does not introduce an unmarked exclusive borrow. These requests add no
runtime operation beyond the borrow and do not replace loan checking.
Passing an already constructed reference is still ordinary value acquisition, not
a fresh borrow request. Nor does absence of mut promise purity: owned resources,
captures and cleanup may carry other effects. The separate dot-receiver adjustment
uses its declared receiver contract.

A reservation is an internal prepared operand, not a first-class `mut ` value.
It freezes the resolved place/address and protects its initialization and identity.
It cannot be copied, inspected, stored, returned, passed to another call, or
captured before activation. Temporary shared reads are permitted; conflicting
writes, moves, replacement, destruction, active exclusives, and other overlapping
reservations are not. Existing shared loans may persist only if they end before
activation. Disjoint field reservations can coexist.

After the callable/receiver and all written arguments complete, check the complete
promised access and activate reservations together. Direct declaration defaults
then execute in the invocation prologue, never by inspecting a reservation value. Address formation does
not acquire the value or grant its capabilities early. Every retained
actual loan must be compatible; copying a descriptor does not erase its referent
loan. Only then are exclusive descriptors delivered and invocation performed.
Nested calls returning references and conditional reference expressions are not
deferred merely because an enclosing call consumes them. A stored descriptor itself is not eligible; an explicit `mut deref descriptor`
is eligible as a direct borrow. A standalone `let p = mut place` creates an active loan. These are
bounded elaboration rules, not a claim that broader safe reservation forms are
impossible.

On a control-flow edge abandoning calls, cancel those calls' reservations before
unwinding their crossed cleanup regions. Preserve reservations of calls that can
still continue, actual descriptor loans, acquired owners, and prepared results.
Run ordinary ordered cleanup, checking its real effects; do not invoke an abandoned
callee or roll back earlier effects. Normal nested-block cleanup during continuing
preparation must respect outstanding reservations. A trap retains the no-unwind
policy. Optimizer aliasing assumptions must not start at reservation formation.

Thus a List[int] supports `items.push(items.len())` and
`push_count(mut items, items.len())`; retaining an overlapping element reference
as another argument rejects. This explicit direct-call eligibility extends beyond
Rust's source-`mut ` rule and needs Vero-specific qualification.

## 3. Borrow types, origins, and loans

`ref[a] T` is shared access; `mut[a] T` exclusive access. Contiguous variable-length
storage has referent type `Slice[T]`; its views are `ref[a] Slice[T]` and
`mut[a] Slice[T]`, carrying an int length.
References refer to initialized, aligned, valid storage under their permission
contract. An empty slice supplies no element, addressable element permission,
or proof that T is inhabited. Dropping a descriptor does not destroy its referent.

`ref place` and `mut place` each create one reference layer; `deref reference`
denotes exactly one target layer.
Borrowing also accepts a non-place operand: evaluate/acquire it into an anonymous
owner in the applicable expression region, then borrow it. Explicit mut creates a
writable anonymous owner, not permission to mutate an immutable named place. Thus `inspect(ref make_value())` and `inspect(ref 1)` keep their temporary owner
through the invocation. mut make_value() likewise borrows its anonymous writable
owner. Root default-initializer owners instead have the invocation-duration regions
specified by [value defaults](#value-defaults-and-call-shape-contracts). Nested blocks
and control heads retain their own regions. This is not use-directed lifetime extension;
the reference cannot outlive that owner, and a binding or numeric literal does not
promote it to static storage. Shared borrowing grants no writable permission.

First-class reference creation checks all access promised by its target type,
not just pointer storage initialization. Only immediate-call reservations defer
that check to activation.
A narrow place need not acquire its suspended whole ancestor. A shared
access path clamps every nested capability to read-only access; it cannot exercise
an embedded exclusive descriptor exclusively, but promised readable data must still
be available. A live exclusive child can prevent that shared readability. Exclusive children
suspend conflicting parent access; shared children suspend writes/exclusive use.
Compatible parent access resumes when children cease to be live. Descriptor
relocation preserves lineage, rather than retargeting children or creating rights.
The whole owner cannot move while a loan into its storage remains live.

### Borrowed parts instead of access views

Public named access views, trait view members, field-set expressions, and narrowed
Drop receivers are not in this baseline. Ordinary narrow references and a library
factory returning split borrowed parts solve the demonstrated helper task without
another access-type system. Construct the parts once per operation, not at each call.
Private owner fields remain private; the factory publishes ordinary borrowed handles
and proves that its returned capabilities are jointly usable.

```vero
struct Work[origin a] {
    pub pending: mut[a] Pending,
    pub accounting: mut[a] Accounting,
    pub config: ref[a] Configuration,
}
fn parts[origin a](owner: mut[a] Processor) -> Work[origin a] {
    Work {
        pending: mut owner.pending,
        accounting: mut owner.accounting,
        config: ref owner.config,
    }
}
```

A message borrowed from pending can remain live across repeated narrow accounting
operations and shared configuration reads. Different field names do not prove
referent or cleanup independence; overlapping actual loans still reject. The owner
cannot move while backed parts remain live. A helper or callback demanding whole
Processor is not equivalent to one accepting accounting/configuration. Acquire the
parts before retaining a borrow that would prevent the factory's whole-owner input.
Late acquisition is not granted private-body permission.

[Associated families](#traits-and-associated-families) express the same split through
abstract Self; [acquisition and retention](#acquisition-retention-and-recovery)
explain reusable mutable state without a separate recovery annotation.
Parts may carry several descriptors, rather than a promised one-pointer restricted
owner. That representation cost and occasional owner regrouping are chosen over
public view identities, containment/disjointness declarations, and special hook
access. Composed resource guards provide cleanup precision under section 8.
This is a scope decision, not a claim that views could never improve a different API.

### Origin syntax and inference

Bind an origin with `[origin a, T]`; apply one with `Family[origin a, T]`.
A reference prefix already selects the origin namespace: `ref[a] T`, `mut[a] T`,
or `mut[a] target: T` for a borrowed-place parameter. The reserved origin static
names static validity. Origin outlives bounds write `origin a: b`; type validity
bounds write `T: origin a`, including in mixed bounds such as `T: Copy + origin a`.
These markers distinguish origin and ordinary type names even when they share a
spelling; no capitalization heuristic or wrong-kind fallback is used.
For example, `fn keep[origin a, a](value: ref[a] a) -> ref[a] a` uses
a lowercase type parameter and same-spelled origin without ambiguity; its type
validity bound is `a: origin a`, not a capitalization convention.
An omitted reference origin, or `ref[_] T`/`mut[_] T`, uses
the inference rules below; generic origin holes are written `origin _`.

`origin a: b` means a outlives b; `T: origin a` means T's embedded borrowing is valid throughout
a. Origins are validity relationships, not owner identities or disjointness proofs.
`origin static` needs actual static storage for an actual borrowed value; a type bound
alone cannot make a local slot static. Type/origin arguments retain all declared,
phantom, and alias-carried requirements even if they have no physical representation.

Input well-formedness supplies its implied bounds. Output origin obligations must
follow from those bounds and declared assumptions; they do not add caller
requirements inferred from a body. Intrinsic layout-kind requirements are fixed
separately by the written interface under section 6. Nominal definitions and alias definitions explicitly bind field/type origins.
Locals may use `origin _`.

In function inputs and results, origin arguments may be omitted independently of
required type/const arguments under [declaration-scoped applications](#declaration-scoped-applications).
Thus `Watched[T]` infers its origin, while `Watched[origin data, T]` uses the named relation.
An origin-only declaration can omit its entire argument list. Each omitted or `origin _`
input origin in a named interface introduces a distinct invocation binder, not an extra explicit call
argument; it does not reuse a nearby named origin. Named origins refer to declared
binders. These rules apply equally to ordinary records/enums, aliases and standard
views; nominal fields and alias definitions cannot introduce unnamed origins.

Resolve omitted and `origin _` result origins from the symbolic interface, not returned
provenance or private call-specific facts. A declared failure type is an owned outgoing
result for layout, validity, dependency and origin-elision purposes too; it cannot
hide a loan of a destroyed parameter or environment. Anonymous literals first complete omissions from an
independently expected callable interface under section 7; the declaration defaults
below apply where that context supplies no relationship. Explicit origins are never
overwritten.

First normalize candidate origins proved equivalent to `origin static` by declared
assumptions and input-implied well-formedness facts: proving an origin outlives
`origin static` suffices, since `origin static` outlives every origin. Do not use output
obligations or body/call-specific facts for this proof. Static candidates do not
compete with nonstatic ones; filter them from both outer-reference candidates and
the count of input parameters contributing candidates. With nonstatic candidates:

- A reference's own origin uses the sole distinct remaining outer origin of explicit
  parameter-reference types after transparent alias expansion. If there is no sole
  outer origin, use the sole distinct remaining expanded input origin.
- A view's or nominal argument's carried origin may use a sole remaining outer borrow
  when that parameter is the only input contributing nonstatic candidates. Otherwise
  it requires one distinct nonstatic origin across the expanded explicit input types.
  This keeps a receiver-only getter concise, without letting an unrelated reference
  win over another data-bearing input. Multiple possible relations require a name.

If no nonstatic candidates remain, use an available implicit shared/exclusive
receiver origin as described below; otherwise use `origin static` if a genuine expanded
input candidate normalized to it. Without either source, require an explicit result
origin. An erased input alias argument is not a source. No general common-bound
selection or new meet origin is inferred from other outlives relationships.

Apply these rules to occurrences inside written output wrappers, not private fields.
An alias argument remains one variable through expansion; if its reference and
carried occurrences cannot use the same default, require an explicit origin. Retained
alias-argument validation terms obey the same rule, without introducing new input
candidates from erased arguments. Finalizing defaults preserves output obligations;
it does not turn them into input assumptions. Explicit result origins override
elision, and an incompatible body never triggers selection of a different default.

An outer origin is not a reference discovered inside a field, Box, or opaque family.
Receivers and equivalent free parameters follow the same rules. Hidden captures are
not candidates. A callable bound, opaque callable bound, or literal with an implicit
shared/exclusive environment receiver uses that receiver's existing fresh invocation
origin when explicit inputs contribute no nonstatic candidates and context has not
already completed the literal's relationship. Static-only labels
therefore do not displace environment lending. If any nonstatic explicit-input
candidates exist, use the ordinary rules above, even when they diagnose or select a
relation the body cannot satisfy. Do not retry with the environment. An owned
receiver or environment-free function pointer supplies no such origin.

This fallback is a receiver-dependent contract, not a claim about the returned
value's actual provenance. Explicit output origins remain authoritative; captured
origins stay fixed and are never inferred as invocation binders. Output bounds
remain obligations, not extra assumptions or restrictions on the invocation domain.
Nested callable contracts have their own invocation/elision scopes: their bound
inputs and receiver do not become enclosing candidates, and their output holes do
not select the enclosing function's inputs.

Thus a Lease getter and an extracted `fn item(lease: ref Lease[origin pool,T]) -> ref T` both
borrow the descriptor's storage. A shared result that must outlive that descriptor
borrow names its independent data origin explicitly. Both
`prefix(data: ByteView, limits: ref Limits) -> ByteView` and
`find(index: ref Index, key: ByteView) -> ByteView` require a named result relation;
matching the view type to an input would wrongly favor the key in the lookup case.
A by-value result can borrow an owner, and a reference can depend on a view's data:
these are declaration defaults, not provenance inferred from result spelling alone.

An independently static candidate cannot limit another source's validity. Thus
`required(doc: ref Document, name: TextView[origin static]) -> TextView` can return a document
view without naming that routine relationship. A local reference to a descriptor
containing static data still contributes its own nonstatic storage origin;
`T: origin static` does not make the local T slot static. Static filtering can change a
previously unambiguous default: with a static reference and a nonstatic by-value
view input, an omitted reference-result origin now follows the latter rather than
the static reference. Write an explicit `origin static` result to preserve independence.
Declared input-bound changes can likewise change an elided contract. Named results
remain the stable choice when an API must retain its relationship through refactoring.

Nested reference origins default independently. For
`slot: mut mut[data] T`, returning `mut mut T` would select the slot origin for
both omissions and need not admit adaptation through the invariant outer referent.
Write `mut mut[data] T` to preserve the inner relationship. Elision never changes
variance or invents a correlation to make the body type-check.

```vero
fn prefix(data: ByteView, end: int) -> ByteView { data.slice(0, end) }
fn field(row: ref Row) -> ref Bytes { ref row.payload }
fn find[origin data](index: ref[data] Index, key: ByteView) -> Option[ByteView[origin data]] { ... }
```

No borrowed local owner, owned parameter destroyed by the function, temporary
capture, or anonymous preparation slot may escape. A temporary can support
immediate expression-local use; retaining its view in a binding does not retain
the temporary. Independently valid copied descriptors and transferred owners may
escape. The syntactic cleanup regions in section 8 determine which immediate use
is possible; neither expected types nor later uses extend them. Lifetime inference
considers all uses, not merely the first initializer.

### Modular call and destruction boundary

Ordinary invocation uses the selected checked interface and caller-local state.
It does not import stronger permissions, identity routes, or effect precision from
a particular private body. Declared type properties and explicitly specified trusted
primitives are interface facts; whole-program optimization is not source permission.

Owning inputs must supply the usable capabilities their types promise, including
possible use/destruction of embedded owners. Shared inputs supply only shared access;
exclusive inputs supply nonconflicting exclusive access. Type abstraction cannot
launder a suspended exclusive descriptor into a callable allowed to exercise it.
No local transport or private transport-only call exception bypasses acquisition,
including generic identity. A narrower operation on a disjoint usable field remains
possible; resolving that place is not acquisition of its suspended whole ancestor.

Ordinary results promise jointly usable capabilities when returned, including
against continuing caller storage that the function could change. A function may
return a child while its stored parent is suspended; it cannot return the suspended
parent while leaving its child in caller storage. Check this promise on every exit,
not by granting callers a particular body's stronger permission matrix. Locals,
aggregate literals, constructors, and initialized exchange obey that same acquisition
requirement; none can smuggle the unusable parent into another carrier.
This result promise makes ordinary lending usable through the declared interface
without a separate transport-only or result-authority annotation. Conditional validity
and entitled lineage are contract obligations, not a private body's extra precision.
A recursive call may preserve actual supplied entitlement under that contract; its
return type alone cannot introduce a supplier or prove physical presence.

Results retain every compatible incoming dependency permitted by their declared
types/origins; they never borrow a dead callee-owned slot. Their jointly usable
exclusive components supply the disjoint minimum required of every implementation.
This does not make continuing caller slots usable while results remain held.
Unknown mutable calls invalidate refinements of tags, contents, and source choices
that their declared access could change, including through caller-reachable slots.
Preserve external lifetime requirements and real loans; invalidating knowledge
is not dropping a dependency. A returned reference may still point to the old
referent after an input descriptor slot changes. No replacement retargets it.

Lending through continuing reference-containing storage is limited by the outer
storage loan as well as embedded validity. `mut[slot] mut[data] T` can lend a
child for slot, not freely export it for data. Copying a stored shared descriptor
preserves its independently valid data origin. Transferring an exclusive descriptor
out through initialized replace can return that whole displaced descriptor with
its declared data origin. This distinction replaces private slot/output lineage
privileges with an expressible ordinary interface.

Generic code may own, choose, store, return, overwrite, and destroy unknown T.
Unknown destruction may use every capability its type permits and invalidate
writable facts. It requires validity through the actual destruction point, not
Copy/static/borrow-free bounds. Calls and cleanup must be compatible with held
results. The universal owning contract rules out inputs whose suspended resources
would require hidden special treatment. Plain descriptor cleanup does not
implicitly dereference. A custom Drop uses its whole typed value and includes all
automatic field cleanup
under the [cleanup contract](#8-cleanup-and-fallible-completion).

A closed inventory of mandatory exclusive descriptors preserves joint compatibility
under interface-permitted whole-descriptor permutations. Identical referent types do
not permit duplication of one affine input or manufacture a parent/child relation by
independently combining possible suppliers. Repeated helpers on two independent
`mut[a] i64` fields accept, including a body that swaps them. Closure requires no
interface-permitted compatible replacement/extraction route that can retain fresh
long-lived children: owned suppliers, writable optional/element storage, reachable
factories, and abstract families must be considered. It is not just a count of fields.
This guarantee is type/interface-derived, never a promise inferred from a harmless
body. Incomplete permutation precision is a compiler limitation.

### Acquisition, retention, and recovery

Recovery follows capability acquisition and actual loan retention, not a `restores`
clause or a universal release promise. An ordinary call may leave a receiver suspended
while a child survives in a result or any continuing storage whose type permits it.
Returning void, ending the call, or destroying one carrier does not end that loan.
No unchanged-data, original-supplier, resource-availability, or external-completion
promise follows from readiness.

For a fresh exclusive invocation on fixed S, newly obstructed capabilities of the
**current** S must remain justified by actual receiver-dependent loans/derivatives.
Once those dependencies truly end, the current typed capabilities are usable again.
This is a consequence to derive from the following operations, not a postcondition
that resets unknown storage to ready:

1. A child lent through borrowed current storage retains its outer storage/receiver
   lease as well as referent ancestry. Copying, returning, wrapping, or publishing
   it preserves those dependencies. Carrier destruction cannot erase descendants.
2. Detaching a ready descriptor through initialized exchange can preserve its long
   data origin. A child of that now-owned descriptor may be independently retained.
   The parent is then suspended and cannot be acquired back into S, another local,
   aggregate, or capture. Plain implicit parent cleanup need not read its referent.
3. Every newly installed value is acquired ready. Direct overwrite destroys the old
   value under its actual cleanup requirements and never retargets surviving children
   or erases their inherited leases. It cannot be used as suspended-value transport.
4. Shared descriptor copies preserve their real data loans without manufacturing
   exclusive authority. Read-only exposure remains read-only through all shells.

This distinguishes a current receiver from storage formerly reached through it.
Replacing a descriptor with a ready spare, publishing a long child of the displaced
parent, and destroying that plain parent can leave the old backing borrowed while
current S is ready. That is legal; reinstalling the suspended parent is not.

A generic lending method has the full domain `Self: origin call`, not the inverse relation
between call and retained data origins. Borrowed-current-storage children cannot be
placed into fixed longer slots just because origins happen to coincide at one call.
An interface explicitly relating a continuing slot to the invocation can allow such
retention; its actual surviving loan still blocks reuse. A generic rejected-item
retry must instead establish that no receiver-dependent holder survives complete
cleanup. Accepted return preserves the actual `Item[origin s]` and its dependencies;
shortening then widening an opaque invariant family is not an admissible repair.

Abstract call/cleanup transitions must preserve these acquisition restrictions,
correlated affine alternatives, storage ancestry, and actual retained derivatives.
They invalidate mutable refinements, not real dependencies. Neither arbitrary
independent slot havoc nor unconditional readiness on return/Drop is correct.
These rules require location-sensitive checking at the retry edge and remain an
implementation/semantic qualification obligation, not a whole-language proof.

### Storage and variance

Derive origin-only variance from all stored positions, including private fields,
callable invocation domains, and bounds. Physical type identity, const arguments,
representation, readonly exposure, and actual loans do not change by adaptation.
Shared references/slices are covariant where their contents permit it; exclusive
reference/slice origins may shorten, but their referent/element types are invariant.
Owned fields, List, Box, and arrays propagate stored relationships. Callable inputs
are contravariant, outputs covariant, subject to complete domain/access checks.
Mixed polarity is invariant. Methods are not stored negative occurrences.

An owning List of long views may transfer as a List of shorter views because the
old owner becomes unavailable. A continuing mutable slot cannot be retyped to
accept shorter elements. Shared exposure does not erase an invariant interior
position. Custom Drop and nominal affinity alone do not impose invariance; their
actual type requirements still apply. Phantom requirements survive adaptation.

Under fresh destination invocation binders, destination assumptions must imply
all source requirements, including input-implied outlives constraints. Then prove
input access and result guarantees. Matching polarities or independently well-
formed endpoints are insufficient. A source `for[origin call] fn(ref[call] ByteView[origin short])
-> ByteView[origin call]` may rely on `origin short: call`; changing its input to a longer view
cannot admit calls lacking that premise. Bound and free origins stay distinct.

Associated-family projections are invariant in opaque arguments unless declared
equality normalizes them to a type with known variance. Do not specialize a public
family's variance from a favorable implementation. Nominal/opaque derived variance
is published checked interface information; changes must be visible to clients,
even when caused by private representation changes.

Ordinary clear retains a collection's type obligations. Whole replacement,
destruction, or proved end of use can release them. Allocation-preserving origin
reset and exposure-specific retyping through invariant components are not next-core
APIs; do not implement them as privileged clear behavior. For self-referential
owner-plus-view storage and pinning, see the [scope boundary](#deliberate-boundaries).

## 4. Nominal data and ordinary containers

Records have named fields; enums have empty, positional, or named payloads.
Tuples `(A, B)` are structural products; `(value,)` is a singleton tuple and
`()` is the empty tuple, with type `void`. Tuple fields use decimal positional selectors such as `pair.0`, checked
against the tuple's statically known arity. A selector consists of decimal digits,
not an expression, radix literal, or floating literal. Chained selectors associate
left: `nested.0.1` means `(nested.0).1`; lexical float recognition must not merge
those selectors. Ordinary `1.0` remains a floating literal.
Variant constructors and record constructors acquire their inputs using ordinary
value rules. Named initializers evaluate in written order; record/tuple fields are
destroyed in declaration/position order. A record-valued variant remains useful
without requiring a wrapper for every multi-value result.

Aliases are transparent and preserve bounds, privacy, Copy and cleanup. Recursive
alias expansion rejects; recursive data uses nominal identity. Recursive references,
Lists, and Boxes are allowed with finite inline layout and valid recursive borrow
schemas. Unbounded inline layout is invalid. Type normalization and native instance
finiteness are separate obligations in section 6.

`Array[T, N]` owns N inline initialized elements; N is an int const parameter.

Array literals [a,b,c] evaluate left-to-right. [value;N] evaluates value once and
requires Copy even at zero length. Array[T,N].from_fn(factory) uses an exclusive
callback fn(int)->T and returns Array[T,N]. The fallible try_from_fn counterpart
accepts fn(int)->Result[T,E] and returns Result[Array[T,N],E]. Visit indexes in
ascending order; on failure protect the actual E, destroy the initialized prefix
in ascending order, then clean the acquired factory. No later callback runs.
Both constructors acquire the factory even at zero length but never invoke it;
no elements exist. Neither implicitly lifts an arbitrary callback's output.

Array moves, borrowing, indexing, and cleanup use the same rules
as other owned data; no heap allocation is implied by the type. Array/list element
cleanup runs in increasing current logical-index order, before relinquishing the
owner's storage ownership.

`List[T]` owns contiguous initialized elements; `Box[T]` owns one indirect value.
`Box[T].new(value)` is the fatal-allocation convenience; `.try_new(value)` returns Result[Box[T],(T,AllocationError)], preserving the actual
uninserted T on refusal without
allocating the error. `.as_ref()` / `.as_mut()` borrow its initialized T through the
receiver; `.into_inner()` consumes the Box, transfers T, and relinquishes its storage
ownership without destroying T. Normal Box destruction destroys T before relinquishing
that storage ownership. Neither operation promises a distinct allocator call or immediate
physical reclamation; [hosted storage optimization](#optimization-effects-and-hosted-storage)
preserves logical ownership and observable destruction.
There is no user-defined dereference protocol or automatic owning extraction through
Box. Zero-sized payload allocation may be elided, not logical ownership/cleanup.
Their descriptors do not imply per-element boxing. The exact aliases are
`type Bytes = List[u8]`, `type ByteView[origin a] = ref[a] Slice[u8]`, and
`type ByteViewMut[origin a] = mut[a] Slice[u8]`.
Their actual implementation migration must remove dedicated type-policy exceptions.
`List[T].new()` returns an empty owner without allocating or requiring T:Copy;
`Bytes.new()` is the same constructor through the alias. Layout, length, capacity,
and allocation arithmetic are checked before addresses are formed. Zero-sized elements retain logical count
and destruction obligations, bounded by int rather than payload allocation.

Allocator selection is owner policy: matching allocation/deallocation and any
retained allocator lifetime travel with the owner. Hosted construction uses a
default allocator without plumbing it through unrelated signatures. This baseline uses the hosted default: `List[T]` and `Box[T]` have no exposed
allocator parameter. Custom allocator traits, policy parameters, and freestanding
storage are excluded rather than left as unresolved parts of these signatures.
Prefer inline owner metadata rather than an additional heap allocation for a
container descriptor; qualify this during runtime migration, not by claiming
current opaque handles already provide that cost model.

| Operation | Intended contract |
|---|---|
| `List[T].new()` | Empty initialized owner, no allocation or element construction |
| `len()` | O(1), int; shared receiver of the owner or sequence referent |
| `container[index]` | Bounds-checked element place; value reads require T:Copy, borrowing does not |
| `get(index)` / `get_mut(index)` | Optional shared/exclusive element reference borrowing the owner or sequence referent |
| `view()` / `view_mut()` | Shared/exclusive slice of initialized storage, under the receiver contracts below |
| `slice(start,end)` / `try_slice(start,end)` | End-exclusive shared view; trap/typed failure, under the receiver contracts below |
| `container[index] = value` | Bounds-checked initialized replacement; destroy old value, with ordinary RHS-first evaluation |
| `push(value)` | Transfer one item, possibly allocate; fatal allocation convenience |
| `try_reserve(additional)` | Typed refusal/overflow; preserve owner, contents, capacity on failure |
| `try_push(value)` | Result[void,PushError[T]], returning actual uninserted value on failure |
| `try_extend_from_slice(source)` | List-only bulk Copy insertion; reserve the whole addition before changing contents |
| `remove(index)` / `swap_remove(index)` | Bounds-checked owned extraction; shift the suffix / fill the gap with the last element |
| `clear()` | Destroy elements under existing type/origin obligations; do not retype storage |

Length/capacity-changing operations are List operations, not Array or slice methods.
Array always owns N initialized elements; slices own no elements. remove and
swap_remove return the selected T, allocate/clone nothing, and destroy no T inside
the operation. remove shifts later owners in order; swap_remove moves the last owner
into the gap unless the selected element was already last. Bounds failure traps
before changing the container. Indexed initialized replacement destroys the
displaced T instead; replace through an exclusive element reference returns it.

Slice[T] is a variable-length contiguous referent, not an owned descriptor type.
Its element type must be Sized. Shared and exclusive views are ordinary
`ref[data] Slice[T]` and `mut[data] Slice[T]` references. Their inline descriptors
carry an address and int length; they own no elements. Slice has one method
interface, with ordinary reference receivers:

```vero
impl[T] Slice[T] {
    pub fn len(self: ref Self) -> int
    pub fn get[origin s](self: ref[s] Self, index: int) -> Option[ref[s] T]
    pub fn get_mut[origin s](self: mut[s] Self, index: int) -> Option[mut[s] T] {
        if 0 <= index and index < self.len() { Some(mut self[index]) } else { None }
    }
    pub fn view[origin s](self: ref[s] Self) -> ref[s] Self
    pub fn view_mut[origin s](self: mut[s] Self) -> mut[s] Self
    pub fn slice[origin s](self: ref[s] Self, start: int, end: int) -> ref[s] Self
    pub fn try_slice[origin s](self: ref[s] Self, start: int, end: int)
        -> Result[ref[s] Self,SliceError]
    pub fn split_at_mut[origin s](self: mut[s] Self, mid: int)
        -> (mut[s] Self, mut[s] Self)
}
```

An indexed value read requires T:Copy; a borrowed element does not.
get/get_mut return None unless 0 <= index < len, without forming
an element address. Slicing requires 0 <= start <= end <= len; try_slice returns
Err(SliceError.Bounds) on failure, with no input borrowing. Empty slices are valid but
provide no element permission. Shared access cannot call exclusive methods.
ByteView uses this same interface at u8, not a separate lifetime policy.

Dot calls reborrow the sequence referent through the reference, not the reference
variable's metadata slot. Thus an immutable binding holding an exclusive reference
can call get_mut or split_at_mut; var is needed to replace the reference, not mutate
its elements. Results can retain the incoming data origin when that referent loan
permits it. Helper extraction needs neither a consuming getter nor a writable local:

```vero
fn element_mut[origin data, T](data: mut[data] Slice[T], index: int)
    -> Option[mut[data] T] {
    data.get_mut(index)
}
```

Reborrowing does not lengthen a short view or erase its incoming ancestry. In
particular, access through `mut[slot] mut[data] Slice[T]` retains the actual
continuing reference-storage lease; it cannot export a child freely for origin data.
A shared path cannot exercise an embedded exclusive capability exclusively.
Array/List methods still borrow the owning receiver's storage: view takes ref[s] Self
and returns ref[s] Slice[T]; view_mut takes mut[s] Self and returns mut[s] Slice[T].
TextView's value receivers in section 10 preserve their independently carried data origin.

The [view witnesses](design-witnesses.md#shared-view-results-and-descriptor-storage)
include direct, wrapped, and function-value calls and distinguish backing-owner
loans from actual reference-storage leases. Indexing and getters agree about
referent dependencies, not evaluation timing: method preparation reborrows its
selected receiver before arguments run. Place indexing reads current metadata after
index effects. Neither form retargets an already returned reference.

Index syntax `container[index]` denotes a checked element place. Acquiring Copy
T copies; use `ref container[index]` or `mut container[index]` for borrowing. It
cannot implicitly move an affine element out, clone it, or create a hole. Evaluate
the base first, then the index, once each. For a place base, resolve and retain its
place identity under ordinary place/access rules; keep its containing storage
stable while evaluating the index. This does not acquire or borrow the whole
container's contents. After the index completes, require initialized storage and
use that place's then-current contents for bounds checking and element-address
formation. Do not retain an old List buffer pointer/length across index effects.
The same rule reads a slice reference's current metadata at this point, not an
earlier snapshot. A non-place base produces an ordinary temporary owner in the
existing full-expression region under section 8; indexing adds no cleanup boundary.

For plain assignment, prepare the RHS first, then evaluate that indexed destination
in base-before-index order. Compound assignment instead resolves and reserves the
place before its RHS under section 6, using the same base/index rules. An exit skips
all unstarted later steps without rolling back completed effects. Existing loans
still constrain mutation and final access. Indexing itself creates no reservation;
an enclosing direct `mut place` call argument keeps its ordinary eligibility.
Initially indexing is for array/list/slice storage; no user-defined indexing protocol
is introduced. The [indexed-place witness](design-witnesses.md#indexed-place-evaluation-and-tuple-selectors)
distinguishes reads from assignment and checks state changes during index evaluation.

Indexing an owned array/list borrows that owner's storage; indexing through a slice
reference accesses its referent, preserving every incoming ancestor dependency.
Neither direct indexing nor a getter adds a loan of an independent local reference
slot merely to retain its metadata. Actual loans inherited through stored references
remain. Element loans prevent conflicting replacement, movement, growth or
destruction. Different dynamic indexes alone do not prove independence.

split_at_mut requires 0 <= mid <= len, otherwise traps before forming child addresses.
It reborrows regions [0,mid) and [mid,len), jointly usable with invariant T and all
incoming ancestry. It allocates nothing and neither clones, moves nor destroys any T.
Empty endpoints are valid; zero-sized elements retain distinct logical positions
even when numeric addresses coincide. Empty regions provide no element permission.
The parent is suspended for conflicting use while children remain live; ordinary
plain-reference cleanup need not dereference it. There is no separate consuming
lookup or split API. Ordinary value arguments still transfer exclusive references;
write `helper(mut deref data)` to retain a parent through a free-function call.

A source mutable iterator takes its ready remainder out of Option with replace,
splits off one element, borrows it through get_mut, and reinstalls only the disjoint
tail. The suspended head and whole references may undergo plain implicit cleanup,
but must not be acquired again while returned children remain needed. The continuing
iterator never contains the old whole reference.

PushError[T] is an ordinary public-field record `{ item: T, error: AllocationError }`
without its own Drop. On success the prepared item belongs to exactly one list
element; on failure to exactly one error payload. Error packaging neither allocates
nor destroys T. All required payload/metadata allocation precedes publication;
reservation covers promised subsequent insertions, including zero-sized metadata.
Refusal leaves capacity/contents unchanged. Argument effects and later user Drop
are outside the operation's no-destruction promise. OS termination is not recoverable
allocator refusal. Error recovery cannot require Copy or static T.

Capacity requests require nonnegative additional counts; a negative request traps,
including on try_reserve. A valid positive request that exceeds int.max, rounded
layout limits or available allocation instead reports recoverable refusal. Detect
that refusal without first performing overflowing primitive arithmetic. At logical
length int.max, try_push returns its actual uninserted item even for zero-sized T.

try_reserve(additional) leaves length unchanged and checks length/capacity arithmetic
before allocating. If existing capacity covers the addition, it succeeds without
allocation or changing capacity. Otherwise all required payload/metadata reservation
succeeds before publication, or refusal preserves the original allocation, capacity,
and initialized contents. Relocation transfers existing elements without invoking
their Drop hooks. Covered subsequent pushes require no further allocation while
that capacity remains available and intervening insertions have not consumed the
reserved space. This is a public reservation
contract, not an assumption about a particular growth factor.

A List also provides ordinary fallible bulk copying:

```vero
impl[T] List[T] {
    pub fn try_extend_from_slice[origin src](self: mut Self, source: ref[src] Slice[T])
        -> Result[void,AllocationError] where T: Copy
}
```

Preflight the full source length with try_reserve, then append copies in increasing
source-index order. On refusal, destination contents/capacity and source are unchanged;
no prefix was inserted. On success, the old prefix is unchanged and the new suffix
contains exactly those copies. Empty input succeeds without allocation. No element
Drop or user callback runs inside this operation; argument effects and later cleanup
remain ordinary. Copies preserve T's actual embedded borrowing, including previously
inherited storage leases, without adding a loan of a source element/descriptor slot
merely to copy T. Mutable-call refinements still follow the ordinary interface rules;
the failure guarantee does not introduce a body-derived borrowing postcondition.

This is a source-composable reservation-and-copy loop, not a builtin-only transport
privilege or a claim that arbitrary Copy values use one raw memcpy. Bytes inherits
the method as List[u8]. Copy is necessary because shared source elements are duplicated;
affine owned elements instead require explicit ownership transfer. A source view into
the destination still conflicts at exclusive receiver activation, even when its
metadata is Copy. Self-range duplication and fixed-buffer output keep their distinct
algorithms; this API neither erases overlap nor silently allocates a temporary source.

### Managed values and controlled storage

Provide two complementary library layers:

| Convenient values | Controlled owners |
|---|---|
| Text | Byte/text builders |
| Persistent Seq and maps | Affine buffers and tables |
| Shared[T] | Box[T] |
| Owning text ranges | Borrowed slices |

Reusable collections can require duplicable elements. General owning containers,
inline options/results, and fixed-size aggregates must still accept arbitrary
resource types; managed-data convenience must not constrain all generic storage.

- Records remain inline unless their fields select indirection.
- Recursive datatypes do not become silently boxed.
- A builder's capacity guarantee cannot be invalidated by implicit sharing.
- Recovering unique backing is explicit.
- Retaining a small range may retain a large allocation.

For example, sharing can be selected at the branching boundary:

```vero
@derive(Copy)
enum Expr {
    Name(Text),
    Pair(Shared[(Expr, Expr)]),
}
```

Algorithms reuse expressions through ordinary acquisition. The representation
author chooses where allocation and sharing occur; constructors can encapsulate
that choice without making every recursive helper manipulate handles.

### Allocation policy

Support two explicit library contracts:

- **Hosted conveniences:** documented fatal-on-OOM allocation, keeping ordinary
  programs straightforward.
- **Recoverable allocation APIs:** explicit fallible operations under the same
  recorded allocator policy, with recovery of actual owners and progress.

These policies do not change between debug and release builds. Recoverable refusal
must be representable without another successful allocation. Where an insertion
promises to return an uninserted owner, it returns the actual owner.

Sharing is not a substitute for compact storage. A cached seven-byte selection can
retain an entire 8192-byte document. Independent copies or compaction remain needed
when the application requires small retained storage or unique old-buffer recovery.

### Managed backing and recovery

Select reference counting, not tracing collection, for the initial managed values.
A strong handle retains its backing; releasing the last strong handle immediately
runs payload cleanup and releases that backing through its recorded allocator.
Nested destruction follows the ordinary specified field order. It is not deferred
to an unspecified collector, worker, or later allocation. Count overflow traps
rather than wrapping. Duplication allocates no backing and calls no user copy hook;
its retain may still require an atomic operation. Stack exhaustion has the fatal,
no-unwind policy rather than a recoverable destructor channel.


The managed root owns one T; each Shared[T] handle owns a strong claim on that root,
not a duplicate T. A handle is Copy without T:Copy. Shared.new first acquires a ready T.
Acquiring a handle requires its shared capabilities, not an exclusive acquisition
of the hidden payload. Borrowing the payload ties that borrow and its descendants
to a live strong handle, including real stored-descriptor leases. A weak handle is
not such a liveness guarantee.

Release is a trusted conditional cleanup operation: only the last strong release
runs T's ordered cleanup. A live root borrow keeps a strong handle alive, so another
handle can be released without destroying that borrowed payload. Unique extraction
succeeds only when no other strong claim survives; together with the source handle's
ordinary borrow check, that establishes a ready owned T on success. It does not
silently remove a child loan or restore a suspended payload. Weak upgrades race
through that same atomic transition and cannot revive an extracted payload.

Track the root's embedded origins and possible T-cleanup uses through every handle.
Last release may publish a borrowed resource into continuing storage exactly as T's
Drop could. Ending a handle, or even the root, is not unconditional loan release.
These are primitive checked root/claim/lease transitions, not private-body privilege
or a user-defined Copy hook. They must be resolved before native emission.

Shared[T] exposes only a shared borrow of T, including the ordinary clamp on
embedded exclusives. It does
not provide mutation of an aliased T or ownership of T through a borrowed handle.
The trusted retain/release primitive is the explicitly contracted managed exception;
user records compose it through ordinary fields and checked derives, not custom
implicit-copy implementations. Generic handle cleanup follows this conditional-root
contract, not unconditional destruction of an inaccessible T.

```vero
impl[T] Shared[T] {
    pub fn new(value: T) -> Self
    pub fn try_new(value: T) -> Result[Self,(T, alloc.AllocationError)]
    pub fn as_ref[origin a](self: ref[a] Self) -> ref[a] T
    pub fn try_unwrap(self: Self) -> Result[T, Self]
    pub fn downgrade(self: ref Self) -> Weak[T]
    pub fn ptr_equal(self: ref Self, other: ref Self) -> bool
}
impl[T] Weak[T] {
    pub fn new() -> Self
    pub fn upgrade(self: ref Self) -> Option[Shared[T]]
}
```

Here alloc denotes std.alloc. try_new returns its actual uninserted T on allocation
refusal without allocating the error; new is the fatal hosted convenience.

Weak[T] is also Copy without T:Copy, retaining only its control block. Weak.new()
creates an empty weak handle without allocation or a T. It does not keep T alive.
Shared.downgrade borrows a strong handle to create a weak one. An upgrade either
returns a new strong handle to the
same live allocation or None. The control block survives until the last weak handle
ends. Strong cycles are not collected and can retain resources indefinitely; weak
edges or explicit cycle breaking are the application's responsibility. Weak upgrade
and strong-count changes are synchronized. Ownership counts are atomic; this does
not synchronize payload mutation or make arbitrary T safe to send or share.
Concurrency APIs and their transfer proofs remain a later qualification boundary.

Consuming `try_unwrap` returns the actual T when the caller owns the only strong
handle; otherwise it returns the actual unchanged strong handle as refusal data.
Because Shared[T] is Copy, write `(move shared).try_unwrap()` to relinquish a named
handle. Calling `shared.try_unwrap()` instead acquires another handle and preserves
the original, so uniqueness cannot be assumed. A freshly returned handle flows
directly into the consuming operation without an extra duplicate.
An outstanding weak handle need not prevent extraction: it cannot upgrade after
extraction wins the strong-count transition. A live borrow of the consumed handle
still blocks consumption. No implicit copy is a fallback for failed uniqueness.
An explicitly copying extraction is a different operation and requires T:Copy or
another explicit copying capability.

Text is immutable validated UTF-8 backed by shared bytes. Its owning ranges may
retain the whole backing allocation. Seq[T] requires T:Copy; persistent maps require duplicable keys/values. They share
immutable nodes. Duplicating a root does not traverse its elements; updates may
copy a path and duplicate affected values. Arbitrary-resource collections instead
use affine List/table storage or explicit Shared elements. Updates and compaction are
explicit library operations with allocation and traversal contracts; their internal
reuse cannot change any old value. Shared identity is separate from value equality.

Builders and buffers remain affine, mutable, contiguous owners. Freeze consumes the
builder and may transfer compatible backing into a managed value without copying;
its contract states validation, allocation and failure. Thawing does not silently
copy: unique recovery either succeeds with the actual backing or refuses with the
actual managed value. A range must cover the complete backing accepted by that
conversion; uniqueness alone does not turn a seven-byte range into a whole-buffer
owner. A named Copy value must be moved into recovery. Copying conversion has a
separate name. A reservation belongs
to the affine owner and cannot acquire aliases merely because a later operation
would find COW convenient.

The text reload witness therefore has two deliberately different operations:
retain an owning range when retaining the old allocation is acceptable; copy the
seven selected bytes into independent backing before replacing the document when
recovering and mutating the old 8192-byte allocation is required. Duplicating a range
never upgrades the first contract into the second.

## 5. Matching, destructuring, and control flow

Match follows ordinary acquisition and references rather than separate read/move/mut
modes:

| Form | Meaning |
|---|---|
| `match value` | Acquire value: Copy or ownership transfer |
| `match ref value` | Shared inspection, borrowed payload bindings |
| `match mut value` | Exclusive inspection, exclusive payload bindings |

Evaluate the scrutinee once and acquire its value ordinarily, including any
reference descriptor. Thus `match reference` transfers an exclusive descriptor;
`match mut deref reference` explicitly reborrows when the original must remain usable.
A whole-binding or wildcard pattern does not implicitly dereference that value.
In particular, binding an `mut mut T` preserves both reference layers, rather
than selecting T or silently reborrowing the original descriptor.

Reference adjustment is pattern-directed. A test or decomposition peels safe
reference shells only as needed to reach its tested shape, selecting borrowed
inspection before nominal dereference and preserving ordinary projection loans.
Stop at each binding leaf: through a borrowed parent it lends that current place,
including scalar Copy fields and stored descriptors. A field of type `mut[data] T`
therefore binds as `ref[slot] mut[data] T` through a shared parent, or
`mut[slot] mut[data] T` through an exclusive parent; it is not flattened to T.
Copying out shared descriptor contents retains their independent data origin;
exclusive slot lending still retains its real storage lease. Every shared shell
clamps nested access read-only. Apply the same recursive adjustment to declaration,
conditional, and yielded for-item patterns, not a separate match-only mode.
Reference matching never extends a temporary or changes acquisition by specialization.
`match move value` explicitly forces transfer; `match mut value` borrows the
written place. Neither introduces an extra matching mode.

Patterns are `_`, a binding name, a writable binding leaf `var name`, a
[place-binding leaf](#place-binding-leaves) `ref name` or `mut name`, tuples,
`Record { field, renamed: pattern, .. }`, qualified empty variants such as
`Option.None`, positional variants such as `Enum.Pair(left, right)`, named variants
such as `Enum.Named { item: pattern }`, bool literals, integer literals (including
[scalar byte literals](#scalar-byte-literals)),
inclusive integer ranges `low..=high`, and alternatives `pattern | pattern`,
recursively. A bare name binds; an empty variant pattern uses its qualified path
or the contextual `.Case` form below. Prelude constructor calls such as Some(item)
resolve ordinarily. There are no
reference-constructor, floating/text, open-ended range, array/slice, or `@` patterns.
A ref/mut leaf requires the corresponding reference input and binds its target;
it does not recursively match a reference constructor or direct reference
adjustment to peel further layers. `..` is
record-pattern remainder in that context; range expressions are separate. `|` is not the
bitwise operator. Declarations without an else, for loops and catch handlers require
irrefutable patterns; declarations with else, match, if-let and while-let admit
refutable patterns.

A binding leaf that shadows a named value constant or const parameter emits a
default-on warning: it binds a new local, never tests that constant's value. Resolve
the nearest visible declaration before introducing the pattern's bindings; do not
use capitalization or search hidden outer declarations. Apply this to explicit,
shorthand and writable binding leaves in every pattern context. Named-constant
patterns are not included; use an ordinary equality condition or a match guard with
a differently named binding when a constant comparison is intended.

Also warn when a let/var declaration with else, if-let, or while-let has a pattern
proved irrefutable for its scrutinee type, unless that type is proved uninhabited.
Use the definition's public type facts, not a private body, favorable specialization
or runtime-value prediction. Ordinary declarations without else and for patterns
need no such warning. These warnings do not change binding, ownership, cleanup,
reachability or source acceptance; unreachable else blocks remain checked. Report
written source once, not each loop replay or expanded alternative, and combine
overlapping causes rather than repeat the same warning.

An alternative pattern matches when any alternative matches. Every alternative
binds exactly the same names with the same per-name types, binding permissions,
and value-versus-place binding kind. Place aliases also retain their input reference's
access and origin/lease contract; equal target types alone do not make alternatives
compatible. Ordinary acquisition and reference-matching obligations still apply. A missing name or changed per-name contract
diagnoses; written binding order may differ. Only the selected alternative runs its
acquisition and residual-discard plan. Named locals initialize in that alternative's
written order and clean up in reverse order, so both binding cleanup order and
siblings discarded by different alternatives may differ. Check every alternative's
cleanup against retained results; a shared arm body does not erase these paths.
Alternatives form ordered complete candidates. Without a guard, the first matching
candidate acquires its bindings; a nonmatching candidate acquires, moves, and destroys
nothing. Alternatives nest inside tuples, records, and variant payloads, with | binding
looser than those forms; an alternative used as a record-field or positional payload
pattern is parenthesized, as in `Record { field: (A | B) }`. Nested choices in an
earlier written subpattern vary more slowly: `(A | B, C | D)` considers AC, AD, BC,
then BD. This specifies selection order, not mandatory textual/code expansion.
Overlapping alternatives are allowed, not duplicate-arm diagnostics; guards below
participate in selecting the first successful candidate.

An inclusive range pattern `low..=high` matches an integer scrutinee in the closed
interval, using the scrutinee's fixed-width or size type. Both bounds are fixed
integer literal patterns of that type, including a negated signed literal.
A scalar byte literal has fixed type u8 in a pattern or range bound too, after
ordinary reference-matching adjustment. It can constrain an unresolved local
scrutinee to u8, not retype a selected int/u16 or rigid generic T. A numerical bound
paired with a byte bound receives ordinary u8 context. `low > high` is an empty
range. Ranges bind no names, admit no floating values, and have no open-ended forms. A size-typed integer match still requires a final
wildcard/binding because its width is target-dependent. Ranges and alternatives
participate in ordinary first-match selection and reference matching. An
alternative pattern is irrefutable only when its alternatives jointly cover the
scrutinee type, and a range is irrefutable only when its interval covers that type;
a size-typed range is never irrefutable. Declarations without else and for accept
alternatives/ranges only under those irrefutability conditions.

A local declaration starts with `let pattern` or `var pattern`. The former defaults
its owned named leaves to immutable; the latter makes all of them writable and
rejects place-binding leaves, whose permissions come from their reference input. Within a
pattern, `var name` makes that leaf writable without creating another binding or
acquisition: `let (var left, right) = pair` makes only left writable. Bare leaves in
match arms, if-let, while-let, for and catch patterns default to immutable. Thus write
`Some(var item)` in an arm or conditional pattern, `for var item in items` for a
writable iteration binding, and `Record { item: var item, tag }` for mixed
record bindings. There is no nested `let name` override or arbitrary subtree
modifier. Conditional forms remain `if let` and `while let`, not `if var`/`while var`.
A `var name` leaf requires a binding name; `_` and `..` introduce no local.

Writability controls the new local slot only. It does not change acquisition,
readiness, origins, or the types supplied by reference matching. A writable ref T slot
still cannot mutate T; an immutable mut T slot can mutate T but cannot replace its
own descriptor. Owning decomposition requires visibility for explicitly selected
fields. Only strict ancestors made partial by field transfers must be hook-free.
Copy bindings leave their source fields initialized. A whole Drop-bearing leaf may
transfer or be discarded. Named leaves become locals in written pattern order,
independently of writability; owning decomposition does not retain the source
aggregate for repair as selective field transfer does.

Wildcard/remainder components are deliberately discarded, not secret scope-long
bindings. Residual initialized components are destroyed at completion of the
selected pattern, in their ordinary aggregate cleanup order, before the arm body
or following statement. An intact owned custom-Drop ancestor is destroyed whole:
run its hook, then clean its post-hook fields. Do not separately discard its
omitted fields before the hook or skip it because every field was copied. Copying
fields does not restore their owner to its consumed source place.
`let _ = expression` explicitly discards at that full expression. A named `_guard`
retains a resource to lexical cleanup; `drop(value)` explicitly consumes a value
through the ordinary owning contract. A borrowed
wildcard never destroys a referent. Discarded-component cleanup must be compatible
with named extracted results. This changes current anonymous-binding timing and
requires deliberate caller/test migration.

Arms are exhaustive and do not fall through. An arm uses => expression or
=> { statements; tail }; expression arms are comma-separated. Both retain the same
pattern scope, cleanup and ordinary expected-result preparation. Test candidate patterns
without provisional binding transfers or destruction; only a completely selected
pattern acquires its bindings and disposes of ignored components. A failed attempt
leaves the scrutinee initialized for later candidates; guard effects and retained
loans still constrain its usability. A final wildcard
or whole binding covers remaining cases; duplicates and later arms diagnose. Exhaustive
named arms retain diagnostics when a variant is added. A zero-arm `match value {}`
is exhaustive only when the scrutinee is proved uninhabited; it has no continuing
edge or dummy result. A merely unknown generic T is not such a proof. Impossible
written arms still undergo source checking but contribute no continuing type/state.

An arm may carry a guard: `pattern if condition => { body }`. The bool condition is
evaluated after the pattern matches but before its bindings are acquired or ignored
components are destroyed. In the guard every pattern binding is a shared place, not
an owned value: reading a Copy binding, borrowing it, and receiver-borrowing methods
are allowed; moving, consuming, replacing, or mutating it diagnoses. An exclusive
payload binding under `match mut ` is read-only in the guard. The names keep their
prospective body-binding types; shared-place access does not change a T binding's
type to ref T. An owning binding's guard view aliases the actual matched storage.
A borrowed descriptor binding instead exposes a provisional reference view: borrowing
its descriptor slot is limited to that guard attempt, without promotion into the body.
A place-binding leaf views the actual target read-only during a guard, with its
prospective target type and real reference/storage dependencies. It does not acquire
its backing descriptor until selection and cannot add an artificial guard-slot lease
or detach an exclusive descriptor stored in the matched value.
Dereferencing the view addresses the real matched place; a borrow of that place
retains its actual head/owner and stored-descriptor leases, not an artificial lease
on the provisional slot. This does not detach an exclusive descriptor stored in
the real payload. Ordinary shared-descriptor copies retain their real data origins.
Freeze the bool result, then finish guard-expression cleanup. A false guard continues
to the next candidate in the same arm; after all candidates fail, continue to the next arm. The scrutinee
remains whole and no pattern bindings are acquired, but side effects, outer-owner
moves, and surviving loans from the guard or its cleanup remain. They constrain
later attempts, binding acquisitions, and discards. A true guard completes selection;
acquire that candidate's bindings and run its residual disposal and body under those
dependencies. Cleanup cannot turn a true guard into another selection attempt.

An overlapping candidate may therefore evaluate the same guard again. Do not merge
those evaluations merely because candidate shapes or binding values coincide; a
repeated outer-owner move must satisfy ordinary initialization rules. Failed attempts
clean only their guard temporaries, not pattern owners. Guarded arms do not contribute
to exhaustiveness, so an unguarded arm or wildcard must cover every remaining case; a guarded arm is not a duplicate of the
same unguarded pattern, and the unguarded arm remains reachable. Guards belong to
`match` arms only, not `let`, `for`, `if let`, `while let`, or catch. An or-pattern guard
uses each attempted candidate's common binding names.

### Early-exit declarations

`let pattern [: Type] = expression else { ... }` and the corresponding `var`
declaration admit a refutable pattern. The else block must have no continuing edge:
return, break/continue to an enclosing loop, propagation, or divergence must leave
before the following statement. Check that property from the ordinary structural
control flow and public inhabitation facts, not a private body's apparent behavior
or a favorable instantiation. A possibly successful try alone is not divergence; its success path must also exit. The else remains source-checked when unreachable.
There is no pattern guard or failure binder; ordinary alternatives are permitted
under the same per-name binding and ordered-selection rules as match.

Parse the complete initializer before looking for the declaration's else. An else
associated with an initializer's if belongs to that if, even across a newline;
parentheses can close that initializer before a declaration else. Braced
initializers are otherwise allowed without mandatory grouping. Grouping adds no
cleanup region or ownership conversion of its own.

Evaluate and acquire the scrutinee once. Attempts do not move or destroy components.
On success acquire the selected bindings, dispose residual components, and finish
head auxiliaries before the following statement. The named bindings then belong
to the surrounding block and clean up in reverse acquisition order. Writability,
visibility, reference adjustment and custom-Drop decomposition restrictions are
unchanged. On failure destroy the whole acquired scrutinee and head auxiliaries
before entering else. No successful-pattern names exist there; any same-named outer
binding still has its actual initialization/loan state. Successful shadowing starts
only after the declaration.

This is an explicit policy for abandoning nonmatching owned values, not implicit
error propagation, an unwrap/trap, or a new linear-use requirement. For example,
`let Ok(document) = load(input) else { return false }` deliberately disposes an
unmatched error before returning false. Use a consuming match when its actual
payload is needed for recovery. Matching a reference instead leaves the original
owner in place; failed-head cleanup ends that acquired reference, not the referent,
and ordinary surviving loans still constrain the else. A successful borrowed
binding retains its real backing/slot loans. It cannot escape a head-local owner
that has just been destroyed, and cleanup may still publish borrowing. Naming an
owner in an outer scope is an explicit lifetime choice, not an automatic repair.

`if` and `match` are expressions. Continuing branch types agree; omitted else means
void, so a continuing then branch must be void. Integer matches require every value
covered by literals, ranges, or a final wildcard/binding; bool and enum matches can
cover their finite cases. `while` has a bool
condition and void-valued body; `loop` has a void-valued continuing body and a result
from agreeing `break value` expressions, or never with no structural break. While
and for breaks have no value. `origin outer: while condition { ... }`, `origin outer: loop { ... }`,
and `origin outer: for item in iterable { ... }` declare loop labels; `break origin outer value`
and `continue origin outer` select the nearest matching enclosing loop. Labels are not
block expressions. `if let` and
`while let` are single-pattern match/control elaborations: scrutinee acquisition,
failed-pattern cleanup, and successful binding scopes follow the same rules.
Their control-head regions finish before body/else/exit as specified in section 8;
rewriting them must preserve those regions.

For independent iteration, `for pattern in expression` uses IntoIterator, then
Iterator.next through an
exclusive borrow of the iterator. Evaluate/acquire the iterable once; scope each
item/binding to its iteration; drop the iterator on all ordinary exits. For Array
and List, owning IntoIterator yields T after ordinary acquisition; ref items yields ref T
and mut items yields mut T. Standard collection/slice iteration visits elements
in increasing logical-index order. A shared slice value yields references with its
data origin; a consumed exclusive slice yields exclusive references with its data origin.
Standard iterator construction reuses the List allocation or holds the Array inline,
without an additional heap allocation; relocating an inline array may move many bytes.
An owning iterator owns unyielded elements and destroys them in increasing remaining
logical-index order on early exit. Yielded values belong to their new owners, not
that iterator. Borrowed iteration never destroys referent elements, and retained
items keep the backing owner borrowed even after iterator cleanup. These are normal
IntoIterator implementations, not extraction through an indexed borrowed place. A
Lender tied to each invocation is a different public interface. For accepts that
protocol when the source type/bounds select it uniquely; a source offering both
requires an explicit adapter. Never select from body escape guesses. Lending items
retain invocation-indexed types and actual loans: surviving children/errors or
cleanup publication can prevent the next borrow. Ending a binding is not loan reset;
invariant families cannot be shortened then widened. Owning sources transfer into
the loop; an explicit borrow retains an existing source.

Track loans and initialization on control-flow edges, joining only continuing
paths. Loop fixed points include entry and every backedge. Returning/diverging
operands preserve completed effects but do not perform the unfinished operation.
Constant-condition branches still type-check. Reachability is structural, not
prediction of runtime termination or favorable specialization.

never is a reserved uninhabited primitive with no values or constructors. The sealed
compiler property Uninhabited publishes checked positive emptiness; no unchecked
user implementation asserts it.
Records need inhabited fields; enums an inhabited variant; references/Box need
inhabited referents; empty lists/slices/arrays can be inhabited
without elements. Use least fixed points over recursive nominal declarations.
Unknown parameters are possibly inhabited unless declared facts prove otherwise.
Publish checked nominal inhabitation facts, including those derived from private
stored fields, just as clients receive derived variance. Exhaustiveness and error
propagation may use those facts without field access. An opaque type or associated
projection remains possibly inhabited unless its public contract proves otherwise;
a favorable hidden implementation is not evidence. Changing a published empty type
to a possibly inhabited one can break clients. Alias requirements still validate
before using emptiness. No dummy value represents divergence, and substitution
cannot rescue an invalid match or body.

## 6. Generics, methods, and requirements

Check every source declaration once under symbolic parameters and published requirements,
including unused declarations. Local acquisition, reference creation, captures,
matching, and numeric selection are frozen checked operations. Substitution does
not recheck source, infer stronger bounds, or repair an invalid body. Unknown owned
T can be destroyed and transferred; it grants no arithmetic, Copy, equality, or
member operations without the corresponding requirements.

### Sized values and referent types

Sized means a type has a fixed value layout at each concrete instantiation.
References are Sized, including the address-and-length references to Slice[T];
Slice[T] itself is referent-only. Bare slices cannot be owned parameters/results,
inline fields, array/list elements or Box payloads. Empty slices do not make their
referent type Sized. This baseline has no user-defined variable-size records.

Type parameters do not have a universal implicit Sized bound. A reference-only
helper `fn identity_ref[T](value: ref T) -> ref T` therefore accepts a slice referent
without an opt-out annotation. Written value positions require Sized: an owned T
parameter/result, a field of type T, or an argument to a constructor requiring
Sized, such as Array/List/Box/Option/Result. These intrinsic layout requirements
determine the declaration's parameter kinds from its whole written interface,
including results, before body checking, and are published as Sized requirements.
Thus `fn empty[T]() -> List[T]` already requires Sized T; its body needs no repeated
bound. An unused T or one used only as a reference target remains unrestricted
unless another declared requirement restricts it. A body-only need for
Sized requires an explicit bound; specialization cannot supply it.

Propagate these requirements through transparent aliases and public type
applications. They are type-formation requirements, not proof of a result value,
an outlives relationship or an arbitrary user-trait bound. Conditional method
requirements stay within their declared domain: `where Self: Sized` can restrict
one owning method without excluding slice implementations from the whole trait.
Absent such a condition, an owning Self position restricts the trait's Self kind.
An associated family returned by value publishes its Sized requirement over its
entire admissible domain; a reference-only associated target need not be Sized.
Copy implies Sized. A by-value opaque return is Sized without exposing its hidden
representation or requiring unrelated captured type parameters to be Sized.

### Declaration-scoped applications

Bracket arguments belong to their written declaration: `Type[origin data].method[T](...)`
keeps type/implementation binders separate from method binders. Elided input origins
are inferred, not invisible explicit slots. Select argument mapping before inference,
independently for each declaration segment:

- With no top-level origin arguments, map written arguments to type/const parameters
  in their relative declaration order. Infer all origins under that occurrence's
  context rules. `Watched[T]` therefore supplies T without repeating `origin _`.
- With any top-level origin argument, including `origin _`, map the written prefix
  to the complete declaration-ordered vector. Use `origin _` for an intervening
  origin to infer; do not skip positions or retry another mapping after a kind,
  arity, bound, or body failure. Context rules below govern the unwritten suffix.

An origin inside a type argument does not select the mixed vector: in
`forward[ref[data] u8]`, the supplied argument is a type. Required type/const arguments
and defaults obey the same rules in both mappings. Omission does not infer origins
in fields, alias definitions, implementation heads, or other origin-binding
positions; those still name the relationship. It does not add reborrowing or change
acquisition. `_` and `origin _` request type/const and origin inference respectively in
applications where inference is permitted. Trailing declared type/const defaults use `= Type` / `= expression`, refer only to earlier
binders, and must be trailing among their exposed parameters. There are no origin
defaults or implementation-binder defaults.

Value/local-inference applications infer first: calls, constructed values, local
annotations and monomorphic function-value projections. Written arguments fix their
parameters; _ and unwritten suffix parameters create inference holes. An absent
list and empty [] both leave these applications' type/const arguments to inference.
An unapplied static function item instead retains binders as specified below.
In mixed-vector mode, an unwritten suffix can likewise infer origins where that
context permits it; intervening positions cannot be skipped. Thus `identity(byte)`,
`identity[](byte)` and `identity[_](byte)` all infer T as u8.

Named interfaces—parameters/results, fields, aliases and bounds—supply required
type/const arguments explicitly; declared defaults may complete their suffix.
They do not create local inference holes. Body uses cannot complete or change
their application. Omitted implementation-method components instead come solely
from the selected trait contract before body checking; written type/const
applications still obey these named-interface rules. Origin elision and binding
retain their separate rules; elided input origins create no extra explicit vector positions.

Resolve each local inference region in these stages:

1. Expose input shapes supplied independently by public declarations, explicit type
   arguments, annotations and expected contracts. Select shared-input adjustment
   under section 2; infer otherwise unknown value inputs from operands' own types,
   including reference layers. Saturate the resulting public argument and callable
   constraints. Operand-driven discovery of a reference type does not reclassify a
   value input as a borrowing input. Direct declaration defaults check at fixed
   types; they do not select an omitted F/W.
2. At a fallback boundary, collect declared defaults for every eligible unresolved
   parameter before applying any of them. Install each declared fallback at most
   once and solve those equations together, including dependencies on earlier
   arguments. Defaults attached to the same unresolved inference root must agree;
   traversal order cannot suppress a competing default.
3. Propagate newly exposed public contracts, including contextual enum identities.
   Newly exposed holes undergo ordinary inference and operand fallback before their
   own default boundary. A still-unresolved dependency is not another choice of the
   same fallback. Never reopen a determined argument to improve a bound, permission
   or later default.
4. Only after no generic fallback can expose further constraints, apply unconstrained
   numeric literal defaults. Diagnose remaining holes and validate kinds, bounds,
   literal ranges and otherwise unused arguments. Failure does not retry another type.

A parameter is eligible for its default only while its inference root is unbound,
including a numeric-constrained root. A rigid outer T, associated projection, or
determined constructor such as Option[X] is not an unbound root: a default
Option[i64] cannot merge into that constructor to fill X. An independently resolved
U need not equal its unused default U=T. Defaults are fallback choices, not equations
imposed on every application.

Thus `fn f[T = i64](value: T) -> T` infers u8 for a typed byte and preserves the
descriptor type for an otherwise unconstrained reference argument. An untyped
integer can use i64 before numeric literal defaulting; `_` permits the same fallback,
not a second inference policy. An independent i64 result or explicit `f[i64]` fixes a scalar input; a reference
operand then rejects instead of becoming a snapshot. Two calls imposing i64
and u8 defaults on the same still-unbound local root reject together. Explicit
arguments or independent constraints can fix that root before either default applies.


A generic fallback may unlock a contextual enum identity, not convert a payload.
With outer default Mark[i64], `keep(.Item(ref number))` rejects: ref i64 is not i64.
Qualified `keep(Mark.Item(ref number))` may infer Mark[ref i64] before fallback
and retains the actual loan. A Mark[i64] annotation rejects either reference payload.

An unapplied named generic function preserves declaration binders, labels and
requirements as a static function item. Value defaults are available only through
direct declaration calls, not a local binding of that item. Each call
instantiates them independently. Explicit brackets fix their written prefix;
written _ requests a local inference hole, while unwritten binders remain universal.
Thus an empty list retains all binders on an unapplied item, unlike completing a call.
A monomorphic expected callable/pointer interface projects one instantiation.
An unapplied qualified method/constructor also retains unfixed owner binders; a value
alias exposes remaining owner-before-member binders in declaration order. Direct
qualified paths keep their separate segment applications. Binder identities/bounds
are preserved, not inferred from a body or pooled during direct path resolution.
An inferred binding does not monomorphize an otherwise generic item. Declaration
origins may be fixed by explicit arguments or expected-interface constraints; any
remaining invocation binders must satisfy the complete domain in section 7. A
universal origin can instantiate at a fixed origin without shortening an invariant
referent type. A fixed origin cannot conversely become universally quantified;
type inference does not manufacture a new higher-ranked reference contract.

Postfix brackets on a resolved generic declaration apply its binders; brackets on
an ordinary value index that value. Value shadowing selects the value interpretation.
Do not retry a failed generic application as indexing, or infer an overloaded
interpretation from argument types. A monomorphic pointer has no source binders to specialize; a static generic
function item retains only its unfixed declaration binders. The parser may retain a neutral bracket node until head
resolution; the checked operation is unambiguous before access checking.

Generic binders may be types, origins, or explicit const parameters with an integer
or bool primitive type, such as `const N: int`. Named module/local constants are
explicitly typed numeric/bool values or static text/byte-string descriptors. Scalar
byte constants are u8 numeric values, not descriptors. Their expressions use literals,
const parameters/named constants, parentheses, and primitive numeric/Boolean operators
under section 9; text/byte-string constants use literals or other constants.
No calls, loops, user-defined operator methods, reflection, allocation, or effects
execute during constant evaluation. Local constants cannot capture runtime locals.
Const parameters cannot be floating, borrowed, or aggregate values. No const address
creates static provenance. Array lengths are int.

Closed arithmetic normalizes. Symbolic equality uses canonical typed expressions
and explicit `where N = M` assumptions, not an arbitrary theorem solver. Evaluate
known operands with the same overflow/rounding rules as runtime; known failing
constant operations diagnose. Unsupported symbolic proofs diagnose distinctly.
Const parameters and physical type arguments are not subtyped by origin variance.


### Value defaults and call-shape contracts

A named declaration parameter may use name: Type = expression. Direct calls through
that declaration, an import alias or a selected dot method may omit it. Defaults
run only on omission, at invocation under fixed types, origins, requirements and result type.
They cannot choose an omitted generic type, publish shape-specific equations,
change callable arity or relax the body contract.

Callable bounds, function pointers and local function values require complete arity,
even when a local value denotes a known declaration. Anonymous literals have no
value defaults. There are no = _ promises, omitted predicates, omission masks,
intersection-selected call shapes, parameter metadata or default-type reflection.
Callable-constraint aliases remain transparent names for a complete contract.

Written operands evaluate once in source order. Activate their eligible reservations,
then initialize omitted parameters in declaration order in the invocation prologue.
Defaults see earlier final logical parameter slots and the declaration's lexical
scope, not themselves/later parameters/caller locals. No second frame move may
invalidate their loans. Every parameter must be initialized and jointly usable at
body entry. A default cannot consume an affine earlier parameter while promising
both, or retain a child that prevents an earlier input's promised access. Temporary
reads or mutation through an earlier reference may finish before the body.
Defaults cannot return/break into the body. A default may propagate through the
declaration's ordinary return carrier under the same public protocol as its body;
that return type remains the interface even when every argument is supplied.

The root of each omitted initializer has an invocation-duration auxiliary region.
Nested blocks/control heads retain their own regions. This is a construction-time
rule, not use-directed extension. After protecting success/error and cleaning inner
regions, destroy initialized parameters in reverse position, each followed by its
remaining default auxiliaries in reverse completion order, then a consumed receiver.
This also applies to prologue failure, including supplied later slots. Skip actual
absent/transferred components. Supplied-argument auxiliaries keep their caller region.
Moving a carrier does not move its backing region. No default view may escape dead
invocation backing; cleanup must remain compatible with every outgoing holder.

Trait methods may declare concrete defaults checked under the trait contract.
Overrides inherit that canonical initializer; no implementation-selected = _ exists.
Full callable adaptation never synthesizes or evaluates defaults. A type-selecting
API instead needs a named producer and separate full-arity operations. The
[cache application](specimens/numeric-report/application/cache.vro) makes that
restructure and its intentionally changed unused-argument cleanup observable.

### Typed packs

A trailing type-pack binder ...T ranges over a statically sized list of types; bounds
apply to every element. A value parameter values: ...T collects remaining positional
arguments as a structural tuple with per-element types. Following parameters are
named-only. ...values spreads a pack/tuple once in element order; it does not flatten
a runtime-length collection or box elements into Any. Empty packs are valid.

For ...value in values explicitly iterates a pack. Check the body once under an
abstract element's bounds and ordinary initialization/loan/backedge obligations,
then expand checked IR, not source. Pack arity and each element's type remain static.
Value acquisition is elementwise Copy-or-Move; the collected tuple occupies one
parameter cleanup position and uses ordinary tuple field cleanup order. No additional
owner or lifetime is created by expansion.

### Contextual enum cases

`.Case`, `.Case(arguments)` and `.Case { fields }` name an enum case from its
contextual enum application. They work in patterns, constructor expressions and
constructor function values. They do not abbreviate record constructors, arbitrary
static members, methods or constants. A bare identifier keeps its existing binding/
value lookup; leading dot explicitly requests a case and never searches local names.

The enum identity must be determined by ordinary public type constraints independently
of the case name. An annotation, a scrutinee, a selected parameter/result contract,
or later local uses may supply it. Constraints may flow through constructors and
ordinary generic call/callable contracts: `lookup.ok_or(.Missing(name))` and
`result.map_err(.Read)` are admitted when the selected public Result interfaces
determine that enum. These construct data, not failure control. Do not require textual adjacency or a particular
inference traversal order. Do not search visible enums, choose an overload, inspect
a hidden body, or invent an empty error to discover an identity. If it remains
undetermined, require qualification even when only one visible enum has that case.

Select a member of the already applied contextual type, with its symbolic arguments
and remaining inference holes. This creates no second nominal application or fresh
default selection. Ordinary constraints resolve its holes before eligible defaults;
an already determined argument or applied fallback remains fixed. With `State[T = i64]`, an explicit `State[u8]` context therefore selects its u8
case, while a separate `State.Case` application follows section 6's ordinary
inference/fallback rules. Write enum arguments when fixing them rather than receiving
or inferring their application. Alias requirements, visibility and case
shape are checked just as for the corresponding applied qualified constructor.

In a pattern, ordinary reference adjustment first identifies the enum being tested;
binding leaves keep their usual owned/borrowed types. Case naming adds no borrowing,
inspection, success lifting or conversion of its own; payload arguments use their
ordinary selected input contracts.
A contextual constructor function value requires a context determining the nominal
enum identity. A monomorphic context projects one instantiation; an unapplied
qualified generic constructor can retain declaration binders like a function item.
Payload constraints may resolve type holes, but `.None` or `.Ok(value)` cannot
invent missing element/error types. An unconstrained `.Case` diagnoses rather than
falling back to a prelude constructor. This changes only name elaboration, not
acquisition, execution order, temporary regions, or error/cleanup ownership.

### Guarded bounds

A bound intersection may contain `(predicates => Bound)`. The consequent applies
to the intersection's subject; the antecedent is a finite conjunction of positive
ordinary trait or outlives predicates over already scoped parameters. For example,
`F: fn(ref T) -> bool + (T: Copy => Copy)` promises F:Copy when T:Copy is proved.
It does not require T:Copy to form F or invoke the function. There are no new
binders, negative tests, runtime branches or type-selection rules in this form.
A comma-separated antecedent means conjunction; parentheses delimit the implication.

A producer publishing such an output bound must prove the consequent for its
actual representation under the antecedent, throughout the admitted domain.
A generic consumer may use a given implication only after proving its antecedent
from public facts. It cannot assume the consequent to establish that same promise,
infer the antecedent backward, or infer its negation when proof is unavailable.
Cycle detection and ordinary proof/normalization resource limits still apply.
This is also a bound on associated witnesses or ordinary generic parameters, not
an opaque-only Copy flag. Unconditional bounds remain unconditional.

Keep output guarantees separate from input requirements: a function's top-level
where clause constrains its caller, whereas a guarded bound inside its opaque
result constrains the producer. Guards do not weaken dependency validation or
permit favorable-specialization body checking. A guard used in a hidden result's
public contract is part of its free dependency scheme.

### Traits and associated families

Traits have complete signatures and declared bounds. Implementations are coherent:
require ownership of the trait or nominal implementing type and reject potentially
overlapping implementations and unconstrained implementation parameters. There is
no specialization, negative implementation, or import-order/argument-directed search.
Ownership is the defining module. Transparent aliases retain the underlying owner;
references are transparent when identifying a nominal owner, so List's module may
implement a foreign trait for ref List[T]. Tuples/arrays have no user-owned nominal head.
Inherent members remain in the type's defining module. A public trait's requirements
cannot depend on private field names. Declared requirements, including trait-level
where predicates on Self or its parameters, are public bound implications. Given
T: Trait[Args], clients, generic bodies, default methods, and implementation bodies
may use those requirements transitively after substitution. A requested but unproved
bound is not such a given. Each implementation must establish its requirements
under declared assumptions; ungrounded cycles cannot prove a requirement.

Callable Self requirements use the ordinary invocation contract, including access,
labels, origin binders/domains, results, and cleanup. An ordinary trait plus a
coherent blanket implementation can therefore name a reusable callback protocol;
no trait-alias syntax, private-body permission, boxing, or erasure is implied.
Bounds inside a higher-ranked contract retain that contract's domain and do not
become unconditional outer assumptions. Default method bodies are checked once
under the trait's assumptions, not by examining later implementations.

Each trait implementation selects associated types or inherits their checked
defaults. Named associated families may bind origins with an explicit admissible
domain and may have a checked default throughout that same domain. Type-parameterized
named families and unrestricted higher-kinded types are outside the initial subset.
The compiler-generated families for [opaque method returns](#trait-method-return-families)
and [callable signature witnesses](#public-invocation-results) can be indexed by
invocation arguments. Naming those existing types does not add user-defined
type-constructor parameters, arbitrary type functions or general higher-kinded inference.


```vero
trait Iterator {
    type Item
    fn next(self: mut Self) -> Option[Self.Item]
}
trait IntoIterator {
    type Item
    type Iter: Iterator[Item = Self.Item]
    fn into_iter(self: Self) -> Self.Iter
}
trait Lender {
    type Item[origin a] where Self: origin a
    fn next[origin a](self: mut[a] Self)
        -> Option[Self.Item[origin a]]
}
impl[origin d] Lender for Lines[origin d] {
    type Item[origin a] = ByteView[origin a] where Self: origin a
    fn next[origin a](self: mut[a] Self) -> Option[Self.Item[origin a]] {
        self.next_line()
    }
}
impl[origin d, I: Iterator] Iterator for mut[d] I {
    type Item = I.Item
    fn next(mut self: Self) -> Option[Self.Item] { self.next() }
}
impl[I: Iterator] IntoIterator for I {
    type Item = type[I as Iterator].Item
    type Iter = I
    fn into_iter(self: Self) -> Self.Iter { self }
}
```

An ordinary Iterator's Item is independent of the fresh next-call receiver.
Fallible sources may use Result[T,E] as that ordinary item. Lender may index its
whole item by the receiver origin, including any success or error references.
A retained error can therefore prevent retry just as a retained successful item can.
For-loops do not implicitly propagate or discard Result items.

The target-bound self names the stored mut I descriptor. Dot lookup selects its
already matching I receiver before borrowing the wrapper's metadata slot; it does
not recursively select this forwarding implementation. Forwarding preserves
I.Item, independent of the wrapper's current receiver loan.
An ordinary adapter or selector can therefore acquire I by value and retain a
caller's cursor through an explicit mut I argument, without separate borrowed and
consuming APIs. Direct Copy inputs copy the iterator value, not its referents;
affine inputs transfer.
Owned-source cleanup must protect the outgoing item, just as when returning an
item from a for-loop that owns its iterator. This is not a borrow-free Item or
harmless-Drop promise. These implementations belong to the standard trait owner,
not an orphan implementation in each consumer module.

Thus an ordinary Iterator works directly in for without a second user implementation.
This is coherent library resolution, not implicit trait inheritance or a special
for rule. A separate IntoIterator implementation for that same iterator overlaps
and rejects, even if equivalent. Collection conversions coexist only while those
collection receiver types are not themselves Iterators; use distinct wrapper types
for a different conversion instead of overlapping implementations.

`T.Item` is permitted when declared bounds select exactly one member. Include their
published requirements/supertraits, not every blanket implementation that could be
applied: I:Iterator alone still selects Iterator.Item after the self-conversion
blanket. Explicit bounds selecting both Iterator.Item and IntoIterator.Item require
qualification even when their types normalize equally. Otherwise use
`type[T as Trait[Args]].Item[origin a]`. The type[...] root selects a checked
implementation, not a runtime type object, cast or alternative argument notation. Fully qualified methods retain
`Trait[Args].method(receiver, ...)`; `type[T as Trait[Args]].make(...)` selects an
associated function when Self is not supplied by a receiver. Associated declarations
use `type Item: Bound`; definitions use `type Item = Concrete`. Associated family
assignments repeat the declared binders/domain modulo renaming and substitution.
Required methods need implementations unless the trait supplies a default body.
An implementation cannot demand stronger inputs, narrow a family domain, change
published labels, or weaken outputs. Body-local binding
names/writability are irrelevant to compatibility.

Associated equalities are named entries after positional trait arguments:
`Iterator[Item = u8]`, `Add[Rhs, Output = Out]`, and
`Source[for[origin a] Item[origin a] = ByteView[origin a]]`. They constrain members rather than consume
generic slots. A family equation quantifies over its declared admissible domain;
it does not extend that domain to static. This is the sole associated-equality
surface; arbitrary type equations and type-level computation are not included.

A generic processor splits through ordinary associated facets:

```vero
trait Processor {
    type Pending[origin a]: Lender where Self: origin a
    type Accounting[origin a]: Accounting where Self: origin a
    type Config[origin a]: Configuration where Self: origin a
    fn parts[origin a](self: mut[a] Self)
        -> Parts[Self.Pending[origin a], Self.Accounting[origin a], Self.Config[origin a]]
}
```

Here Parts is an ordinary public-field generic record. Facet traits expose narrow
operations under ordinary acquisition and retained-loan rules. Neither family names
nor private layout grant extra separation; the factory's ready-result obligation does.

A family projection is well formed only in its declared domain. Higher-ranked
requirements quantify over every fresh origin satisfying that domain, not over
an unconditional `origin static` invocation. For example, Item[origin a] with Self: origin a does not
force a borrowed lender to be static. Implementations cannot narrow the admitted
domain. Caller uses prove actual family bounds; input well-formedness supplies
only the declared implications. Preserve fresh and captured origins separately.
Projection equality/normalization must terminate or report a type-normalization
limit, never invoke user code or accept by assuming a recursive goal proves itself.

An ordinary Iterator's Item is independent of the current self borrow; it may
contain references into independently retained storage. Lender.Item[origin a] may borrow
its reusable storage for this invocation. Ordinary mutable iterators establish
nonoverlapping retained items through owned remainder state and checked splitting.
Filtering lenders require location-sensitive loans and the acquisition/retention
argument in section 3. A rejected candidate undergoes complete cleanup and leaves no
receiver-dependent retainer before the next call; an accepted return preserves the
actual invariant family item and its loan. Shared paths do not exercise exclusive
captured authority; all other captured capabilities retain real conflict checks.
Shared does not mean globally pure: later interior-mutation facilities need their
own access boundary. An unknown item method/Drop follows ordinary rules, not a hidden
restoration clause. Neither dead wrapper storage nor type-origin expiry alone proves
its loans ended. This is required delivery, not optional precision after claiming
lending support.
A generic nonconsuming predicate may accept ref Item; Item = ref T then legitimately gives
ref ref T. Do not silently specialize that contract to pass ref T, or require Copy merely
to remove nesting. Ordinary borrowed-item APIs may instead expose a narrow referent
inspector or an explicit adapter. Qualify both ownership kinds and callback/helper
composition before freezing such APIs, rather than making incidental nesting the
only user-facing path.

A generic repeated lending selector must exclude predicate retention on false,
not just clean up its candidate. With a fixed Item[origin s] predicate, mutable callback
state could retain a copied source view on a false answer; candidate cleanup would
not make retry safe. Shared inspection of ref Item alone does not prohibit that
publication. The [complete selection source](specimens/stdlib/iter/lib.vro) uses fresh
family origins over the source's full admissible domain, not just the eventual
return origin. It returns the actual candidate
alongside a predicate error. This preserves source-borrowing error inspection
without requiring a result-family protocol or allowing false-path retention.
The caller may copy independently carried shared data from the returned item,
then destroy its wrapper; all actual loans remain. An exclusive-inner borrow still
retains its real short inspection/storage lease. Neither error nor success result
may borrow a dead candidate-local slot. A stored lending adapter retains its
actual adapter storage lease and is not a lifetime-neutral replacement for a free
selector whose temporary predicate ends before the selected item.

### Fallible iteration and owned recovery

Iterator has one next/Item protocol. Result-valued items represent per-step
outcomes without a second throwing next channel. Ordinary map preserves the
callback's entire output, even when that output is itself Result data; it does
not automatically flatten or propagate it. Fallible traversals and selectors
explicitly interpret Result outcomes. Pure wrappers may use E=never; a pure
callback returning T does not silently become a callback returning Result[T,E].

Independent source and callback errors use ordinary domain types and explicit
mapping. No root with_error adapter, automatic error sum, implicit boxing or
private-body inspection selects a chain's error domain. An application may stop,
recover, or continue after an error item only according to the source's published
progress contract; an Err is neither automatic exhaustion nor proof of retryability.

A state-recovering fold intercepts the returned error before destroying its
surrounding iterator and state, then returns those actual progressed owners.
On step failure the current item has already been acquired by the callback;
recovering that item requires the callback's error contract to return it.
Neither fold nor cleanup reconstructs an accepted prefix or replayable state.

Lending selection may return an error containing the actual candidate. Fresh
predicate-call borrows must end before moving that candidate into an outgoing
payload. A callback that can retain such a borrow needs a different public
contract. Dropping temporary predicate configuration does not end loans in the
selected item or error. These obligations apply to ordinary Result payloads,
not a separate error-origin family attached to the callable.

### Implementation method signatures

A method in `impl Trait[Args] for Type` has one independently selected requirement.
It may omit parameter types, its result annotation, or its whole method-binder list.
Complete those parts from the substituted trait declaration, not body uses, actual
callers or a choice among overloads. An omitted result inherits that requirement's
result, including its ordinary Result payloads, rather than defaulting to void. Defaults, bounds, domains, input/result correlations and public labels
remain the trait's contract. Outside trait implementations, result omission instead
means the fixed `void` result, including in trait requirements and default bodies;
parameter types still declare the interface. Associated type/family definitions remain
explicit.


A trait requirement's concrete defaults belong to its canonical declaration and are
inherited by overrides, not replaced by concrete versus trait spelling. They check
at fixed types across the declared domain. Parameter slots map by public position,
not body-local names. Auxiliary regions and failure exits follow ordinary invocation.
Formatting preserves written versus inherited result annotations.

An omitted method-binder list introduces fresh rigid binders without adding the
trait's binder names to body scope. Existing implementation/enclosing names keep
ordinary lexical lookup. A written list names all declared method slots in position/
kind order, with conforming bounds, defaults and domains modulo renaming; it need
not name implicit invocation origins. This neither changes generic argument mapping
nor lets a method body choose convenient type/const arguments or originate new bounds.

Bindings use the ordinary parameter rules. A plain/var name binds the inherited
value or descriptor; var permits slot replacement, not referent mutation. A ref/mut
place-binding instead requires the inherited input to have that known reference
shape and binds its target. It cannot turn a rigid unknown T into a reference.
For a written annotation, account for that binding form, then check the resulting
input against the requirement. Complete omitted origins from the expected interface,
not fresh free-function/receiver defaults; preserve independent inputs and their
correlations with results. Explicit origins must agree. The method's local names
never change named-call labels, positional delivery or reverse-position cleanup.

A written result contract may publish only the existing allowed refinements: stronger
opaque bounds or reduced dependency permissions without stronger inputs, narrower
domains or a different surrounding shape. An omitted result inherits the corresponding
opaque family positions and permissions; producing paths still select one concrete
representation per position. It publishes no extra Copy promise or narrower permission
from a favorable body. Ordinary checked opaque variance remains published. Explicit
`opaque Trait` is still closed: its absent dependency list is not an inference hole.
Default bodies and overrides retain their ordinary family identities/checking rules.

The [numeric library](specimens/numeric-report/operators/lib.vro) combines owning/borrowed
operators, a target-bound Drop receiver, and a formatter naming its writer binder for
a local universal-origin function pointer while inheriting other header parts.
The [factory](specimens/closures/factory/lib.vro) keeps Threshold's explicit Copy result
but inherits Interval's result without exposing private Copy. The source can retain
full annotations for local visibility; changing a trait contract can change an
inherited header even when its body still checks, and requires interface review.
Header completion introduces no different evaluation, borrowing, cleanup or native
layout mechanism.

### Specialization, operators, and interface identity

Type validity and native instance finiteness are separate. A finite source generic
body is checked independently; it does not require materializing every hypothetical
specialization of an unused declaration. A selected executable root needs a finite
closed instance/layout graph. Finite permutations or resetting to a concrete type
are allowed; proved unbounded growth rejects that native instantiation. A resource
budget is an implementation-limit diagnostic, not a memory-safety rule. No runtime
termination proof is required. Invalid source is not rescued by a constant branch,
Copy/never specialization, or an uncalled implementation.

Fixed operator traits provide explicit generic arithmetic/equality, not arbitrary
new operators, implicit conversions, or argument-sensitive overload search. Arithmetic
value operators use their trait's owning operands; reference implementations can
avoid consuming large owners. Equality/order use shared operand access and do not
imply deep structural comparison or mathematical laws the compiler may assume.
Primitive numeric rules in section 9 remain fixed. Logical short-circuit operators,
plain assignment, and reference creation are not user-overloadable.

The binary value traits in std.ops have exactly the following Add declaration
shape, substituting the trait/method names from the table. This specifies ordinary
library declarations, not a source macro or generated operator facility.

```vero
pub trait Add[Rhs = Self] {
    type Output
    fn add(self: Self, right: Rhs) -> Self.Output
}
pub trait Neg {
    type Output
    fn neg(self: Self) -> Self.Output
}
pub trait BitNot {
    type Output
    fn bit_not(self: Self) -> Self.Output
}

@derive(Copy)
pub enum Ordering { Less, Equal, Greater }

pub trait Equal[Rhs = Self] {
    fn equal[origin left, origin right](self: ref[left] Self, right: ref[right] Rhs) -> bool
}
pub trait PartialOrder[Rhs = Self]: Equal[Rhs] {
    fn partial_compare[origin left, origin right](self: ref[left] Self, right: ref[right] Rhs)
        -> Option[Ordering]
}
```

| Binary operator | Trait | Method |
|---|---|---|
| + | Add | add |
| - | Sub | sub |
| * | Mul | mul |
| / | Div | div |
| % | Rem | rem |
| & | BitAnd | bit_and |
| \| | BitOr | bit_or |
| ^ | BitXor | bit_xor |
| << | Shl | shl |
| >> | Shr | shr |

Unary minus calls Neg.neg; ~ calls BitNot.bit_not. All value methods acquire their
operands once, left-to-right. Self may itself be a reference: an implementation for
ref Owner acquires descriptors, not Owner. There is no implicit borrowing fallback from
owner + other to ref owner + ref other, or automatic nominal forwarding between those implementing
types. Reference operands retain their own types: deref or a target binder explicitly
selects a primitive. Operator syntax does not insert scalar inspection. Output is
sized but otherwise unconstrained; it may be a borrowing owner or
an ordinary Result, with no success lifting or implicit error conversion.

### Compound assignment

The statements `place += right`, `-=`, `*=`, `/=`, `%=`, `&=`, `|=`, `^=`, `<<=`
and `>>=` invoke fixed in-place traits in std.ops. Each has the following shape,
substituting the corresponding binary trait/method stem plus Assign / _assign:

```vero
pub trait AddAssign[Rhs = Self] {
    fn add_assign(self: mut Self, right: Rhs) -> void
}
```

Thus <<= uses ShlAssign.shl_assign, &= uses BitAndAssign.bit_and_assign, and so on.
These traits have no Output or owning-operator supertrait. They are independent
capabilities: Add may return a Result or scalar rather than Self, and an in-place
type need not provide Add at all. There is no automatic derivation, Copy requirement,
nominal-reference forwarding, or fallback to `place = place + right`. Implementations
use ordinary mutation/replacement; elaboration never extracts an affine value from
borrowed storage, inserts a clone, or installs a placeholder.


Compound assignment selects its written place's exact type. A target binder already
denotes T; a reference binding denotes a descriptor slot. Write deref descriptor +=
value for its target. There is no primitive-only implicit dereference or forwarding
inferred from specialization.

Resolve the target's place/type once under these rules. `place += right`
then prepares exactly the call `ops.AddAssign[Rhs].add_assign(mut place, right)`:
form the usual immediate-call reservation, evaluate/acquire right, check complete
access, activate and invoke once. Here Rhs is the right operand's resolved type,
not an alias named Rhs in user scope. Temporary shared RHS reads can finish before
activation, including `x += x` for a primitive. Retained overlapping references,
conflicting writes, moves, growth and cleanup still reject. References created while
evaluating the place do not become reservations retroactively. For a reference-typed written place, Self remains that reference type. Explicit deref still selects a particular layer, including when a nominal
reference implementation rather than its referent is intended. Plain assignment
always replaces its written place: parent = mut other rebinds a writable descriptor;
parent = 1 does not assign through it. Use deref parent = 1 or a target binding for
plain referent replacement.

Place effects precede RHS effects. Indexing uses its normal base/index/bounds rules;
no old buffer address survives index effects. Once resolved, the destination does
not retarget if an independent owned descriptor slot is rebound. With a=7, b=9 and
p=mut a, `deref p += { p = mut b; deref p }` updates a to 16, not b to 18, where ordinary
rebinding rules permit it. An overlapping RHS write such as `x += { x = 7; 2 }`
rejects even for primitives. To deliberately choose RHS-first sequencing, prepare
it in a preceding binding; that is not an effect/cleanup-neutral refactoring.

This differs deliberately from plain replacement's RHS-first order in section 2:
a compound statement selects an existing owner to mutate, not a new value to store.
On RHS error/return, cancel the abandoned operation's reservation before crossed
cleanup; do not invoke the implementation or undo completed effects. On normal
completion run ordinary parameter and statement-region cleanup. A trap retains
section 8's no-unwind policy. void completion promises neither rollback, arithmetic
laws, allocation-freedom nor the end of borrowing published by cleanup. Compound
assignment is a statement, not a value expression or a new error-propagation form.

Primitive availability and policies match the corresponding binary operation:
integer overflow/division/shift failures trap, floating arithmetic remains IEEE,
and shift counts may have another integer type. There is no floating remainder or
bitwise assignment. Recoverable checked updates use explicit ordinary methods such
as try_add_assign returning Result; += does not select a checked variant from its
context. Increment/decrement and logical compound assignments are not included.

### Operator selection and shared comparisons


The left operand's own resolved type selects Self before trait/access checking.
Value arithmetic acquires operands; a reference is not implicitly peeled to a
primitive. Use deref or a target binder. Numeric literals may receive context from
an independently known actual operand type, not its referent or implementation
search. Shifts retain their count's own integer type and do not type the left literal.
A generic add[T](a:T,b:T) needs its declared capability; ref int does not silently
become int. Explicit add[int] with reference operands also rejects. Desired Output,
failed bounds and failed access never select another type.

Rhs = Self is an ordinary declaration default: the named interface T:Add[Output=T]
selects homogeneous addition, while heterogeneous bounds supply Rhs. A qualified
value application such as ops.Add.add(left, right) infers Rhs from ordinary input
constraints before fallback; ops.Add[_] follows the same policy. This also applies
to a value path rooted at type[Owner as Trait]. Dot lookup uses an already selected
trait instance; multiple receiver-matching instances need qualification, not overload selection
from another argument. Operator elaboration supplies the
already constrained right operand's type explicitly, not that default. Primitive
shifts therefore still accept any integer count type. Trait selection uses the fixed
resolved identity even without importing std.ops; shadowing a trait's name does not
change an operator. No candidate search chooses operand types or implementations
from a desired Output. Ordinary local inference still constrains numeric literals.
A method function value likewise fixes Self through its receiver-parameter type,
not its result; its calls require the declared explicit arguments.


Comparison syntax elaborates to shared borrows at the operands' own Self/Rhs types,
not affine acquisition or reference peeling. Both method origins are fresh and
independent; well-formedness supplies only necessary bounds. Public labels remain
self/right. Qualified calls admit the ordinary shared-input adjustment; explicit
`ref left` and `ref right` select the same Self/Rhs types as the operator even when
the operands are themselves references. This fixed operator elaboration retains
access rather than taking early scalar snapshots.
Standard homogeneous reference equality compares readable referents under their
Equal requirements, not addresses. Shared[T] similarly compares T when T:Equal;
Shared.ptr_equal is the separate explicit allocation-identity operation.

| Comparison | Exactly one selected method call | True result |
|---|---|---|
| == | Equal.equal(ref left, ref right) | Returned bool |
| != | Equal.equal(ref left, ref right) | Logical negation of returned bool |
| < | PartialOrder.partial_compare(ref left, ref right) | Some(Less) |
| <= | PartialOrder.partial_compare(ref left, ref right) | Some(Less) or Some(Equal) |
| > | PartialOrder.partial_compare(ref left, ref right) | Some(Greater) |
| >= | PartialOrder.partial_compare(ref left, ref right) | Some(Greater) or Some(Equal) |

None makes all four ordered comparisons false. In particular, <= does not expand
into < or ==, > does not reverse operands, and >= is not not (left < right). A comparison
method's own calls/effects remain ordinary code. None means unordered, not a typed
operational failure. PartialOrder publishes Equal as a required capability, not a
blanket implementation or proof of agreement: each implementation must supply that
requirement. The library consistency condition is Some(Equal) exactly when equal
returns true, with compatible reverse/transitive relations where those instances
participate. These are result preconditions, not optimizer axioms or memory-safety
assumptions.
IEEE NaN remains unequal to itself. Heterogeneous implementations imply no reverse
implementation; Equal[Rhs] alone implies no ordering.

`@derive(Equal)` on a struct or enum declares one checked `Equal[Self]` implementation
with field-wise structural equality. A record compares fields in declaration order;
an enum first requires the same variant, then compares that variant's payload in
declaration order; empty variants equal themselves. Comparison short-circuits at the
first unequal field or payload. The implementation compares shared operands and
copies, moves, or destroys no field. It targets the standard `Equal` identity used
by `==`, so no import is required. The generated implementation is checked like the
equivalent manual implementation. Its conditional requirements follow the actual
field/payload comparisons and their coherent implementations, not mere occurrence
of a generic parameter. A field of type T needs T: Equal; a field of type S.Key
needs equality for S.Key, not for S; an unconditionally comparable Wrapper[T] does
not impose T: Equal. Requirements constrain the generated implementation, not the
nominal declaration. Generated implementation declarations are available for
recursive field comparisons under their checked requirements; arbitrary recursive
trait goals do not prove themselves. A concrete field with no usable Equal
implementation diagnoses at the marker. A manual `Equal` implementation that
overlaps the generated one conflicts and diagnoses. The standard library supplies
ordinary `Equal` implementations for primitives, tuples, references, Option/Result, and its
containers under their element requirements; `@derive(Equal)` does not synthesize them for
library types. `@derive(Equal)` does not derive `PartialOrder`, ordering, hashing,
formatting, or a heterogeneous `Equal[Rhs]`.

Unary logical not  and binary and/or remain bool operations. A generic arithmetic API
declares its needed Output equality rather than assuming every Add returns Self.
No implicit structural-equality/order implementation or allocation-freedom follows
from implementing these ordinary methods; `@derive(Equal)` is the explicit exception.
The [numeric operator caller](specimens/numeric-report/README.md#fixed-operator-interfaces)
compares borrowed checked arithmetic with an owning, resource-preserving offset
operation and a genuinely partial interval order.

Sorting/searching libraries may require consistent ordering and compatible comparison
policies for their result guarantees. Those are not implicit compiler laws or
permission to omit bounds/ownership checks. A comparison may mutate its own context;
returning Ordering alone certifies neither purity nor mathematical totality. The
[slice-algorithm specimen](specimens/stdlib/README.md) and its
[bounded metadata-index caller](specimens/text-records/README.md#stable-metadata-index)
compare borrowed callbacks, fallible ordering and ordinary disjoint initialized
exchange without a Copy requirement or another standard ordering trait.

Checked interface identity includes types, origin/domain bounds, associated members,
public conditional Copy/variance, dependency and readiness contracts, complete
cleanup obligations, must-use, callable contracts, and any
promised layout/effect properties. Changes to private fields may change a published
derived type property; tools must expose that change. Body-only optimization facts cannot
silently strengthen an ordinary callable interface.

## 7. Callables and closure environments

### Receiver adjustment and function values


A method declares owned Self, ref Self or mut Self. Dot lookup selects its public
method and receiver adjustment before access checking; failure never retries.
Shared/exclusive receivers may borrow an owner or reborrow their matching target
through safe-reference shells, preserving clamps and actual leases. An exclusive
receiver may reserve for that immediate call.

An owned receiver needs an operand already of Self; it cannot peel a descriptor to
duplicate its referent. Write deref explicitly. A target binder already names Self,
so ordinary acquisition may duplicate a usable Copy target, not extract an affine
one. True move still requires owned storage. Named managed values must be moved
into uniqueness-sensitive recovery.

Qualified methods supply their receiver as an ordinary argument. A known shared
input may borrow in `Type.method(value,...)`; a fresh exclusive borrow still writes
`Type.method(mut value,...)`. Free, generic and function-value calls apply the same
public input rules. Helper extraction cannot invent target snapshots or implicit
exclusive reborrows, and specialization cannot alter the checked plan. Dot lookup
does not search for a reference-Self owning method as a borrowing fallback.

When a reference and its referent both implement the same trait method, an already
matching reference receiver is used before introducing a borrow of the reference's
metadata slot. Thus `let r = mut iterator; r.next()` reborrows the iterator rather
than requiring var r merely because the standard reference-forwarding implementation
also exists. This choice precedes access checking, not a retry after permission
failure. A generic body's declared bound fixes its receiver adjustment before
substitution; concrete instantiation does not redo lookup.

A function value has the complete value/reference parameter and result contract.
Pointer types and callable bounds may omit parameter names for positional-only use;
a written public label is necessary for named invocation through that interface.
Target-local parameter names do not change a function value's published labels.
Write `fnptr(i64) -> bool` for an environment-free Copy function-pointer type and
`F: fn(i64) -> bool` for a shared-environment callable requirement. A callable bound
can admit captured state; a pointer type cannot. Pointer invocation can quantify origins, not runtime-universal type/const
parameters. Static generic function items and generic callable bounds can retain
those binders without implying runtime-erased polymorphic dispatch.
`fn(...)` is not a standalone value type. Exclusive/consuming erased callable value
types do not exist; use a generic bound or an opaque concrete return. Explicit-Env
receiver contracts likewise belong to literals and callable/opaque bounds, not
fnptr types.
Environment-free function pointers supply shared invocation; the ordinary access
adaptation also admits compatible exclusive/consuming bounds. That changes environment
access only, not parameter acquisition, result origins, or the declared failure policy.
A named generic function item retains unfixed type/const declaration binders under
section 6; a requested monomorphic interface projects an instantiation. Declaration-bound origin parameters
may remain fresh invocation binders in a compatible `for[...] fn` interface, or
instantiate at fixed origins supplied by that interface. For example a callback's
Watched[origin counter,T] can use the fixed counter origin of the fold's state while its
outer mut state borrow remains fresh per invocation. Explicit fixed origin arguments
and captured implementation origins cannot be promoted to universal binders. These
are public interface instantiations/adaptations, not source rechecking. A noncapturing closure may become an expected compatible pointer;
capturing closures never implicitly become pointers. Direct and indirect calls with
the same caller interface have the same argument acquisition/reservation rules,
independent of target-body
knowledge. Taking a bound method requires an explicit closure; no hidden environment
allocation or receiver lifetime extension is introduced.

A nominal type exposes one callable contract through a public inherent `call`
method. The declared receiver selects shared, exclusive, or consuming invocation;
its parameters, origins, labels, and results are the complete contract.
`counter(2)` elaborates to that method's bounded receiver call. Private helpers or
same-named trait methods do not create another callable overload. For example:

```vero
struct Counter { value: i64 }
impl Counter {
    pub fn call(self: mut Self, step: i64) -> i64 {
        self.value = self.value + step
        self.value
    }
}
```

This supplies `mut fn(step: i64) -> i64` without a separate callable
implementation syntax or body-based invocation choice. Function pointers and anonymous
environments have their intrinsic checked contracts. A closure's synthetic capture
slots retain their declared writability even under exclusive environment access.

Reference-shell callable lookup uses the same checked receiver adjustment for both
invocation and callable-bound satisfaction. A shared target receiver can forward
through ref F or mut F. An exclusive target receiver can forward through mut F when
the wrapper's invocation supplies exclusive access; shared wrapper access cannot
upgrade it. An owning target receiver is not silently forwarded through a reference. Explicitly
acquire a Copy target with deref if wanted; an affine pointee cannot be extracted. Borrowed forwarding uses the actual target; it does not invent writable storage
or allocate an adapter environment. It preserves the target's existing result
family and its published bounds, not a fresh wrapper-associated output identity.

In particular, a mut-callable F admits an mut F subject for the corresponding
mut-callable bound. Fresh target-call origins instantiate anew at each invocation;
fixed/captured origins and the complete domain are preserved. An explicit environment-
borrowed result remains bounded by the wrapper invocation's real storage/receiver
lease, not freely by the longer origin inside a stored reference. Do not promote
fixed origins to fresh binders, flatten stored exclusive-reference leases, or lend
from a Copy snapshot destroyed by an owning invocation. The same public interface
adaptation proof is required as for other forwarding, without rechecking a target body.

Non-environment-lending generic helpers can take a callback by value and make its
local slot writable when they invoke it exclusively. A caller may supply a Copy
function pointer directly, transfer an affine environment, or pass mut callback
to retain that environment and its state. These are consequential ownership choices:
owned environment cleanup occurs at the helper's exit; cleanup of a borrowed
reference does not destroy its target. Returned borrowing and cleanup still obey
section 8; a fixed result type cannot hide a borrow of a dying local environment.
An environment-lending helper instead exposes the necessary receiver/result relation.

### Prepared-input boundary and native representation

All invocation inputs are owned values or checked reference descriptors after any
shared-input, receiver or direct-borrow preparation. Target compatibility follows the interface,
including higher-ranked domain and result guarantees. No alternate Copy-sensitive
read ABI is part of language semantics. Owned values may pass in registers or
indirectly; borrowed descriptors retain their meaning. Checked ABI adaptations are
allowed only when observationally equivalent, without source rechecking, hidden
allocation, or altered destruction. This is an internal ABI, not public C/Vero ABI.

### Contextual closures and captures

A closure is a concrete anonymous environment plus an ordinary call contract.
Capture slots hold acquired values or explicit borrowed capabilities, not publicly
projectable/destructurable record fields, including through an explicit environment
receiver.
Write an optional `for[...]` invocation binder/domain, then `fn` or `consume fn`,
an optional capture list, parameters, an optional result clause, and the body:
`for[origin call] fn[value](item: ref[call] T) -> R { ... }` illustrates the order.
The brackets immediately after fn always construct captures; `fn[]` explicitly
captures nothing. The for-list may bind origins, types and const parameters. These invocation binders
scope over the call contract/body, not capture construction. A generic literal is a
statically dispatched callable, not an erased runtime-universal pointer. Universal
type/const binders must be written or supplied by an independently declared generic
expected contract; incompatible ordinary calls do not invent polymorphism.
Construction happens once in the enclosing scope; each invocation
instantiates the call contract anew. An outer origin used by a capture initializer
remains that fixed outer origin, even when the invocation binder shadows its name.

Each literal introduces a distinct type family applied to its checked free
type/const/origin dependencies: capture types, complete result signature, domain, typed-body
dependencies and retained validation, not every binder lexically surrounding it.
Its own invocation binders are not free indices. Publishing that application is
part of checking the provider, not permission for clients to inspect its body.
Preserve genuine phantom indices, but do not add unrelated enclosing binders to a
literal's family. Real recursive type dependencies still pass the ordinary occurs
and cycle checks; fixed-shape defaults add no omission-indexed family equations.

An independently available expected callable interface supplies omitted parameter/
result types and omitted origins inside written types of an anonymous literal.
Match the written type structure and preserve the expected interface's fresh
invocation binders, fixed origins, complete domain and input/result correlations.
Explicit origins are not overwritten; ordinary interface adaptation still applies.
Only remaining origin omissions without contextual information use section 3's declaration
defaults. Adding a type annotation that repeats the expected shape must not silently
replace its origin relationships with new binders or a receiver default.

Do not derive the expectation from the same body's returned provenance, invent
outlives assumptions, or retry with another policy after a conflict. A literal has one checked contract. Calls instantiate its declared binders, not
recheck or retarget its source body. Independently declared named
interfaces retain declaration-time elision; implementation methods inherit omitted
relationships from their trait instead. A body cannot invent stronger public bounds
or alter dependency permissions. For example a factory returning `opaque[origin data] fn() -> ByteView[origin data]` may implement it with
`fn [data]() -> ByteView { data }`: the written view type keeps the expected
external-data relationship rather than borrowing the environment.

A closure captures free bindings using ordinary acquisition:

```vero
let minimum = 20
let accepts = fn(ref row: Row) {
    row.score >= minimum
}
```

- Duplicable values are captured as owned snapshots.
- Affine values transfer into the closure.
- Borrowing an outer variable is explicit.
- Private mutable closure state is explicit.

```vero
var update = fn[mut count]() {
    count += 1
}
```

An explicitly captured reference remains a reference; value capture is not deep
snapshotting. A shared mutable handle likewise retains its shared identity.

`fn`, `mut fn`, and `consume fn` bounds specify shared, exclusive, and owning
environment invocation. A plain anonymous literal infers the least environment
access its checked body needs; `consume fn` can require owning invocation even when
the body only reads. Named functions and environment-free fnptr values need no
owned environment. An opaque callable explicitly publishes its invocation bound.
Repeated invocation and Copy of an environment remain different capabilities.

Without a capture list, infer static free-place captures in first-use order.
Capture a used owned record-field path rather than an unrelated whole record, but
stop at a dereference, indexing operation, or method receiver. Those operations
remain in the invocation body. A whole-root use subsumes its field captures. Each
selected capture uses ordinary value acquisition and must satisfy the same custom
Drop, borrowed-storage and joint-readiness restrictions as a local binding.
Inference does not move an affine field out of a custom-Drop ancestor or borrow
instead because a transfer failed.

A written capture list is complete unless it ends in `..`. Its ordinary entries
acquire values, `move name` forces transfer, `var name` constructs private writable
state, and `ref name`/`mut name` borrow target places. Named initializers such as
`threshold = config.minimum` select an explicit snapshot; `var state = initial`
selects a writable owned slot. Initializers run once in written order in the outer
scope, followed by inferred remainder captures in first-use order. Captured names
do not become a temporary initializer scope. Explicit roots suppress overlapping
inferred captures. Inferred owned captures are not writable merely because the
closure is mut-callable.

A consuming invocation acquires the environment by the ordinary rule: it may
invoke a duplicate when Copy is proved. `(move callback)(...)` explicitly invalidates
even a Copy environment. A callback owns its captures even when never invoked;
skipping it still destroys those captures. Capture slots clean up in
construction order, like record fields, after outgoing values are protected. Escape analysis cannot
choose a different source capture policy.

Explicit borrowed initializers acquire exactly their written reference layer, not
an implicit owner borrow. A plain reference capture is still a descriptor. Capture
initializer failure belongs to the surrounding admitted region, not the callback.
Interrupted construction destroys completed captures in construction order while
protecting the outgoing value; initializer auxiliaries keep ordinary region order.

Capture permissions and invocation access serve different purposes. A plain
anonymous `fn` without explicit self infers the required shared, exclusive or owning
environment receiver needed by its checked operations. It does not infer capture
ownership. Bounds remain explicit: `F: fn(...)` promises shared
invocation, `F: mut fn(...)` exclusive, and `F: consume fn(...)` consuming.
Nominal call methods likewise keep their declared receivers.

| Literal form | Invocation access |
|---|---|
| `fn(args)` without explicit self | Infer required shared, exclusive or owning Env access |
| `consume fn(args)` without explicit self | Own Env |
| `fn(self: ref Env, args)` or `fn(ref self: Env, args)` | Explicitly require shared access |
| `fn(self: mut Env, args)` or `fn(mut self: Env, args)` | Explicitly require exclusive access |
| `fn(self: Env, args)` | Own Env |

Infer access to the captured environment, not whether the body contains a write.
Mutating an explicit `mut T` parameter alone requires no exclusive Env. Calling a
declared exclusive operation on captured C, reborrowing through a captured exclusive
reference, or lending an exclusive reference to captured storage does. Use declared
callee contracts, not their implementations. A writable capture that is only read
can still yield shared invocation. An immutable owned capture stays immutable under
exclusive or consuming invocation; an owned exclusive reference can mutate its
referent without making its own descriptor slot writable.

Moving an affine owned capture requires owning invocation; infer that requirement
from the checked capture operation under declaration-time Copy facts. Moving an
ordinary owned parameter does not consume the environment. Borrowed captures never
grant owning extraction, even if the environment itself is consumed. Infer from
access demands, not from escape requirements or a favorable result-origin choice;
never upgrade a capture or retry a failed borrow as ownership.

The environment and invocation have one checked contract; there is no per-omission
capture or receiver plan. Anonymous literals have complete input lists.

A consuming call destroys remaining captures before returning even if its body only
reads them. Write consume fn to force that cleanup choice when the body does not
otherwise require ownership. An explicit self freezes the receiver contract and
rejects stronger body access. `mut fn` remains a callable requirement, not a literal
mode modifier; a mut borrow expression around a literal still obeys ordinary
addressability, writability and temporary-cleanup rules. Do not combine consume fn
with explicit self.

An explicit owning self additionally
binds the whole environment, for example to return Err(self) when admission refuses
work and retry the same callback later. It names the same owner as the captured
bindings, not another copy. Whole-environment acquisition requires every capture
to be ready; moving an affine capture out prevents returning self until repaired.
The [closure program](specimens/closures/README.md) exercises this ownership-preserving
retry without reconstructing or exposing capture fields.

Borrowed receivers retain section 3's result-default rules when context has not
already supplied the relationship. Explicit self participates in ordinary input
selection. Inference never changes capture acquisition, grants writable permission,
or repairs escape. A body edit can change a local inferred callback from shared to
exclusive or owning and therefore reject an immutable callback slot, a retained
use, or a published weaker bound; diagnose the captured operation causing that change. `Self` remains the
lexical implementing type. Env denotes the concrete environment or the subject
of a callable/opaque bound; it does not expose capture fields.

Shared invocation can adapt to exclusive and either to consuming invocation when
the complete domain, results, and cleanup permit it. In particular, consuming
adaptation cannot return a borrow into the environment it destroys. A Copy environment
may be copied for owning invocation; consume-callability is not a linear-use promise.
Receiver access does not override an immutable owned slot or a shared capture.

A lending callable can use its ordinary shared/exclusive form when explicit inputs
contribute no nonstatic candidates: `opaque fn() -> ByteView` lends through the
shared receiver, and `opaque mut fn() -> ref i64` through the exclusive receiver. For example:

```vero
fn viewer(data: Bytes) -> opaque fn() -> ByteView {
    fn [data]() -> ByteView { data.view() }
}
```

The bound supplies the literal's expected receiver/result relationship. Use an explicit
reference receiver such as `fn(self: ref Env) -> ref i64` or
`fn(self: mut Env) -> mut i64` for named or mixed-input relationships; `Env` remains
available rather than compulsory for simple lenders. Callers still write
`callback(args)`. Borrow the actual environment, not a Copy snapshot; keep every
retained result loan and reference-wrapper storage lease. A consuming receiver may
return external descriptors/owned captures, not storage it destroys.

A captured shared view returning `ByteView[origin data]` instead publishes independence
from the environment. Without that written or contextual relationship, omission
may conservatively tie the result to the receiver even when the body merely copies
external metadata. Neither body inspection nor Copy eligibility recovers a stronger
public contract. Adding a nonstatic-origin-bearing argument disables the fallback;
keep a fixed relationship explicit in an API that must survive that refactoring.

Invocation binders and their admissible domain share one for-list:
`F: for[origin a where S: origin a] fn(S.Item[origin a]) -> void`. The same prefix applies to a
literal or fnptr type, subject to that kind's allowed binders. Binders keep their
explicit kinds and distinct identities; a where-clause follows them inside the
brackets and uses ordinary comma-separated predicates. Its
requirements belong to that invocation domain, not the enclosing function.
A domain with no written binders uses `for[where T: Requirement]`; omitted
input/receiver origins retain their ordinary meaning. Empty `for[]` diagnoses.
Each omitted input origin in a pointer or callable contract is a distinct fresh
invocation binder, including origins in borrowed nominal input types.
An implicit shared/exclusive environment receiver has its own independent fresh
origin; a pointer/owned receiver has none. Fixed written or captured origins are
not freshened. Elided outputs use ordinary input-selection rules, not new binders.
Generic callable bounds/literals can quantify types/consts; pointers quantify only
origins after any monomorphic projection. Input well-formedness and explicit bounds
delimit every binder's admissible domain;
there is no unconditional static invocation or deeper higher-rank nesting.

For example `fn(record: ref Record) -> bool` quantifies independently over its outer
borrow and Record data origin, subject to data outliving that borrow. It is not
literally `for[origin a] fn(record: ref[a] Record[origin a]) -> bool`. Compatibility must be proved
from the public interface: known covariance and an origin-shortening forwarding
call can permit adaptation; opaque/invariant family arguments need not permit it.
The same interface-adaptation proof applies to generic forwarding and concrete
function values, not nominal trait-implementation matching or private body inspection.
Keep explicit correlations where necessary; matching apparent arity is insufficient.


### Callback scope

Callbacks use ordinary explicit literals, including nested resource helpers. There
is no flat use fn remainder-binding surface. Return, propagation and loop exits
obey their actual function/block scopes. A lexical Result handler is not a callback
boundary and acquires no outer captures. Moving work into a callback can change
acquisition, cleanup and return scope; indentation alone is not that refactor.

### Concrete opaque returns

Outgoing-position `opaque Trait` hides one concrete type chosen by the callee,
not only a callable. An opaque leaf inside Result may hide a success or error type
under the same dependency/domain rules. The opaque keyword identifies hidden type identity; impl
introduces implementation declarations, not return types. Callable spellings are
bounds using the same mechanism. Opaque leaves may occur inside ordinary return
constructors, including Result. `opaque Trait + Other` is closed;
`opaque[origin saved, T, N] Trait + Other` lists permitted dependencies before the whole
bound list. There are no argument-position opaque parameters or associated
definitions of the form `type Item = opaque Trait`.
An equality in an opaque bound, such as `opaque Iterator[Item = u8]`, uses section 6's
ordinary associated-equality rules; it constrains the exposed contract rather than
defining another opaque type. Each opaque position has one hidden identity keyed by
its canonical declaration/result position, enclosing implementation/trait/Self
context, and explicitly listed invocation arguments; all producing paths agree.
Listed but unused indices remain public indices, not body-pruned implementation
details. An absent Err/never position contributes no alternate type. Different
closure literals are not one type just because their methods match.
Use an explicit enum for runtime alternatives; dynamic erasure is outside this baseline.

`opaque[origin saved, T] Trait` bounds the free dependencies of the whole hidden
scheme, naming existing origin, type or const parameters rather than binding new
ones. This includes representation, phantom indices, callable signatures and typed
bodies, nested families, public guarded bounds and retained alias validation—not
just runtime fields. A ref[a] T capture requires both `origin a, T`, plus T:origin a
validity; the T entry permits type dependence, not necessarily ownership of a T.
An owned T preserves dependencies carried inside T without separately listing them.
Canonical context identifies a family but does not authorize hidden use of an
unlisted Self or other contextual parameter.

A closed form permits no free nonstatic origins or unlisted generic dependencies.
Origins bound wholly inside the returned callable's invocation are not free factory
indices; an escaping factory-local origin remains invalid. Merely consulting an
input to construct an independent scalar output does not make the output scheme
depend on that input. Conversely, returning a phantom Stamp[origin a] requires a
even with no stored reference. Public signatures do not silently grant permission.

Thus a method call[origin a,T](self:ref[a]Self, minimum:T) returning opaque[T]
fn(ref T)->bool has identity H[context,T], independent of its receiver borrow a.
Listing a would instead publish H[context,a,T]. Validate the full applied method
domain, including input-implied Self:origin a, before projecting either result.
Index omission establishes type equality, not an outlives or release theorem.

Dependencies are permissions, not proof of actual presence, outlives, independent
exclusive access, harmless cleanup, or allocation. A generic captured guard may
write through caller-reachable slots on drop. Actual construction and eventual
cleanup retain those obligations. Prove validity of every permitted retained
family for a use; a capture-list entry is not itself Hidden: origin a.

Publish ordinary bounds, associated-type equalities needed by users, domains,
conditional properties expressly exposed, and checked origin variance. Do not
expose private Copy automatically. An explicit Copy bound holds for every admitted
instantiation. For example, `opaque[T] (fn(ref T) -> bool + (T: Copy => Copy))`
accepts affine T while promising Copy for Copy T; check that implication against
the hidden representation. An unpromised opaque predicate still hides Copy even
at u64. An exact marked nominal return is another API choice, not a required
wrapper for conditional properties. Infer variance from stored representation and
public contracts, treating a distinguished self receiver as the environment,
not an unrelated negative input that makes all lenders invariant. Hidden fields
remain inaccessible. Opaque field/alias types and associated definitions of opaque
types remain outside this return-position subset.

Explicit dynamic erasure is a later library/interface boundary, not forbidden in
principle. Borrowed erasure need not allocate; owned erased storage and dispatch
are separate explicit choices. Dyn compatibility, object lifetime, associated-family
exposure, and dispatch ABI must be specified before that feature is implemented.

#### Trait method return families

Trait requirements and default methods may use the same return-position opaque
leaves. Each position denotes an anonymous associated result family, keyed by the
selected implementation, trait/method identity, position and listed invocation
arguments. Repeated calls with the same indices produce the same applied type,
not a fresh hidden identity per invocation. Runtime configuration does not change
that identity. The family inherits the method's published well-formedness
requirements and admissible domain, including input-implied origin validity.

An implementation inherits or explicitly repeats the corresponding opaque positions
and supplies one checked concrete representation for each throughout that domain.
Its opaque syntax defines the requirement's implementation family, not a second unrelated free-function
opaque type. A concrete return annotation cannot reveal the hidden representation.
All producing paths must agree, as for free functions. A default body is checked once
under the trait's assumptions; inheriting it substitutes the selected implementation's
arguments, not rechecks its source. An override supplies that implementation's own
family. Recursive normalization cannot certify its own representation or bounds.

Implementation headers may explicitly strengthen output bounds, including Copy,
or reduce dependency permissions. They cannot widen permitted dependencies, narrow
admitted domains, strengthen inputs or change the surrounding return shape.
Unknown generic Self:Trait code receives only the trait requirement's guarantees.
A publicly selected implementation can expose its explicit stronger output contract,
not additional guarantees inferred from a favorable body. Inherited defaults do not
publish extra bounds merely because their bodies satisfy them. Opaque Copy still
requires an explicit published Copy bound. Unknown-Self result projections are
invariant; when public implementation selection normalizes one to its opaque
identity, that identity's published checked variance applies.

Self can appear in the dependency list to permit dependence on that type.
A borrowed ref[a] Self needs `origin a, Self` and Self:origin a validity, even
though the callback does not own Self. Context identity is not hidden-use permission.
An opaque value result is Sized; a reference-only method does not thereby require
Sized Self. These are the ordinary dependency and
layout rules, not a trait-specific escape or capture policy.

The [factory library and separate consumer](specimens/closures/README.md#trait-factories)
return anonymous predicates, compose two producers in a generic default method and
lend a predicate through a shared receiver. No named environment, erasure or allocation
is required by the opacity mechanism. [Public result projections](#public-invocation-results)
name these existing families for downstream bounds, storage and result contracts
without exposing their representations. A named associated output remains an API
choice, not a prerequisite for naming an anonymous environment. Projection does not
add associated definitions of opaque types.

### Public invocation results

A callable requirement can introduce a provider-associated signature witness with
`type[indices] Bound` at an outgoing position, including a success or error leaf
inside an ordinary Result constructor. It names an existing family, not erasure
or a default-type equation. The
indices name distinct existing invocation type, const or origin binders;
`origin a` retains its kind. This form binds no new invocation parameter and is not a value type, an opaque declaration or a capture-permission
list. For example:

```vero
trait MakeCall[T: Ranked] = fn(minimum: T) -> type[] fn(ref T) -> bool
trait DefaultMaker = for[T: Ranked]
    fn(minimum: T) -> type[T] fn(ref T) -> bool

type Selection[C, T: Ranked] =
    type[C as fn(minimum: T) -> _].Output
where C: MakeCall[T]
```

MakeCall[T] fixes an outer T; its type[] witness is uniform across remaining
invocation binders, not across different outer arguments. DefaultMaker promises
the operation for every admitted T and entails each corresponding fixed-T view.
A helper storing or forwarding a result at one T needs only MakeCall[T], so an
ordinary monomorphic producer can participate without implementing a universal API.

For each subject and fixed surrounding arguments, the provider must publish one
existing result type per index tuple, uniform across every other invocation binder
throughout the admissible domain. Compare admissible assignments at the same index
tuple using each assignment's input well-formedness and declared assumptions; no
inadmissible static invocation is required. `type[T]` promises the same result across
fresh receiver origins; `type[origin a, T]` may distinguish a. `type[]` requires one
result across the entire invocation domain. All invocation binders still share the
ordinary flat domain; this is an additional result equality obligation, not a new
quantifier scope inferred from which origins happen to be written.

Prove uniformity from the checked public result scheme and its declared constraints.
A concrete producer returning its exact closure family D[T] can supply that witness. A public
opaque[T] result of call[origin a,T] supplies H[T], uniform in the omitted a by
its checked dependency contract. An explicitly a-indexed opaque family H[origin a,T]
does not become uniform in a merely because it retains no receiver borrowing or
has identical hidden layouts. An unresolved phantom index
also cannot be discarded. The witness is the selected public result itself, not a
compatible common supertype chosen from its bounds; variance alone is not equality.
A provider that cannot establish that equality fails conformance; do not restrict
its invocation domain or inspect specialized bodies to make it conform.

The constraint introduces no new result identity or opacity boundary. Equivalent
views and transparent aliases refer to the provider's same checked result. Generic
clients receive the stated bounds and ordinary associated-family dependency/domain
obligations, including the subject's and indices' carried families. The index list
is not a permission to capture a receiver borrow or a promise that nothing is
retained. An actual opaque-producing declaration still exposes only its published
bounds, dependencies and variance: private Copy never leaks through a projection.
A nominal callable's already-public structural Copy predicate, by contrast, remains
available after public normalization. Unknown result families remain invariant.


Witnesses name fixed-shape public outputs, not default parameter types. There is no
.Parameters namespace, omission reflection or hidden slot discovery. A cache names
a producer's existing family and provides separate install/install_with operations.
Construct the new selection, run policy, then replace/destroy the old selection.
Store selection before producer and policy in cleanup order. The supplied path has
no unused minimum: its construction/drop intentionally disappears. Producer Copy is
not required for selected-family Copy. Retroactive naming of an inline void
installer's default callback is deliberately lost.

`type[C as fn(arguments) -> _].Output` projects a complete applied public result.
It projects the whole ordinary output, including Result when present. Public
associated-type projections may then name its payloads; there is no separate
callable .Error namespace. Selection does not inspect defaults.
The subject is a callable type or resolved function/method item, not a runtime
expression. Labels/arity select one contract. Normalized input patterns may contain
local _ holes; public constraints and declared generic fallbacks instantiate that
fixed scheme. Output comes from the scheme, not a desired bound, private body or
omitted slot. Substitution preserves its selected plan and origin domain.

Residual query binders may remain only when grounded public evidence proves the
same output for every admissible completion. Thus discard[T](value:T)->void can
project void without choosing T. Preserve phantom/validation dependencies, occurs
and cycle limits; contradictions or an ungrounded recursive proof do not establish
uniformity. Unknown families stay invariant. Invalid applications remain invalid.

Fix origins on which the result depends. fn(self:ref[a] Env)->_ applies a callable
receiver; fn(ref[a] F)->_ applies an unbound method's first ordinary input. Use its
checked relationship, not fresh elision. No residual local binder escapes.
`type[F as Trait].method[args].Output` is concise when declaration arguments and
the public scheme determine the result. Otherwise use the applied signature query
on the resolved method. A result query changes no return carrier or propagation
policy. Normal visibility/member resolution applies.

Projection runs nothing, creates no default/capture, grants no constructor rights
and promises no loan release. Opaque results retain their identities and only
published guarantees. Equal outputs do not imply equal producers/inputs. Runtime
pointers retain their monomorphic/origin signature; no boxing or source rechecking.

## 8. Cleanup and fallible completion

Normal exits destroy initialized owners exactly once, excluding transferred values.
Locals drop in reverse declaration order; owned parameters follow locals in reverse
parameter order, with each parameter's default auxiliaries immediately afterward
as specified by [value defaults](#value-defaults-and-call-shape-contracts);
record/tuple fields and active variant payload fields in declaration order; list/array elements in ascending index order; captures in construction order.
For consuming invocation, the closure environment or nominal callable is the
distinguished first receiver: after locals, destroy remaining ordinary parameters
in reverse position order, then the remaining consumed environment. A shared/exclusive
invocation borrows rather than destroys its environment. Unconsumed temporary
callable owners remain in their caller-side expression region; transferring the
environment into an invocation removes that owner from caller-side cleanup.
Unbound temporaries drop in reverse completion order at their full expression.
Explicit wildcard disposal follows section 5, rather than creating unnamed long-lived
locals. Shadowing does not accelerate old-owner cleanup.

### Full expressions and control heads

A full expression is a syntactic cleanup region, not every nested expression.
Unbound auxiliary owners belong to the region in which they are created; their
remaining initialized contents are destroyed in reverse completion order when it
ends. Transferring an owner into a named binding, result, callee parameter, or the
hidden for-loop iterator removes it from that auxiliary cleanup. The new owner
follows its own cleanup rules. Copying a descriptor is not such a transfer of its
referent or a way to retain the referent's temporary owner.

| Region | Normal completion boundary |
|---|---|
| Declaration initializer and pattern setup | After acquiring named bindings and disposing ignored components, before the following statement |
| Expression statement | After evaluating/disposing its result |
| Plain assignment | After RHS acquisition, destination evaluation, displaced cleanup, and installation; the RHS is not a separate early-cleanup region |
| Compound assignment | After place reservation, RHS acquisition, activation, invocation and parameter cleanup; remaining auxiliaries share the statement region |
| Block tail | After acquiring the block result, before remaining block-local cleanup and leaving the block |
| Return/break operand | After protecting the outgoing value, as the ordered exit cleanup below runs |
| Control head | After selecting the branch/pattern and preparing its bindings, before entering body, else, or loop exit |
| Each evaluated `and`/`or` operand | After obtaining its bool, before the short-circuit decision/next operand |
| Each attempted match guard | After freezing its bool, before retry or selected-binding acquisition |
| Root omitted-parameter initializer | After that parameter's cleanup at invocation exit, including early refusal; nested regions remain nested |
| Interpolation field | After rendering that field, before evaluating the next field |

Control heads are the bool conditions of if/while; the scrutinees and pattern setup
of match/if-let/while-let and declarations with else; and for-loop iterator setup. A typed handler instead receives an error after the
failed head's crossed cleanup; successful try adds no head boundary. On a successful pattern,
acquire bindings and perform specified residual-component disposal before cleaning
head auxiliaries. Those named bindings remain in their ordinary arm/iteration
scope; a declaration with else instead puts successful bindings in its surrounding
block. On failed if-let/while-let or declaration with else, destroy the acquired
scrutinee and head auxiliaries before else/loop exit. Do not destroy a scrutinee between failed match candidates.
For setup acquires the hidden iterator before auxiliary cleanup; it then remains
owned through the loop. Every iteration has its own item/binding scope.
Freeze the head's bool or selected alternative before cleanup. Destruction can
change continuing storage and invalidate its refinements; it does not reevaluate
the head or choose a different arm. Named results must remain compatible with
those effects.

Control heads have this boundary even when nested inside a larger expression or
call argument. Finishing an inner region cleans only its own auxiliaries, not an
outer call's earlier prepared arguments or owners. Other ordinary operands,
constructor inputs, call arguments, successful try expressions, and pipes do not introduce
new full-expression boundaries. In particular, an ordinary argument's temporary
owner remains through the whole invocation, not merely its argument evaluation.
Transferred callee parameters still undergo that callee's ordinary cleanup.
Parentheses alone add no region; a block tail does. Unevaluated branches and lazy
operands create no owners to clean up.

A borrowed view of a head-local owner cannot be used in the selected body after
that owner is destroyed. Name the owner in an explicit surrounding scope instead.
Moving an actual owner into a selected binding is different: it survives as that
binding, not by temporary lifetime extension. A copied descriptor with independently
valid external data may survive auxiliary cleanup when its public relationship and
actual dependencies permit it. Residual and auxiliary destruction must remain
compatible with every retained result/binding's uses and cleanup; do not skip a
hook, extend a region, or infer early destruction to accept the program.

These rules deliberately make `if condition` and `match condition` clean their
head auxiliaries before branch code, even for a copied bool. They also mean that
inlining a helper's internal match at a call site can change regions: an argument's
owner can live through that helper call but not through a new caller-side match
head. Preserve ownership with a named owner and a suitably bounded block when
claiming that refactor preserves behavior. Hoisting the owner to a larger lexical
scope may retain a resource longer; it is not an equivalent repair by default.
Cleanup can publish a ready borrowed resource into continuing storage. Ending a
head therefore does not establish that all its backing loans have ended.

### Interrupted preparation and destruction

Prepared operands are retained until transferred, invocation/result preparation
finishes, or their call is abandoned. Interleaved lexical/expression regions unwind
innermost first. Return/break/propagation acquisition occurs before remaining cleanup; cleanup
cannot invalidate a held result. Partial records clean up only present descendants;
conditional presence uses conditional destruction flags. Trap, allocator termination,
host panic, and process termination do not unwind or promise cleanup. The prelude
function `assert(condition: bool) -> void` returns on true and invokes this same
defined trap on false. It is an ordinary eagerly evaluated call, not a macro;
libraries can state and enforce programming preconditions without contrived
out-of-bounds accesses or numeric conversions. Hosted defined
traps report best-effort source locations and status 70; that status is not a language
requirement on future embedding/freestanding hosts.

Drop is a reserved checked trait, with one defining implementation covering every
nominal instantiation under exactly its bounds. Its sole hook is
`fn drop(self: mut Self) -> void`, checked with whole typed access. There are no
narrowed receivers, unchecked harmlessness annotations, specialization, or stronger
Copy requirements.

The hook runs before field cleanup and cannot consume self, leave uninitialized
fields, or return an error. It may replace initialized fields within its access.
The custom-Drop ancestor restriction on owned field extraction still applies. Cleanup receives temporary writable permission even for an immutable
owner; this does not authorize ordinary mutation through shared access. Hooks are
not directly callable. Ordinary `drop[T](value:T)` consumes a value, distinct from
exposing the hook; on Copy inputs it drops the acquired copy, not the original.

Effective cleanup is the hook followed by recursive cleanup of every initialized
field, using post-hook contents and the ordinary field order. The hook may use all
typed capabilities, including callbacks and trait methods. Generated destruction of
a plain descriptor does not read its referent; a guard, closure, collection element,
or unknown T contributes its actual or conservatively permitted cleanup uses.

Destruction follows ordinary borrowing-resource semantics. A hook may transfer a
ready borrowed resource into continuing storage—for example returning a checked-out
buffer descriptor to its pool. Destroying the lease does not end the buffer's loan:
the pool now retains it. There is no universal release/restoration marker, implicit
`restores` promise, or requirement that all borrowing end with its first carrier.
Owned allocations containing borrowed fields retain those fields' obligations too.

Check the hook and recursive fields as one ordered operation. Fields remain
initialized and their post-hook values receive actual cleanup. A ready final Self,
empty field, or ended hook does not prove an earlier referent ready: account for
transfers, indirect calls, retained descendants, and every field's cleanup. Unknown
Drop cannot erase loans or bypass acquisition. Temporary suspension can end with
child cleanup; publishing a ready independent resource can legitimately retain its
backing. Starting an observing hook on a suspended required capability still rejects.

For counter-plus-ByteView precision, put Drop on a CounterCleanup component beside
the plain ByteView in a hook-free outer record. The byte loan can end after actual
use while the counter remains retained to lexical cleanup. No special hook view is
needed. Replacing the ByteView with an observing guard retains its real cleanup uses.

Unknown owned T retains the conservative cleanup contract of its declared bounds;
a particular instantiation cannot weaken the generic body's actual-use or validity
obligations. Writable refinements invalidate as for ordinary calls. Generated field
cleanup does not dereference plain descriptors. Borrowed validity lasts through
actual cleanup uses, not merely the final explicit
read. An unavailable/suspended required capability cannot be made usable by running
Drop or erasing T. Ordinary `drop[T](value:T)` first acquires its ready input;
implicit cleanup of an old plain descriptor can end that descriptor without reading
its referent. Neither path releases a loan retained by another actual holder.

Flush, finish, close, and commit are explicit fallible operations. Their failure
contracts identify any live returned state; ownership alone does not prove retryability.
A close error can accompany release. never blindly retry a possibly released handle.
Consumption, returning, dropping, or cancellation does not prove external completion
or successful release. A trap during cleanup retains the termination contract.

## 9. Numbers and bit operations

Provide i8/i16/i32/i64, u8/u16/u32/u64, target-sized signed int and unsigned uint,
f32/f64, bool, void and never. Native types are distinct from fixed-width types,
even when their layouts coincide. Native integer width follows the selected target;
fixed widths do not. Wire values, file positions and cross-chunk aggregates use
explicit fixed widths. Ordinary local indexes and arithmetic use int. There are
no implicit conversions or mixed-type primitive arithmetic. Unconstrained integer/
float literals default to int/f64 only after local constraints resolve. Contextually
typed literals may select a floating format without first clipping to a machine
integer; typed operands never change width or arithmetic policy retrospectively.
[Scalar byte literals](#scalar-byte-literals) already have type u8; they do not
participate in numeric-literal fallback or contextual width selection.

Lengths, capacities and positions in one collection use int, with valid lengths
in 0..int.max. Negative get/get_mut indexes return None; indexing traps. Slicing
requires `0 <= start <= end <= len`, and split positions require `0 <= mid <= len`;
fallible slicing reports Bounds for violated bounds. Array lengths must be
nonnegative constant ints. Object byte extents, rounded layouts and collection
metadata must fit int.max. Zero-sized elements retain distinct logical positions,
but their collection length is also bounded by int.max. This intentionally gives
up the upper half of the former unsigned logical-count domain; uint remains
available for explicitly unsigned native quantities, not ordinary indexing.

Signed indexes permit a negative intermediate such as len-1 on an empty collection;
they do not make that value a valid index or remove bounds checks. Native32 and
native64 have different limits. Accumulating across independently processed chunks
therefore uses a fixed-width domain type, not an assumption that a total fits int.

For an integer primitive I with width w, unsigned bounds are 0 through 2^w-1
and signed bounds are -2^(w-1) through 2^(w-1)-1. The constants I.min and I.max have type I
and denote those bounds, including the target-dependent size types. Signed bit
operations use the width-bit two's-complement encoding.

Integer literals are mathematical values with decimal, 0x, or 0b spelling and
separators only between digits. Negation of a literal, including parentheses,
participates before range checking; negating a bound signed minimum traps.
Unsigned unary minus diagnoses, including negative zero. Postfix binds more tightly
than prefix: `-1.wrapping_add(2)` negates the method result; `(-1).wrapping_add(2)`
uses a negative receiver. Integer literals may suffix an integer primitive name
(e.g. 0u64, 1u64 << 63); floating literals may suffix f32/f64. A suffix fixes its
operand type before operation selection. No Boolean-as-integer conversion.

| Operation | Primitive contract |
|---|---|
| +, -, *, signed unary - | Exact result or defined overflow trap in every build mode |
| / | Truncate toward zero; zero divisor and signed MIN/-1 trap |
| % | Dividend-signed remainder; only zero divisor traps; MIN%-1 is zero |
| &, \|, ^, ~ | Fixed-width bit operations |
| <<, >> | Checked count; left discards high bits; signed right sign-extends |

Shift counts may be any integer type; negative or >= left width traps. Wrapping
shifts/rotates reduce a nonnegative count modulo width; negative counts still trap.
Wrapping arithmetic reduces modulo width; saturating arithmetic clamps. Wrapping
MIN/-1 returns MIN, saturating returns MAX, but neither permits division by zero.
`try_add/sub/mul/div/rem/neg/shl/shr` return Result[Self,NumericError] instead of
their specified traps. The prelude NumericError has the empty variants Overflow,
ZeroDivisor, OutOfRange, InvalidShift, and Inexact, with no input borrowing.
Arithmetic range failures return Overflow, including signed minimum negation,
MIN/-1 division, and nonzero unsigned try_neg. Division/remainder by zero returns
ZeroDivisor; invalid checked shift counts return InvalidShift. OutOfRange and
Inexact follow the conversion contracts below. try_rem(MIN,-1) succeeds with zero.
Unsigned try_neg succeeds only for zero. try_shl/try_shr check the count, not lost
high bits: a u8 value of 128 shifted left by one succeeds with 0. Checked shifts
therefore cannot replace checked multiplication when discarded bits must cause
Overflow; multiplying a u64 prefix by ten is not equivalent to checked shifts
by three/one followed by checked addition.

Integer destinations offer from (trapping representability), try_from (typed range
failure), wrapping_from, and saturating_from. Integer from/wrapping/saturating are
integer-source operations; floats use the explicit conversions below. Destination
selection does not silently select the source's width/format. Thus
`u64.try_from(1 << 63)` evaluates an int shift before conversion: native64 produces
int.min and then OutOfRange; native32 traps on the shift count. Write
`u64.from(1) << 63` or `let bits: u64 = 1 << 63` to give the operation its intended
portable width. A conversion does not type its argument as its destination.
Integer-literal arithmetic uses the resolved primitive width, not a separate
arbitrary-precision expression language. This keeps contextual floating arithmetic
and operator/helper calls on the same typed rules; mathematical integer literals
themselves remain range-checked only after their context is resolved.

Floating literals require digits around a decimal point, a decimal exponent, or a
floating suffix on a decimal whole-number spelling (1f32). Float syntax cannot take
an integer suffix; integer radix syntax does not acquire a floating interpretation.
Round directly to selected binary32/binary64, nearest ties-to-even. Finite literals
rounding to infinity diagnose; underflow to signed zero is valid. IEEE arithmetic
preserves gradual underflow, signed zero, infinity and NaN without traps for those
values. NaN is unequal to every value; ordered comparisons with it are false. NaN
payloads produced by arithmetic are not portable. `f32.from_bits(u32)` / `.to_bits()`
and f64's u64 equivalents preserve the explicit IEEE binary encoding without numeric
conversion; all bit patterns are admitted. No implicit fusion, reassociation, or
fast-math flags; mul_add explicitly requests fusion. Float remainder/bitwise operators
are absent.

| Conversion | Contract |
|---|---|
| f32/f64.round_from(integer or float) | Nearest-even rounding, including finite overflow to infinity |
| f32/f64.try_from(integer or float) | Exactness; OutOfRange on finite float overflow, Inexact on lost precision/NaN |
| Integer.from_trunc / try_from_trunc(float) | Truncate first, then check finite/range; trap/OutOfRange |
| Integer.try_from(float) | Check original range, then exactness; Inexact only for an in-range fraction |

Exact floating destinations preserve signed zero and same-signed infinity; NaN
is not exact. Exact integer destinations accept either floating zero as zero;
nonfinite input is OutOfRange. For example u8.try_from(-0.5) is OutOfRange while
try_from_trunc(-0.5) succeeds with zero. u8.try_from(255.5) is OutOfRange, not Inexact.
Targets unable to preserve these contracts diagnose rather than relax them.

Precedence, high to low: postfix calls/fields/index, prefix, */%, +-, shifts,
bitwise &, ^, |, comparisons, and, or, range ../..=, pipe, catch clauses. Comparisons do not chain. Formatting
parenthesizes bitwise/comparison mixtures. Plain assignment is a statement with
RHS-first preparation as in section 2; compound assignment uses section 6's
place-first mutating-call contract. No result-location optimization may change
observable value reads into incremental writes to the destination.

### Range values

a..b and a..=b construct ordinary standard range values with same-typed integer
endpoints; endpoint expressions evaluate left-to-right once. They do not enumerate
or allocate. Ascending inverted bounded ranges are empty. IntoIterator produces a
cursor visiting ascending values, with inclusive endpoints stopping at the maximum
without computing maximum+1. Reversal is explicit; no implicit descending range.
A full machine-domain traversal need not have an int-sized length: no universal
exact-size promise, and checked length may refuse.

a.. traverses from a through its integer domain's maximum. ..b, ..=b and .. describe
open slicing bounds; they do not independently implement iteration. Supply an
explicit lower bound or a bounded adapter first.
For slicing, omitted bounds mean zero/length; inclusive end must identify an element.
Apply normal bounds and UTF-8 boundary checks without first overflowing an exclusive
end calculation. Range expressions do not add user-defined indexing or numeric casts.

### Primitive member interfaces and generic abstraction

Primitive inherent members are compiler-owned declarations; users cannot add inherent
implementations to reserved primitive types. Their fixed source/count requirements
are part of the checked interface, not argument-directed lookup among user overloads.
The following signature families use I for an integer primitive, F for a floating
primitive, and S/C for exposed source/count type parameters:

| Members | Signature / admitted source |
|---|---|
| I.try_add/sub/mul/div/rem | `(self: I, right: I) -> Result[I,NumericError]` |
| I.try_neg | `(self: I) -> Result[I,NumericError]` |
| I.try_shl/shr[C] | `(self: I, count: C) -> Result[I,NumericError]`; C integer |
| I.wrapping_add/sub/mul/div; I.saturating_add/sub/mul/div | `(self: I, right: I) -> I` |
| I.wrapping_neg / saturating_neg | `(self: I) -> I` |
| I.wrapping_shl/shr[C]; I.rotate_left/right[C] | `(self: I, count: C) -> I`; C integer |
| F.mul_add | `(self: F, right: F, addend: F) -> F`; one rounding of self*right+addend |
| I.from/wrapping_from/saturating_from[S] | `(value: S) -> I`; S integer |
| I.try_from[S] | `(value: S) -> Result[I,NumericError]`; S integer or float |
| I.from_trunc[S] / try_from_trunc[S] | `(value: S) -> I` / `Result[I,NumericError]`; S float |
| F.round_from[S] / try_from[S] | `(value: S) -> F` / `Result[F,NumericError]`; S integer or float |
| f32.from_bits / to_bits | `(bits: u32) -> f32` / `(self: f32) -> u32` |
| f64.from_bits / to_bits | `(bits: u64) -> f64` / `(self: f64) -> u64` |

The documented wrapping/saturating arithmetic uses the corresponding owned Self
operands/result; unary negation has no right operand. Wrapping shifts/rotations use
an exposed integer count parameter C and the count rules above; rotations cycle
the width-bit encoding. There are no wrapping/saturating remainder members: ordinary
remainder already has no range-failure case. These families add no float remainder,
float bitwise operation, saturating shift, or implicit conversion.
The single try_from family uses the source-sensitive exact/range behavior above;
it does not choose a different declaration by searching argument kinds.

Normal local inference fixes S/C before checking the primitive-source requirement;
explicit brackets can fix them directly. An unsuffixed conversion argument retains
its own literal constraints/default, not the destination's width. Obtaining a member
function item retains unfixed source/count binders; explicit arguments or a
monomorphic expected interface select an instantiation. A conversion cannot infer
its source type merely from the destination result. Intrinsic identity and fully checked
source/target types survive into the checked program before lowering.

This baseline has no source-level Integer/Float kind bound. Bare generic T cannot
call these members or gain them merely by implementing an arithmetic operator trait.
Generic algorithms instead require the particular public trait operations they use,
or accept a compatible conversion/checked-operation function value. User-owned traits
can have coherent implementations for primitives; the compiler owns the intrinsic
members and fixed primitive operator implementations. No generic body is rechecked
under a favorable numeric specialization. A broad numeric hierarchy is excluded,
not an unstated requirement for duplicating every parser/formatter by width.

Decimal parsing, aggregation, and numeric formatting remain ordinary libraries.
The [numeric report witness](specimens/numeric-report/README.md) compares a concrete
loop with generic callback extraction, preserving actual failure state and progress.
Encounter-order parsing and preflight count/sum updates are application contracts,
not global grammar precedence or automatic rollback supplied by failure control.

## 10. Bytes and validated text

Bytes and ByteView contain arbitrary bytes; Text owns valid UTF-8 behind private
fields and TextView borrows valid UTF-8. Literal `"é"` is static TextView and
`b"é"` static ByteView of its UTF-8 bytes, neither allocating. Text and byte-string
escapes are newline, carriage return, tab, NUL, backslash, double quote, and two-digit
hexadecimal. Byte strings permit invalid UTF-8; decoded text literals do not.
No normalization or lossy repair.

### Scalar byte literals

`b'A'` denotes the u8 value 65, not a view, character type or contextually typed
integer literal. The prefix and opening quote are adjacent. Its content is exactly
one printable ASCII character (U+0020 through U+007E, except unescaped single quote
or backslash), or one escape: `\n`, `\r`, `\t`, `\0`, `\\`, `\'`, `\"`, or
`\xNN` with exactly two hexadecimal digits. Hexadecimal letters may be upper/lower
case; escapes denote byte values 0..255 without UTF-8 validation. Empty/multiple
contents, unescaped controls/newlines, non-ASCII source characters, unknown escapes,
Unicode/octal escapes and suffixes diagnose. Thus `b'é'` rejects; `b'\xe9'` is byte
233, whereas `b"é"` is the two-byte UTF-8 view C3 A9. Neither accepted form adds a
Unicode character type. Plain `'A'` remains unsupported.

The type stays u8 through bindings, generic inference, constants, patterns and
arithmetic. `identity(b'0')` selects T = u8 even with a declared T = int fallback;
`let wide: u16 = b'0'` diagnoses instead of widening or retyping the literal.
Ordinary expressions can use `u16.from(b'0')`; this adds no conversion calls to
bounded constant evaluation. Wider constants can use numerical spelling under their
declared type. A byte value has ordinary Copy and temporary-borrow rules, not the
static backing storage of a byte string. `b'\xff' + 1` is u8 arithmetic and traps;
widen before adding when that is the intended operation. Byte literals select no
special Debug presentation: an aliased Bytes still prints numeric elements.


### Text storage and views

Text is an immutable Copy value backed by shared validated UTF-8. TextBuilder is an
affine mutable UTF-8 buffer. Bytes remains affine arbitrary-byte storage; TextView
is a nonowning validated view. Literal text remains static TextView; explicit
Text.from_static gives it an owning static-backed value without allocation.
Text.new is empty and allocation-free. Copy retains backing, not a byte snapshot.
Lengths/offsets are int byte counts. count_scalars scans; grapheme segmentation and
normalization remain separate work. as_bytes is constant-time shared access.
Safe validated text never exposes mutable raw bytes. Text/TextBuilder and their
construction errors belong to std.text; alloc below denotes std.alloc.

```vero
pub enum Utf8Error { InvalidSequence(int) }
pub enum SliceError { Bounds, Boundary(int) }
pub struct InvalidText { pub bytes: Bytes, pub error: Utf8Error }
pub struct FreezeError { pub builder: TextBuilder, pub error: alloc.AllocationError }

impl[origin data] TextView[origin data] {
    pub fn validate(input: ByteView[origin data]) -> Result[Self,Utf8Error]
    pub fn len(self: Self) -> int
    pub fn count_scalars(self: Self) -> int
    pub fn as_bytes(self: Self) -> ByteView[origin data]
    pub fn slice(self: Self, start: int, end: int) -> Self
    pub fn try_slice(self: Self, start: int, end: int) -> Result[Self,SliceError]
}
impl Text {
    pub fn new() -> Self
    pub fn from_static(part: TextView[origin static]) -> Self
    pub fn from_bytes(bytes: Bytes) -> Result[Self,InvalidText]
    pub fn from_view(part: TextView) -> Self
    pub fn len(self: ref Self) -> int
    pub fn count_scalars(self: ref Self) -> int
    pub fn view[origin a](self: ref[a] Self) -> TextView[origin a]
    pub fn as_bytes[origin a](self: ref[a] Self) -> ByteView[origin a]
    pub fn slice[origin a](self: ref[a] Self, start: int, end: int) -> TextView[origin a]
    pub fn try_slice[origin a](self: ref[a] Self, start: int, end: int)
        -> Result[TextView[origin a],SliceError]
    pub fn range(self: ref Self, start: int, end: int) -> Self
    pub fn try_range(self: ref Self, start: int, end: int) -> Result[Self,SliceError]
    pub fn try_into_bytes(self: Self) -> Result[Bytes, Self]
}
impl TextBuilder {
    pub fn new() -> Self
    pub fn from_bytes(bytes: Bytes) -> Result[Self,InvalidText]
    pub fn view[origin a](self: ref[a] Self) -> TextView[origin a]
    pub fn as_bytes[origin a](self: ref[a] Self) -> ByteView[origin a]
    pub fn append(self: mut Self, part: TextView)
    pub fn try_append(self: mut Self, part: TextView) -> Result[void,alloc.AllocationError]
    pub fn into_bytes(self: Self) -> Bytes
    pub fn freeze(self: Self) -> Text
    pub fn try_freeze(self: Self) -> Result[Text,FreezeError]
}
```

TextView validation scans once, allocates nothing, and preserves the input origin.
Report the first invalid sequence's starting byte offset, including truncated tails;
reject overlong encodings, surrogates and values beyond U+10FFFF. InvalidText returns
the actual rejected Bytes with no input loan or reconstruction. TextBuilder.from_bytes
needs no allocation or copy; into_bytes recovers its actual buffer. Text.from_bytes
validates then freezes, with fatal hosted metadata OOM. Recoverable freezing instead
uses try_freeze, returning the actual builder on refusal without allocating its error.
Freeze can transfer compatible byte backing without a byte copy, but may allocate
managed metadata. No silent COW or second policy under optimization is promised.

Text.from_view explicitly copies the selected bytes into independent compact
backing, with hosted fatal OOM. It must not retain a large source buffer to pretend
compaction succeeded. range/try_range instead retain the managed backing and may
keep the whole allocation. They return owning Text, not a lifetime-extended view.
Static backing may be retained without a count or allocation.

slice/try_slice borrow; check bounds first, then start and end scalar boundaries,
even for empty slices. End-of-view is a boundary. slice/range trap; their try forms
return Bounds/Boundary errors with offsets relative to the checked input and no input loan.
A scalar boundary is not a grapheme boundary. Successful borrowed views retain actual
owner/storage ancestry. Replacing or moving their owner while they remain needed
rejects; copying a view does not retain that owner.

try_into_bytes is deliberate refusal data: Result.Ok owns the actual unique buffer;
Result.Err owns the unchanged Text. Recovery requires one strong owner and a range
covering the full accepted backing. Named Copy values must be moved into recovery;
an ordinary read preserves an alias. Static backing or incompatible representations
may refuse rather than allocate or copy. A copying conversion has a separate name.

Builder append preserves UTF-8 without rescanning validated prefixes. try_append
preflights the whole addition before insertion; refusal preserves actual contents
and capacity, including deterministic int/layout limits. Empty input allocates
nothing. No further recoverable allocation/callback occurs after copying starts.
A source borrowed from the destination conflicts even when its view is Copy; an
independent compact copy ends that overlap before append. Source/callback effects
are not rolled back. Repeated editing uses the affine builder, not a mutating Text.
Higher-ranked prefix observers may inspect between edits but cannot retain that
fresh borrow in fixed callback state/error E. Returned errors preserve their actual
owners before crossed cleanup, not views of destroyed local builder storage.

The [report alternatives](specimens/text-records/README.md#whole-report-alternatives)
contrast this builder with streaming and byte-oriented output. The seven-byte cache
must copy independently before recovering/reusing the old 8192-byte document buffer;
an owning managed range is not a substitute for that storage guarantee.

### Owned text interpolation

f"count={count}, sum={sum}" constructs an owned valid Text snapshot, not a borrowed
deferred plan. Literal parts use ordinary text escapes; {{ and }} denote literal
braces. Fields contain expressions, evaluated and rendered with Display left-to-right.
Each field's formatting use and temporary cleanup complete before the next field.
The result retains no loans to formatted inputs. Unmatched braces diagnose.

Default allocation refusal is fatal under hosted storage policy; explicit fallible
text builders use typed failure. Interpolation may allocate; ordinary print
does not first build this Text. Fusion is allowed only when evaluation, cleanup,
effects and allocation policy remain equivalent. A format-specification DSL beyond
default Display is not selected; typed formatting adapters remain ordinary APIs.

## 11. Errors, hosted entry, and I/O

Recoverable failure is Result-first: outcomes use ordinary values and one ordinary
function-output model, with explicit propagation and lexical local recovery.
There is no separate throwing-function kind. This unifies direct calls, retained
outcomes, batch validation, rejected resources and deferred completion under the
same ownership, origin and cleanup rules. Pure/fallible callback composition may
need explicit wrappers or separate adapters; no contextual output lifting repairs
that cost. Sequential, expression-oriented and higher-order code share these
contracts rather than choosing different failure semantics by programming style.
No runtime speed or safety advantage follows merely from choosing Result.

Result[T,E] and Option[T] are ordinary library enums with resolved identities.
Explicit Ok/Err construction is required. Postfix expression? evaluates/acquires
its operand once and yields its actual success value or exits the enclosing
function/closure with the actual residual. It composes left-to-right with calls,
fields and indexes: read().map_err(.Read)?; read()?.field. It adds no control-head
cleanup boundary. Prefix try is not an alias in this intended language.

The mechanism is the public standard protocol. Try, FromResidual and ControlFlow
belong to std.ops; the first two are prelude traits. Elaboration uses those resolved
standard identities independently of imports or shadowing, while dispatch/ownership
follow their ordinary coherent public implementations:

```vero
pub enum ControlFlow[B, C] { Break(B), Continue(C) }
pub trait Try {
    type Output
    type Residual
    fn branch(self: Self) -> ControlFlow[Self.Residual, Self.Output]
}
pub trait FromResidual[R] {
    fn from_residual(residual: R) -> Self
}
```

Try.branch owns the operand; its ordinary effects/cleanup remain observable.
Continue yields Output in the surrounding expression region. Break constructs the
enclosing return value using that return type's coherent FromResidual implementation,
then protects it before crossed cleanup/call abandonment. Public associated output/
residual types are sized, and all declared requirements must hold. No affine payload
can be extracted from shared storage without an owning protocol implementation.

Standard Result[T,E] has Output=T and Residual=Result[never,E]; it implements
FromResidual[Result[never,E]] only with that SAME E, subject to ordinary permitted
origin adaptation. Standard Option[T] has Output=T and Residual=Option[never];
None propagates only into Option. Explicit map_err changes errors; ok_or crosses
Option to Result. No blanket From conversion, success lifting, inferred error union,
universal boxed error or throwing-function kind is inserted. User carriers can
implement the ordinary protocols; their actual residuals/effects are not erased.

If public definition-time inhabitation facts prove Residual empty, no exit
destination or FromResidual is needed: ? may extract in a plain-returning function.
Still execute branch, preserve ordinary acquisition/cleanup and validate all type
requirements. A known success tag, private body or favorable specialization is not
emptiness evidence; inference must not invent an empty residual. Newly inhabited
residuals make such plain-returning callers reject, not silently trap.
Propagation never targets a loop or arbitrary block; no try-block is introduced.

### Lexical Result recovery

`expression catch pattern => { body }` handles the actual returned Result[T,E].
The pattern must be irrefutable for E under the definition's public type facts.
Ordinary visibility, writable leaves, reference inputs and custom-Drop restrictions
apply. There is no guard or implicit propagation of unselected errors; use an inner
match for selective policies. The arrow separates record patterns from their body:

```vero
let source = TextBuilder.from_bytes(bytes) catch InvalidText { bytes, error } => {
    return Err(.Utf8 { input: Input { bytes, state }, cause: error })
}
```

Acquire one resolved Result with ordinary Copy-or-Move semantics. On Ok, protect
its actual success payload. On Err, acquire pattern bindings and dispose ignored
components. Finish head auxiliaries before continuing with success or entering the
handler. Handler bindings then have ordinary block cleanup. Retained payloads must
survive those effects with their real data and slot ancestry; no owner is extended,
hook skipped or lease erased. A reference to an affine Result cannot authorize owned
extraction. A ref/mut pattern leaf requires the corresponding reference payload,
not implicit borrowing of an owned E.

The handler is lexical, not a callback or capture. Outer owners are acquired only
by their executed uses, so an error path can return state also needed on success.
Return, propagation and loop exits target their ordinary enclosing function/closure/loop.
Catch does not intercept exits inside its operand, including propagation within a block
operand: it handles a returned value, not a throwing scope. Continuing recovery
does not abandon an outer call; earlier prepared arguments and reservations remain.
An exit abandoning that call instead uses ordinary cancellation and ordered cleanup.

After head cleanup the success path forwards T; the handler supplies the other
branch. Apply ordinary branch-result preparation and continuing-type inference,
without success lifting, error conversion or invented empty types. An expected
scalar never converts a reference payload into its referent or extends its backing. A payload publicly
proved uninhabited contributes no continuing edge, as in match. Thus a fixed Result[never,E]
can recover to an integer; merely unknown T is not empty. Impossible written handlers
remain source-checked. Ignoring E cannot resolve an otherwise unknown operand error
type. Expected results participate in ordinary public generic inference, never
private-body inspection or favorable specialization.

A catch clause follows a complete pipe expression. Clauses associate left; a second
clause handles the first one's returned value, which must itself be Result. To call,
project, apply an operator to, or pipe the handled result onward, group the whole
expression: `(result catch error => { fallback }) |> consume(_)`.
`input |> parse(_) catch error => { fallback }` handles the whole first pipe.
Pipe-marker paths cannot cross this control-flow boundary. Postfix ? binds more
tightly: `operation()? catch error => { ... }` propagates before catch handles the
returned success value; catch does not intercept that propagation. There is no Option handler, try-block or error union.

**Cleanup intentionally differs from successful propagation.** ? keeps its auxiliaries
in the enclosing expression region; catch, like match, ends its head first. A view
borrowing an unnamed operand owner cannot survive through catch to an outer consumer.
An explicit bounded owning scope can preserve it, but changes its ownership region.
Replacing ? with a forwarding catch is not always lifetime/Drop preserving.
Conversely, head cleanup can release a temporary guard before recovery needs its
resource; it does not prove release of loans published into other holders.

The [loader and handler controls](specimens/error-composition/README.md),
[generic fold](specimens/numeric-report/fold/lib.vro) and
[retained completion policy](specimens/streaming-pipeline/retained/lib.vro) exercise
path-local ownership. Keep match for two-sided accounting and map_err for simple
wrappers. This construct requires no additional allocation or dispatch.
[Conformance](conformance.md#coverage-and-evidence-navigation) identifies qualified
current-source routes; those do not qualify the complete loader/fold/completion
specimens or establish runtime costs.

Option.as_ref/as_mut return Option[ref T]/Option[mut T] borrowed through their shared/
exclusive receiver. Consuming Option.unwrap returns the actual T or traps on None;
Result.unwrap likewise returns the actual Ok payload or traps on Err. These fatal
conveniences use ordinary trap behavior, not recoverable error conversion.
These are ordinary methods, not descriptor-extraction privileges. A present borrowed
payload retains its slot lease; copying shared contents follows the usual data-origin
rule. Result.map_err below is likewise an ordinary consuming operation.

Option.ok_or is an ordinary owning method, not another propagation mode:

```vero
impl[T] Option[T] {
    pub fn ok_or[E](self: Self, error: E) -> Result[T,E]
}
```

Acquire the receiver and error argument under normal call preparation. Some returns
its actual T in Ok and destroys the unused E; None returns the actual E in Err.
Protect the outgoing payload before cleanup. No Copy or static bound, implicit
cloning or allocation is introduced. Actual loans must permit acquisition and
cleanup together. Dropping the unused error can publish a borrowed resource into
continuing storage; it does not necessarily end that loan.

The error expression runs even for Some. Its effects, allocation, refusal or trap
occur before the adapter is entered. `lookup.ok_or(Error.Missing(name))?` explicitly
chooses the absence policy and then uses ordinary Result propagation. When error
construction must be conditional, use a match or an ordinary helper accepting
`F: consume fn() -> E`. Such a helper invokes F once only on None and destroys it
unused on Some. Only its body is deferred: callback construction and capture
acquisition happen on both paths. It cannot return a loan into its destroyed
callback environment. A non-Copy owner needed on success cannot also be transferred into
the eager error or an owned callback capture; keep that choice inside a consuming
match. No separate standard lazy adapter is required by this contract.

Constructor function values use declaration-owned generic binders and ordinary
owning inputs. A record type path names its constructor, with field parameters in
declaration order; named arguments map without changing evaluation order. A variant
path names its positional/named-payload constructor, or its value for an empty variant.
Named record/payload literals use braces; positional constructor calls use parentheses.
Obtaining a constructor function value requires access to the canonical constructor
AND every field that its function parameters initialize, at that acquisition point.
Aliases or inferred type identities bypass neither check. Calling an already
legitimately obtained callable uses its ordinary public callable contract.
Follow section 6's static function-item rules: expected monomorphic constraints
participate before eligible defaults; an otherwise generic constructor retains its
binders without runtime-universal dispatch. Standard Some/None/Ok/Err are the
corresponding prelude identities, not special error modes. A consuming map_err owns
its Result and prepared callable, invokes the callback once only on Err, forwards
Ok unchanged, and destroys unused captures on the other path. Callback construction
and capture acquisition happen on either path. A non-Copy owner needed in both
success and error outcomes therefore uses an ordinary consuming match, not an
owning map_err capture that has already consumed it. These effects and result loans
remain ordinary code.

Hosted main has no parameters and returns void, i64, Result[void,E], or Result[i64,E].
The executable root is one nongeneric free main in the root module; imported main
functions are ordinary declarations. Checking a library module does not require main.
E is any closed sized value with actually static embedded borrowing, including a
top-level static reference/view. void succeeds with status zero; i64 statuses must
be 0..255 or trap. Err selects status one, reports a static qualified type/outer
variant label best-effort without allocating or invoking user formatting, then
destroys the error. Reporting failure does not replace status; a destructor trap
still terminates as specified. Rich reporting is explicit application code.

Libraries own arguments, files, errors, writers, and completion policy. Ordinary
printing uses the general call model below, not type-specific print aliases.
Argument indexes and in-memory read limits use int. Fixed-width file positions
use explicit conversion at memory boundaries. Bounded reads detect excess instead
of silently truncating; the cap limits accepted bytes, not necessarily peak allocation.
Unix paths/arguments preserve bytes. Errors identify actionable operation/category/
code without allocating a message or retaining undeclared input storage.

### Ordinary printing and text presentation

```vero
print("Hello", name)
print("count:", count, sep: ", ", end: "!\n")
print(ref report)
try_print_to(mut writer, ref report, flush: true)?
```

Printing uses complete ordinary owning packs: Copy values duplicate, affine values
transfer, and an explicit ref keeps an affine owner. Thus ordinary Text/scalars
remain reusable, while print(ref report) borrows a nonduplicable report. There is
no print-specific implicit borrowing mode. Read-only Display formats those acquired
values; it does not deep-copy them. Holds and destruction are ordinary effects.

print writes to stdout, returns void, and terminates with status one on observed
output failure without unwind. try_print instead returns Result[void,io.IoError].
try_print_to takes an explicit mut W:Output and returns Result[void,W.Error]; it has no generic
stdout-selecting default. Both render values in order, separator between, then
terminator, then flush iff requested. Zero values still write the terminator.
All written arguments finish before rendering. The default separator/end are
TextView values; an owned custom separator spells its view explicitly.

```vero
pub fn try_print_to[W: io.Output, ...T: fmt.Display](
    output: mut W, values: ...T,
    sep: TextView = " ", end: TextView = "\n", flush: bool = false,
) -> Result[void,W.Error]

pub trait TextSink {
    type Error
    fn write_text(self: mut Self, input: TextView) -> Result[void,Self.Error]
}
pub trait Display {
    fn display[S: TextSink](self: ref Self, sink: mut S) -> Result[void,S.Error]
}
```

Display/TextSink belong to std.fmt. io.Output extends minimal Write with
flush(self:mut Self)->Result[void,Self.Error]. A runtime flush flag requires Output
even when false; nonflushing fmt.write instead needs only Write. Text/TextView print
UTF-8 unquoted; integers use decimal, bool true/false, void (), and floats use the
scalar diagnostic spelling below. References/Box forward readable targets, not
addresses. User records/enums implement Display explicitly; Debug grants none.
Arbitrary bytes require fmt.bytes; application projection may fail explicitly
before presentation. Typed Display failure is the sink's Error.

A byte writer implements TextSink through an adapter accepting validated fragments.
A TextBuilder sink reserves a whole fragment before commitment so allocation refusal
preserves valid UTF-8. Custom Display cannot assert arbitrary bytes valid. Standard
scalar formatting uses bounded scratch, not a heap builder; custom formatters retain
ordinary effects and allocation. Byte output may accept a prefix inside a scalar.

stdout constructs an ordinary handle to process-owned buffering; destroying that
handle does not discard accepted pending bytes. Exclusivity concerns the handle,
not global uniqueness of stdout. Normal entry first cleans main/error, then flushes
stdout and stderr in that order, attempting both after ordinary refusal. Late refusal
changes zero to one but preserves nonzero status. Traps have no unwind/flush promise.
A flush is not durability. Acceptance into a buffer is not flush, and rerendering may
duplicate an accepted prefix; resumable encoders keep their actual cursor.

std.text.TextSource retains its ordinary shared receiver view contract for generic
text-source APIs; it does not insert an ordinary-call conversion or change print's
fixed defaults. Source wrappers retain their actual storage leases. Filesystem
PathSource similarly uses explicit shared operands.

### Buffered writers and explicit completion

Flushing is not atomicity: failure may follow partial bytes or all bytes plus a
failed flush. Errors without progress counts do not permit safe full-input retry. General writers provide:

| Operation | Contract |
|---|---|
| write(input) | Result[int,WriteError], possibly a prefix accepted |
| write_all(input) | Result[void,WriteError], cumulative accepted count on error |
| flush() | Drain pending data downstream and successfully flush it; retain unaccepted/pending state on failure |
| finish() | Consume and perform specified fallible completion/release |
| sync/durability operation | Separate explicit durability guarantee |

Both successful counts and WriteError.accepted must be in 0..input.len(); the
error owns its cause. A protocol violation traps before progress arithmetic rather
than being clamped or reclassified as recoverable I/O failure. Acceptance includes
owned buffering, not merely OS submission. write_all converts a nonempty
zero-count success into NoProgress rather than looping; empty writes succeed with zero.
Buffered construction is fallible and returns a live underlying writer on allocation refusal. Retained bytes are copied
into owned storage, never a silently retained caller view.

Each layer discards only bytes accepted by the next layer. If an inner writer accepts
six of eight bytes and then fails, the outer retains two; the inner owns its pending
accepted bytes. After write failure, retry only the unaccepted input suffix while the
writer remains live. Repeated flush drains retained state and retries downstream
flush even when the outer buffer is empty; it does not resubmit caller input.
Resumption requires the continuing logical output, including its accepted pending
bytes; passing the suffix to a fresh writer does not deliver the original message.
A valid Text owner does not make byte progress a scalar boundary. Its delivery
cursor may fall inside a UTF-8 sequence: retry through `as_bytes().slice(cursor, end)`,
not Text slicing, scalar rounding or replacement decoding. The owner stays valid;
the accepted prefix and unaccepted suffix need not separately be valid text. The
[text report caller](specimens/text-records/README.md#resumable-text-delivery)
combines this boundary with self-range construction and separate flush retry.

Standard buffer Drop never initiates flush: discard pending bytes and destroy the
underlying writer under its declared cleanup policy. Standard handles attempt release
best-effort; user-defined Drop effects are not suppressed. Consuming finish failure
leaves no usable resource unless its error explicitly guarantees a live returned state.
Target close/interruption semantics govern native retry; an error does not prove the
handle stayed open. Flush is not filesystem durability.

Scoped helpers are ordinary library code. The chosen owned-output helper is:

```vero
enum CompletionError {
    Drain { error: WriteError, release: Option[CloseError] },
    Flush { error: FlushError, release: Option[CloseError] },
    Release(CloseError),
}
enum OutputError[E] {
    Body { error: E, release: Option[CloseError] },
    Completion(CompletionError),
}
fn with_output[U, E, F](var output: BufferedOutput, body: F)
    -> Result[U,OutputError[E]]
where F: for[origin w] consume fn(writer: mut[w] BufferedOutput)
    -> Result[U,E]
```

U/E are fixed outside w and cannot retain that writer loan. Error packaging uses
these ordinary named-payload variants, allocates nothing, and returns no writer.
An opener handles open/buffer-allocation failure before this helper; allocation
refusal returns the actual live underlying writer under its separate typed error.
A secondary release error is stored with the earlier Body/Drain/Flush failure;
Release has no secondary slot. This encodes stage discrimination, not evidence
that the stages ran or that an external resource was released.

Invoke body once, then complete its environment cleanup while protecting the result.
On callback success, return its value only after draining, flushing, and explicit
release all succeed. A drain/flush failure preserves the first error and its progress,
destroys the held success value, discards pending bytes, and attempts release once.
A release-only failure becomes the primary completion error; destroy the success
value and do not release again. The optional secondary release error exists only
when a distinct earlier stage failed. A consumed handle must not trigger a second
release attempt through its later Drop, including on the release-error path. A trap
interrupts this sequence without unwind.
On callback failure, preserve E, discard pending bytes without flushing/committing,
explicitly release once, and return Body with any separately observed release error.
Earlier emitted bytes are not rolled back. Best-effort Drop is not an error collector.
Borrowed results must survive both owned-storage cleanup and external completion
effects; pointing outside the resource is not sufficient.

Progress always names an input coordinate: a completion Drain count is relative to
that attempt's pending-byte input, not all bytes produced by the body. A nested
FlushError retains its own layer's progress domain. A failed old-buffer drain accepts
zero bytes of a new caller input. Counts describe the observed attempt; completion
retry does not mutate them into a cumulative receipt. Neither acceptance nor an
empty pending buffer certifies flush or durability.

A buffer-only helper may instead return a live failed buffer for explicit retry.
Its policy must say whether it destroys or returns the held body value. If it
preserves that value, an ordinary pending record can own both it and the failed
buffer; retry invokes only completion, never the already-effectful body. If it
destroys the value, retrying the buffer cannot recover or reconstruct it. These are
distinct library policies, not rollback or a new error effect. Keep them separate
from with_output, which returns no writer and does not authorize another release.

### Diagnostic formatting

Adopt a closed `@derive(Debug)` marker generating an ordinary `std.fmt.Debug`
implementation. Formatting uses the minimal byte-output contract `std.io.Write`,
separate from flushing, release and durability:

```vero
pub trait Write {
    type Error
    fn write_all(self: mut Self, input: ByteView) -> Result[void,Self.Error]
}
pub trait Debug {
    fn debug[W: io.Write](self: ref Self, writer: mut W) -> Result[void,W.Error]
}
pub fn bytes[origin data](view: ByteView[origin data]) -> opaque[origin data] Debug + Display
```

Write belongs to std.io; Debug and bytes belong to std.fmt; io denotes std.io.
Write success means that the complete input was accepted. Error may follow an
accepted prefix; its actual Error owns whatever cause/progress that writer promises.
Implementations handle short writes and must not treat nonempty zero progress as
successful completion; empty input succeeds without writing. Ordinary adapters can forward an existing writer's write_all
without imposing flush, an error conversion, allocation or a universal error type.
A sink may be bounded, buffered, resource-owning, or deliberately discard output.
Formatting itself neither flushes nor finalizes it.

The marker targets the resolved standard Debug identity regardless of imports or
shadowed names. Generate the same code as a manual shared formatter in the type's
defining module with fresh generated bindings: fields/payloads in declaration order,
qualified calls to the resolved
Debug/Write methods with explicit shared field references or writer reborrows, and
ordinary error propagation. An inherent method with the same spelling or another
imported trait must not redirect generated dispatch. It receives
no narrow-access or harmless-body privilege. In particular, an exclusive reference
field is only readable under the normal shared clamp; do not copy its descriptor,
activate exclusive access, or bypass suspension. Conditional requirements follow
only actual stored field types, not phantom parameters; these condition the generated
impl, not construction or other uses of the type. Discharge known requirements,
publish expressible conditional bounds, and diagnose a known unsupported field or an
unpublishable private requirement. Recursive requirements use ordinary coherent
instance resolution, not repeated source expansion. An overlapping manual impl
rejects; a type choosing manual redaction omits the marker. This derives no Copy,
equality, ordering, hashing, codec or arbitrary user trait.

Opting in authorizes presentation of every field, including private field names and
values. Other types' private layouts remain inaccessible: use their Debug methods.
A secret/redacted representation uses a manual impl, not skip/rename attributes or
an inferred policy. Public conditional Debug availability is part of interface
identity; a representation change may alter its requirements or output.

The standard presentation is compact UTF-8, with no implicit indentation/newline:
records print `Type { field: value, ... }` (an empty record prints `Type {}`);
user enum cases print `Type.Case`, `Type.Case(values)` or
`Type.Case { field: value }`. Prelude Option/Result use Some/None/Ok/Err.
The supplied NumericError implementation uses its named cases (for example,
`NumericError.Overflow`); this is not a blanket capability for arbitrary errors.
Integers use decimal, bool true/false, void (), floats a shortest round-tripping
finite decimal with a decimal point or exponent, preserving negative zero; infinities
use inf/-inf and NaN uses NaN without a payload-preservation promise. Text/TextView
use quoted UTF-8. Escape quote, backslash, LF/CR/tab/NUL and other ASCII control/DEL
bytes; other valid UTF-8 is retained. A singleton tuple prints `(value,)`, other
tuples `(values)`, and Array/List/Slice use `[values]`. References and Box
format the referent, never an address. No standard function-pointer/callable Debug
implementation is implied.

Transparent aliases cannot select another presentation: Bytes and ByteView are
List[u8]/ref Slice[u8] and therefore print numeric elements. `std.fmt.bytes(view)` is an
ordinary borrowed-view adapter whose Debug and Display print `b"..."`, escaping
nonprintable and non-ASCII bytes with lowercase two-digit hex. Its Display emits
validated ASCII fragments through TextSink; this is not a generic conversion of
arbitrary byte-writing Debug implementations into valid text. It retains that view's real loans.
It does not validate bytes as text, copy storage, or change the aliased type's Debug.
The explicit report/wire encoders remain separate application policy.

Generated structure and supplied scalar/container formatters create no heap builder
or hidden clone; literal fragments and bounded scalar scratch suffice. Nested manual
formatters and sinks retain their ordinary effects/allocation contracts. No output
elision or hidden depth limit is inserted: a large/deep value may be expensive.
Clients requiring bounded output provide a bounded Write sink with explicit refusal.
Ordinary recursion/stack and native resource limits still apply; Debug does not
prove arbitrary user code terminates or preserve sharing in the printed structure.

Presentation and field order do not fix the generated literal-emission chunk sizes.
Forward the actual failing writer/field error unchanged; protect it through ordinary
cleanup. Counts from a nested write error stay in that write's input coordinate,
not a synthesized whole-format receipt. A failure may leave an already accepted
prefix, including part of a UTF-8 scalar. Formatting is not resumable and retrying
it on the same sink can duplicate that prefix. A resumable application encoder must
keep its own cursor, as the numeric report does. Neither success nor error erases
loans retained in a sink, error or destructor publication. The representation is
intended for inspection, not parsing, wire compatibility, redaction by default or
stable output across representation/library revisions.

### Named arguments and pipes

Allow a positional prefix followed by unique named arguments, written `name: expr`.
The selected interface must publish those labels; missing/duplicate/unknown labels
diagnose. Evaluate expressions in written order, then deliver in parameter positions.
Only parameters with value defaults may be omitted; all required arguments must
be supplied. Labels do not participate in overload selection. A function-value interface may
publish its own labels; internal target parameter names do not reorder delivery.
The positional prefix already occupies its parameter positions; naming one again
is a duplicate. A pipe's argument marker occupies its written positional or named
slot under those same rules, not an additional implicit first position. Public label
changes affect callers that use them. After invocation, parameter cleanup follows
section 8's reverse parameter-position order, not written argument order. Before
invocation, abandoned prepared owners instead undergo their ordinary
reverse-completion region cleanup.

Pipes are optional call composition, not a separate API or execution model. Ordinary
calls, methods, and named steps remain first-class alternatives. Each `|>` stage
requires exactly one explicit `_` argument-slot marker:

```vero
input |> parse(_) catch error => { return Err(Error.Parse(error)) }
state |> trace.mark(6, _) |> summarize(_)
data |> make_encoder(options).encode(_)
config |> transform(data, _)
input |> transform(value: _, options: config)
```

The RHS is an ordinary expression. The marker must be a complete ordinary
positional or named argument of one eagerly evaluated call, ignoring parentheses
around that argument. That call is the receiving call. It may be nested in another
call's arguments or an index selector; `x |> f(g(_))` and
`x |> table[index(_)]` are valid stage forms. An explicitly written method receiver
remains the receiver; a callable field uses its ordinary call contract. A qualified
`Type.method(...)` may mark its explicit receiver argument like any other argument.

The marked call must be reached through eager expression positions: callable and
receiver expressions, ordinary arguments, strict operator operands, literal
initializers, member/index expressions, grouping and nested pipe inputs. Its path
to the RHS root cannot cross a control-flow expression, short-circuit operator, block body, or
function body. These restrictions concern the marked call, not unrelated RHS
subexpressions. This is a structural stage boundary, not a proof obtained from
constant conditions or a private body. Thus `x |> f(condition and g(_))` and
`x |> f(fn() { g(_) })` reject; one textual marker is not permission for conditional,
repeated, or deferred delivery. Ordinary calls or explicit named sequencing remain
available when those control structures are needed.

A stage may use the receiving call's result in ordinary enclosing expressions,
including calls, projections, indexing and strict operators. The first example
admits the pipe and explicitly wraps its Parse error into the enclosing domain. Computed receivers and callable
factories need no special grouping to select a target: the marker identifies it.
There is no implicit-first fallback, unary-callable shorthand or arity/type-directed
search. Ordinary Result mapping remains data, not special pipe control. `x |> f()` is missing a marker;
`x |> f(_, _)` has two. Both reject rather than guessing an insertion target or
requiring Copy to duplicate the input.

The marker is an argument slot, not a topic variable, receiver placeholder, or
partial application. `x |> _.method()`, `x |> f(ref _)`, and `x |> _ + 1` reject;
write an explicit borrow as the input when exclusive owner borrowing is required.
The input must already have the receiving argument's exact type. Spell a shared
borrow too: `ref value |> inspect(_)`. It names no
runtime binding to borrow or capture. The delivered value may be stored or returned under the call's ordinary contract. A nested pipe binds markers
only in its own RHS; its input is evaluated in the enclosing expression context.
Thus `x |> f(_, y |> g(_))` has one marker per stage, and
`x |> wrap(g(_) |> h(_))` delivers x to g before that result becomes h's pipe input.
A marker cannot capture an enclosing stage's input across a function boundary.
Existing pattern wildcards and type/const inference holes keep their meanings.
Outside a pipe, `f(_, a)` does not construct a function.


Resolve the receiving call's complete argument contract before evaluation. Acquire
the input at its own type once, before every RHS callee/receiver/argument. At the
marker deliver that prepared operand without reevaluation or another acquisition.
An input can transfer before a later RHS use even when its parameter position is
last. Remaining arguments evaluate in written order; cleanup follows parameter
positions after delivery. Before delivery, an abandoned prepared owner cleans once
in its existing region. Effects/transfers are not rolled back. A delivered operand
cannot be cleaned again by a later pipe stage's failure.

Pipes associate left and add no cleanup region, implicit owner borrow, descriptor
reborrow, scalar snapshot, allocation, Result lifting, admission or error conversion.
A stage's failed call needs an enclosing try just like an ordinary call.

An outermost mut place input, ignoring parentheses, can reserve for its selected
receiving call before RHS evaluation. Protect its resolved place throughout that
preparation; temporary shared reads are allowed, conflicting mutations are not.
Activate it with that call's other reservations only after its callable/receiver
and all arguments complete. The selected call may precede later calls in the same
stage; once it invokes, the input is an actual descriptor, not a reservation carried
to those calls. A block, conditional or preceding call result does not become a reservation.
An existing descriptor transfers ordinarily; `mut deref descriptor` explicitly
reborrows and may reserve as a direct input. Forced move invalidates even Copy. If preparation exits before the selected call,
cancel its reservation before crossed cleanup. A later RHS failure cannot cancel
an already delivered descriptor or erase its surviving loans, including loans
carried inside wrappers or published to continuing storage under public contracts.
Preserve acquired owners, outgoing errors, earlier effects, and all nonabandoned
reservations.

The explicit slot costs one marker per stage but accommodates ordinary parameter
orders without adapters or receiver-parenthesis rules. First-argument insertion
as in [Elixir](https://hexdocs.pm/elixir/Kernel.html#%7C%3E/2) and
[Gleam](https://tour.gleam.run/functions/pipelines/) is concise but privileges one
argument position. [F#](https://learn.microsoft.com/en-us/dotnet/fsharp/language-reference/functions/#pipelines)
pipes unary callables, relying on partial application for multiargument operations.
[R](https://stat.ethz.ch/R-manual/R-devel/library/base/html/pipeOp.html) combines
implicit insertion with restricted explicit slots, but its lazy syntax-rewrite
semantics are not Vero's input-first acquisition. The
[JavaScript topic proposal](https://github.com/tc39/proposal-pipeline-operator)
permits general expressions; Vero instead marks a single eager call argument, without
another variable/capture scope or an implicit insertion mode.

Formatting preserves the marked target and ordinary postfix grouping. Intermediate
owners and borrows obey the existing full-expression rules. The
[named/piped report callers](specimens/numeric-report/README.md#named-arguments-and-pipes)
exercise argument positions, computed targets, preparation order, resource cleanup,
and cancellation; the [slot witnesses](design-witnesses.md#pipe-argument-slots)
define the positive and negative stage forms.

## 12. Checked representation and validation

One checked semantic authority retains declaration identities, symbolic types and
bounds, public type properties, explicit projections, fixed receiver adjustments and prepared input
types, acquisitions/borrows, reserved versus active call operands, place and
initialization state, actual loans, origin/domain proofs,
access-relative readiness proofs and retained derivatives, control edges, captures, cleanup
operations, and resolved numeric/library operations.
The same checked access contract drives call dependencies, retained cleanup loans,
implicit hook checking, and lowering. These consumers must not independently infer
different permissions from a callee's body or erase a retained loan at return/Drop.
Lowering may introduce further IRs, not a second semantic interpretation. Origins
erase after checking; runtime pointer bits do not prove permission. Optimization,
debug-information, and cache settings must not change source acceptance, arithmetic
failure policy, evaluation order, ownership, or specified cleanup. A faster development
build uses the same checked meaning, not a weaker safety mode or another evaluator.

Source models, native representations, and operational aliasing rules are different
layers. In this safe baseline, initialized owned storage remains stable while borrowed;
shared paths permit reads only, exclusive paths require unique conflicting access,
and borrowed slots carry their independent storage/ancestor dependencies. A projection
cannot widen a region or remove those dependencies; splitting proves disjoint regions,
not arbitrary integer-index independence. Moving a descriptor preserves provenance.
Initialization and loans change on the specified control/cleanup edges before native
emission. There is no source operation to forge a reference or expose a numeric
address. These are source contracts, not permission for blanket optimizer metadata.
 Preserve a narrow trusted boundary for allocation, raw storage, and foreign
operations. Ordinary shared access does not promise global purity or exclude future
interior-mutable cells. A cell's shared-mutation permission cannot erase exclusive
uniqueness or synchronization obligations. Do not assume a source mut automatically
justifies every LLVM noalias annotation, especially during reservation or through
foreign calls. Pinned/raw/MMIO/foreign semantics must be reviewed before their use.

### Optimization effects and hosted storage

Access and dependency facts do not by themselves establish purity, termination or
safe speculation. Optimization must account for memory reads/writes, I/O, allocation
and refusal, publication, control exits, defined traps, possible nontermination and
observable destruction, including that of generic inputs and callable environments.
These are obligations on transformations of the checked program, not a new source
effect-row language or stronger call permission inferred from a private body.

A read-only comparison can print; an unused checked addition can trap. In signed
arithmetic, `(MAX + 1) - 1` traps whereas `MAX + (1 - 1)` need not. Fusion,
reassociation and parallel execution require evidence for their actual operations,
not mathematical laws inferred from an operator name or the absence of writes.
In particular, Array.from_fn still selects the first failing index, invokes no
later factories, and destroys the actual initialized prefix and acquired environment
in their specified order. Eliminating array storage does not eliminate that protocol.

Hosted allocation operations request storage under their value, layout, capacity
and failure contracts; they do not promise one allocator invocation or a physical
heap location per source owner. Backing storage may be eliminated, stack-placed or
combined only when the implementation preserves those contracts, source-valid
borrowing and observable destruction on the resulting source execution. Relinquishing
one owner's storage need not immediately return coallocated bytes while another
owner remains live. This is physical storage management, not implicit shared source
ownership or an extension of any value's usable lifetime.

Changing physical storage needs can change contingent hosted OutOfMemory outcomes,
including those of other allocations through changed memory pressure. There is no
promise of identical OOM outcomes against a hypothetical unoptimized execution.
Deterministic count/layout refusals and negative-input traps retain their specified
meaning; discarding an error result does not make a trapping precondition optional.
Arguments, callbacks, actual returned owners and cleanup follow the selected source
execution, not every counterfactual OOM branch.

A backing acquisition that remains necessary is not assumed infallible. Preserve
its typed refusal and preflight/publication boundary. A successful reservation must
honor covered insertions without a newly fallible backing acquisition, including
when an owner escapes or virtual storage is materialized. A transformation cannot
replace recoverable refusal with a later fatal allocation. Stack placement needs a
bounded/provisioned strategy or fallible check/fallback rather than substituting
fatal stack exhaustion for backing refusal. OS termination and platform faults are
outside the recoverable allocator-refusal guarantee, not a way to satisfy it.
Future custom allocator calls need a separate observability contract; these
permissions concern the hosted default.

### Combined design reviews before dependent implementation

The value/reference model, modular call/destruction boundary, positive nominal Copy,
value/reference matching, inclusive-range and alternative patterns, borrowed-binding
pattern guards, the closed `@derive(Equal)` marker, narrowed must-use propagation, a general
unused-value warning, bounded field transfer, direct-call reservations, associated
families, general return opacity, int sizes, uniform ready
acquisition, exact ordinary operands and bounded receiver adjustment, ordinary borrowing-resource
destruction, and ordinary library composition are chosen decisions. Public named access views and narrow
hooks are excluded. The selected syntax and policies are binding here, not universal consequences of
[safety or ownership](#0-semantic-invariants-and-design-choices). Algorithm selection
and qualification remain implementation work. A concrete counterexample, ordinary
composition failure, or material authoring/cost problem can reopen a contract;
change this owner explicitly before implementing another meaning.
Ordinary-authoring failures and material cost can contradict the goals without
exhibiting unsafety. Compare whole-model alternatives early; do not postpone an
otherwise justified syntax/contract correction merely because its implementation
has dependencies. Adopted meaning and qualified compiler support remain distinct.

[Design witnesses](design-witnesses.md) owns complete core examples and distinct
accept/reject obligations. The migration must demonstrate generic choose/discard,
conditional borrowing, mutable iteration, filtering lending, opaque captures,
remaining-field cleanup, rejected-item recovery, and layered completion through real
entry points. Syntax recognition or draft IR helpers are insufficient support.
An independent small semantic model may be an oracle, not a production execution
fallback and not a claimed proof of the entire language.

Diagnostics must distinguish invalid source, unsupported feature, implementation
limit, and target/tool failure. Explain the original move/borrow, affected place,
required type/domain, and later use or destructor that creates a conflict. Structured
output uses the same facts, includes source identities/spans and related locations,
and must not suggest cloning, boxing, unsafe access, or discarded behavior as an
unacknowledged repair. Semantic API changes must be inspectable by humans and tools.

An unused expression statement whose type is inhabited and neither void nor never
warns unless must-use already rejects it; `let _ =` or a binding acknowledges it.
A direct unused marked nominal or alias remains an error. This warning is not
must-use propagation: it does not inspect aggregate contents and does not replace
cleanup or completion. Section 5 also specifies default-on warnings for
constant-shadowing pattern bindings and irrefutable conditional heads; those do
not reinterpret names or turn otherwise valid source into an error.

### Checked-interface inspection

Adopt `vero inspect SOURCE` as a check-only view of the same checked program used
for compilation. It checks the source graph just as check does, needs no main or
native tools, and emits no interface on a failed check. By default show the root
module's exported declarations. `--decl NAME` selects one declaration in that root
(`Type.method` for an inherent member), including its private declarations;
`--at LINE:COLUMN` instead selects the innermost typed node containing that root-file
position. Positions use the existing one-based UTF-8 byte columns. The selectors
are mutually exclusive; absent/ambiguous declarations, invalid positions and positions
without checked semantic information diagnose rather than selecting a nearby guess.
Checking failures exit 1, invalid CLI usage 2, successful inspection 0.

The declaration projection contains resolved parameter/result types and labels,
explicit declaration arguments/defaults, implicit invocation binders, origin/domain
requirements (including intrinsic Sized requirements), associated members,
conditional Copy/Debug/variance/Uninhabited facts, ordinary result types and control edges,
must-use, opaque exposed bounds/dependency indices, guarded guarantees and callable
contracts. Distinguish implicit invocation origins from explicit origin argument slots: printing a fresh
name must not suggest a replacement declaration that adds a new caller argument.
Preserve selected defaults and retained requirements, including those whose alias
arguments were erased. Private field paths and hidden opaque representations are
not public contracts; show published derived facts without exposing those paths or
naming inaccessible identities. Layout/ABI details appear only when actually promised.

Report parameter binding kind separately from the input type and call contract.
Result error payloads are ordinary type structure, not separate callable metadata
or an alternate acquisition convention.
For implementation methods, distinguish inherited components from written annotations
and local binding names from trait labels. Show resolved fresh method binders without
suggesting that the trait's private binder spelling is a name in the body.
For `ref name` or `mut name`, distinguish the normalized reference input from the
written target-place type and
permissions; do not print it as an owning T parameter or as argument autoborrowing.
Binding kind does not create another function-type identity.

A local node query additionally shows its inferred type, selected constructor/
method/trait identity and applied arguments, parameter-slot mapping, and literal
capture/invocation contracts where applicable, including the captured operations
requiring exclusive or owning invocation. Show construction-time value acquisition,
forced moves, explicit borrowed captures, paths and actual initializer contracts.
Mark local implementation information as local rather than an exported guarantee.
At a generic definition, report its frozen symbolic facts, not a favorable concrete
caller's instantiation or a rechecked body. An imported opaque result still exposes
only its published contract. Contextual
`.Case` and implicit operator calls show their resolved identities, so omitted
source spelling remains inspectable without private-body call permission.

Use deterministic source-order presentation and alpha-normalized names for inferred
binders while retaining their kind/scope and declared names. Default output is a
human-readable signature/fact view, not a proposed source rewrite. `--json` emits
one object with `kind` (module/declaration/node), source identity and byte span,
declaration identity/visibility where applicable, canonical type/signature spelling,
binder/argument mappings and the same supported fact groups. Omit inapplicable groups,
not facts that weaken the visible contract; label implicit/defaulted/inferred choices.
Both views use one semantic projection, not different inference or a second checker.
No runtime addresses, solver node/loan IDs, favorable instantiated-body proofs or
private-layout readiness recipes become a user protocol. Inspection neither changes
source acceptance nor claims that an actual runtime value is currently ready.

Declaration inspection must publish value-default applicability, static callable
binders, fixed receiver access and declaration-only default availability.
Show invocation-local default backing as a region constraint, not a static origin
or runtime solver identity. Reachable private identities do not imply accessible
constructors/fields. Aliases retain canonical declaration identity in both text and
JSON; these facts come from the same checked public interface.

### Deliberate boundaries

No public access-view or narrowed-hook language, mutability-parametric accessors,
yield-based computed projections, self-referential owner-plus-view structures or
pinning, general inferred effect-row/authority-summary language, transport-only
callable protocol, exposure-specific retyping,
allocation-reusing origin reset, nested higher-rank polymorphism, general associated
type-level functions, user-defined indexing,
arbitrary nominal conversions, casts, foreign exception interoperation/stack unwinding, macros, or implicit
dynamic objects is part of this baseline. Prefix operators are -, not, ~, deref,
ref, mut and move; there is no unary plus. Postfix ? uses the public carrier protocol;
catch handles returned Result values. No separate throwing channel or try-block is
included. Text/byte
strings have no unescaped newline or raw-string alternative; f-strings produce
owned interpolated text. Single-quoted literals exist only as the
fixed-u8 byte spelling in section 10; there is no plain `'A'` literal or Unicode
scalar character type in this baseline. Literal text/bytes and explicit library
operations suffice. No source-level raw pointers, unsafe blocks,
extern declarations, async/yield, or threading/atomic primitives are included. These decisions bound the
model; they do not claim coherent future designs are impossible. Codegen resource
limits and incomplete checker precision must not masquerade as these scope decisions.

Before stabilizing later boundaries, qualify an explicit C ownership/allocator pair,
a freestanding fixed-storage payload, a bounded concurrent handoff with transfer/
sharing obligations, and one externally retained buffer through actual completion.
Borrowed external access cannot rely merely on dropping or cancelling a user-visible
handle; runtime ownership or a scoped protocol must prevent premature reuse even
when handle destruction is skipped. Address stability and actual completion are
separate from lexical lifetime. GPU/address-space eligibility, sync atomics, explicit
erasure, and custom allocators get bounded contracts at those interfaces, not a
speculative universal runtime in every value.

This contract is revisable, with no backward-compatibility, release, portability,
performance, human/agent superiority, or whole-language soundness claim implied.
