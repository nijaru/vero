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
| Reference operands | Ordinary owning inputs copy under declaration-visible Copy evidence, otherwise move, including references; shared inputs admit bounded views; exclusive children require explicit borrows or target binders, except borrowed receiver adjustment |
| Capture construction | Omission infers shared/exclusive borrowing or actual owning demand; final .. explicitly selects value-capture remainder; explicit entries select snapshots, forced transfer, borrowed targets or private writable state |
| Invocation inference | A plain literal infers required shared, exclusive or owning environment access; explicit consume forces owning cleanup; capture acquisition stays independent |
| Origin inference | Public symbolic inputs and independently available expected contracts supply elision; private returned provenance does not strengthen an interface |
| Generic completion | Local constraints precede joint declared fallback defaults; named interfaces fix their applications independently of bodies |
| Indexed relationships | Named first-order families admit declared origin/type/const domains; fixed-T helpers use ordinary F; fully applied queries name existing public outputs |
| Storage | Mutable/resource containers are affine; immutable managed values opt into retained sharing; no implicit deep clone, COW repair or mandatory tracing GC |
| Allocation | Ordinary backing acquisition returns typed refusal with its promised actual owners; allocation-free operations stay plain and termination is explicit caller policy |
| Destruction | Owners have specified lexical/temporary cleanup regions; last use of a borrow is not last-use destruction of its owner; fallible external completion stays explicit |
| Failure | Recoverable outcomes are ordinary Result values; propagation is explicit and recovery lexical, with no second throwing channel or hidden error conversion |
| Numerics and layout | Explicit widths/conversions, checked integer arithmetic in every build mode and strict FP; target-relative layout is not an automatic foreign ABI |
| Static computation | Explicitly eligible scalar const functions reuse checked integer/Boolean calculations; no body-inferred eligibility, symbolic function evaluation or unrestricted staging |
| Modules | Directory-owned identity/privacy and explicit dependency-root exports; build-declared roots, not path knowledge, define external visibility |
| Extension architecture | Access, concurrent sharing, representation/address spaces and supported operations are independent proofs |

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

Borrowed inferred captures keep read-only helper extraction from silently moving
caller-owned records. Explicit value captures make returned callbacks and snapshots
intentional; large inline snapshots and affine transfers remain real costs.
Fixed-shape callables and declaration-owned defaults replace omission-indexed type
selection. Naming a producer is a real API restructure, not lossless reflection.

Result-first failure keeps immediate, stored and retained outcomes in the same
ordinary value and ownership model. Explicit propagation keeps sequential code
direct; lexical recovery need not introduce a callback or capture. Independent
errors use ordinary domain types and explicit mapping. Fixed-shape algorithms offer
plain and callback-fallible entry points over shared Result-based engines;
unconstrained mapping preserves results as data. Adding callback failure changes
the selected entry point, not the failure model. Neither inserts implicit lifting.

Allocation refusal follows that same Result model rather than requiring an alternate
try-prefixed call graph. A helper that starts allocating must expose or handle that
refusal. This costs propagation and possibly large owner-carrying errors, but does
not make every callback or destructor fallible and does not promise recovery from
platform faults. Empty/inline construction remains ordinary infallible code.

Named indexed families describe relationships a generic consumer genuinely needs;
ordinary one-input-type storage instead uses F. Fully applied public result queries
name anonymous outputs without reflecting private bodies. Restricted const functions
reuse scalar calculations without turning type checking into arbitrary execution.
Explicit root exports let libraries reorganize cooperating modules without making
every pub helper path part of their external API. These choices trade additional
provider/export declarations and compiler machinery for public, searchable boundaries.

These are whole-model trade-offs, not usability or performance measurements.
[Comparative evidence](../comparisons/contracts.md#syntax-and-authoring-evidence)
owns outside observations. The [report application](specimens/numeric-report/application/README.md),
[resource loader](specimens/error-composition/README.md) and
[generic algorithms](specimens/stdlib/README.md) own combined source outcomes.

## 1. Scope and source conventions

The practical CPU core covers owned values, explicit references, nominal and
structural data, generic functions/traits, associated types and bounded origin/type/
const-indexed families, closures, concrete opaque returns, iteration, synchronous
resources, text/bytes, defined numerics and restricted scalar const functions. This is the complete chosen scope of this baseline,
not a claim to include every future systems facility. The roadmap stages implementation,
not selection between competing meanings. Foreign/raw source APIs, custom allocator
interfaces, general dynamic erasure, concurrency, address-stable self-reference, and hardware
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
specified order. Boolean `and` and `or` short-circuit. Comparisons bind more
strongly than Boolean `not`, then `and`, then `or`: `not a < b and ready`
means `(not (a < b)) and ready`. To use a negation as an operand of a tighter
operator, group it explicitly, as in `a == (not b)`.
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
nominal ownership and privacy; subdirectories are separate modules. File splitting within that directory preserves identity and visibility when the
moved declarations retain their effective imports, aliases and trait scope. Source filenames/spans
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
routes may avoid exposing implementation path spellings, not grant private
fields/constructors or new implementation rights. Within one declared source root,
cooperating modules may import any of its source directories and their pub members;
there is no module-level privacy modifier. Across roots, access starts at the
dependency root module's exported declarations and pub import routes. An unexported
implementation module is not externally importable merely because its source path
is known. A relative path, module alias or wildcard cannot bypass that boundary.
Declaration/field visibility remains enforced; type aliases obey the same principle.

A build declares the local source root, dependency-root identities and their source
or checked-artifact mappings. Every canonical source directory belongs to exactly
one root; ambiguous/overlapping membership diagnoses rather than choosing an owner
from import order. Physical nesting is allowed only with an explicit partition.
Canonicalize symlinks before checking membership. Root identity is a declared stable
build identity, not a local import alias or checkout path. Renaming an alias or
relocating an unchanged checkout preserves its targets. Changing root membership is
a build/interface change, not a permission available to an importing expression.

The entry module, source root and process working directory are different inputs.
Selecting a file selects its containing module, not a new root. Relative imports
stay within their declared root; crossing to another root requires its named export
route. Tools must supply the root mapping as a build input, not guess a Git root or
silently enlarge a root after encountering an import. This selects a visibility and
identity contract, not a package manager or a build-configuration file format.
The design corpus declares docs/specimens as one cooperating source root; its
relative sibling imports are therefore internal, while std is a dependency root.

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
and drop/replace/swap/assert/print/print_or_exit. Operator traits live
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
Grouping, propagation and pipe delivery do not reacquire an already prepared value.
A known shared-reference input may first prepare a view under the rules below;
ownership then acquires that prepared descriptor, not the source parent whose target
was lent. A matching exclusive-reference input does not request a child: plain
descriptor acquisition moves, independently of annotations or concrete/generic spelling.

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
import std.alloc

fn identity[T](value: T) -> T { value }
fn inspect(data: ref Bytes) { let _ = data.len() }
fn append(data: mut Bytes, byte: u8) -> Result[void, alloc.PushError[u8]] {
    data.push(byte)
}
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
writable item:T without repeating mut on the initializer. A matching shared
reference is acquired ordinarily. For a known exclusive descriptor place used as the
initializer, a mut leaf selects the immediate referent before checking its target
annotation. An annotation cannot redirect that borrow to the descriptor slot. Write
`let mut slot = mut descriptor` to borrow the slot itself, or `mut deref descriptor`
to borrow the referent explicitly. Computed and explicitly moved references forward.
For other places the mut leaf may borrow the written place at its requested target
type, including ordinary slice projection; it does not peel arbitrary reference layers.
These local borrows activate immediately, never as call reservations.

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

Choose the binding by what the body names, not by whether it is a method. Use
`ref value: T` / `mut value: T`, including `ref self: Self` / `mut self: Self`,
when ordinary code inspects or changes the target. Use `value: ref T` /
`value: mut T` when code transports, stores or replaces a reference value itself.
These are different local operations over the same normalized input contract,
not interchangeable style variants or separate parameter-passing modes:

```vero
fn increment(mut value: int) { value += 1 }
fn forward[T](value: mut T) -> mut T { value }
fn install_reference[origin data, T](mut slot: mut[data] T, next: mut[data] T)
    -> mut[data] T { replace(mut slot, next) }
```

Here slot names a reference-storage place, so replacing it returns the actual old
descriptor without extracting its referent. An ordinary `let saved = reference`
preserves the descriptor; `let ref observed = reference` names a shared target.
The annotation selects that target layer when one is supplied. Moving ref/mut across
the colon changes what the body names even when the normalized public input type
is unchanged. A formatter must not rewrite one binding kind into the other.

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
warning below covers that expression without propagating the marker.

### Unused-value diagnostics

An unused expression statement whose type is inhabited and neither void nor never
warns unless must-use already rejects it; `let _ =` or a binding acknowledges it.
A direct unused marked nominal or alias remains an error. This warning is not
must-use propagation: it does not inspect aggregate contents and does not replace
cleanup or completion. [Pattern diagnostics](#5-matching-destructuring-and-control-flow)
also specify default-on warnings for bindings shadowing constants or empty variants,
and for irrefutable conditional heads. They do not reinterpret names or turn
otherwise valid source into an error.

### Duplicated-owner diagnostics

Resolved standard drop, Shared.try_unwrap and Text.try_into_bytes calls emit a
default-on warning when their frozen acquisition duplicates a named Copy source
that remains live. A direct `let _ = place` also warns when it copies a named
`Shared`, `Weak` or `Text` (including transparent aliases), rather than disposing
of that handle. This discard check does not inspect private or aggregate structure
or presume that a generic `Copy` bound entails reference counting.

- `drop` and `let _ =` clean the acquired duplicate, not the original. Managed Copy can retain/
  release backing or trap on count overflow; do not call it effect-free.
- Unique recovery leaves the original claim alive. It prevents unique Shared
  extraction if invocation is reached, and can prevent managed Text backing recovery.
  A static/empty Text representation does not necessarily own another strong claim.

Suggest an explicit move only when ordinary ownership, field and loan checks allow
it, never moving out of a borrowed target. Imports/aliases preserve declaration
identity; an unrelated user function named drop does not trigger this diagnostic.
Warn once per written site from the frozen definition-time plan, not specialization:
an unknown rigid T that transfers does not warn merely because a later substitution
is Copy. Fresh owned results and explicit transfers do not warn. These are diagnostics,
not consuming-method magic, a Copy exception or a change to lexical cleanup.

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
initialized contents, and install. A refusing RHS propagated with `?` wins before
destination effects or bounds checks. No replacement occurs on a noncontinuing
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

**Ordinary inputs preserve values; independently known shared inputs admit bounded views.**
Ordinary binding, value captures and unfixed generic value inputs preserve reference
type and identity.
`identity(reference)` transports its descriptor; `identity[int](reference)` rejects
instead of copying its referent. An int annotation cannot select a snapshot. Use
a target binder for routine target access, or deref for an explicit target read.
A Copy target may be acquired ordinarily; an affine borrowed target cannot be
extracted. Ordinary value acquisition inserts no clone, target-value conversion or
reference reborrow; the bounded known-input adjustments below are separate.

An expression input may receive an independently known reference contract from a
call parameter, typed declaration initializer, declaration default, result clause,
record/variant field, expected tuple/array component, or assignment destination type.
These are source expression-input sites, not additional acquisitions of prepared
values. An expected aggregate supplies its component contracts before operand-driven
inference; inferring an aggregate type from those operands does not retroactively
insert views. Parentheses and ordinary contextual propagation preserve the selected
contract without adding another adjustment.

For assignment, the destination supplies only its statically determined expected
type before RHS checking. Evaluate and acquire the RHS before evaluating the
destination, as for any assignment. Its reference view is already active during
destination evaluation; the destination cannot change which earlier target was
selected. A noncontinuing RHS never evaluates the destination. Parameter/field
installation, consuming pattern extraction and internal transfers are not new view
requests. Explicit value captures retain their selected value acquisition.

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

This applies at the independently known expression-input sites above, including
function-value calls. A single ref binding leaf
provides such an input; it then names the resulting target. It does not make every
reference-valued expression a target value. Inferred plain `let p = reference`
still binds a reference, and value capture still acquires that reference. A rigid
unknown T keeps its checked plan under specialization. Operand-driven inference
and generic fallback do not reopen a value input to insert borrowing.

An exclusive input `mut[a] U` acquires a matching descriptor ordinarily. Because
exclusive references are not Copy, a plain descriptor place moves even when the
reference constructor is independently known. This applies uniformly to calls,
typed initializers, fields, defaults, assignment RHSs and results. Adding an annotation
that repeats the selected type does not turn transfer into lending. Concrete and
generic code use the same rule under the same declaration-visible Copy evidence;
adding or removing Copy evidence can legitimately change acquisition.

Request an exclusive child with `mut target`, `mut deref descriptor`, or an explicit
mut target binder. Select exactly the requested target layer; no arbitrary shells,
Box/Shared protocols or failed permissions are searched. Shared access to descriptor
storage cannot grant exclusive authority. Preserve actual data, ancestry and
descriptor-storage leases without inventing a lease on an independently owned
metadata slot. A matching computed reference forwards its already acquired value;
no adjustment is inserted retroactively after inference or specialization.

Thus f(parent);g(parent) moves at the first call and rejects the second;
f(mut deref parent);g(mut deref parent) requests sequential children. A typed plain
alias or field also transfers parent; `let mut alias: U = parent` explicitly lends
its target. Retained children suspend conflicting parent access. Explicit children
activate immediately unless eligible for immediate call/construction preparation
below. A child returned from a block, conditional or preceding call is already active;
lowered temporary storage creates no new reservation eligibility.

A parameter p:mut[a]T may return p by transfer, or explicitly lend its external
target with mut deref p for a; neither borrows its dying owned descriptor slot.
Through borrowed descriptor storage, the real outer slot lease still bounds a child.
An arm-local descriptor can similarly transfer or explicitly lend its external target,
not export metadata or owned arm-local backing. In a closure, an explicit child
through a borrowed environment retains its invocation/storage lease. Plain return
of an owned affine descriptor capture consumes the environment in both concrete and
generic code; a reference result annotation cannot silently change it into lending.
Explicit borrowing instead requests lending. Never infer ownership to repair an
invalid borrow, or extract an affine value from borrowed capture storage by consuming
the environment.

An independently exposed `Slice[T]` target also admits a bounded standard sequence
view. After exact reference/target matching, a shared input may project the nearest
Array[T,N] or List[T] reached under the shared-input rules to its initialized slice.
The Slice constructor must be known independently of operand-driven choice; its
T may still be inferred. Each operand contributes its own sequence element type,
unified jointly under ordinary equality/origin constraints. Do not convert elements,
search deeper after failed access, or let the first operand select a later one's
reference depth. Validate alias and phantom requirements before projection. Box,
Shared, arbitrary user conversions and user-defined dereference are not candidates.

An independently known exclusive slice input requires an explicit borrow request
or an already exclusive sequence reference. `mut place` may project an Array/List
place to its slice, resolving the place once. An eligible immediate call/construction
input retains its ordinary reservation; other explicit borrows are active immediately.
A single `let mut target: Slice[T] = owner` is likewise an explicit, active borrow request. None permits mutation of an immutable owner. `mut descriptor`
still borrows the descriptor slot: it does not peel an existing reference to find a
sequence. Write `mut deref descriptor` for a fresh projected target reborrow.
An already exclusive Array/List descriptor at a known slice input transfers into
the projected view by ordinary acquisition, whether named, computed or explicitly
moved. Projection does not require a fresh borrow and does not preserve a named
source descriptor. Use mut deref descriptor or an explicit mut target binder to
retain that parent. Only eligible explicit immediate preparations reserve; other
children activate immediately. This conversion follows no additional reference
shells. Shared projection clamps nested exclusives.

These views allocate, clone and acquire no elements; they retain the source
storage/backing loan and every actual ancestor or descriptor-slot lease. They never
extend an anonymous owner's full-expression lifetime or export an inner data origin
past continuing outer reference storage. Projection is the standard view operation,
not method-lookup fallback, an owning Array-to-List conversion or a change to generic
value acquisition. Thus `identity(values)` still acquires the Array/List as a value;
`identity[ref Slice[int]](values)` explicitly exposes a shared slice input and may
borrow/project it. Direct, pointer, generic, named and piped calls use one plan.

```vero
fn total(ref values: Slice[int]) -> int {
    var result: int = 0
    var index: int = 0
    while index < values.len() {
        result += values[index]
        index += 1
    }
    result
}
fn fill_prefix(mut values: Slice[int], count: int) {
    for index in 0..count { values[index] = index }
}
var values: Array[int, 3] = [1, 2, 3]
let sum = total(values)
fill_prefix(mut values, values.len())
```

The second call reserves the array before reading its length, then activates the
exclusive slice input. Spelling an intervening view_mut call instead creates its
ordinary active borrow; this is not permission to defer arbitrary reference-returning
calls. Explicit view()/view_mut() remain useful for storing or returning a view.

```vero
fn inspect(ref data: Bytes) -> int { data.len() }
var data = Bytes.new()
let length = inspect(data)          # Shared input borrows data; no transfer.
let ref view = data                 # Shared target alias, not a Bytes snapshot.
let other = view                   # Reject: Bytes is affine and view is borrowed.
let descriptor = ref data           # Ordinary reference value.
let same = identity(descriptor)     # Preserves the reference type.
```

A matching exclusive input moves a named descriptor, just like an unknown owning
input. `helper(mut deref descriptor)` explicitly requests a target child while
retaining the parent; mut descriptor instead borrows its metadata slot and
requires that slot writable. Borrowed target names remain convenient:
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
A direct outer `mut place` input (including `mut deref descriptor`, ignoring
parentheses) may reserve for its immediate call or
construction boundary. This applies to direct/indirect calls, record/tuple/array/variant
construction and explicit borrowed-target capture entries. An exclusive dot-receiver
adjustment reserves for its immediate call; replace/swap and compound assignment
retain the same call lifecycle. A computed reference is not eligible merely because
a receiving input is exclusive. Inferred remainder captures acquire immediately in
their normal post-initializer order; they introduce no reservation.

A construction boundary prepares all its operands, then checks their complete
promised access and activates its eligible reservations together. It then completes
the aggregate or environment, without invoking a user body. Named fields keep written evaluation
order; capture initializers precede inferred captures in their specified order.
Nested constructions activate at their own boundaries, not the outer one. There is
no reservation tunnelling through a constructed Some, block, conditional, returned
reference or computed capture initializer.

An explicit mut argument requests an exclusive borrow; it does not assert that
its callee actually writes. Fresh borrowing of owned target storage outside a
receiver requires that visible request, including when lending authority already
carried by an exclusive descriptor.
A single mut leaf likewise explicitly requests a local exclusive alias. Shared-input
adjustment does not introduce an unmarked exclusive borrow. These requests add no
runtime operation beyond the borrow and do not replace loan checking.
A plain matching descriptor moves; it does not reserve a child under a known input.
Computed reference values still forward ordinarily. Nor does absence of mut promise purity: owned resources,
captures and cleanup may carry other effects. The separate dot-receiver adjustment
uses its declared receiver contract.

A reservation is an internal prepared operand, not a first-class `mut ` value.
It freezes the selected target/address and protects its initialization and identity.
For a reborrow through an independently owned descriptor, this does not invent a
lease freezing that descriptor's metadata slot. Permitted metadata replacement does
not retarget the prepared child. A reborrow through continuing borrowed descriptor
storage instead preserves its actual slot lease, which can prevent replacement.
It cannot be copied, inspected, stored, returned, passed to another call, or
captured before activation. Temporary shared reads are permitted; conflicting
writes, moves, replacement, destruction, active exclusives, and other overlapping
reservations are not. Existing shared loans may persist only if they end before
activation. Disjoint field reservations can coexist.

At a call boundary, after the callable/receiver and all written arguments complete,
check the complete promised access and activate reservations together. Declaration-owned defaults
then execute in the invocation prologue, never by inspecting a reservation value. Address formation does
not acquire the value or grant its capabilities early. Every retained
actual loan must be compatible; copying a descriptor does not erase its referent
loan. Only then are exclusive descriptors delivered and invocation performed.
Nested calls returning references and conditional reference expressions are not
deferred merely because an enclosing call consumes them. Explicit
`mut deref descriptor` may prepare a child reservation; it does not deactivate
that descriptor's existing loan or erase its storage ancestry. A standalone `let p = mut place`
creates an active loan. These are
bounded elaboration rules, not a claim that broader safe reservation forms are
impossible.

On a control-flow edge abandoning a call or construction, cancel that boundary's
reservations before unwinding its crossed cleanup regions. Preserve reservations of
boundaries that can still continue, actual descriptor loans, acquired owners and
protected outgoing results.
Run ordinary ordered cleanup, checking its real effects; do not invoke an abandoned
callee or roll back earlier effects. Normal nested-block cleanup during continuing
preparation must respect outstanding reservations. A trap retains the no-unwind
policy. Optimizer aliasing assumptions must not start at reservation formation.

Thus a List[int] supports `items.push(items.len())` and
`push_count(mut items, items.len())`; retaining an overlapping element reference
as another argument rejects. This explicit call/construction eligibility differs
from [Rust's two-phase cases](../comparisons/contracts.md#veros-selected-boundary)
and needs Vero-specific qualification.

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
specified by [value defaults](#value-defaults-and-call-shape-contracts). Nested explicit blocks,
short boolean/guard regions and iteration regions retain their own boundaries. This is not use-directed lifetime extension;
the reference cannot outlive that owner, and a binding or numeric literal does not
promote it to static storage. Shared borrowing grants no writable permission.

First-class reference creation checks all access promised by its target type,
not just pointer storage initialization. Only eligible immediate call/construction
reservations defer that check to activation.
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

Forming ref[a] T or mut[a] T requires T: origin a. Nominal reference fields
publish these structural origin-validity conditions as part of their type's
formation contract, including conditions carried through their field types.
An explicit where-clause may repeat them. This does not infer trait requirements
from fields or requirements from method bodies.
Input well-formedness supplies its implied bounds, including those public nominal
formation conditions. Output origin obligations must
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

- Use the sole distinct remaining outer borrow origin when its parameter is the
  only explicit input contributing nonstatic candidates. That parameter may also
  carry embedded origins: an ordinary receiver-only getter still follows its receiver.
- Otherwise require one distinct nonstatic origin across the expanded explicit input
  types. Multiple possible relationships require a name; an unrelated outer borrow
  cannot win merely because another input carries its origin inside a view.

Apply this same rule to every omitted output-origin occurrence, whether it belongs
to a reference, a carried view or a nominal type argument. Transparent wrapping,
including an alias or Result, does not select a different relationship. No result-shape
classification or body provenance chooses between competing input origins.

If no nonstatic candidates remain, use an available implicit shared/exclusive
receiver origin as described below; otherwise use `origin static` if a genuine expanded
input candidate normalized to it. Without either source, require an explicit result
origin. An erased input alias argument is not a source. No general common-bound
selection or new meet origin is inferred from other outlives relationships.

Apply these rules to occurrences inside written output wrappers, not private fields.
An alias argument remains one variable through expansion; its repeated occurrences
cannot receive independent inferred origins. Retained alias-argument validation terms
obey the same rule, without introducing new input candidates from erased arguments. Finalizing defaults preserves output obligations;
it does not turn them into input assumptions. Explicit result origins override
elision, and an incompatible body never triggers selection of a different default.

An outer origin is not a reference discovered inside a field, Box, or opaque family.
Receivers and equivalent free parameters follow the same rules. Hidden captures are
not candidates. A callable bound, opaque callable bound, or literal with an available
shared/exclusive environment receiver uses that receiver's existing fresh invocation
origin when explicit inputs contribute no nonstatic candidates and context has not
already completed the literal's relationship. A literal with no captured paths or
initializers supplies no implicit receiver candidate (including `fn[]` and inferred-empty
captures); determine emptiness from the capture list and free-place selection, not
from the returned value. A written environment receiver remains available. Static-only
inputs therefore do not displace environment lending when a receiver is available.
If any nonstatic explicit-input candidates exist, use the ordinary rules above,
even when they diagnose or select a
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
Variant/record constructors and field literals prepare their source expressions
under the [known-input and activation rules](#call-preparation-and-exclusive-activation),
then acquire the prepared values ordinarily. Named initializers evaluate in written
order; record/tuple fields are
destroyed in declaration/position order. A record-valued variant remains useful
without requiring a wrapper for every multi-value result.

Aliases are transparent and preserve bounds, privacy, Copy and cleanup. Recursive
alias expansion rejects; recursive data uses nominal identity. Recursive references,
Lists, and Boxes are allowed with finite inline layout and valid recursive borrow
schemas. Unbounded inline layout is invalid. Type normalization and native instance
finiteness are separate obligations in section 6.

`Array[T, N]` owns N inline initialized elements; N is an int const parameter.

Array literals [a,b,c] evaluate left-to-right. [value;N] evaluates value once and
requires Copy even at zero length. Array[T,N].from_fn(factory) acquires a factory
satisfying F: mut fn(int)->T and returns Array[T,N]. The fallible try_from_fn
counterpart requires F: mut fn(int)->Result[T,E] and returns Result[Array[T,N],E].
Visit indexes in ascending order; on failure protect the actual E, destroy the initialized prefix
in ascending order, then clean the acquired factory. No later callback runs.
Both constructors acquire the factory even at zero length but never invoke it;
no elements exist. Neither implicitly lifts an arbitrary callback's output.

Array moves, borrowing, indexing, and cleanup use the same rules
as other owned data; no heap allocation is implied by the type. Array/list element
cleanup runs in increasing current logical-index order, before relinquishing the
owner's storage ownership.

`List[T]` owns contiguous initialized elements; `Box[T]` owns one indirect value.
`Box[T].new(value)` returns Result[Box[T],(T,AllocationError)], preserving the
actual uninserted T on refusal without allocating the error or invoking T's Drop. `.as_ref()` / `.as_mut()` borrow its initialized T through the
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
| `reserve(additional)` | Result[void,AllocationError]; typed refusal/overflow, preserving owner, contents and capacity on failure |
| `push(value)` | Result[void,PushError[T]], returning actual uninserted value on failure |
| `extend_from_slice(source)` | Result[void,AllocationError]; List-only bulk Copy insertion, reserving the whole addition before changing contents |
| `remove(index)` / `swap_remove(index)` | Bounds-checked owned extraction; shift the suffix / fill the gap with the last element |
| `pop()` | List-only optional extraction of the actual last owner; None when empty |
| `swap(left,right)` | Slice-only bounds-checked initialized exchange; valid equal indexes are a no-op |
| `clear()` | Destroy elements under existing type/origin obligations; do not retype storage |

Length/capacity-changing operations are List operations, not Array or slice methods.
Array always owns N initialized elements; slices own no elements. remove and
swap_remove return the selected T, allocate/clone nothing, and destroy no T inside
the operation. remove shifts later owners in order; swap_remove moves the last owner
into the gap unless the selected element was already last. Bounds failure traps
before changing the container. Indexed initialized replacement destroys the
displaced T instead; replace through an exclusive element reference returns it.

`List.pop(self: mut Self) -> Option[T]` returns None for an empty list. Otherwise
it transfers the actual last T and decreases length by one, preserving the prefix
and capacity. It requires no Copy bound, allocates/clones nothing and destroys no T.
The extracted owner retains every embedded dependency and must satisfy ordinary
readiness. It is source-composable as a length check followed by remove(length-1),
not privileged indexed extraction or a source-visible uninitialized slot.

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
    pub fn swap(mut self: Self, left: int, right: int) {
        let length = self.len()
        assert(0 <= left and left < length)
        assert(0 <= right and right < length)
        if left == right { return }
        if left < right {
            let (low, high) = self.split_at_mut(right)
            swap(mut low[left], mut high[0])
        } else {
            let (low, high) = self.split_at_mut(left)
            swap(mut high[0], mut low[right])
        }
    }
}
```

Slice.swap checks both indexes before any element acquisition or mutation. Equal
valid indexes are a no-op; equal invalid indexes still trap, including swap(0,0)
on an empty slice. Distinct indexes exchange ready initialized T, allocating and
cloning nothing and destroying no T. Embedded borrowing follows the actual owners.
The source implementation above uses split_at_mut and ordinary swap; the method
adds no arbitrary-index disjointness proof or privileged uninitialized hole.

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
lookup or split API. Borrowed dot receivers retain their adjustment; free helpers
instead use helper(mut deref data) to retain the parent. Both helper(data) and
helper(move data) transfer it, as does an unknown owning value input.

A source mutable iterator takes its ready remainder out of Option with replace,
splits off one element, borrows it through get_mut, and reinstalls only the disjoint
tail. The suspended head and whole references may undergo plain implicit cleanup,
but must not be acquired again while returned children remain needed. The continuing
iterator never contains the old whole reference.

std.alloc.AllocationError is an inline enum with OutOfMemory and CapacityOverflow
cases; it contains no allocated message or borrowed storage. Count/layout refusal
uses CapacityOverflow and available-storage refusal uses OutOfMemory.
PushError[T] is an ordinary public-field record `{ item: T, error: AllocationError }`
without its own Drop. On success the prepared item belongs to exactly one list
element; on failure to exactly one error payload. Error packaging neither allocates
nor destroys T. All required payload/metadata allocation precedes publication;
reservation covers promised subsequent insertions, including zero-sized metadata.
Refusal leaves capacity/contents unchanged. Argument effects and later user Drop
are outside the operation's no-destruction promise. OS termination is not recoverable
allocator refusal. Error recovery cannot require Copy or static T.

Capacity requests require nonnegative additional counts; a negative request traps,
including on reserve. A valid positive request that exceeds int.max, rounded
layout limits or available allocation instead reports recoverable refusal. Detect
that refusal without first performing overflowing primitive arithmetic. At logical
length int.max, push returns its actual uninserted item even for zero-sized T.

reserve(additional) leaves length unchanged and checks length/capacity arithmetic
before allocating. If existing capacity covers the addition, it succeeds without
allocation or changing capacity. Otherwise all required payload/metadata reservation
succeeds before publication, or refusal preserves the original allocation, capacity,
and initialized contents. Relocation transfers existing elements without invoking
their Drop hooks. Covered subsequent pushes require no further allocation while
that capacity remains available and intervening insertions have not consumed the
reserved space. Successful incremental growth has amortized O(1) element relocation
per single-element push, excluding explicit capacity changes, allocation work and
refused attempts. No particular growth factor is promised. A preferred growth target
beyond count/layout limits is not itself a CapacityOverflow when the required layout
fits; choose a legal growth target.

A List also provides ordinary fallible bulk copying:

```vero
impl[T] List[T] {
    pub fn extend_from_slice[origin src](self: mut Self, source: ref[src] Slice[T])
        -> Result[void,AllocationError] where T: Copy
}
```

Preflight the full source length with reserve, then append copies in increasing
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

Ordinary allocating APIs return typed refusal by default, under the hosted default
allocator. No ambient mode, build profile or caller context changes their return
types. Equivalent allocation try_X aliases and fatal-default overloads are not part
of this contract; callers may explicitly choose termination, for example with
unwrap, rather than making termination a hidden library default. Bounds try_slice,
numeric try_add, uniqueness try_unwrap and callback-fallible Array.try_from_fn
remain different contracts, not allocation aliases.

Refusal payloads are inline and allocation-free. Constructors returning an
uninserted T return that actual T without Copy, static or cloning requirements;
freezing returns the actual builder. Preflight all required count/layout/payload/
metadata storage before mutation or publication. Empty List/Text construction and
inline BorrowCell construction remain plain allocation-free values. A successful
reservation covers its promised insertions, not independent later allocations.

Fixed bool callbacks, Display/Debug and Drop do not silently gain AllocationError.
Prepare fallible state before invocation, handle refusal locally, deliberately
terminate, or change the declared interface. Ordinary applications propagate actual
allocation causes through explicit error variants. Standard formatting streams into
the supplied sink with bounded scalar scratch rather than allocating intermediate
Text. By-value opaque inline closures need no heap allocation merely for opacity.

This selects transitive recovery at the cost of Result-bearing signatures, branches
and owner-carrying error payload ABI; these costs are unmeasured. It does not promise
recovery from OS overcommit termination, stack exhaustion, traps or RC-count overflow.
The host default allocator remains implicit owner policy; no custom allocator
parameter is introduced.

Sharing is not a substitute for compact storage. A cached seven-byte selection can
retain an entire 8192-byte document. Independent copies or compaction remain needed
when the application requires small retained storage or unique old-buffer recovery.

### Managed backing and recovery

Select reference counting, not tracing collection, for the initial managed values.
A strong handle retains its backing. Last strong release first makes weak upgrades
fail, then immediately runs payload cleanup and relinquishes payload ownership;
reentrant cleanup cannot resurrect the root. Physical reclamation uses its recorded
allocator and is subject to the control-block lifetime below.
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
not itself provide arbitrary mutation of an aliased T or ownership of T through a
borrowed handle. BorrowCell uses its own explicit shared protocol; this is not a
general removal of the clamp on shared payload access.
The trusted retain/release primitive is the explicitly contracted managed exception;
user records compose it through ordinary fields and checked derives, not custom
implicit-copy implementations. Generic handle cleanup follows this conditional-root
contract, not unconditional destruction of an inaccessible T.

```vero
impl[T] Shared[T] {
    pub fn new(value: T) -> Result[Self,(T, alloc.AllocationError)]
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

Here alloc denotes std.alloc. new preflights payload and managed metadata before
publication, returning its actual uninserted T on allocation refusal without
allocating the error or invoking T's Drop.

Weak[T] is also Copy without T:Copy, retaining only its control block. Weak.new()
creates an empty weak handle without allocation or a T. It does not keep T alive.
Shared.downgrade borrows a strong handle to create a weak one. An upgrade either
returns a new strong handle to the
same live root or None. Closing upgrades starts teardown, not control-block
reclamation. Teardown holds a control-block claim through payload destruction or
unique extraction, including reentrant cleanup that releases the last weak handle.
Reclaim the control block only after teardown and all weak claims end. If payload
and control block share an allocation, that allocation also waits for both; this
never delays logical payload destruction. Strong cycles are not collected and can retain resources indefinitely; weak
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

The [duplicated-owner diagnostic](#duplicated-owner-diagnostics) makes named Copy
recovery refusal visible without changing this acquisition policy.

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

### Checked interior storage

std.cell.BorrowCell[T] is an affine, inline owner of T plus checked borrow state.
It provides explicit runtime-checked interior mutation for registries, caches and
shared graph nodes; it is not implicit mutation through every shared reference.
The following library signatures are accepted design, not current implementation:

```vero
pub enum BorrowError { Busy, Exhausted }
impl[T] BorrowCell[T] {
    pub fn new(value: T) -> Self
    pub fn try_read[origin c](ref[c] self: Self)
        -> Result[ReadGuard[origin c, T], BorrowError]
    pub fn try_write[origin c](ref[c] self: Self)
        -> Result[WriteGuard[origin c, T], BorrowError]
    pub fn get_mut[origin c](mut[c] self: Self) -> mut[c] T
    pub fn into_inner(self: Self) -> T
}
impl[origin c, T] ReadGuard[origin c, T] {
    pub fn get[origin g](ref[g] self: Self) -> ref[g] T
}
impl[origin c, T] WriteGuard[origin c, T] {
    pub fn get[origin g](ref[g] self: Self) -> ref[g] T
    pub fn get_mut[origin g](mut[g] self: Self) -> mut[g] T
}
```

Shared BorrowCell readiness exposes its borrow protocol, not readability or exclusive
access to T. Owned/exclusive cell access requires its payload ready and no conflicting
guard leases. ReadGuard promises a dynamic shared payload right; WriteGuard promises
a dynamic exclusive payload right. Acquiring or returning a guard, including inside
Result, acquires its already established protocol right, not T recursively. Only
get/get_mut expose payload references with their actual guard-storage leases. Failed
acquisition creates no claim and accesses no payload. These published type-envelope
facts apply equally through ordinary wrappers; they are not exceptions inferred from
private layout, harmless method bodies or an unknown generic T. Moving a guard with
a live child still conflicts with its storage loan. Ordinary suspended exclusive
descriptors remain untransportable.

try_read returns Busy while a writer exists; otherwise it returns Exhausted if a
reader increment would overflow, or acquires one reader. try_write returns Busy
unless there are no readers or writer, then acquires the sole writer. Failures leave
state unchanged. Creation, acquisition and guard release allocate nothing, invoke no
user callbacks and neither duplicate nor destroy T. There are no implicit waits,
retries or static-borrow-error fallbacks. Reentrant acquisition observes the same
protocol. Access through get_mut on a statically exclusive cell bypasses dynamic
acquisition only because conflicting guards cannot coexist with that access.

Guards are affine and retain actual cell validity. References into the payload keep
the actual guard-storage lease g as well as cell dependencies; shortening c, wrapping
or returning a child cannot detach that lease. A guard cannot move or clean up while
such a child remains needed, and a cell cannot move or clean up while a guard depends
on it. Copying an independently stored shared descriptor can preserve its own longer
data origin; this is not escape of a reference to the payload slot. Guard destruction
releases its dynamic right, never T. Once idle the payload is again ready. Cell
destruction destroys T exactly once; into_inner instead transfers the actual T with
no payload Drop, independently of the ordinary custom-Drop field-extraction rule.
There is no T:Copy or static-lifetime requirement.

BorrowCell and WriteGuard are invariant in T. ReadGuard permits shared-payload
origin covariance where T permits, retaining its actual control and storage leases;
this never retags or exposes the underlying invariant cell, nor introduces T-dependent
writeback or destruction through its protocol token. None of these types is Copy. Nested cells may still mutate under an outer read guard: shared is not deep
immutability or purity. No concurrent payload-sharing permission follows from this
single-execution protocol or from atomic Shared reference counts.

Shared[BorrowCell[T]] permits explicit shared identity. Copying/releasing another
strong handle or attempting acquisition requires protocol usability, not hidden
payload readiness while a writer is active. A guard keeps its borrowed strong handle
live; mutable handle storage is not exclusive access to the cell. Shared's existing
conditional cleanup and unique-extraction rules remain in force. Cyclic strong roots
are not collected automatically; weak links or an explicit arena/identity model are
a separate choice.

Displacing a resource uses ordinary initialized replace through a writer. Release
the guard before destroying the returned old owner when its destructor may reenter
the cell. Destroying it while holding the writer may instead observe Busy; the API
does not roll back that effect. Compiler lowering must represent protocol effects
explicitly and cannot mark shared cell access globally readonly or infer payload
noalias from the enclosing call. Qualification obligations are at the
[interior-storage witnesses](design-witnesses.md#checked-interior-storage).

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

A binding leaf that shadows a named value constant, const parameter or visible
empty enum variant (including a prelude or imported constructor) emits a default-on
warning: it binds a new local, never tests that value or case. For a case test, use
`.Case` or the qualified variant path. Resolve the nearest visible declaration before
introducing the pattern's bindings; do not use capitalization or search hidden outer
declarations. Apply this to explicit, shorthand and writable binding leaves in every
pattern context. Named-constant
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
Alternatives form ordered complete structural candidates. Select the first matching
candidate without acquiring bindings or destroying residuals; structural failure
changes no ownership. With no guard, selection immediately acquires that candidate's
bindings. With a guard, test it once for the selected candidate as specified below.
Alternatives nest inside tuples, records, and variant payloads, with | binding
looser than those forms; an alternative used as a record-field or positional payload
pattern is parenthesized, as in `Record { field: (A | B) }`. Nested choices in an
earlier written subpattern vary more slowly: `(A | B, C | D)` considers AC, AD, BC,
then BD until the first structural match. This specifies selection order, not
mandatory textual/code expansion. Overlapping alternatives are allowed, not
duplicate-arm diagnostics. Guard failure skips the whole arm, not just that alternative.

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
Freeze the bool result, then finish guard-expression cleanup. A false guard skips
the entire arm, with no retry of its other structural alternatives. The scrutinee
remains whole and no pattern bindings are acquired, but side effects, outer-owner
moves, and surviving loans from the guard or its cleanup remain. They constrain
later arms, binding acquisitions, and discards. A true guard completes selection;
acquire that candidate's bindings and run its residual disposal and body under those
dependencies. Cleanup cannot turn a true guard into another selection attempt.

Each reached arm evaluates its guard at most once. Overlapping or nested alternatives
therefore cannot multiply user-visible guard effects: `P | P if condition` tests
condition once. To try different bindings after guard failure, write separate arms;
that makes repeated effects and ownership uses explicit. A failed guard cleans only
its temporaries, not pattern owners. Guarded arms do not contribute to exhaustiveness,
so an unguarded arm or wildcard must cover every remaining case; a guarded arm is not
a duplicate of the same unguarded pattern, and the unguarded arm remains reachable.
Guards belong to `match` arms only, not `let`, `for`, `if let`, `while let`, or catch.
An or-pattern guard uses the selected structural candidate's common binding names.

### Early-exit declarations

`let pattern [: Type] = expression else { ... }` and the corresponding `var`
declaration admit a refutable pattern. The else block must have no continuing edge:
return, break/continue to an enclosing loop, propagation, or divergence must leave
before the following statement. Check that property from the ordinary structural
control flow and public inhabitation facts, not a private body's apparent behavior
or a favorable instantiation. A possibly successful propagation expression alone is not divergence; its success path must also exit. The else remains source-checked when unreachable.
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
Their failed checkpoints clean before else/exit; successful if-let support stays in
the surrounding expression and successful while-let support lasts through that
iteration, as specified in section 8. Rewriting them must preserve those regions.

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
positions; those still name the relationship. Argument mapping itself does not
change acquisition; an independently fixed reference input uses its ordinary
contextual call plan. `_` and `origin _` request type/const and origin inference respectively in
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
   arguments, annotations and expected contracts. First saturate exact constraints
   from ordinary value operands, result/expected types, callable contracts and
   omitted-argument applicability, without using target suggestions from unresolved
   shared inputs. Then resolve independently exposed shared inputs under section 2:
   use fixed targets where known, otherwise collect immediate target suggestions
   jointly. For `fn probe[T](view: ref T, exact: T) {}` and `r: ref int`,
   `probe(r, r)` fixes T to `ref int` from `exact` and borrows the slot of r for
   `view`. Swapping formal and actual positions preserves that choice. If a circular
   dependency would require guessing a target to choose a public contract, require
   an annotation. Operand-driven discovery of a reference type does not reclassify
   an otherwise unknown value input as borrowing. Supplied arguments contribute no
   default applicability; no initializer executes during inference.
2. At a fallback boundary, collect declared defaults for every eligible unresolved
   parameter before applying any of them. Install each declared fallback at most
   once and solve those equations together, including dependencies on earlier
   arguments. Defaults attached to the same unresolved inference root must agree;
   traversal order cannot suppress a competing default.
3. Propagate newly exposed public contracts. Generic fallback cannot discover the
   nominal identity behind a contextual enum case. Newly exposed holes otherwise
   undergo ordinary inference and operand fallback before their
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


A generic fallback cannot discover a contextual enum identity. An otherwise
unconstrained `keep(.Item(number))` rejects even with outer default Mark[i64];
bind `let item: Mark[i64] = .Item(number)` and pass `item` to fix the owning scalar input. Qualified
`keep(Mark.Item(ref number))` may infer Mark[ref i64] before fallback and retains
the actual loan. A Mark[i64] context rejects a reference payload.

An unapplied named generic function preserves declaration binders, labels and
requirements and canonical declaration identity as a static function item. Its
value defaults remain available while that identity is preserved under the call
rules below. Each call instantiates the retained binders independently. Explicit
brackets fix their written prefix;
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

Postfix brackets on a resolved generic declaration or a static function-item value
apply its retained binders. Brackets on other values index that value. Shadowing
selects the nearest binding and its checked kind/type, not a declaration hidden by
that binding.
Do not retry a failed generic application as indexing, or infer an overloaded
interpretation from argument types. A monomorphic pointer has no source binders to specialize; a static generic
function item retains only its unfixed declaration binders. The parser may retain a neutral bracket node until head
resolution; the checked operation is unambiguous before access checking.

Generic binders may be types, origins, or explicit const parameters with an integer
or bool primitive type, such as `const N: int`. Named module/local constants are
explicitly typed numeric/bool values or static text/byte-string descriptors. Scalar
byte constants are u8 numeric values, not descriptors. Their expressions use literals,
const parameters/named constants, parentheses, primitive numeric/Boolean operators
under section 9, and closed calls to explicitly eligible const functions below;
text/byte-string constants use literals or other constants. Local constants cannot
capture runtime locals. Const parameters cannot be floating, borrowed, or aggregate
values. No const address creates static provenance. Array lengths are int.

#### Reusable scalar constant functions

A module-level const fn declares eligibility for both constant evaluation and ordinary
runtime calls. Its explicit parameters and result are integer or bool primitives;
it has no generic binders, receiver, value defaults, packs or captures. Eligibility
is a checked public declaration property, not a new callable mode: projecting the
item to an ordinary function pointer does not make an indirect call constant-eligible.

The entire body must use only primitive integer/Boolean values, initialized let/var
locals and assignment, primitive operators, if/match over scalar values, loops,
break/continue/return, named scalar constants, and direct calls to other eligible
const functions. All branches are checked even if present constant arguments would
skip them. No aggregate or floating computation, borrowing, allocation, resource,
Drop, user-defined operator dispatch, reflection, I/O, indirect call or runtime-local
capture is eligible. This bounded facility supports reusable layout/protocol
calculations, not general compile-time execution or type construction.

```vero
pub const fn digit_count(var value: u64) -> int {
    var count: int = 1
    while value >= 10 {
        value = value / 10
        count += 1
    }
    count
}
const DIGITS: int = digit_count(u64.max)
```

The same checked primitive operations execute at runtime and in constant evaluation,
with the selected target's widths and section 9 arithmetic. Executing a failing
operation in a constant call diagnoses at that call with its evaluation chain;
ordinary runtime invocation has the ordinary trap contract. A skipped branch does
not execute. Constant-call arguments, including values read from constants, must
all be closed after substitution. Symbolic digit_count(N) is not an admitted term
or an invitation to execute a generic body under guessed arguments.

Eligible definitions are checked once, including mutually recursive call groups;
recursion is allowed but not assumed terminating. Constant-value dependency cycles
are invalid, separately from recursive function calls. Each root constant request uses a
deterministic, finite work/depth budget shared across all nested calls and constant
dependencies, not reset at a callee boundary. Cache hits must account for the same
logical evaluation work so cache state cannot choose acceptance. Exhaustion reports
an implementation limit and the request chain, not an invalid source theorem. Runtime calls have no such evaluator budget. Evaluation
cannot perform network access or read host environment state.

A compiled dependency supplying const functions must carry their eligible checked
bodies and transitive constant/callee dependencies in a versioned compilation
artifact. Cache keys include these contents and the target/semantic model; a public
signature alone cannot evaluate a function. The API inspection artifact publishes
eligibility, not implementation bodies, and is not a substitute for that compilation
artifact. Changing a const body can change a client's computed constants without
changing the function's signature facts.

Fold closed constant subexpressions with the same overflow/rounding rules as runtime;
known failing operations diagnose. Remaining symbolic expressions are typed trees:
compare operator identity, ordered operands and binder identities after substitution
and alpha-normalization. Explicit same-typed const equalities, such as `where N = M`,
supply equality assumptions and congruence through those trees, not algebraic
reassociation, commutation or cancellation. Thus N+0 is not definitionally N, and
(N+12)-12 is not N without a stated equality; a closed instance may still fold to
the same number. Do not drop an original expression's well-formedness or overflow
obligations merely because an assumed equality relates it to a simpler term.
Unsupported symbolic proofs diagnose distinctly; no arbitrary theorem solver runs.

Validate closed const arguments, array lengths and physical extents at each closed
type/instance formation, before emission. Symbolic declarations retain those
obligations rather than asserting that every int argument gives a valid array or
adding an inferred inequality requirement. Negative lengths, failing arithmetic
and oversized objects diagnose on the applied instance; specializing never rechecks
the body to recover a missing symbolic equality. Const parameters and physical
type arguments are not subtyped by origin variance.


### Value defaults and call-shape contracts

A named declaration parameter may use name: Type = expression. A call may omit it
when the checked callable type or selected lookup identifies that canonical
declaration at source-checking time. This includes declaration/import-alias/dot
calls, unprojected static function items transported through bindings, fields,
tuples or identity helpers, and explicit static applications. Concrete nominal
invocation selects the same public inherent call declaration as its dot spelling.
No runtime target analysis or specialization recovers declaration identity.
Defaults remain the declaration's initializers and lexical environment; transporting
an item neither copies initializer code nor creates another callable arity.
They run only on omission, in its invocation prologue. A default may determine
otherwise generic arguments through the checked applicability contract below;
it does not create another callable arity or relax the full-arity body contract.

Each initializer has an independently established result-type scheme D and finite
applicability equalities obtained by ordinary bounded matching of D to its parameter
type P, retaining the existing adjustments for independently exposed input shapes.
Uniform defaults need no extra equalities. Establish this scheme using declaration-
local checking, including any parameter type context already fixed by the declaration
(`minimum: u64 = 0` checks the literal as u64), not a future caller's chosen type;
unresolved schemes or cyclic inference do not authorize a guess or body recheck.
Default types use the declaration's public binders and existing checked type
identities, including static items, opaque results and literal families with their
actual dependencies. A caller's desired
instantiation cannot choose or retype the initializer, expose a private representation,
or manufacture a new higher-ranked contract.

Check each initializer once under the declaration requirements and its own matching
equalities; freeze its acquisition/capture plan after those types resolve. Independently
prove that the default substitution satisfies affected declaration bounds and public
formation domains. An assumed requirement on the binder being fixed is not evidence
that its selected default type satisfies that requirement: W:Write does not itself
prove DefaultType:Write. Unaffected generic assumptions and coherent implementation
facts remain usable. No recursive goal or exhausted proof budget supplies evidence.

The full function body is checked once under only the original declaration
requirements, with every logical parameter initialized. It cannot use default-only
equalities. An initializer cannot borrow another default's equalities: the other
argument may be supplied. Equalities must follow from its argument type matching,
not from guessing whatever would make its operations or propagation succeed.
No inferred omission-only Copy/trait requirements, inverse associated-output search,
symbolic arithmetic inversion, implicit type joining, conversion or error lifting
is added. Direct const matching can infer N=2 from Array[u8,N] and Array[u8,2];
it cannot solve N+1=2 by inversion.

At a call, conjoin the contracts of exactly the omitted slots with ordinary written
argument, annotation and expected-result constraints, before generic type/const
fallback defaults. They are mandatory argument constraints, not fallback preferences.
Solve them jointly; operand or default traversal order cannot choose a winner.
An explicitly supplied value activates neither that initializer nor its equalities.
Unused defaults also impose no constraints on full-arity callable/pointer adaptation.

```vero
fn default_identity[T](value: T = 7u8) -> T { value }
let small = default_identity()        # T = u8
let wide = default_identity(9u64)     # T = u64; no default runs
```

Explicit default_identity[u64]() rejects: the omitted argument is u8, not a
caller-retargeted literal. A declared generic fallback T=u64 would not override the
omitted value's T=u8 constraint. Multiple defaults may share a binder: for
f[T](first:T=1i64,second:T=2u8), omitting both rejects incompatible equalities,
while supplying first as u8 permits second's default. There is no common-type search.
Likewise f[T](earlier:T,later:T=1i64) permits omission only when the ordinary input
constraints agree with T=i64; a typed u8 earlier argument cannot be widened.

These contracts are declaration-owned checked interface facts, not an
omission-indexed callable/result family or a user-visible default-type reflection
facility. They preserve one ordinary parameter/result schema, instantiated by
the actual call's resolved arguments.

Abstract callable bounds, function pointers and opaque callable interfaces require
complete arity. They publish a full contract, not the hidden declaration's defaults.
A generic identity can return an exact item to a caller that knows its type, but an
unknown F's body gains no omission capability from eventual instantiation. Selecting
between distinct declarations at runtime does not select a common default merely
because signatures match. Exact-item storage is consequently coupled to that item;
interchangeable callbacks need explicit arguments or a nominal wrapper with its own
default-bearing call declaration. Anonymous literals have no value defaults.
There are no = _ promises, user-written omitted predicates, omission-mask type
indices, intersection-selected call shapes, parameter reflection or default-type
reflection. Checked applicability is ordinary declaration interface metadata.
Callable-constraint aliases remain transparent names for a complete contract.

Written operands evaluate once in source order. Activate their eligible reservations,
then initialize omitted parameters in declaration order in the invocation prologue.
Defaults see earlier final logical parameter slots and the declaration's lexical
scope, not themselves/later parameters/caller locals. No second frame move may
invalidate their loans. Every parameter must be initialized and jointly usable at
body entry. A default cannot consume an affine earlier parameter while promising
both, or retain a child that prevents an earlier input's promised access. Temporary
reads or mutation through an earlier reference may finish before the body. An
invocation-lived auxiliary borrowing an earlier owned parameter's storage therefore
rejects the declaration, even if this body only reads that parameter or a caller supplies
all defaults. A copied shared descriptor may instead support another shared view
of external data or earlier default-local backing without borrowing its own slot.
Defaults cannot return/break into the body. A default may propagate through the
declaration's ordinary return carrier under the same public protocol as its body,
checked using its own applicability equalities only. A different initializer's
refinement or a desired error conversion supplies no proof. The same declared
return schema applies when every argument is supplied.

The root of each omitted initializer has an invocation-duration auxiliary region.
Nested blocks and short boolean/guard regions retain their own boundaries; match
support belongs to its containing region. This is a construction-time
rule, not use-directed extension. After protecting success/error and cleaning inner
regions, destroy initialized parameters in reverse position, each followed by its
remaining default auxiliaries in reverse completion order, then a consumed receiver.
This also applies to prologue failure, including supplied later slots. Skip actual
absent/transferred components. Supplied-argument auxiliaries keep their caller region.
Moving a carrier does not move its backing region. No default view may escape dead
invocation backing; cleanup must remain compatible with every outgoing holder.

Trait methods may declare defaults checked under the trait contract and each
default's independently validated applicability equalities.
Overrides inherit that canonical initializer; no implementation-selected = _ exists.
Full callable adaptation never synthesizes or evaluates defaults. An API whose
constructor must consume another owned input can expose construction and installation
as separate full-arity operations; type inference does not relax slot readiness.
Ordinary fixed-T helpers carry an explicit result parameter F; naming a producer's
output family is not required for such storage.
The [cache application](specimens/numeric-report/application/cache.vro) preserves
that separation without constructing an unused minimum on its supplied path.

### Typed packs

A trailing type-pack binder ...T ranges over a statically sized list of types;
bounds apply to every element. Explicit generic arguments reaching the pack fix its entire
finite sequence, not an open prefix; omission infers it at a call or retains it on
an unapplied static item. A parameter `values: ...P` expands the ordinary type
expression P pointwise over that one pack: `...T` owns each Ti, `...ref T` receives
each ref Ti, and `...mut T` receives each mut Ti. Ordinary constructors/projections
obey ordinary type formation and inference; this is not higher-kinded application,
reverse associated-type inference or runtime-length variadic dispatch. Following
parameters are named-only. Empty packs are valid; no individual pack slot has a
value default. Static function items and callable bounds retain the declared pack;
a function pointer cannot erase universally quantified type/arity binders.

Establish arity from written positional arguments and statically shaped spreads.
Expose each element's receiving input before selecting its acquisition/borrowing
plan. Shared inputs use ordinary bounded adjustment; exclusive children require
an explicit mut request. Plain matching descriptor places move, and computed
references forward ordinarily. No Copy-
dependent snapshot or print-specific convention is inserted. Owning ...T requires
each Ti:Sized; reference-only elements can have unsized targets when their other
requirements permit it. Every omitted reference-input origin is independently fresh
per element; a written `...ref[a] T` uses its declared common a. Do not infer a
user-visible origin pack, merge independent input origins or choose arity from a
result type or implementation-body search.

`...values` spreads a pack/tuple once in element order. For a place operand, resolve
that source once and project its tuple fields under their selected receiving plans;
do not first acquire an affine whole tuple when the destination only borrows its
fields. An unfixed owning destination still acquires each field by ordinary
Copy-or-Move; independently exposed reference destinations use their view plans.
A non-place tuple has its ordinary anonymous owner in the caller's existing full-
expression region. `...(move values)` first transfers its source, then supplies
fields of that owned temporary; shared inputs cannot cancel the explicit move.
Spreading neither flattens a runtime-length collection nor boxes elements into Any.
For an exclusive reference pack, direct mut arguments use their ordinary
immediate-call reservation plans. A plain place spread moves affine descriptor
fields; request children explicitly in a tuple literal to retain them. A
computed/moved tuple forwards its already acquired descriptor fields;
spreading cannot retroactively defer their creation. Neither ...owners nor
...(mut owners) borrows each owned referent. Shared tuple access cannot exercise
embedded exclusives. Ordinary exclusive-descriptor acquisition transfers; explicit
move also forces transfer for Copy sources. A moved source cannot be reused.

`for ...pattern in values` explicitly iterates a pack. Check its body once under an
abstract element's bounds and ordinary pattern, initialization, loan and backedge
obligations, then expand checked IR, not source. Thus `for ...ref value in values`
can bind shared targets from a reference pack without making unknown Ti Copy.
The collected descriptor/value tuple occupies one parameter cleanup position and
uses ordinary tuple field cleanup order. Original referents remain caller-owned
when borrowed; expansion creates no additional owner or lifetime.

```vero
fn show_twice[...T: fmt.Display](values: ...ref T) -> Result[void, io.IoError] {
    print(...values)?
    print(...values)?
    Ok(())
}
```

Here fmt/io denote std.fmt/std.io. Both calls forward ordinary shared descriptors;
no affine referent is acquired or cloned, including when an argument is a tuple
field. This is reusable variadic API machinery, not a formatting-only borrowing rule.

### Contextual enum cases

`.Case`, `.Case(arguments)` and `.Case { fields }` name an enum case from its
contextual enum application. They work in patterns, constructor expressions and
constructor function values. They do not abbreviate record constructors, arbitrary
static members, methods or constants. A bare identifier keeps its existing binding/
value lookup; leading dot explicitly requests a case and never searches local names.

The enum identity must be determined by ordinary public type constraints before
generic fallback and independently of the case name. Once the identity is known,
its remaining arguments may still infer or use their ordinary defaults. An annotation, a scrutinee, a selected parameter/result contract,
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
This is also a bound on associated families or ordinary generic parameters, not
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

For a requested bound not already given, structurally match public implementation
headers against current rigid facts and inference holes. Do not use prerequisites,
desired result projections or failed access to choose a candidate. If exactly one
header remains, its freshly instantiated head and checked associated equations may
contribute ordinary unification constraints, with every prerequisite retained as an
obligation. Publish implementation evidence and derived trait implications only after
those obligations independently prove. An assumed requested bound, recursive goal or
exhausted budget supplies no proof. Multiple compatible heads need independent
constraints or explicit arguments; failure cannot retry another interpretation.
This is general constrained trait resolution; no library-specific compiler privilege
or private method body supplies implementation evidence.

Callable Self requirements use the ordinary invocation contract, including access,
labels, origin binders/domains, results, and cleanup. An ordinary trait plus a
coherent blanket implementation can therefore name a reusable callback protocol;
no private-body permission, boxing, or erasure is implied.

A declaration `trait Name[parameters] = CallableContract` instead names a transparent
callable constraint, as in [SummaryCall](specimens/numeric-report/application/interfaces.vro).
Its declared parameters follow ordinary kind, bound and application rules. Expanding
it preserves the complete callable access, inputs/labels, invocation binders/domain,
result and existing opaque-family identities. It introduces no nominal trait identity,
implementation family, value-default initializer or standalone erased value type.
Satisfaction is satisfaction of that underlying public contract, not a new nominal
implementation. This restricted callable-constraint form is not a general alias
for arbitrary trait combinations. An ordinary trait with members/default methods
still uses the nominal declaration and implementation rules above.

Bounds inside a higher-ranked contract retain that contract's domain and do not
become unconditional outer assumptions. Default method bodies are checked once
under the trait's assumptions, not by examining later implementations.

Each trait implementation selects associated types or inherits their checked
defaults. Named first-order associated families may bind origins, types and primitive
const parameters, with declared bounds, an explicit admissible domain and a checked
default throughout that domain. Each application supplies all indices, using the
ordinary kind/application rules. A family declaration is not an owning position:
write T:Sized explicitly if every implementation must be able to store T.

A family domain includes all public formation requirements from its declaration,
bounds, domain types and default, including symbolic layout obligations. Check an
implementation equation once under that public domain: its right-hand side must be
well formed and establish the declared bounds for every admitted application. It
cannot add a private formation requirement or silently narrow the trait's domain.
For example, an Array[T,N] equation needs the public array-formation obligations;
it cannot promise a physical array for every int N. Closed negative or oversized
applications reject under section 6's symbolic layout rules, not an invented
inequality language or favorable body specialization.

These are named relationships on a selected trait subject, not type-constructor
parameters, partial family applications, arbitrary type functions or higher-kinded
inference. The compiler-generated families for
[opaque method returns](#trait-method-return-families) remain available; an
[applied public result query](#public-invocation-results) may name an existing output
as an associated equation without introducing associated-type opacity.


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
impl[origin d, L: Lender] Lender for mut[d] L {
    type Item[origin a] = L.Item[origin a] where Self: origin a
    fn next[origin a](self: mut[a] Self) -> Option[Self.Item[origin a]] {
        Lender.next[origin a](mut deref self)
    }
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
The forwarding Lender reborrows at the invocation origin, not at the descriptor's
stored origin: `mut[d] L: origin a` implies `origin d: a`, and formation of
`mut[d] L` requires `L: origin d`. Thus `L.Item[origin a]` is in domain and no
variance of the item family is needed. For-loops do not implicitly propagate or
discard Result items.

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
`Source[for[origin a] Item[origin a] = ByteView[origin a]]`. Type and const family
equalities use the same form, for example
`Maker[for[T: Ranked + Sized] Selection[T] = DirectSelection[T]]`.
They constrain members rather than consume generic slots. A family equation
quantifies over its declared admissible domain;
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

A family projection has a rigid selected subject/member head and fully applied
origin/type/const indices. Substitute those indices into its declaration-checked
equation only after establishing the public domain and bounds. Equal outputs do
not imply equal subjects or indices; desired output types cannot select an
implementation or reverse-infer family arguments. Unknown projections remain
invariant. A family projection is well formed only in its declared domain. Higher-ranked
requirements quantify over every fresh origin satisfying that domain, not over
an unconditional `origin static` invocation. For example, Item[origin a] with Self: origin a does not
force a borrowed lender to be static. Implementations cannot narrow the admitted
domain. Caller uses prove actual family bounds; input well-formedness supplies
only the declared implications. Preserve fresh and captured origins separately.
Projection equality/normalization must terminate or report a type-normalization
limit, never invoke user code or accept by assuming a recursive goal proves itself.
Growing obligations that never repeat an identical goal are subject to the same
requirement. Trait requirements, implied bounds, guarded guarantees, family/domain
entailment and applied invocation-result normalization share an effective bounded
work budget; handing a goal to another proof subsystem cannot restart that budget.
A limit diagnostic identifies the originating requirement and an informative
obligation chain, distinct from a demonstrated missing implementation or contradiction.
This bounds checking, not runtime recursion or a blanket structural-decrease rule
on otherwise coherent user implementations.

An ordinary Iterator's Item is independent of the current self borrow; it may
contain references into independently retained storage. Lender.Item[origin a] may borrow
its reusable storage for this invocation. Ordinary mutable iterators establish
nonoverlapping retained items through owned remainder state and checked splitting.
Filtering lenders require location-sensitive loans and the acquisition/retention
argument in section 3. A rejected candidate undergoes complete cleanup and leaves no
receiver-dependent retainer before the next call; an accepted return preserves the
actual invariant family item and its loan. Shared paths do not exercise exclusive
captured authority; all other captured capabilities retain real conflict checks.
Shared does not mean globally pure: checked interior storage has its own explicit
access boundary. An unknown item method/Drop follows ordinary rules, not a hidden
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
not automatically flatten or propagate it. Terminal traversals/selectors use the
plain and callback-fallible entry points below. Explicit adapters may produce
Result[T,never]; a plain callback returning T does not silently become a callback
returning Result[T,E].

Independent source and callback errors use ordinary domain types and explicit
mapping. No root with_error adapter, automatic error sum, implicit boxing or
private-body inspection selects a chain's error domain. An application may stop,
recover, or continue after an error item only according to the source's published
progress contract; an Err is neither automatic exhaustion nor proof of retryability.

A state-recovering fold intercepts the returned error before destroying its
surrounding iterator and state, then returns those actual progressed owners.
On step failure the current item has already left the iterator and been acquired
by the callback. Recovery depends on where that callback transfers it: E, the
returned post-step state, or continuing caller-owned storage may hold it. An item
already destroyed by the callback cannot be reconstructed. Neither fold nor cleanup
reconstructs an accepted prefix or replayable state.

Lending selection may return an error containing the actual candidate. Fresh
predicate-call borrows must end before moving that candidate into an outgoing
payload. A callback that can retain such a borrow needs a different public
contract. Dropping temporary predicate configuration does not end loans in the
selected item or error. These obligations apply to ordinary Result payloads,
not a separate error-origin family attached to the callable.

### Plain and fallible algorithms

Algorithms with a fixed callback success shape have plain and callback-fallible
entry points. The plain entry accepts Ordering, bool, Option[O] or void as appropriate;
the corresponding try_ entry accepts Result of that shape and an explicit error
domain. Generic composition uses fixed Result success/error types, not a public
completion-carrier family whose Returned type might not itself support branching.

| Operation | Plain callback and completion | Callback-fallible completion |
|---|---|---|
| Slice lower_bound | Ordering; int | try_lower_bound returns Result[int,E] |
| Slice insertion_sort | Ordering; void | try_insertion_sort returns Result[void,E] |
| Iterator find_map | Option[O]; Option[O] | try_find_map returns Result[Option[O],E] |
| Iterator find | bool; Option[I.Item] | try_find returns Result[Option[I.Item],E] |
| Lending find_lending | bool; Option[L.Item[origin s]] | try_find_lending returns Result[Option[L.Item[origin s]],(E,L.Item[origin s])] |
| State fold run | void; S | try_run returns Result[S,FoldError[I,S,E]] |

Each pair shares one Result-based loop. A plain facade explicitly normalizes its
actual borrowed callback to Result with Error=never, then uses ordinary ? to extract
the success. For example, the slice sort facade is ordinary source:

```vero
import std.ops

pub fn insertion_sort[T, C](mut data: Slice[T], var compare: C)
where C: mut fn(left: ref T, right: ref T) -> ops.Ordering {
    try_insertion_sort(mut data,
        fn[mut compare](left: ref T, right: ref T) -> Result[ops.Ordering, never] {
            Ok(compare(left, right))
        })?
}
```

The normalizer borrows, not copies or reconstructs, the actual comparator and its
progressed state. Plain owning iterator/fold facades keep their actual source in
the outer facade and pass an explicit child to the engine: callback cleanup still
precedes source cleanup. The temporary normalizer ends before the original callback
is destroyed. Outgoing values are protected through all parameter cleanup, including
user Drop that can publish dependencies. Borrowed input descriptors ending do not
destroy their caller's source or callback.

The normalized engine error is never or a publicly empty wrapper such as
FoldError[I,S,never] or (never,L.Item[origin s]). Its Result[never,Error] residual is
therefore empty too. Extraction needs no fabricated error, trap, unwrap, Copy bound
or private-body proof. The fold error otherwise owns the actual remaining iterator,
post-step state and E. A failed item is absent from the remainder but may survive
in that state, E or continuing external storage according to the callback's actual
transfers. Lending refusal owns E and the actual candidate, with all its
real dependencies; it neither reconstructs nor destroys that candidate. False
candidates finish cleanup before borrowing the source again. Both lending entry
points require the predicate over the complete fresh family-origin domain, not only
a fixed selected item type.

Known callback output shapes give ordinary contextual inputs: .Less can resolve as
Ordering in the plain sort, and .Err(7) as Result in try_insertion_sort. E comes from
ordinary public constraints, including the enclosing expected Result when available;
it is not defaulted to never. An all-Ok callback with no error constraint diagnoses
an undetermined E. Named generic items, pointers and wrappers obey the same fixed
public interfaces; no body rechecking, automatic success lifting or error-sum search
selects a callback interpretation.

Unconstrained map still preserves its complete callback output as data.
Option[Result[T,E]] is plain selection data; a try_ selector returning
Result[Option[Result[T,E]],F] interprets only outer F. Custom completion carriers
require explicit adapters; the standard algorithms do not invoke user-selected
success/failure constructors or promise arbitrary carriers compose through ?.
An instrumentation wrapper that merely stores and returns an arbitrary R needs
neither algorithm family nor carrier interpretation. If it records completion after
the call, it must do so for an ordinary Err value too; propagation before that
record would change its contract.

This pairing concerns callback fallibility, not allocator policy. An allocating
operation must still expose or handle its own allocation refusal even with a plain
callback; there is no fatal allocating twin selected by omitting try_. A domain
combining allocation, source and callback errors remains explicit.

The cost is an additional public entry point and a call-site name change when a
callback becomes fallible. The gain is plain common calls plus Result-based generic
sequencing without completion-family bounds or reconstruction effects. Adapters,
Result construction, calls and cleanup remain actual operations; no zero-overhead
or guaranteed branch elimination follows from this source factoring.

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
inherited by overrides, not replaced by concrete versus trait spelling. They use the trait's declared domain and the initializer's own checked
applicability, as specified under [value defaults](#value-defaults-and-call-shape-contracts). Parameter slots map by public position,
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
one. Owning Self follows ordinary Copy-or-Move acquisition even when Self is a
reference: an independently known shared descriptor copies and an exclusive
descriptor moves. Rigid Self without Copy evidence still moves under specialization.
Knowing reference-Self independently does not silently create a child. This matches the
qualified call and never invents a reference-Self borrowing fallback for an owner.
True move still requires owned storage. Named managed values must be moved
into uniqueness-sensitive recovery.

Qualified methods supply their receiver as an ordinary argument. A known shared
input may borrow in `Type.method(value,...)`; a fresh exclusive borrow still writes
`Type.method(mut value,...)`. Free, generic and function-value calls apply the same
public input rules: plain exclusive descriptors transfer; explicit children lend.
Helper extraction
cannot invent target snapshots or reopen an unknown value input as a borrow, and
specialization cannot alter the checked plan. Dot lookup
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
`fn(...)` is not a standalone value type. Use a generic bound or an opaque concrete
return to preserve a target's static type. An application-owned enum can store
runtime alternatives, including nominal providers with private fields. Owned callable
erasure remains an [open interface choice](roadmap.md#5-reconsider-excluded-extensions-only-at-their-boundaries),
not a prerequisite for runtime-configured order or state.
Explicit-Env receiver contracts belong to literals and callable/opaque bounds, not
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
independent of target-body knowledge.

An enclosing rigid type parameter does not make its function pointer parametric in
that type. In `advance[T](step: fnptr(T) -> Result[T,T], item: T)`, the helper is
checked for any permitted T, but `step` at a concrete instantiation may have been
written specifically for that T. Either arm can carry a replacement. Invocation
must preserve dependencies that the instantiated interface permits, including
loans supplied through a differently typed argument; it must also account for
cleanup of acquired inputs. The result is usable as T, not evidence that a
particular input survived, that a particular dependency ended, or that cleanup
had no effect. Reusing a named generic definition's whole-value proof for an
unrestricted pointer is not a valid implementation of this contract.

Taking a bound method requires an explicit closure; no hidden environment
allocation or receiver lifetime extension is introduced.

A nominal type exposes one callable contract through a public inherent `call`
method. The declared receiver selects shared, exclusive, or consuming invocation;
its parameters, origins, labels, and results are the complete contract.
`counter(2)` elaborates to that method's bounded receiver call, including its
canonical value defaults when the nominal contract is statically known. Abstract
callable-bound satisfaction exposes the complete shape, not those defaults.
Private helpers or same-named trait methods do not create another callable overload. For example:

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
and cycle checks. Typed-default applicability may refer to that existing literal
family; it does not introduce an omission-indexed result family.

An independently available expected callable interface supplies omitted parameter/
result types and omitted origins inside written types of an anonymous literal.
For a monomorphic literal, these public constraints may come from later uses in
the enclosing local inference region; an earlier let/var binding is not itself a
fallback boundary. Resolve one complete contract before freezing acquisition and
capture plans. This is local inference, not invocation-time body rechecking or
invention of type/const invocation binders.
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

- Without a list, inspection and Copy reads infer shared borrowed captures.
- Referent-exclusive access through read-only capture storage infers a unique-immutable
  borrowed capture; mutation of captured storage infers exclusive borrowing. Actual
  affine consumption or forced move infers ownership. Join demands before construction.
- Explicit `[value]` or `[..]` selects Copy-or-Move value capture, including snapshots.
- Private writable owned closure state remains explicit with `[var state]`.
- Borrowing never retries as ownership because a callback escapes or access fails.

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

Without a capture list, select static free-place paths and infer their minimum
required access from checked public operations: shared borrowing for inspection or
Copy reads, unique-immutable borrowing for exclusive referent access through read-only
storage, exclusive borrowing for storage mutation, and ownership for actual affine
consumption or forced move. Capture a used record-field path rather than an unrelated
whole record, but stop at dereference, indexing and method-receiver boundaries.
Those operations remain in the invocation body. Join demands and subsume overlapping
paths before constructing anything; whole-root access subsumes field captures.

Inference grants no private writable owned slot. Mutation of private owned state
requires an explicit var capture. A unique-immutable capture instead leases the
selected continuing source region uniquely while keeping its storage read-only.
With `let p = mut value`, an inferred body may inspect p's metadata and reborrow its
exclusive target sequentially through that one joined capture. It may not replace
p, move an affine value out of borrowed storage, or gain authority through a shared
reference shell. Metadata mutation still requires writable source storage and an
exclusive capture; owning demand grants neither inferred writable state nor borrowed
extraction. No failed borrow retries as ownership.

This is a capture capability, not an ordinary ref mut T with hidden exclusive access
or a new public reference type. Its unique source lease prevents conflicting reads,
replacement, acquisition or destruction while the capture or its derivatives still
need that region. Existing descriptor-storage ancestry remains real. A borrowed local
or parameter descriptor cannot escape through this capture merely because its target
outlives it; an explicit owned descriptor capture or a valid target capture has a
different dependency. Environments containing unique-immutable captures are not Copy.
Exercising their exclusive authority requires exclusive environment invocation.
Consuming the environment does not erase borrowed-source or retained-result leases.
Actual owned acquisition still obeys custom-Drop field restrictions, readiness and
embedded dependencies. A returned read-only callback borrowing a dying local rejects;
write `[value]` or `[..]` to select its owned snapshot deliberately.

Inferred captures use a stable declaration/path order, not body first use. Parameters
are ordered left-to-right; lexical local declarations by source order; pattern names
by their first written occurrence (the first alternative establishes that static
order); enclosing capture bindings by their existing slot order. Sort selected field
paths by field-declaration order after demand joining/root subsumption. One literal
therefore has one checked construction/cleanup order regardless of which pattern
alternative executed. Reordering independent body operands cannot reorder its
inferred capture construction merely by changing their first textual use.

A written capture list is complete unless it ends in `..`. Its ordinary entries
acquire values, `move name` forces transfer, `var name` constructs private writable
state, and `ref name`/`mut name` borrow target places. Named initializers such as
`threshold = config.minimum` select an explicit snapshot; `var state = initial`
selects a writable owned slot. Initializers run once in written order in the outer
scope, followed by the inferred remainder in stable declaration/path order. A final
`..`, including `fn[..]`, explicitly selects ordinary Copy-or-Move value capture
for that remainder, not borrowed inference or forced move. Captured names do not
become a temporary initializer scope. Explicit roots suppress overlapping inferred
captures. Inferred owned captures are not writable merely because the closure is
mut-callable.

A consuming invocation acquires the environment by the ordinary rule: it may
invoke a duplicate when Copy is proved. `(move callback)(...)` explicitly invalidates
even a Copy environment. A callback owns its captures even when never invoked;
skipping it still destroys those captures. Remaining capture slots clean up in reverse
construction order after outgoing values are protected. This unwinds acquisitions
in the same order as interrupted construction. Record fields instead keep declaration
order even when their initializers were written in another order. Escape analysis cannot
choose a different source capture policy.

Explicit borrowed initializers acquire exactly their written reference layer, not
an implicit owner borrow. A plain reference capture is still a descriptor. Capture
initializer failure belongs to the surrounding admitted region, not the callback.
Interrupted construction destroys prepared captures under [ordinary interruption
cleanup](#interrupted-preparation-and-destruction), not completed-environment cleanup.

Capture permissions and invocation access serve different purposes. A plain
anonymous `fn` without explicit self infers the required shared, exclusive or owning
environment receiver needed by its checked operations. Capture selection is a
separate frozen plan: omitted lists infer demanded access, while explicit entries
and value remainders determine construction directly. Bounds remain explicit: `F: fn(...)` promises shared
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
Use an explicit, possibly recursive enum for a closed runtime alternative grammar.
An enum may contain nominal providers without exposing their private fields;
assembly knowledge does not require a common untyped state format. Unrelated opaque
families do not implicitly convert or unify. An unchanged runtime slot accepting
arbitrary new provider types would require a separately selected erasure contract.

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

Runtime erasure of callables, arbitrary trait interfaces and associated families
remains a separate interface decision. A borrowed erased interface could persist
across calls while separately managed backing owners live; that model would not
itself supply a self-contained owned environment. The
[runtime-policy comparison](../comparisons/contracts.md#stored-runtime-policy-composition)
compares these choices, including the closed data representation's simpler cases.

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

Named associated families in section 6 express public indexed result relationships:

```vero
trait Maker {
    type Selection[T: Ranked + Sized]:
        fn(ref T) -> bool + (T: Copy => Copy)
    fn make[T: Ranked + Sized](ref self: Self, minimum: T) -> Self.Selection[T]
}

type DirectSelection[T: Ranked + Sized] =
    type[make_selector as fn(minimum: T) -> _].Output
```

An implementation chooses one existing type per admitted T and implements make
throughout that same domain. Selection has no receiver-origin index, so the result
must agree across fresh receiver borrows. A public opaque[T] call output can supply
the equation by an applied query; opaque[origin a,T] cannot supply it when a varies
independently. Absent runtime borrowing, matching layouts or covariance do not
establish equality. An origin-indexed named family can instead express that distinct
relationship, with its full declared domain. There is no public structural
`type[indices] Bound` witness grammar.

Ordinary fixed-T helpers carry F with C:fn(T)->F, and containers store that F without
requiring Maker or a query. A universal producer implements the named interface;
a free generic function used through it needs an explicit zero-state provider
wrapper. A fixed-T closure adapts make to an ordinary callable. This costs source
adapters compared with structural signature conformance, but uses one named indexed
relationship model for lending and type/const results. Neither the wrappers nor
the family rules imply cheap compilation, allocation or runtime erasure.
Universal known-output contracts such as for[T] fn(T)->T remain ordinary callable
requirements; removing structural output witnesses does not remove those binders.

`type[C as fn(arguments) -> _].Output` projects a complete applied public result
for aliases, fields, bounds and associated equations. It projects the whole ordinary
output, including Result when present. Public associated-type projections may then
name its payloads; there is no separate callable .Error namespace. Selection does
not inspect defaults. The subject is a callable type or resolved function/method
item, not a runtime expression. Labels/arity select one contract. Normalized input
patterns may contain local _ holes only if public constraints and declared generic
fallbacks resolve them completely. Output comes from the fixed public scheme, not
a desired bound, private body or omitted slot. Substitution preserves its selected
plan and complete formation/origin domain.

Every invocation type/const binder must be applied, even when the result is
independent of it: discard[T](value:T)->void cannot be queried with unresolved T.
A rigid outer T used to apply that invocation binder is fully applied, not a
residual inference hole. Fresh invocation origins may remain only when the public
result is structurally independent of them after substitution. Do not infer
independence by proving arbitrary uniformity equations or inspecting a hidden body.
Preserve phantom/validation requirements, occurs/cycle checks and the shared finite
normalization budget. Invalid applications remain invalid even with constant output.

Fix origins on which the result depends. fn(self:ref[a] Env)->_ applies a callable
receiver; fn(ref[a] F)->_ applies an unbound method's first ordinary input. Use its
checked relationship, not fresh elision. No residual local binder escapes.
`type[F as Trait].method[args].Output` is concise when declaration arguments and
the public scheme determine the result under the same fully applied rules.
Otherwise use the applied signature query on the resolved method. A result query
changes no return carrier or propagation policy. Normal visibility/member resolution
applies. Unknown result families remain invariant.

Projection introduces no identity or opacity boundary: equivalent views and aliases
name the existing public result. An opaque declaration exposes only its published
bounds, dependencies and checked variance; private Copy never leaks through a query.
A nominal callable's already-public structural Copy predicate remains available
after public normalization. Origins and dependencies carried by the subject and
indices retain their public formation and actual loan obligations.

These facilities name outputs, not default parameter types. There is no .Parameters
namespace, omission reflection or hidden slot discovery. The cache provides separate
install/install_with operations: construct the new selection, run policy, then
replace/destroy the old selection. Store selection before producer and policy in
cleanup order. The supplied path constructs no unused minimum. Producer Copy is not
required for selected-family Copy. Retroactive naming of an inline void installer's
default callback is deliberately lost.

Projection runs nothing, creates no default/capture, grants no constructor rights
and promises no loan release. Equal outputs do not imply equal producers/inputs.
Runtime pointers retain their monomorphic/origin signature; no boxing or source
rechecking is introduced.

## 8. Cleanup and fallible completion

Normal exits destroy initialized owners exactly once, excluding transferred values.
Locals drop in reverse declaration order; owned parameters follow locals in reverse
parameter order, with each parameter's default auxiliaries immediately afterward
as specified by [value defaults](#value-defaults-and-call-shape-contracts);
record/tuple fields and active variant payload fields in declaration order;
list/array elements in ascending index order; captures in reverse construction order.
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
| Boolean if/while condition | After freezing its bool, before branch/body/exit |
| Match support / successful if-let support | Surrounding full-expression completion, not arm entry/exit |
| Failed conditional pattern | After disposing scrutinee/pattern residue and checkpoint auxiliaries, before else/loop exit |
| Successful while-let support | After iteration bindings on each iteration exit, before the next head |
| For iterable support | After the hidden iterator is destroyed, including early loop exit |
| Each evaluated `and`/`or` operand | After obtaining its bool, before the short-circuit decision/next operand |
| Each reached match-arm guard | After freezing its bool, before the next arm or selected-binding acquisition |
| Root omitted-parameter initializer | After that parameter's cleanup at invocation exit, including early refusal; nested regions remain nested |
| Interpolation field | After rendering that field, before evaluating the next field |

Boolean if/while conditions, guards and short-circuit operands freeze their result
and clean their own auxiliaries before branch/body/continuation. Failed conditional
patterns have cleanup checkpoints: dispose the acquired scrutinee and remaining
head auxiliaries before else or loop exit. A declaration with else still completes
its initializer/pattern region before the following statement, including on success.
Its named successful bindings do not retain unnamed backing owners.

Match supporting auxiliaries instead belong to the surrounding full-expression
region, in their original completion order. Successful if-let similarly keeps its
supporting auxiliaries there. Acquiring pattern bindings and disposing ignored owned
components still happens before body entry; bindings remain ordinary arm-local
owners. A borrowed view backed by a surrounding auxiliary may therefore be inspected
in the arm or passed from the match to an immediate outer consumer. A reference to
an owned arm-local payload still cannot escape that payload's cleanup. No scrutinee
is destroyed between structural alternatives or failed guards. Guard temporaries
have their own short checkpoint; their surviving effects/loans remain real.

A successful while-let keeps supporting owners through that iteration, then cleans
iteration bindings before its remaining support owners on every backedge, continue,
break or exit. They do not accumulate across iterations. For setup retains iterable
auxiliaries through the hidden iterator's lifetime, destroying the iterator first,
then its remaining setup auxiliaries on every normal or early exit. Each for item
and its bindings retain their ordinary iteration-local cleanup.

Successful ? and catch, ordinary operands, constructor inputs, call arguments and
pipes add no full-expression boundary. Catch failure cleans only its operand
checkpoint before recovery. Earlier prepared outer arguments and reservations are
not part of an inner checkpoint. Transferred callee parameters retain callee cleanup;
explicit blocks, root-default regions and declaration initializers retain their
own boundaries. Parentheses and formatting create none. Nested regions cannot be
revived or silently enlarged by expected types or later uses.

These rules make direct matching of temporary-backed data compose with an ordinary
helper call without inventing a named owner solely to keep it alive through arm
inspection. The accepted tradeoff is that a supporting temporary guard can remain
held through later outer arguments and the enclosing invocation, even if a particular
arm only copies a scalar. Use a preceding completed scalar/bool declaration when
early release is intended; do not select lifetime policy from body provenance or
whether a later borrow happens to need it. In particular, matching a temporary bool
and using boolean if on it need not have identical temporary cleanup.

Protect outgoing values before cleanup and preserve every real data/slot lease.
No view may survive its actual owner region, conflict with residual/arm-local Drop,
or outlive a default initializer's invocation backing. Cleanup can publish resources
into continuing storage; ending a branch, checkpoint or carrier is not a universal
release promise. These are syntactic region contracts, not use-directed lifetime
extension or a private harmless-destructor exception.

### Interrupted preparation and destruction

Prepared operands are retained until transferred, their call/construction preparation
finishes, or that boundary is abandoned. Protect the outgoing value and cancel
only abandoned reservations. Undelivered prepared owners clean in reverse completion
order within their preparation region. This includes record/variant literals,
direct and indirect constructor calls and capture construction. There is no partial
whole-value Drop hook. A completed aggregate or environment follows its own normal
cleanup order. Cancellation neither rolls back effects nor erases published loans. Interleaved lexical/expression regions unwind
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

The [duplicated-owner diagnostic](#duplicated-owner-diagnostics) warns when a named
Copy argument preserves its original owner instead of deliberately releasing it.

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
satisfying `0 <= len <= int.max`. Negative get/get_mut indexes return None; indexing traps. Slicing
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

Precedence, high to low: postfix calls/fields/index, tight prefix (-, ~, deref,
ref, mut, move), */%, +-, shifts, bitwise &, ^, |, comparisons, not, and, or,
range ../..=, pipe, catch clauses. Comparisons do not chain. Formatting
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

a.. traverses from a through its integer domain's maximum. Standalone ..b, ..=b
and .. are not value expressions; remainder markers in patterns/captures retain
their separate meanings. Ranges do not provide a container-indexing or slicing
surface. Use the declared slice(start,end)/try_slice(start,end) operations with
explicit exclusive bounds; their ordinary bounds and UTF-8 checks apply. In
particular data[1..] rejects rather than selecting an implicit view, and an inclusive
iteration endpoint does not silently become an exclusive slice endpoint. This adds
no user-defined indexing or numeric cast.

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
Generic algorithms require the particular public operations they use or accept a
compatible operation function. Standard checked addition supplies this ordinary
std.ops trait, without a new operator or numeric hierarchy:

```vero
pub trait CheckedAdd {
    type Error = NumericError
    fn try_add(ref self: Self, ref right: Self) -> Result[Self, Self.Error]
}
```

Every integer primitive implements CheckedAdd with Error=NumericError and the
existing checked-add result/error semantics. The implementation copies its scalar
targets into the unchanged intrinsic; it does not change the inherent value-input
signature. For a concrete primitive, inherent lookup still wins; for symbolic
T:CheckedAdd, lookup selects this shared-input trait once. Specialization cannot redo
that selection. No float implementation or implicit numeric conversion is supplied.
User-defined numeric owners can return their own allocation/domain error without
requiring Copy, cloning either input or hiding allocation refusal in a NumericError.
The operation preserves its operands' abstract numeric values and produces a ready
owned result, not necessarily new backing. This library law implies neither purity,
allocation-freedom, deep immutability, rollback of external effects nor device legality.

User-owned traits can likewise have coherent primitive implementations; the compiler
owns intrinsic members and fixed primitive operator implementations. A broad numeric
hierarchy is excluded, not an unstated requirement for duplicating every aggregate by
width. The [generic totals program](specimens/numeric-report/totals/lib.vro) uses only
CheckedAdd, keeps its state affine and requires no Copy bound on its sum. Its parameter
owns the normally prepared argument: affine numeric owners transfer even on count
failure, while independently known reference arguments follow the same view rules.
It is not a retry receipt.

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
pub enum TextCause { Utf8(Utf8Error), Allocation(alloc.AllocationError) }
pub struct TextError { pub bytes: Bytes, pub cause: TextCause }
pub struct FreezeError { pub builder: TextBuilder, pub error: alloc.AllocationError }
pub enum AppendWithinError { Range(SliceError), Allocation(alloc.AllocationError) }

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
    pub fn from_bytes(bytes: Bytes) -> Result[Self,TextError]
    pub fn from_view(part: TextView) -> Result[Self,alloc.AllocationError]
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
    pub fn reserve(self: mut Self, additional: int) -> Result[void,alloc.AllocationError]
    pub fn append(self: mut Self, part: TextView) -> Result[void,alloc.AllocationError]
    pub fn append_within(self: mut Self, start: int, end: int)
        -> Result[void,AppendWithinError]
    pub fn into_bytes(self: Self) -> Bytes
    pub fn freeze(self: Self) -> Result[Text,FreezeError]
}
```

TextView validation scans once, allocates nothing, and preserves the input origin.
Report the first invalid sequence's starting byte offset, including truncated tails;
reject overlong encodings, surrogates and values beyond U+10FFFF. InvalidText returns
the actual rejected Bytes with no input loan or reconstruction. TextBuilder.from_bytes
takes the actual buffer and capacity without allocation or copying; into_bytes
recovers that buffer. Text.from_bytes validates first, then preflights freezing:
TextError returns the actual Bytes on UTF-8 or metadata/allocation refusal, with
unchanged contents and capacity and no allocated diagnostic. freeze likewise returns
the actual builder on refusal. Freeze can transfer compatible byte backing without
a byte copy, but may allocate managed metadata. No silent COW or second policy under
optimization is promised.

Text.from_view explicitly copies the selected bytes into independent compact
backing and returns Result[Text,alloc.AllocationError]. Compaction uses this same
typed copying contract, not a fatal allocation escape hatch. It must not retain a
large source buffer to pretend compaction succeeded. range/try_range instead retain
the managed backing and may keep the whole allocation. They return owning Text, not a lifetime-extended view.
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

Builder `reserve` uses the List reservation contract with additional bytes: it
preserves length and UTF-8, leaves contents and capacity unchanged on refusal, and
covers subsequent valid `append` and `append_within` additions while that capacity
remains. It does not reserve `freeze` metadata. Builder append preserves UTF-8
without rescanning validated prefixes. It
preflights the whole addition before insertion; refusal preserves actual contents
and capacity, including deterministic int/layout limits. Empty input allocates
nothing. No further recoverable allocation/callback occurs after copying starts.
A source borrowed from the destination conflicts even when its view is Copy; an
independent compact copy ends that overlap before append. Source/callback effects
are not rolled back.

append_within instead duplicates the builder's own entry range [start,end).
With entry length L, first check 0 <= start <= end <= L, then start and end scalar
boundaries in that order, including empty ranges. Failure returns Range with the same
pure SliceError coordinates and no allocation, content or capacity change. Only a
valid range proceeds to checked additional-length/layout reservation. Overflow or
allocation refusal returns Allocation, preserving the actual bytes and capacity.
A valid empty range succeeds without allocation; available capacity also avoids
allocation. No user callback or recoverable failure occurs after insertion starts.
Success preserves the old prefix and appends exactly its selected entry bytes.

Keep offsets, not borrowed addresses, across growth; relocate the old prefix before
forming source/destination addresses from the successful backing. The operation
needs no temporary substring, UTF-8 prefix rescan or final validation. Copying k
selected bytes costs O(k); growth may additionally relocate the old L bytes. Offsets
are not snapshots or owner identities: they select this builder's current entry
contents. Existing live views still block its exclusive receiver; this API creates
no public self-borrow or aliasing exception. It makes only this append atomic, not
previous formatting, separator writes or observer effects. A retry must not replay
those effects. The [generated-text caller](specimens/text-records/README.md#generated-output-reuse)
distinguishes this need from reusing an independent original source.

Repeated editing uses the affine builder, not a mutating Text.
Higher-ranked prefix observers may inspect between edits but cannot retain that
fresh borrow in fixed callback state/error E. Returned errors preserve their actual
owners before crossed cleanup, not views of destroyed local builder storage.

The [report alternatives](specimens/text-records/README.md#whole-report-alternatives)
contrast this builder with streaming and byte-oriented output. The seven-byte cache
must copy independently before recovering/reusing the old 8192-byte document buffer;
an owning managed range is not a substitute for that storage guarantee.

### Owned text interpolation

f"count={count}, sum={sum}" returns Result[Text,alloc.AllocationError], constructing
an owned valid Text snapshot on success, not a borrowed deferred plan. Literal parts
use ordinary text escapes; {{ and }} denote literal braces. Fields contain expressions, evaluated and rendered with Display left-to-right.
Each field's formatting use and temporary cleanup complete before the next field.
The result retains no loans to formatted inputs. Unmatched braces diagnose.
For output that needs no owned snapshot, render fragments directly with a Display
implementation or a borrowed `print` pack. A pack prepares all arguments before
rendering; direct output may expose a prefix on refusal. Neither is an implicit
lowering of owned interpolation.

Allocating interpolation uses a TextBuilder sink whose Error is AllocationError;
fragment growth and final freezing propagate that actual cause. Refusal discards the
partial local builder, not earlier field effects; later fields do not run. Display's
fixed sink-error interface does not gain a second error channel. Interpolation may
allocate; ordinary print does not first build this Text. Fusion is allowed only when
evaluation, cleanup, effects and typed refusal remain equivalent. A
format-specification DSL beyond default Display is not selected; typed formatting adapters remain ordinary APIs.

## 11. Errors, hosted entry, and I/O

Recoverable failure is Result-first: outcomes use ordinary values and one ordinary
function-output model, with explicit propagation and lexical local recovery.
There is no separate throwing-function kind. This unifies direct calls, retained
outcomes, batch validation, rejected resources and deferred completion under the
same ownership, origin and cleanup rules. Fixed-success-shape algorithms have plain
and callback-fallible entry points over shared Result-based engines; unconstrained
data mapping preserves complete outputs. No contextual output lifting changes a
callback or guesses its error interpretation. Sequential, expression-oriented and
higher-order code share these
contracts rather than choosing different failure semantics by programming style.
No runtime speed or safety advantage follows merely from choosing Result.

Result[T,E] and Option[T] are ordinary library enums with resolved identities.
Explicit Ok/Err construction is required. Postfix expression? evaluates/acquires
its operand once and yields its actual success value or exits the enclosing
function/closure with the actual residual. It composes left-to-right with calls,
fields and indexes: read().map_err(.Read)?; read()?.field. It adds no control-head
cleanup boundary. Prefix try is not an alias in this intended language.

The mechanism is the public standard protocol. Try, FromResidual and ControlFlow
belong to std.ops and are not in the prelude. Elaboration uses those resolved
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

Acquire one resolved Result with ordinary Copy-or-Move semantics. Evaluate its operand
with a cleanup checkpoint for auxiliaries belonging to the surrounding expression
region. On Ok, protect its actual success payload and leave remaining operand
auxiliaries in that surrounding region in their original completion order. On Err,
protect the actual error, acquire pattern bindings and dispose ignored components,
then destroy remaining operand auxiliaries before entering the handler. Earlier outer
prepared operands and reservations are not part of that cleanup. Nested blocks,
control heads, invocations and defaults retain their own boundaries; already-destroyed
owners cannot be revived. Handler bindings have ordinary block cleanup. Retained
payloads must survive the applicable cleanup with their real data and slot ancestry;
no owner is extended beyond its existing region, hook skipped or lease erased.
A reference to an affine Result cannot authorize owned extraction. A ref/mut pattern
leaf requires the corresponding reference payload, not implicit borrowing of an owned E.

The handler is lexical, not a callback or capture. Outer owners are acquired only
by their executed uses, so an error path can return state also needed on success.
Return, propagation and loop exits target their ordinary enclosing function/closure/loop.
Catch does not intercept exits inside its operand, including propagation within a block
operand: it handles a returned value, not a throwing scope. Continuing recovery
does not abandon an outer call; earlier prepared arguments and reservations remain.
An exit abandoning that call instead uses ordinary cancellation and ordered cleanup.

The success path forwards T without checkpoint cleanup; after failed-operand cleanup
the handler supplies the other branch. Apply ordinary branch-result preparation and
continuing-type inference,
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

**Successful recovery preserves the surrounding expression region.** Like successful
?, successful catch adds no temporary-cleanup boundary. A view borrowing an operand
auxiliary owner may be consumed within that existing region, but cannot escape its
boundary. On Err, operand checkpoint cleanup precedes the handler, allowing recovery
after temporary guards have been destroyed. This does not end loans published into
other holders. Replacing successful ? with a forwarding catch preserves its temporary
region, but a handler that changes the error/result or executes effects need not be
behavior-preserving. Ordinary match also retains support in its surrounding expression; owned pattern
residue and arm-local bindings still have their distinct cleanup.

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
input preparation/acquisition. Independently known reference inputs request the same
views as direct constructor calls or field literals; only eligible calls reserve. A record type path names its constructor, with field parameters in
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
The executable entry is one nongeneric free main in the target module; imported main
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

### Bounded filesystem input

The hosted whole-file convenience has this std.fs contract:

```vero
pub trait PathSource {
    fn path_bytes[origin p](ref[p] self: Self) -> ByteView[origin p]
}
pub enum ReadError {
    InvalidPath,
    TooLarge { limit: int },
    Allocation(alloc.AllocationError),
    Io(io.IoError),
}
pub fn read_bytes[P: PathSource](path: ref P, limit: int) -> Result[Bytes, ReadError]
```

ByteView, Bytes, TextView and Text implement PathSource by lending their existing
bytes; the text cases supply UTF-8 bytes, not formatted output. Standard projection
performs no allocation or backing-owner copy. User implementations obey the same
borrowed-result contract and retain ordinary effects. A negative limit traps before
path projection or host I/O, after ordinary written-operand evaluation. Otherwise
read_bytes invokes path_bytes once. Embedded NUL is InvalidPath before host I/O,
never silent truncation. Unix path bytes pass unchanged; on other hosts this convenience accepts
UTF-8 spelling and rejects invalid or unrepresentable paths instead of substituting
characters. It does not specify every host's arbitrary native-path representation.
Relative paths use the process working directory.

Success owns the actual bytes read through EOF with length at most limit. Excess
returns TooLarge, not a truncated success; limit zero still distinguishes empty
from nonempty input. The limit is not a peak-capacity bound or a filesystem snapshot
guarantee. Open/read failures return Io; recoverable storage refusal returns
Allocation. The first observed failure wins; metadata does not prove that a later
read or allocation cannot fail. Error cleanup discards partial bytes. Internal
read-only handles undergo ordinary best-effort release on every normal exit;
release errors are not collected by this convenience, and success certifies neither
release nor durability. ReadError owns its causes with actually static embedded
borrowing: no path loan, live file handle or partial-input receipt escapes.
The [report loader](specimens/numeric-report/application/load.vro) uses this bounded
contract; resumable input and observed resource release require a different API.

### Ordinary printing and text presentation

```vero
print("Hello", name)?
print("count:", count, sep: ", ", end: "!\n")?
print(report)?
print(report, to: mut writer)?
io.Output.flush(mut writer)?
print_or_exit("finished")
```

Printing uses ordinary shared-reference packs. Each independently known ref Ti input
borrows under the same rules as a nonvariadic shared parameter; T bounds describe
the referents. Named affine reports, managed Text and scalar values remain reusable
without explicit ref at each logging call. Existing shared references forward normally.
Explicit move still transfers an owner into its ordinary expression-local backing
before borrowing it. There is no print-only ownership or lifetime privilege.

These are retained views, not early scalar snapshots: `print(value, mutate(mut value))`
rejects if the later argument conflicts with a prepared shared input. Prepare an
explicit snapshot first when that is intended. All arguments finish before rendering;
Display and cleanup retain their ordinary effects. Borrowing a named Text does not
create another owning managed claim merely to present it.

print returns Result[void,W.Error] and accepts a named to destination. Omitting it
uses the ordinary typed-default contract W=io.Stdout; supplying it preserves the
actual writer and its own error type, without constructing or imposing a stdout
handle. Ordinary failure is recoverable by default; Result remains must-use.
print_or_exit has the same destination/defaults and is the explicit hosted convenience
returning void, terminating with status one on observed output failure without
unwind. That terminal path promises no normal owner/error cleanup or completion.
There are no print_to or try_print aliases. Failure may follow a rendered prefix:
neither operation promises atomic output or a whole-message retry receipt.
Stateful resumable encoders retain their actual encoded owner/cursor instead.

Both render values in order, separator between, then terminator. Zero values still
write the terminator. Neither operation flushes or has a flush flag: completion is
an explicit Output operation, including for stdout. This keeps the same generic
print usable with a Write-only sink without a fake flush implementation or a
value-dependent capability requirement. The default separator/end are TextView
values; an owned custom separator spells its view explicitly.

```vero
pub fn print[W: io.Write, ...T: fmt.Display](
    values: ...ref T, to: mut W = mut io.stdout(),
    sep: TextView = " ", end: TextView = "\n",
) -> Result[void,W.Error]

pub fn print_or_exit[W: io.Write, ...T: fmt.Display](
    values: ...ref T, to: mut W = mut io.stdout(),
    sep: TextView = " ", end: TextView = "\n",
) -> void

pub trait TextSink {
    type Error
    fn write_text(self: mut Self, input: TextView) -> Result[void,Self.Error]
}
pub trait Display {
    fn display[S: TextSink](self: ref Self, sink: mut S) -> Result[void,S.Error]
}
```

Display/TextSink belong to std.fmt. io.Output extends minimal Write with
flush(self:mut Self)->Result[void,Self.Error]. print is the ordinary Write-only
presentation operation with a default destination; flushing remains separate.
Text/TextView print UTF-8 unquoted; integers use decimal, bool true/false, void (),
and floats use the
scalar diagnostic spelling below. References/Box forward readable targets, not
addresses. User records/enums implement Display explicitly; Debug grants none.
Arbitrary bytes require fmt.bytes; application projection may fail explicitly
before presentation. Typed Display failure is the sink's Error.

A byte writer implements TextSink through an adapter accepting validated fragments.
A TextBuilder sink reserves a whole fragment before commitment so allocation refusal
preserves valid UTF-8. Custom Display cannot assert arbitrary bytes valid. Standard
scalar formatting uses bounded scratch, not a heap builder. Custom formatters retain
ordinary effects, but their fixed Result[void,S.Error] cannot propagate a distinct
AllocationError: prepare owned state before formatting, handle refusal locally or
explicitly terminate, or choose a different interface. Byte output may accept a
prefix inside a scalar.

std.io publishes the nominal Stdout and stdout()->Stdout. Construction is
allocation-free and performs no write or flush; it does not hold a process-wide
output lock across user Display calls. Stdout implements Write[Error=IoError] and
Output. IoError is Sized and outlives origin static: it can own error information,
but contains no loan into a temporary stdout handle. Neither type is implicitly Copy.

The omitted to initializer borrows its actual local handle owner in the invocation's
default auxiliary region. Process-owned buffering does not give that local address
static provenance. The descriptor ends before its handle backing, and no returned
view/error may retain that local backing. A full-arity print projection for another
writer has no stdout equality or constructor. Stdout is an ordinary library default,
not a print intrinsic, runtime writer-type branch or global destination mutation.

Destroying a handle does not discard accepted process-owned pending bytes or flush
them. Exclusivity concerns the handle, not global uniqueness of stdout. Normal entry
first cleans main/error, then flushes stdout and stderr in that order, attempting
both after ordinary refusal. Late refusal
changes zero to one but preserves nonzero status. Traps have no unwind/flush promise.
A flush is not durability. Acceptance into a buffer is not flush, and rerendering may
duplicate an accepted prefix; resumable encoders keep their actual cursor.

std.text.TextSource retains its ordinary shared receiver view contract for generic
text-source APIs; it does not insert an ordinary-call conversion or override print's
checked default applicability. Source wrappers retain their actual storage leases.
Filesystem PathSource uses the explicit shared projection in [bounded filesystem input](#bounded-filesystem-input).

### Buffered writers and explicit completion

Flushing is not atomicity: failure may follow partial bytes or all bytes plus a
failed flush. Neither `io.Write` nor `io.Output` alone promises a retry offset.
Resumable byte delivery instead uses the separate `io.ProgressWrite` capability:

```vero
pub struct WriteFailure[E] { pub accepted: int, pub cause: E }
pub enum WriteAllCause[E] { Refused(E), NoProgress }
pub trait ProgressWrite {
    type Error
    fn write(self: mut Self, input: ByteView) -> Result[int,WriteFailure[Self.Error]]
}
pub fn write_all_progress[W: ProgressWrite](mut writer: W, input: ByteView)
    -> Result[void,WriteFailure[WriteAllCause[W.Error]]]
```

The wrapper retains the actual typed cause without allocation or conversion.
`ProgressWrite` does not imply flush or install a blanket `Write` implementation.
An ordinary `Write` adapter can delegate its `write_all` to `write_all_progress`;
it may expose or deliberately discard the count according to its own error contract.
Completion remains separate:

| Operation | Contract |
|---|---|
| flush() | Drain pending data downstream and successfully flush it; retain unaccepted/pending state on failure |
| finish() | Consume and perform specified fallible completion/release |
| sync/durability operation | Separate explicit durability guarantee |

Every progress count, on success or failure, is relative to the exact slice offered
and satisfies `0 <= accepted <= input.len()`. Check it before advancing a cursor
or translating it into an outer input's coordinates, even when the translated count
would fit the outer range. A violation traps. Acceptance includes owned buffering,
not merely OS submission. `write_all_progress` accumulates counts across attempts,
returns the actual cause in `Refused` on the first error, and returns `NoProgress`
on a nonempty zero-count success. It succeeds on empty input without calling the
sink. Progress does not guarantee liveness or retryability: the concrete writer's
error contract must say whether the same logical output remains live for retry.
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
    Drain { error: WriteFailure[WriteAllCause[IoError]], release: Option[CloseError] },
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
write an explicit mut borrow as the input when fresh exclusive borrowing is required.
The receiving call's public input contract selects the same preparation plan as an
ordinary argument: exact value acquisition, bounded shared-input borrowing or a
standard sequence view. Thus `value |> inspect(_)` may borrow for a known shared
input; an otherwise unknown value input still acquires value at its own type.
The marker itself names no runtime binding to borrow or capture. The delivered value
may be stored or returned under the call's ordinary contract. A nested pipe binds markers
only in its own RHS; its input is evaluated in the enclosing expression context.
Thus `x |> f(_, y |> g(_))` has one marker per stage, and
`x |> wrap(g(_) |> h(_))` delivers x to g before that result becomes h's pipe input.
A marker cannot capture an enclosing stage's input across a function boundary.
Existing pattern wildcards and type/const inference holes keep their meanings.
Outside a pipe, `f(_, a)` does not construct a function.


Resolve the receiving call's complete argument contract and input preparation plan
before evaluation. Evaluate and prepare the input once under that plan, before every
RHS callee/receiver/argument. A selected shared borrow or sequence view begins here,
not at the marker; it constrains intervening RHS effects. At the marker deliver that
prepared operand without reevaluation or another acquisition.
An input can transfer before a later RHS use even when its parameter position is
last. Remaining arguments evaluate in written order; cleanup follows parameter
positions after delivery. Before delivery, an abandoned prepared owner cleans once
in its existing region. Effects/transfers are not rolled back. A delivered operand
cannot be cleaned again by a later pipe stage's failure.

Pipes associate left and add no cleanup region or borrowing rule beyond the receiving
input's ordinary plan, including an explicit child borrow when written.
They insert no additional scalar snapshot, allocation, Result lifting, admission or
error conversion.
A Result-producing stage uses ordinary explicit propagation, recovery or value
handling; the pipe itself does not unwrap success or intercept failure.

An outermost mut place input, including mut deref descriptor and ignoring
parentheses, can reserve for its selected receiving call before RHS evaluation. Protect its resolved place throughout that
preparation; temporary shared reads are allowed, conflicting mutations are not.
Activate it with that call's other reservations only after its callable/receiver
and all arguments complete. The selected call may precede later calls in the same
stage; once it invokes, the input is an actual descriptor, not a reservation carried
to those calls. A block, conditional or preceding call result does not become a reservation.
A plain descriptor place transfers even under an independently known receiving
input; it does not reserve. A computed descriptor forwards ordinarily, and
mut deref descriptor explicitly requests a child reservation.
Forced move invalidates even Copy. If preparation exits before the selected call,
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
operations, and resolved numeric/library operations. Retain checked default type/
applicability contracts separately from the particular call's supplied slots and
selected initializer operations. Emission cannot reconstruct those choices from
source or recheck a default under a favorable caller substitution.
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
operations. Ordinary shared access does not promise global purity; BorrowCell has its own
explicit interior-mutation boundary. A cell's shared-mutation permission cannot erase exclusive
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
In particular, Array.try_from_fn still selects the first failing index, invokes no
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

### Portable execution and observable work

Cross-target reuse is a design objective, not permission to reinterpret ordinary
code. A high-level bulk operation may advertise portable computation separately from
execution/placement policy, with documented automatic defaults and optional tuning.
No universal scheduler, capability syntax or accelerator API is selected here.
Ordinary loops, callbacks, ownership and strict arithmetic retain their contracts;
a compiler may parallelize/offload them only when their observable meaning is
preserved, just as for other optimizations.

Scheduling cannot silently change source-observable callback counts/effects,
value-default evaluation,
short-circuit behavior, failure priority or ordered destruction. An API that admits
unordered work, recomputation or a different reduction grouping must state that
meaning, including callback/capture cleanup. Read-only access, Copy, empty errors,
a mathematical-looking operator and a favorable private body supply no public
purity or target-admission guarantee. Compiler staging cannot run source effects
only at trace time or omit them from execution. An unsupported requirement diagnoses
at the declared boundary; it is not repaired by silently invoking a host callback.

Shape, dtype and layout inference may resolve declared relationships, not introduce
broadcasting, conversion, deep copying or transfers to repair a mismatch. An operation
may explicitly advertise those behaviors. Runtime-shaped/strided views remain a
valid design alternative; every helper need not acquire static shape/layout binders.
Placement and transfer may be routine implementation work under an admitted operation's
storage/cost contract, not a blanket exemption from ownership or refusal semantics.
Inspectable plans must distinguish materialization, intermediate storage, transfer,
recomputation, target fallback and specialization/compilation work when present;
inspection is not a promise of one fixed physical schedule or measured performance.

A blocking operation returning a usable success cannot silently become acceptance
now and execution failure later. An advertised pending/lazy operation may defer work;
its materialization boundary establishes the promised output validity and required
completion before exposing usable output. Failure preserves actual pending/failed
protection or returns usable owners only after their accesses are quiescent. This
need not wait for unrelated device work. Quiescence alone proves neither successful
contents nor external commitment, and materialization does not undo earlier effects.
Callback cleanup cannot drift across publication merely because work was offloaded.

Owned is not detached: owned values and closure environments may contain caller-stack
loans. Runtime-retained work must retain actual backing owners or borrows protected by an
enclosing lifetime proof before external publication, with embedded borrowing valid
for its execution domain. A detached
operation with no enclosing lifetime proof requires actually static borrowing; a
scoped borrowed alternative keeps its enclosing scope from returning normally or
through Result error until its external accesses are quiescent. Child-ticket Drop,
leak or cancellation alone cannot enforce that boundary. Background execution or
cleanup of host callbacks requires its own transfer/executor contract; it is not an
implicit consequence of asynchronously executing data computation.

These constraints also apply to host task libraries, FFI and asynchronous I/O. They
add no static or device restriction to ordinary generic ownership and select no
new syntax. The extension architecture separates four admission questions:

| Proof | What it must establish; what it does not imply |
|---|---|
| Ownership/access | Ready initialized ownership and compatible actual loans; not concurrent or device safety |
| Concurrent transfer/sharing | Permitted cross-executor transfer/shared use, including cleanup executor affinity; not implied by Copy, shared references or atomic reference counts |
| Representation/address accessibility | Target-relative layout and reachable address spaces; origins establish validity, not host/device accessibility |
| Supported operations | Acquisition, defaults, invocation, replacement, error construction and recursive cleanup all supported under the promised operational ceiling |

Address space is distinct from origin. No future target adapter may reinterpret a
host reference as a universal pointer, narrow native integers silently, or treat a
contiguous Slice as a strided/tensor view. Specialization may choose a supported
checked representation, not change generic acquisition or redo source acceptance.

The four proof dimensions are architectural constraints, not new marker traits that
users can assert without checking. No source facility for declaring operational
restrictions is selected; the [extension evaluation](roadmap.md#5-reconsider-excluded-extensions-only-at-their-boundaries)
must account for acquisition, selected defaults, indirect calls and cleanup, not only
the invoked body. An explicit sink skips the unused stdout initializer under the
ordinary call rule; that does not establish portability of the selected writer,
rendering operations or cleanup.

Scope protection must precede destruction of every borrowed backing owner, including
an owner captured by a callback that submits work and then returns. Joining only
before an outer helper returns is too late if that callback's environment has already
been destroyed. Join within that ownership boundary, retain the actual environment,
or transfer the backing before publication; dropping/cancelling a ticket is no repair.
A parallel bulk API must select its execution/failure/cleanup policy independently
of sequential first-failure Array construction. Likewise, reduction grouping and
accumulation precision are explicit contracts, not automatic reassociation rights. The [parallel/device witnesses](design-witnesses.md#parallel-and-device-boundary-compatibility)
include the failure/publication and scheduling counterexamples.

### Diagnostic contract

Diagnostics must distinguish invalid source, unsupported feature, implementation
limit, and target/tool failure. Explain the original move/borrow, affected place,
required type/domain, and later use or destructor that creates a conflict. Structured
output uses the same facts, includes source identities/spans and related locations,
and must not suggest cloning, boxing, unsafe access, or discarded behavior as an
unacknowledged repair. Semantic API changes must be inspectable by humans and tools.

[Section 0](#0-semantic-invariants-and-design-choices) distinguishes invariants from
revisable policies; the [design route](README.md#develop-or-review-the-language-contract)
connects contracts, program outcomes and evidence. The
[roadmap](roadmap.md#qualification-paths-through-existing-programs) owns migration
dependencies, and [conformance](conformance.md) owns qualification. A bounded semantic
model may supply an independent oracle, not a production execution fallback or a
proof of the entire language.

### Checked-interface inspection

Adopt `vero inspect SOURCE` as a check-only view of the same checked program used
for compilation. It checks the source graph just as check does, needs no main or
native tools, and emits no interface on a failed check. Here the target module is the directory containing SOURCE, not the logical source
root or working directory. By default show that module's public declarations and
exported aliases. `--decl NAME` selects one declaration in that target module
(`Type.method` for an inherent member), including its private declarations.
Selectors follow exported alias routes, retaining both the selected route and
canonical declaration identity; Type.method may select an accessible public
inherent member through a re-exported type. Dependency targets expose only their
public interface, never dependency-private declarations, fields or bodies.
A selector for a module or wildcard itself diagnoses: select a resolved declaration
route instead. Root-private selection does not grant access to a dependency's
private representation. File-local import aliases are not root declarations for
--decl; select an exported or canonical root declaration route.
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
At expression inputs distinguish ordinary Copy-or-Move acquisition from bounded
shared views and explicit exclusive children. Identify declaration-visible Copy
evidence and the annotation/interface supplying a shared or sequence-view context;
mark eligible call/construction reservations. Distinguish unique-immutable inferred capture
from shared or writable-storage borrowing; do not print it as an ordinary ref type
with stronger authority. Retain source provenance rather than presenting lowered
temporary fields as new reservation eligibility. A conflict explains the selected
view and real storage lease; suggest explicit borrowing only where that child is legal.
When inferred capture makes a later use invalid, identify the construction site,
selected capture path and mode, and body use requiring that mode. For an inferred
transfer, make clear that the move happened at construction, not invocation.
Mark local implementation information as local rather than an exported guarantee.
Show capture acquisition and cleanup order, distinguishing written entries from
declaration/path-ordered inferred captures, their access demands and subsumed field paths. This makes a helper extraction
or body reorder's resource-lifecycle change inspectable, not a claim of effect-free
capture inference.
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

Declaration inspection must publish canonical value-default ownership/availability,
independently checked result-type schemes and applicability equalities, public
formation/origin obligations, static callable binders and fixed receiver access.
Show existing reachable anonymous default identities with their exposed properties,
not their hidden representation or new construction rights. Node inspection distinguishes a retained
item declaration from a full-arity projection or abstract callable contract.
At a call, show which slots were omitted and the type constraints they contributed;
a conflict identifies the omitted slot and the competing written argument, explicit
application, expected type or other omitted slot. A full-arity call reports no
active default constraints. Show invocation-local default backing as a region constraint, not a static origin
or runtime solver identity. Reachable private identities do not imply accessible
constructors/fields. Aliases retain canonical declaration identity in both text and
JSON; these facts come from the same checked public interface.

### Stable interface artifacts and build inputs

`vero inspect SOURCE --api` emits a versioned JSON public-interface artifact from the
same successful checked program. It selects the same target module's public surface,
including declared root identity/export boundaries, and is mutually
exclusive with --decl/--at/--json, needs no main/native tools, and emits nothing on
failed checking. Unlike local node inspection, it omits spans, absolute paths,
source-order presentation, solver IDs and private representation. Sort canonical
logical declaration/alias routes and alpha-normalize binders. File splitting and
checkout relocation cannot change an otherwise identical interface artifact.

Include exported declaration and callable-constraint kinds; public record fields
and enum variants/payloads with their names, types and visibility; public inherent
and trait members; client-relevant implementation headers, including blanket and
generated implementations; and module/selected/wildcard re-export routes with
resolved canonical targets. Private field paths and implementation bodies remain
omitted. Include parameter/result types, public labels, declared generic defaults
(including type/const values), exported compile-time constant values and const-function eligibility, canonical
value-default availability, checked default result types and applicability equalities,
formation/backing obligations, bounds and origin relationships, associated equations,
canonical root identities/export boundaries, opaque dependency/family identity,
visibility/construction rights and checked
Copy/variance/inhabitation promises. Preserve ordered public constructor slots even
when field names and types would otherwise sort identically: swapping two fields of
`Pair(int, int)` can change `Pair(1, 2).left` and must appear in the diff. Preserve
every retained requirement, including
phantom/erased arguments.
Normalized input contracts, not target-binder versus descriptor local spelling,
determine interface identity. Publish only actually promised layout/target facts;
include the target data model, language-semantic model and interface-schema identity
so incompatible contexts cannot be compared as if equal. A global change in acquisition
or numeric meaning cannot appear as identical contracts merely because type spelling
is unchanged; a semantics-preserving toolchain patch need not change that model identity. Reachable private types have opaque stable identity,
not newly accessible names, fields or constructors.

`vero api-diff BEFORE AFTER` reads two compatible artifacts and reports facts grouped
as added/removed exports, members, variants and implementations; changed types,
labels, generic defaults, value-default availability/types/applicability and exported
constant values;
strengthened or changed requirements; changed result/dependency families; and lost
published guarantees. Exit 0 means identical published interface facts in compatible
contexts, 1 means a detected interface-fact change, and 2
means invalid/incompatible artifacts or usage. Additions are not automatically called
compatible: wildcard resolution, exhaustive matching and coherence can affect users.
A diff neither chooses a release version nor proves all clients compatible.

Changing a default from 7u8 to 7u64 changes its public applicability even if the
written parameter remains T. Changing initializer operations without changing that
contract can still change behavior.

Source-less compilation dependencies must additionally carry checked initializer
code or compiled default entry points with their transitive dependencies and canonical
ownership. The API artifact is metadata, not executable initialization. Clients
instantiate those checked operations; they do not reparse or recheck initializer
source, infer new applicability or recover hidden callable defaults. Cache invalidation
must include the implementation dependencies as well as the interface facts.

A changed const-function body, default initializer or public default-method body can
change behavior even when its callable shape stays fixed. Do not label unchanged type facts as proof of
behavior, ABI or performance equivalence. A separate source/behavior review remains
necessary; do not expose private bodies or import their stronger permissions to make
the artifact appear more precise.

Deterministic checking/building declares its input graph: source/dependency contents,
standard library and toolchain identities, target/data model, relevant options,
linker and explicitly admitted environment inputs. Checking performs the specified
bounded constant evaluation, not unrestricted host-code execution, import
initialization or implicit network access. Normalize diagnostic paths/order
independently of filesystem enumeration. Cache keys and invalidation account for those inputs and public facts;
a missing/stale/incomplete cache is never permission to weaken checking. Deterministic
checking/API output, reproducible native artifacts under a pinned complete toolchain,
and cache reuse are separate guarantees. None establishes the other automatically.
These are accepted tooling contracts, not implemented commands or reproducibility
qualification of the current compiler.

### Deliberate boundaries

No public access-view or narrowed-hook language, mutability-parametric accessors,
yield-based computed projections, self-referential owner-plus-view structures or
pinning, general inferred effect-row/authority-summary language, transport-only
callable protocol, exposure-specific retyping,
allocation-reusing origin reset, nested higher-rank polymorphism, general associated
type-level functions, user-defined indexing,
arbitrary nominal conversions, casts, foreign exception interoperation/stack unwinding, macros, or implicit
dynamic objects is part of this baseline. Prefix operators are -, not, ~, deref,
ref, mut and move; `not` binds below comparisons. There is no unary plus. Postfix ? uses the public carrier protocol;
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
