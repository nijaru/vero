# Next-core language contract

**Status: accepted redesign, 2026-10-12; not implemented or qualified in full.**
This document supersedes the mode-based core at `f4d4687`. It owns intended
semantics, including breaking changes; [language.md](language.md) describes the
current compiler instead. [Constitution](constitution.md) owns goals,
[roadmap](roadmap.md) delivery, and [conformance](conformance.md) evidence.
Examples below use the accepted language and are design examples until the
language reference explicitly declares their support. Acceptance of this design
is not a soundness proof or a stability milestone.

## Contents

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

## 1. Scope and source conventions

The practical CPU core covers owned values, explicit references, nominal and
structural data, generic functions/traits, associated types and origin-indexed
families, closures, concrete opaque returns, iteration, synchronous resources,
text/bytes, and defined numerics. The roadmap stages these facilities; none is
claimed delivered merely by appearing here. Foreign/raw source APIs, concurrency,
address-stable self-reference, and hardware execution are separate boundaries.

Source is UTF-8; identifiers are ASCII letters, digits, and underscores, not
starting with a digit. Braces delimit blocks; indentation is formatting. Keep
`#` line comments, but reserve every `#[...]` form for attributes. Unknown,
malformed, duplicate, or misplaced attributes diagnose. The initial nominal
attributes are `#[copy]` and `#[must_use]`, before `pub` when present. Aliases
cannot introduce them. There is no arbitrary attribute execution or macro system.

Newlines or semicolons separate statements. Outside parentheses and argument or
type-argument lists, a newline ends a completed expression. Do not infer
continuation from an operator on the next line. A final newline before `}`
preserves the tail value; a semicolon discards it subject to must-use checking.
Headers allow newlines until their required body/signature terminator. An alias
ends after its complete target and bounds. A newline may precede a required body
or its immediately associated `else`, not an intervening statement.

Calls, ordinary operands, captures, and written initializers evaluate once in
specified order. Binary `&&` and `||` short-circuit. Maximal-munch lexing does
not force meaningless spaces: `&&T` and prefix `&&place` parse as nested shared
references/borrows in those positions; infix `a && b` is logical-and. Group record
constructors in control-flow conditions/scrutinees when their braces would
otherwise open the control-flow body.

Named functions declare parameter and result types. Each body is a local
inference region: initializers, later uses, and declared interfaces can resolve
holes, but cannot retype a binding, invent a default element/error type, or repair
ownership. Defaults apply only to unconstrained numeric literals. Conflicting
constraints diagnose with their causes. Expected callable contracts may type an
anonymous function; they cannot recheck a named function or change captures.

`let` introduces an immutable binding; `var` a writable binding. Sequential
shadowing creates a new identity after evaluating the initializer using the old
scope. Shadowing does not replace or destroy the old owner. Names in a parameter
list or pattern are distinct except `_`. `return` without an operand returns Unit;
`()` is the Unit value. Local `const` and const parameters use the bounded
constant-expression rules in section 6, not arbitrary compile-time execution.

Relative imports use quoted paths with filename-stem aliases and optional
`as name`; `import std.io` selects a shipped module. Register and canonicalize the
source graph before checking bodies. Imports run no initialization, so import
cycles are allowed; recursive layouts and type normalization are checked
separately. No arbitrary build scripts run during checking. Public declarations,
fields, bounds, and variants obey nominal visibility. Public contracts cannot
name inaccessible types or private field paths. Exporting a record does not
export its fields. Construction and decomposition require field access.

## 2. Values, storage, and copyability

### Acquisition and binding permissions

An owning value position acquires its operand: copy when Copy is proved in the
current declaration context, otherwise transfer ownership. This one rule applies
to bindings, parameters, constructor fields, returns, block/break results,
consuming patterns, and explicit owning captures. No later use changes a transfer
into borrowing. A generic caller without Copy evidence keeps its transfer plan
under specialization, even if an eventual concrete type is Copy. One acquisition
rule applies to bindings, arguments, fields, and results, rather than making direct
and abstract calls use different read/transport contracts. Inspection pays explicit
borrow spelling; bounded receiver elaboration and borrowed descriptors by value
reduce routine ceremony without changing ownership.

| Parameter | Contract |
|---|---|
| `x: T` | Own T, in an immutable local binding |
| `var x: T` | Own T, in a writable local binding |
| `x: &T` | Own a Copy shared descriptor, not its referent |
| `x: &mut T` | Own an affine exclusive descriptor, not its referent |

`var` affects the callee's slot only and is not part of callable compatibility.
An immutable binding containing `&mut T` may modify T through that descriptor;
replacing the descriptor itself requires a writable slot. `let` is not deep
immutability. Unmarked T parameters do not read-borrow. The old `mut x: T`,
`move x: T`, and `move mut x: T` conventions are removed from the intended language.
There is no general expression `move` needed to select value acquisition;
`move` remains meaningful in explicit capture construction.

```vero
fn identity[T](value: T) -> T { value }
fn inspect(data: &Bytes) -> Unit { let _ = data.len() }
fn append(data: &mut Bytes, byte: U8) -> Unit { data.push(byte) }
fn normalize(var data: Bytes) -> Bytes { data }
```

### Copy and must-use

Scalars, shared references, shared slices/views, and function pointers are Copy.
Exclusive descriptors and owning containers are not. Tuples and arrays are Copy
when their elements are Copy. User nominal structs/enums are affine by default.
`#[copy]` publishes a conditional structural Copy promise: each stored field and
all variant payloads must be Copy, and the type cannot have custom Drop. A generic
marked type's Copy predicate follows its actual stored types, not every phantom
parameter. A marker with a known inherently non-Copy field or custom Drop
diagnoses rather than pretending to opt in. No user hook implements implicit Copy.

Copy may move many bytes; it does not imply cheapness, borrow-freedom, lifetime
independence, or cloning of pointed-to storage. A nominal permit needs controlled
construction as well as nonduplication. Standard Option/Result opt into
conditional Copy. Anonymous closure types use structural capture eligibility;
opaque returns expose Copy only through an explicit public Copy bound.

`#[must_use]` is independent of affinity and cleanup. Result is marked. The marker
propagates through owned aggregate fields/payloads and aliases, not references.
An unused marked expression diagnoses; explicit binding, propagation, return,
or discard acknowledges it. Affinity alone does not require an otherwise useless
binding. Must-use is not proof of successful finalization or exactly-once use.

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

`replace[T](target: &mut T, value: T) -> T` replaces initialized storage and returns
its old owner without destroying it. `swap[T](left: &mut T, right: &mut T) -> Unit`
exchanges nonoverlapping initialized places. They allocate/clone nothing and
preserve embedded obligations. A Drop wrapper may replace an optional field with
None before consuming the old resource; neither operation permits borrowed holes.

### Read preparation

There is no separate nonowning read convention. A value argument copies or moves;
a reference argument is an explicitly prepared descriptor. Physical by-address
passing of an owned value does not turn it into a shared source borrow. Read-heavy
APIs should use shared references or borrowed descriptors by value as appropriate.
An existing shared reference can be passed directly to a shared-reference parameter;
borrowing its binding instead adds a descriptor-storage layer. Ordinary inspectors
should not require that layer without a reason: Copy views travel by value, while
&mut &T expressly permits replacing a caller's reference, not modifying T. Keep
reference types compositional; no distinct Ref constructor or automatic flattening
is needed to erase this real storage distinction.

Ordinary arguments do not implicitly borrow, dereference through arbitrary shells,
or reborrow an existing exclusive descriptor. `f(parent)` transfers that descriptor;
`f(&mut *parent)` explicitly creates a child. Direct, generic, qualified, and
function-value calls use the same rule. Method/closure receiver adjustment is
bounded syntactic elaboration described in section 7, not general coercion.

### Call preparation and exclusive activation

The callable expression/receiver is evaluated first, then arguments left-to-right
in written order. Named arguments change positional mapping, not evaluation order.
An exclusive receiver adjustment, or an argument whose outer expression is directly
`&mut place` (ignoring parentheses), may prepare a reservation for this immediate
call. This applies equally to direct and indirect calls and to replace/swap.

A reservation is an internal prepared operand, not a first-class `&mut` value.
It freezes the resolved place/address and protects its initialization and identity.
It cannot be copied, inspected, stored, returned, passed to another call, or
captured before activation. Temporary shared reads are permitted; conflicting
writes, moves, replacement, destruction, active exclusives, and other overlapping
reservations are not. Existing shared loans may persist only if they end before
activation. Disjoint field reservations can coexist.

After every argument completes, activate all reservations together. Every retained
actual loan must be compatible; copying a descriptor does not erase its referent
loan. Only then are exclusive descriptors delivered and invocation performed.
Nested calls returning references, conditional reference expressions, casts, and
stored descriptor values are not deferred merely because an enclosing call will
consume them. A standalone `let p = &mut place` creates an active loan. These are
bounded elaboration rules, not a claim that broader safe reservation forms are
impossible.

On a control-flow edge abandoning calls, cancel those calls' reservations before
unwinding their crossed cleanup regions. Preserve reservations of calls that can
still continue, actual descriptor loans, acquired owners, and prepared results.
Run ordinary ordered cleanup, checking its real effects; do not invoke an abandoned
callee or roll back earlier effects. Normal nested-block cleanup during continuing
preparation must respect outstanding reservations. A trap retains the no-unwind
policy. Optimizer aliasing assumptions must not start at reservation formation.

Thus a List[Usize] supports `items.push(items.len())` and
`push_count(&mut items, items.len())`; retaining an overlapping element reference
as another argument rejects. This explicit direct-call eligibility extends beyond
Rust's source-`&mut` rule and needs Vero-specific qualification.

## 3. Borrow types, origins, and loans

`&'a T` is shared access; `&'a mut T` exclusive access. `Slice['a, T]` and
`SliceMut['a, T]` are contiguous borrowed descriptors with a Usize length.
References refer to initialized, aligned, valid storage under their permission
contract. An empty slice supplies no element, addressable element permission,
or proof that T is inhabited. Dropping a descriptor does not destroy its referent.

`&place` and `&mut place` create loans; `*reference` denotes a place. A shared
access path cannot exercise an embedded exclusive descriptor. Exclusive children
suspend conflicting parent access; shared children suspend writes/exclusive use.
Compatible parent access resumes when children cease to be live. Descriptor
relocation preserves lineage, rather than retargeting children or creating rights.
The whole owner cannot move while a loan into its storage remains live.

### Named access views

Named access views are an accepted direction to qualify, not a commitment to ship
a new mechanism regardless of cost. They let an interface borrow a defined part of
one nominal owner without exposing private field names. Retain them only if they
improve whole-task composition and reviewability over narrow references and
library-created split borrowed views. If those simpler alternatives provide
comparable results with less contract machinery, simplify or replace this mechanism
before stabilizing it.

Ordinary field references remain sufficient for many helpers; access views are not
a mandatory wrapper for every borrow. They are borrow-only access restrictions,
not owned partial values or general effect rows. Declaration and borrow spelling
remain to be selected against the authoring witnesses. These are semantic
constraints for qualification, not executable syntax.

The defining module maps each view to a finite set of stored record/tuple-field
subtrees. Paths cannot traverse a reference, collection element, variant selection,
or unknown representation. Overlapping groups are allowed. Public declarations
expose view identities and promised containment/disjointness relationships; the
compiler verifies those promises against the mappings: containment requires subtree
coverage, and disjointness requires nonoverlapping selected storage. Clients of
opaque views cannot infer extra independence from an unpublished mapping. The
defining module can still use its visible field paths. Views grant access, not
field visibility.

A shared or exclusive view descriptor has an ordinary origin and owns no part of
the referent. Shared descriptors are Copy; exclusive descriptors are affine.
Access is restricted to the selected subtrees. Shared access still cannot exercise
embedded exclusive descriptors. A view cannot recover whole Self, acquire/copy the
whole owner, replace it, or call a method requiring broader access. It may reborrow
an equal or provably contained view. Explicit borrow/reborrow formation and bounded
receiver adjustment can select a view from context; ordinary arguments still do
not implicitly borrow, and no operation silently widens a view.

Formation requires a definitely present backing owner, initialized selected subtrees,
and their published validity requirements, not usable contents of excluded fields.
An empty selection does not establish an absent owner's existence. Loaded descriptor
ancestors and inherited storage guards remain required; selection cannot make an
invalid pointer to the owner usable. The descriptor retains the backing storage
and every selected referent dependency; excluded fields do not acquire an implied
outlives requirement merely from the owner type appearing in the descriptor.
Selection does not retype the owner or relax invariant type arguments. Nominal
declaration bounds still apply. Per-view origin/type dependencies and compatibility
promises are checked interface properties, including
when derived from private fields. Changing them can break clients despite unchanged
method spelling. Neither an origin name nor an opaque view name proves disjointness.

Disjoint views separate selected storage, not arbitrary referents, callbacks, or
cleanup effects reachable through it. Those dependencies keep their ordinary loans
and guards. A loan prevents movement/replacement of its backing owner, not unrelated
access to an excluded sibling field. A function body is checked once with only its
declared access; returning or storing a view retains its real storage dependency.
Result suppliers and mutable-call invalidation are limited to the declared access,
including its reachable dependencies, never recovered from a particular body.

[Trait requirements](#traits-and-associated-families) carry the same contracts across
unknown Self. Mixed shared/exclusive field modes use separate view arguments or an
ordinary borrowed record; arbitrary view-set variables, public field-set expressions,
and automatic whole-Self recovery are not adopted.

The representation is one base pointer with compile-time selection information;
forming/passing a view must not allocate, clone, or add dynamic dispatch. Native
lowering must not exercise excluded fields or attach whole-owner access assumptions.
This is a representation requirement to qualify, not a measured zero-cost claim.
[Cleanup](#8-cleanup-and-fallible-completion) reuses these restrictions for hook access.

### Origin syntax and inference

`'a: 'b` means a outlives b; `T: 'a` means T's embedded borrowing is valid throughout
a. Origins are validity relationships, not owner identities or disjointness proofs.
`'static` needs actual static storage for an actual borrowed value; a type bound
alone cannot make a local slot static. Type/origin arguments retain all declared,
phantom, and alias-carried requirements even if they have no physical representation.

Input well-formedness supplies its implied bounds. Outputs must follow from those
bounds and declared assumptions; they do not add caller requirements inferred from
a body. Nominal definitions explicitly bind field origins. Locals may use `'_`.
Each elided input origin is distinct. Elide an output only when the expanded explicit
input types contain exactly one distinct candidate origin. The receiver has no
priority and hidden captures are not candidates. Multiple relationships need names.

```vero
fn prefix(data: ByteView, end: Usize) -> ByteView { data.slice(0, end) }
fn field(row: &Row) -> &Bytes { &row.payload }
fn find['data](index: &'data Index, key: ByteView) -> Option[ByteView['data]] { ... }
```

No borrowed local owner, owned parameter destroyed by the function, temporary
capture, or anonymous preparation slot may escape. A temporary can support
immediate expression-local use; retaining its view in a binding does not retain
the temporary. Independently valid copied descriptors and transferred owners may
escape. Lifetime inference considers all uses, not merely the first initializer.

### Modular call and destruction boundary

Ordinary invocation uses the selected checked interface and caller-local state.
It does not import stronger permissions, identity routes, or effect precision from
a particular private body. Declared type properties and explicitly specified trusted
primitives are interface facts; whole-program optimization is not source permission.

Owning inputs must supply the usable capabilities their types promise, including
possible use/destruction of embedded owners. Shared inputs supply only shared access;
exclusive inputs supply nonconflicting exclusive access. Type abstraction cannot
launder a suspended exclusive descriptor into a callable allowed to exercise it.
Local transport of a suspended descriptor may remain safe, but ordinary value
calls do not gain a private transport-only exception, including generic identity.
This is a chosen abstraction restriction, not a claim such transport is unsound.

Ordinary results promise jointly usable capabilities when returned, including
against continuing caller storage that the function could change. A function may
return a child while its stored parent is suspended; it cannot return the suspended
parent while leaving its child in caller storage. Check this promise on every exit,
not by granting callers a particular body's stronger permission matrix. Local
relocation and trusted initialized exchange retain their specified transport rules.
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
storage loan as well as embedded validity. `&'slot mut &'data mut T` can lend a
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
implicitly dereference. A custom Drop without an explicit access view uses its
whole typed value; a narrowed hook still includes all automatic field cleanup
under the [cleanup contract](#8-cleanup-and-fallible-completion).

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
formed endpoints are insufficient. A source `for['call] fn(&'call ByteView['short])
-> ByteView['call]` may rely on short:call; changing its input to a longer view
cannot admit calls lacking that premise. Bound and free origins stay distinct.

Associated-family projections are invariant in opaque arguments unless declared
equality normalizes them to a type with known variance. Do not specialize a public
family's variance from a favorable implementation. Nominal/opaque derived variance
is published checked interface information; changes must be visible to clients,
even when caused by private representation changes.

Ordinary clear retains a collection's type obligations. Whole replacement,
destruction, or proved end of use can release them. Allocation-preserving origin
reset and exposure-specific retyping through invariant components are not next-core
APIs; do not implement them as privileged clear behavior. Self-referential
owner-plus-view structures and pinning are also outside this core.

## 4. Nominal data and ordinary containers

Records have named fields; enums have empty, positional, or named payloads.
Tuples `(A, B)` are structural products; `(value,)` is a singleton tuple and
`()` Unit. Tuple fields use numeric projections. Variant constructors and record
constructors acquire their inputs using ordinary value rules. Named initializers
evaluate in written order; records/tuple payloads destroy fields in declaration/
position order. A record-valued variant remains useful without requiring a wrapper
for every multi-value result.

Aliases are transparent and preserve bounds, privacy, Copy and cleanup. Recursive
alias expansion rejects; recursive data uses nominal identity. Recursive references,
Lists, and Boxes are allowed with finite inline layout and valid recursive borrow
schemas. Unbounded inline layout is invalid. Type normalization and native instance
finiteness are separate obligations in section 6.

`Array[T, N]` owns N inline initialized elements; N is a Usize const parameter.
Array literals `[a, b, c]` evaluate left-to-right. `[value; N]` evaluates value once
and requires Copy for repetition; non-Copy initialization uses an explicit factory
operation whose partial initialization is cleaned on failure. Zero-length arrays
create no elements. Array moves, borrowing, indexing, and cleanup use the same rules
as other owned data; no heap allocation is implied by the type.

`List[T]` owns contiguous initialized elements; `Box[T]` owns one indirect value.
Their descriptors do not imply per-element boxing. Bytes is `List[U8]`, ByteView
is `Slice[U8]` with its origin, and ByteViewMut is the corresponding SliceMut.
Their actual implementation migration must remove dedicated type-policy exceptions.
Empty lists allocate nothing. Layout, length, capacity, and allocation arithmetic
are checked before addresses are formed. Zero-sized elements retain logical count
and destruction obligations, bounded by Usize rather than payload allocation.

Allocator selection is owner policy: matching allocation/deallocation and any
retained allocator lifetime travel with the owner. Hosted construction uses a
default allocator without plumbing it through unrelated signatures. A generic
allocator/storage parameter with a default is the chosen extension direction;
its concrete trait/ABI is not stabilized before a custom-allocator workload.
Prefer inline owner metadata rather than an additional heap allocation for a
container descriptor; qualify this during runtime migration, not by claiming
current opaque handles already provide that cost model.

| Operation | Intended contract |
|---|---|
| `len()` | O(1), Usize |
| `at(index)` | Copy T under T:Copy; trap on bounds |
| `get(index)` / `get_mut(index)` | Option[&T] / Option[&mut T], tied to receiver |
| `view()` / `view_mut()` | Shared/exclusive slice of initialized storage |
| `slice(start,end)` / `try_slice(start,end)` | End-exclusive borrowed view; trap/typed failure |
| `set(index,value)` | Bounds-checked initialized replacement; destroy old value |
| `push(value)` | Transfer one item, possibly allocate; fatal allocation convenience |
| `try_reserve(additional)` | Typed refusal/overflow; preserve owner, contents, capacity on failure |
| `try_push(value)` | Result[Unit,PushError[T]], returning actual uninserted value on failure |
| `remove(index)` / `swap_remove(index)` | Explicit owned extraction while maintaining initialized storage; preserve/order-relax as named |
| `clear()` | Destroy elements under existing type/origin obligations; do not retype storage |

Index syntax `container[index]` denotes a checked element place. Acquiring Copy
T copies; use `&container[index]` or `&mut container[index]` for borrowing. It
cannot implicitly move an affine element out, clone it, or create a hole. Index
and receiver evaluate once. Initially indexing is for array/list/slice storage;
no user-defined indexing protocol is silently introduced with different lifetimes.
All such operations retain checked bounds and real loans.

Element loans prevent conflicting replacement, movement, growth, or destruction.
Different dynamic indexes alone do not prove independence. Checked split_at_mut
and disjoint-access operations establish actual disjoint child regions, including
empty sides, without deriving rights from origin names.

PushError[T] is an ordinary public-field record `{ item: T, error: AllocationError }`
without its own Drop. On success the prepared item belongs to exactly one list
element; on failure to exactly one error payload. Error packaging neither allocates
nor destroys T. All required payload/metadata allocation precedes publication;
reservation covers promised subsequent insertions, including zero-sized metadata.
Refusal leaves capacity/contents unchanged. Argument effects and later user Drop
are outside the operation's no-destruction promise. OS termination is not recoverable
allocator refusal. Error recovery cannot require Copy or static T.

## 5. Matching, destructuring, and control flow

Match follows ordinary acquisition and references rather than separate read/move/mut
modes:

| Form | Meaning |
|---|---|
| `match value` | Acquire value: Copy or ownership transfer |
| `match &value` | Shared inspection, borrowed payload bindings |
| `match &mut value` | Exclusive inspection, exclusive payload bindings |

A reference scrutinee selects borrowing before automatic nominal dereference.
Borrowed payload bindings remain references even for scalar Copy fields. Copying
out is an ordinary value operation. A stored descriptor payload lends its slot;
copying that slot's shared contents retains the embedded referent instead. Reference
matching never upgrades shared exposure to exclusive access or extends a temporary.
The old `match move` and `match mut` forms are not retained as aliases.

Patterns include bindings, `_`, nominal constructors, records, tuples, and nested
patterns. Whole owning decomposition requires visibility and hook-free parents;
binding a whole Drop-bearing leaf or discarding the whole value is allowed. Named
leaves become locals in written pattern order; owning decomposition does not retain
the source aggregate for repair as selective field transfer does. `var` in a let
pattern makes its introduced named bindings writable.

Wildcard/remainder components are deliberately discarded, not secret scope-long
bindings. Residual initialized components are destroyed at completion of the
selected pattern, in their ordinary aggregate cleanup order, before the arm body
or following statement. `let _ = expression` explicitly discards at that full
expression. A named `_guard` retains a resource to lexical cleanup; `drop(value)`
explicitly consumes a value through the ordinary owning contract. A borrowed
wildcard never destroys a referent. Discarded-component cleanup must be compatible
with named extracted results. This changes current anonymous-binding timing and
requires deliberate caller/test migration.

Arms are braced, exhaustive, and do not fall through. A final wildcard or whole
binding covers remaining cases; duplicates and later arms diagnose. Exhaustive
named arms retain diagnostics when a variant is added. Impossible arms still
undergo source checking but contribute no continuing type/state. Pattern guards
are not part of this first contract; do not invent move/rollback semantics for them.

`if` and `match` are expressions. Continuing branch types agree. `while` has a Bool
condition and Unit-valued body; `loop` has a Unit-valued continuing body and a result
from agreeing `break value` expressions, or Never with no structural break. While
breaks have no value. Apostrophe labels select enclosing loop targets. `if let` and
`while let` are single-pattern match/control elaborations: scrutinee acquisition,
failed-pattern cleanup, and successful binding scopes follow the same rules.

`for pattern in expression` uses IntoIterator, then Iterator.next through an
exclusive borrow of the iterator. Evaluate/acquire the iterable once; scope each
item/binding to its iteration; drop the iterator on all ordinary exits. `&items`
and `&mut items` select borrowed iteration through normal implementations. A
Lender tied to each invocation is a different interface: use next with while-let
or a scoped callback, not overloaded for-protocol guessing. Its rejected item and
cleanup must end before reborrowing in the next iteration.

Track loans and initialization on control-flow edges, joining only continuing
paths. Loop fixed points include entry and every backedge. Returning/diverging
operands preserve completed effects but do not perform the unfinished operation.
Constant-condition branches still type-check. Reachability is structural, not
prediction of runtime termination or favorable specialization.

Never is uninhabited. Records need inhabited fields; enums an inhabited variant;
references/Box need inhabited referents; empty lists/slices/arrays can be inhabited
without elements. Use least fixed points over recursive nominal declarations.
Unknown parameters are possibly inhabited unless declared facts prove otherwise.
No dummy value represents divergence, and substitution cannot rescue an invalid
match or body.

## 6. Generics, methods, and requirements

Check every source declaration once under symbolic parameters and declared bounds,
including unused declarations. Local acquisition, reference creation, captures,
matching, and numeric selection are frozen checked operations. Substitution does
not recheck source, infer stronger bounds, or repair an invalid body. Unknown owned
T can be destroyed and transferred; it grants no arithmetic, Copy, equality, or
member operations without the corresponding requirements.

### Declaration-scoped applications

Bracket arguments belong to their written declaration: `Type['data].method[T](...)`
keeps type/implementation binders separate from method binders. Elided input origins
are inferred, not invisible explicit slots. Explicit vectors follow exposed binder
order; `_` and `'_` request type/const and origin inference respectively. Trailing
declared defaults may be omitted; they do not inspect later uses to change policy.
Kinds, all bounds, and otherwise unused arguments must resolve and validate.

Postfix brackets on a resolved generic declaration apply its binders; brackets on
an ordinary value index that value. Value shadowing selects the value interpretation.
Do not retry a failed generic application as indexing, or infer an overloaded
interpretation from argument types. A nongeneric function value has no source
binders to specialize. The parser may retain a neutral bracket node until head
resolution; the checked operation is unambiguous before access checking.

Generic binders may be types, origins, or explicit `const N: Usize` values. The
first const-expression subset is literals, const parameters/named constants,
parentheses, and checked integer/Boolean operators. No calls, loops, package code,
reflection, allocation, or effects execute to check an array type. Closed arithmetic
normalizes; symbolic equality uses canonical expressions and declared equality,
not an assumption that an arbitrary solver will establish it. Unsupported symbolic
proofs diagnose distinctly. Const parameters and physical type arguments are not
subtyped by origin variance.

### Traits and associated families

Traits have complete signatures and declared bounds. Implementations are coherent:
require ownership of the trait or nominal implementing type and reject overlap;
no specialization or import-order/type-directed overload search. Until a package
boundary exists, ownership is the defining module, including transparent aliases.
Inherent members remain in the type's defining module. A public trait's requirements
cannot depend on private field names. Declared supertrait requirements are ordinary
bound implications; cycles that cannot be grounded diagnose. Default method bodies
are checked once under the trait's assumptions, not by examining later implementations.

Traits may declare finite named access-view members and containment/disjointness
requirements. Implementations map them to checked views of their nominal Self and
must satisfy every promised relationship and validity contract. Qualified member
identity resolves same-named views from different traits; this is not arbitrary
associated set computation. Generic bodies use only declared relationships and
per-view validity requirements, not full Self validity or an implementation's field
layout. A callback requiring whole Self cannot be substituted for one promised only
a view. No specialization may recover broader access.

Each trait implementation selects its ordinary associated types. Associated families
may bind origins with an explicit admissible domain. Type-parameterized associated
families and unrestricted higher-kinded types are outside the initial family subset.

```vero
trait Iterator {
    type Item
    fn next(self: &mut Self) -> Option[Self.Item]
}
trait Lender {
    type Item['a] where Self: 'a
    fn next['a](self: &'a mut Self) -> Option[Self.Item['a]]
}
```

`T.Item` is permitted when declared bounds select exactly one member. Otherwise use
`<T as Trait[Args]>.Item['a]`; angle brackets here select an implementation path,
not an alternative generic-application notation. Fully qualified methods retain
`Trait[Args].method(receiver, ...)`. Implementation names/binders match after
substitution and renaming; an implementation cannot demand stronger inputs or
weaken outputs. Extra local binding writability is irrelevant to callers.

A family projection is well formed only in its declared domain. Higher-ranked
requirements quantify over every fresh origin satisfying that domain, not over
an unconditional `'static` invocation. For example, Item['a] with Self:'a does not
force a borrowed lender to be static. Implementations cannot narrow the admitted
domain. Caller uses prove actual family bounds; input well-formedness supplies
only the declared implications. Preserve fresh and captured origins separately.
Projection equality/normalization must terminate or report a type-normalization
limit, never invoke user code or accept by assuming a recursive goal proves itself.

An ordinary Iterator's Item is independent of the current self borrow; it may
contain references into independently retained storage. Lender.Item['a] may borrow
its reusable storage for this invocation. Ordinary mutable iterators establish
nonoverlapping retained items through owned remainder state and checked splitting.
Filtering lenders require location-sensitive loans: a rejected candidate and its
destruction end before the next call, while an accepted return preserves its loan.
This is part of delivery, not optional precision after declaring lending supported.
A generic nonconsuming predicate may accept &Item; Item = &T then legitimately gives
&&T. Do not silently specialize that contract to pass &T, or require Copy merely
to remove nesting. Ordinary borrowed-item APIs may instead expose a narrow referent
inspector or an explicit adapter. Qualify both ownership kinds and callback/helper
composition before freezing such APIs, rather than making incidental nesting the
only user-facing path.

### Specialization, operators, and interface identity

Type validity and native instance finiteness are separate. A finite source generic
body is checked independently; it does not require materializing every hypothetical
specialization of an unused declaration. A selected executable root needs a finite
closed instance/layout graph. Finite permutations or resetting to a concrete type
are allowed; proved unbounded growth rejects that native instantiation. A resource
budget is an implementation-limit diagnostic, not a memory-safety rule. No runtime
termination proof is required. Invalid source is not rescued by a constant branch,
Copy/Never specialization, or an uncalled implementation.

Fixed operator traits provide explicit generic arithmetic/equality, not arbitrary
new operators, implicit conversions, or argument-sensitive overload search. Arithmetic
value operators use their trait's owning operands; reference implementations can
avoid consuming large owners. Equality/order use shared operand access and do not
imply deep structural comparison or mathematical laws the compiler may assume.
Primitive numeric rules in section 9 remain fixed. Logical short-circuit operators,
assignment, and reference creation are not user-overloadable.

The fixed binary value traits are Add, Sub, Mul, Div, Rem, BitAnd, BitOr, BitXor,
Shl, and Shr, with a declared right-operand type and associated Output. Their
method takes owned Self and the right operand. Neg and BitNot take owned Self
and have Output. Equal[Rhs] compares shared operands and returns Bool; != is one
equality call followed by logical negation. PartialOrder[Rhs] compares shared
operands and returns Option[Ordering], whose Copy variants are Less, Equal, Greater;
None yields false for each ordered comparison, including primitive NaN cases.
Unary logical ! and binary &&/|| remain Bool operations. Trait selection uses the
fixed operator identity and already constrained operand types, not conversion or
candidate-name guessing. A generic arithmetic API declares its needed associated
Output equality rather than assuming every Add returns Self. No implicit derive
of structural equality/order, unchecked algebraic laws, or allocation-freedom follows
from implementing one of these ordinary methods.

Checked interface identity includes types, origin/domain bounds, associated members,
public conditional Copy/variance, named access-view identities and dependency/
compatibility contracts, cleanup access, must-use, callable contracts, and any
promised layout/effect properties. Changes to private fields may change a published
derived type property; tools must expose that change. Body-only optimization facts cannot
silently strengthen an ordinary callable interface.

## 7. Callables and closure environments

### Receiver adjustment and function values

A named method declares its self parameter: owned `Self`, `&Self`, `&mut Self`,
or a shared/exclusive named access view of Self.
Dot invocation acquires an owning receiver, creates/copies an appropriate shared
receiver descriptor, or explicitly elaborates an exclusive reborrow. It does not
invent a writable descriptor slot or take an affine value out of borrowed storage.
The adjustment is fixed before access checking and follows ordinary reservations.
Field/method lookup may follow reference shells; ordinary arguments do not acquire
that implicit-conversion privilege. A qualified call such as
`Type.method(&mut value, ...)` supplies the receiver as an ordinary explicit
argument; it does not silently apply dot-receiver borrowing. This keeps qualified
methods, free functions, and function values on the same argument rule.

A function value has the complete value/reference parameter and result contract.
Function types may omit parameter names for positional-only use; a written public
label is necessary for named invocation through that interface. Target-local
parameter names do not change a function value's published labels.
A function pointer has no environment and is Copy; capturing closures do not
implicitly become pointers. Direct and indirect calls with the same caller interface
have the same argument acquisition/reservation rules, independent of target-body
knowledge. Taking a bound method requires an explicit closure; no hidden environment
allocation or receiver lifetime extension is introduced.

### Prepared-input boundary and native representation

All invocation inputs are owned values or checked reference descriptors after any
receiver/direct-borrow preparation. Target compatibility follows the interface,
including higher-ranked domain and result guarantees. No alternate Copy-sensitive
read ABI is part of language semantics. Owned values may pass in registers or
indirectly; borrowed descriptors retain their meaning. Checked ABI adaptations are
allowed only when observationally equivalent, without source rechecking, hidden
allocation, or altered destruction. This is an internal ABI, not public C/Vero ABI.

### Contextual closures and captures

A closure is a concrete anonymous environment plus an ordinary call contract.
An omitted capture list infers read captures: Copy when proved at the closure
declaration, shared borrowing otherwise, in first lexical-use order. A borrowed
capture exposes a read-only place, not ownership of its referent. Inference never
moves or exclusively captures because the body needs mutation, consumption, or escape.

An explicit list is exhaustive and constructed left-to-right. `[x]` requests the
same read capture; `[move x]` owns x; `[move var x]` owns writable x;
`[&mut x]` captures exclusive access to x. Capturing cannot exceed the source
binding's permissions. Captures from an owned function parameter may escape only
when actually owned/copied or externally borrowed, not by borrowing its dead slot.

Callable shorthand describes receiver access, not another argument-mode system:
`fn(args)->R` uses a shared environment, `mut fn(args)->R` an exclusive environment,
and `move fn(args)->R` an owned environment. These elaborate to ordinary Self,
&Self, or &mut Self receiver contracts. Infer the least invocation requirement
consistent with fixed captures unless explicitly constrained; never upgrade captures.
A consuming invocation cannot run repeatedly on one affine owner. A Copy environment
may be copied for owning invocation, so consume-callability is not a linear-use promise.

A lending callable writes an explicit reference receiver, with the same origins
as a named method. Callers still write `callback(args)`. Borrow the actual environment,
not a Copy snapshot; keep its loan live in a result that depends on it. A consuming
receiver cannot lend storage it destroys but may return external descriptors or
owned captures. Receiver access cannot override an immutable owned capture's binding
permission or a shared capture's readonly exposure. Expected contracts may supply
receiver and parameter/result types without inventing an unwritten self binding.

Higher-ranked contracts use `for['a] fn(...) -> ...`, with input-implied and explicit
bounds defining admissible invocations. Fixed captured origins are not fresh binders.
Do not promote a fixed-origin function instance to a universal callback. Deeper
higher-rank nesting beyond this first-order callable/family use is outside the initial
subset, not silently approximated.

### Concrete opaque returns

General return-position `impl Trait` hides one concrete type chosen by the callee,
not only a callable. Callable spellings are bounds using the same mechanism.
Opaque leaves may occur inside ordinary return constructors, including Result.
Each syntactic position has one hidden identity per declaration/instantiation;
all producing paths agree. An absent Err/Never position contributes no alternate
type. Different closure literals are not one type just because their methods match.
Use an explicit enum or explicit erasure for runtime alternatives.

`impl['saved, T] Trait` lists permitted dependencies, naming existing origins/type
parameters rather than binding new ones. Origin entries permit retained borrowing;
type entries permit retained owned families. An explicit &'a T capture needs its
'a dependency and T:'a validity, not a redundant owned-T permission. Const parameters
used in the hidden representation must likewise be listed. A closed form permits
no nonstatic captured origins or unlisted parameter families. The public method
signatures do not silently authorize capturing every in-scope parameter.

Dependencies are permissions, not proof of actual presence, outlives, independent
exclusive access, harmless cleanup, or allocation. A generic captured guard may
write through caller-reachable slots on drop. Actual construction and eventual
cleanup retain those obligations. Prove validity of every permitted retained
family for a use; a capture-list entry is not itself Hidden:'a.

Publish ordinary bounds, associated-type equalities needed by users, domains,
conditional properties expressly exposed, and checked origin variance. Do not
expose private Copy automatically. Infer variance from stored representation and
public contracts, treating a distinguished self receiver as the environment,
not an unrelated negative input that makes all lenders invariant. Hidden fields
remain inaccessible. Opaque field/alias types and trait-requirement opaque returns
are outside the first return-position subset.

Explicit dynamic erasure is a later library/interface boundary, not forbidden in
principle. Borrowed erasure need not allocate; owned erased storage and dispatch
are separate explicit choices. Dyn compatibility, object lifetime, associated-family
exposure, and dispatch ABI must be specified before that feature is implemented.

## 8. Cleanup and fallible completion

Normal exits destroy initialized owners exactly once, excluding transferred values.
Locals drop in reverse declaration order; owned parameters follow locals in reverse
parameter order; record/tuple fields and active variant payload fields in declaration
order; list/array elements in ascending index order; captures in construction order.
Unbound temporaries drop in reverse completion order at their full expression.
Explicit wildcard disposal follows section 5, rather than creating unnamed long-lived
locals. Shadowing does not accelerate old-owner cleanup.

Prepared operands are retained until transferred, invocation/result preparation
finishes, or their call is abandoned. Interleaved lexical/expression regions unwind
innermost first. Return/break acquisition occurs before remaining cleanup; cleanup
cannot invalidate a held result. Partial records clean up only present descendants;
conditional presence uses conditional destruction flags. Trap, allocator termination,
host panic, and process termination do not unwind or promise cleanup. Hosted defined
traps report best-effort source locations and status 70; that status is not a language
requirement on future embedding/freestanding hosts.

Drop is a reserved checked trait, with one defining implementation covering every
nominal instantiation under exactly its bounds. The default hook contract is
`fn drop(self: &mut Self) -> Unit`. An implementation may instead explicitly restrict
its receiver to one named exclusive access view of Self. Its body, including indirect
calls and callbacks, is checked against that view; harmlessness is not inferred
from the body or asserted by an unchecked annotation. No specialization or stronger
Copy requirement is allowed.

The hook runs before field cleanup and cannot consume self, leave uninitialized
fields, or return an error. It may replace initialized fields within its access.
Narrowing does not relax the custom-Drop ancestor restriction on owned field
extraction. Cleanup receives temporary writable permission even for an immutable
owner; this does not authorize ordinary mutation through shared access. Hooks are
not directly callable. Ordinary `drop[T](value:T)` consumes a value, distinct from
exposing the hook; on Copy inputs it drops the acquired copy, not the original.

Effective cleanup access is the declared hook access followed by recursive cleanup
of every initialized field, using post-hook contents and the ordinary field order.
A whole-value hook may use all typed capabilities, including callbacks and trait
methods. A narrowed hook does not retain an excluded plain descriptor's referent
merely to destroy that descriptor. An excluded guard, closure, collection element,
or unknown T still contributes its actual or conservatively permitted cleanup uses.
Narrowing cannot erase those obligations or waive an initialized field's destruction.

Unknown owned T retains the conservative cleanup contract of its declared bounds;
a particular instantiation's narrower hook cannot weaken the generic body's
obligations. Writable refinements invalidate as for ordinary calls. Generated field
cleanup does not dereference plain descriptors. Borrowed validity lasts through
actual cleanup uses, not merely the final explicit
read. An unavailable/suspended required capability cannot be made usable by running
Drop or erasing T. A narrower cleanup contract does not relax ordinary owning-input
readiness: passing the whole owner remains a different operation.

Flush, finish, close, and commit are explicit fallible operations. Their failure
contracts identify any live returned state; ownership alone does not prove retryability.
A close error can accompany release. Never blindly retry a possibly released handle.
Consumption, returning, dropping, or cancellation does not prove external completion
or successful release. A trap during cleanup retains the termination contract.

## 9. Numbers and bit operations

Provide I8/I16/I32/I64, U8/U16/U32/U64, target-sized Isize/Usize, F32/F64, and Bool.
Size types are distinct primitives even on 64-bit targets. They describe addressable
sizes/capacities/indexes and signed differences; wire values, file positions, and
portable counters use declared fixed widths. No implicit numeric conversions or
mixed-type primitive arithmetic. Usize layout/limits follow the selected target;
fixed widths do not. Unconstrained integer/float literals default to I64/F64 only
after local constraints resolve. Contextually typed constants may select a floating
format without first clipping to a machine integer.

Integer literals are mathematical values with decimal, 0x, or 0b spelling and
separators only between digits. Negation of a literal, including parentheses,
participates before range checking; negating a bound signed minimum traps.
Unsigned unary minus diagnoses, including negative zero. Postfix binds more tightly
than prefix: `-1.wrapping_add(2)` negates the method result; `(-1).wrapping_add(2)`
uses a negative receiver. No numerical suffix or Boolean-as-integer conversion.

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
`try_add/sub/mul/div/rem/neg/shl/shr` return NumericError instead of their specified
arithmetic traps. NumericError distinguishes Overflow, ZeroDivisor, OutOfRange,
InvalidShift, and Inexact. Unsigned try_neg succeeds only for zero.

Integer destinations offer from (trapping representability), try_from (typed range
failure), wrapping_from, and saturating_from. Integer from/wrapping/saturating are
integer-source operations; floats use the explicit conversions below. Destination
selection does not silently select the source's width/format.

Floating literals require digits around a decimal point or a decimal exponent.
Round directly to selected binary32/binary64, nearest ties-to-even. Finite literals
rounding to infinity diagnose; underflow to signed zero is valid. IEEE arithmetic
preserves gradual underflow, signed zero, infinity and NaN without traps for those
values. NaN is unequal to every value; ordered comparisons with it are false. NaN
payloads are not portable. No implicit fusion, reassociation, or fast-math flags;
mul_add explicitly requests fusion. Float remainder/bitwise operators are absent.

| Conversion | Contract |
|---|---|
| F32/F64.round_from(integer or float) | Nearest-even rounding, including finite overflow to infinity |
| F32/F64.try_from(integer or float) | Exactness; OutOfRange on finite float overflow, Inexact on lost precision/NaN |
| Integer.from_trunc / try_from_trunc(float) | Truncate first, then check finite/range; trap/OutOfRange |
| Integer.try_from(float) | Check original range, then exactness; Inexact only for an in-range fraction |

Exact floating destinations preserve signed zero and same-signed infinity; NaN
is not exact. Exact integer destinations accept either floating zero as zero;
nonfinite input is OutOfRange. For example U8.try_from(-0.5) is OutOfRange while
try_from_trunc(-0.5) succeeds with zero. U8.try_from(255.5) is OutOfRange, not Inexact.
Targets unable to preserve these contracts diagnose rather than relax them.

Precedence, high to low: postfix calls/fields/index/?, prefix, */%, +-, shifts,
bitwise &, ^, |, comparisons, &&, ||, pipe. Comparisons do not chain. Formatting
parenthesizes bitwise/comparison mixtures. Assignment is a statement with RHS-first
preparation as in section 2; no result-location optimization may change observable
reads into incremental writes to the destination.

## 10. Bytes and validated text

Bytes and ByteView contain arbitrary bytes; Text owns valid UTF-8 behind private
fields and TextView borrows valid UTF-8. Literal `"é"` is static TextView and
`b"é"` static ByteView of its UTF-8 bytes, neither allocating. Escapes are newline,
carriage return, tab, NUL, backslash, quote, and two-digit hexadecimal. Byte literals
permit invalid UTF-8; decoded text literals do not. No normalization or lossy repair.

Lengths and offsets use Usize and count bytes. `.count_scalars()` scans explicitly;
grapheme segmentation/normalization are separate library work. `.as_bytes()` creates
a constant-time shared descriptor without validation or copying. Validated text
never exposes raw mutable bytes through a safe API.

TextView.validate(view) scans once without allocation, preserving the input origin
on success. Utf8Error reports the first invalid sequence's starting byte offset,
including truncated tails; reject overlong encodings, surrogates, and values beyond
U+10FFFF. Text.from_bytes(bytes) transfers the owner after validation or returns
InvalidText owning the rejected bytes and error. No copy is required on either branch.
Text.into_bytes() transfers storage. Explicit copies may allocate. Appending validated
text preserves UTF-8 without rescanning existing contents.

Slicing checks start <= end <= length first. Text also checks start then end UTF-8
boundaries, even for an empty slice; the end-of-view position is a boundary. `.slice`
traps; `.try_slice` returns typed Bounds/Boundary failure. Successful views retain
real input loans and allocate nothing. Bounds errors do not retain input. A borrowed
append source may not conflict with mutable destination storage merely because
its descriptor is Copy; use an explicit independent copy when overlap is intended.

## 11. Errors, hosted entry, and I/O

Result[T,E] and Option[T] are ordinary library enums with resolved identities.
Explicit Ok/Err construction is required. `?` acquires Result, extracts success,
or returns exactly the enclosing error type. It cannot extract an affine owner
from a shared Result. map_err and consuming matches provide explicit conversion;
no implicit From conversion, success lifting, inferred error union, universal
boxed error, or unwinding exception policy is introduced.

Constructor function values use declaration-owned generic binders and ordinary
owning inputs. Record positions follow declaration order; named arguments map
without changing evaluation order. A consuming map_err owns its Result and callable,
invokes the callback once only on Err, forwards Ok unchanged, and destroys unused
captures on the other path. These effects and result loans remain ordinary code.

Hosted main has no parameters and returns Unit, I64, Result[Unit,E], or Result[I64,E].
E is any closed sized value with actually static embedded borrowing, including a
top-level static reference/view. Unit succeeds with status zero; I64 statuses must
be 0..255 or trap. Err selects status one, reports a static qualified type/outer
variant label best-effort without allocating or invoking user formatting, then
destroys the error. Reporting failure does not replace status; a destructor trap
still terminates as specified. Rich reporting is explicit application code.

Libraries own arguments, files, errors, writers, and completion policy. Retain
exact-byte and decimal-plus-LF flushed printing conveniences. Add size printing
alongside fixed-width printing as the Usize migration requires; no silent narrowing.
Argument indexes and in-memory read limits use Usize. Fixed-width file positions
use explicit conversion at memory boundaries. Bounded reads detect excess instead
of silently truncating; the cap limits accepted bytes, not necessarily peak allocation.
Unix paths/arguments preserve bytes. Errors identify actionable operation/category/
code without allocating a message or retaining undeclared input storage.

### Buffered writers and explicit completion

Success of a flushed print is not atomicity: failure may follow partial bytes or
all bytes plus a failed flush. Legacy print errors with no progress count do not
permit safe full-input retry. General writers provide:

| Operation | Contract |
|---|---|
| write(input) | Result[Usize,WriteError], possibly a prefix accepted |
| write_all(input) | Result[Unit,WriteError], cumulative accepted count on error |
| flush() | Drain pending data downstream and successfully flush it; retain unaccepted/pending state on failure |
| finish() | Consume and perform specified fallible completion/release |
| sync/durability operation | Separate explicit durability guarantee |

WriteError owns a cause and accepted count bounded by this input length. Acceptance
includes owned buffering, not merely OS submission. Nonempty zero-progress writes
return NoProgress; empty writes succeed with zero. Buffered construction is fallible
and returns a live underlying writer on allocation refusal. Retained bytes are copied
into owned storage, never a silently retained caller view.

Each layer discards only bytes accepted by the next layer. If an inner writer accepts
six of eight bytes and then fails, the outer retains two; the inner owns its pending
accepted bytes. After write failure, retry only the unaccepted input suffix while the
writer remains live. Repeated flush drains retained state and retries downstream
flush even when the outer buffer is empty; it does not resubmit caller input.

Standard buffer Drop never initiates flush: discard pending bytes and destroy the
underlying writer under its declared cleanup policy. Standard handles attempt release
best-effort; user-defined Drop effects are not suppressed. Consuming finish failure
leaves no usable resource unless its error explicitly guarantees a live returned state.
Target close/interruption semantics govern native retry; an error does not prove the
handle stayed open. Flush is not filesystem durability.

Scoped helpers are ordinary library code. On callback success, return its value only
after explicit completion succeeds. On callback failure, do not initiate flush/commit;
discard pending bytes and perform specified cleanup, without rolling back emitted data.
On completion failure after success U, destroy U normally unless the error returns it.
Preserve the first failed requested stage and progress, plus a separately observed
explicit release error, without allocating error packaging. Best-effort Drop is not
an error collector. Borrowed results must survive both owned-storage cleanup and any
external effects of completion; pointing outside the resource is not sufficient.

### Named arguments and pipes

Allow a positional prefix followed by unique named arguments, written `name: expr`.
The selected interface must publish those labels; missing/duplicate/unknown labels
diagnose. Evaluate expressions in written order, then deliver in parameter positions.
Labels do not participate in overload selection. A function-value interface may
publish its own labels; internal target parameter names do not reorder delivery.
Public label changes affect callers that use them.

`x |> f(a, b)` inserts x as the first ordinary argument of the RHS call. Evaluate
x once before the callable expression and remaining arguments; a pipe is a specified
sequence, not a textual let that extends lifetimes. Chains associate left. The RHS
must be call-shaped, optionally followed by ? applied to the resulting call. There
is no placeholder, implicit method receiver, error adapter, parallelism, or allocation.
Parenthesize multiline chains under the ordinary newline rule. Intermediate owning
and borrowed results obey ordinary full-expression and acquisition rules.

## 12. Checked representation and validation

One checked semantic authority retains declaration identities, symbolic types and
bounds, public type properties, explicit acquisitions/borrows, reserved versus active
call operands, place and initialization state, actual loans, origin/domain proofs,
control edges, captures, cleanup operations, and resolved numeric/library operations.
The same checked access contract drives call dependencies, retained cleanup loans,
implicit hook checking, and lowering. These consumers must not independently infer
different permissions from a callee's body or treat a view as a whole-owner borrow.
Lowering may introduce further IRs, not a second semantic interpretation. Origins
erase after checking; runtime pointer bits do not prove permission. Optimization,
debug-information, and cache settings must not change source acceptance, arithmetic
failure policy, evaluation order, ownership, or specified cleanup. A faster development
build uses the same checked meaning, not a weaker safety mode or another evaluator.

Source models, native representations, and operational aliasing rules are different
layers. Preserve a narrow trusted boundary for allocation, raw storage, and foreign
operations. Ordinary shared access does not promise global purity or exclude future
interior-mutable cells. A cell's shared-mutation permission cannot erase exclusive
uniqueness or synchronization obligations. Do not assume a source &mut automatically
justifies every LLVM noalias annotation, especially during reservation or through
foreign calls. Pinned/raw/MMIO/foreign semantics must be reviewed before their use.

### Combined design reviews before dependent implementation

The value/reference model, modular call/destruction boundary, positive nominal Copy,
value/reference matching, bounded field transfer, direct-call reservations, associated
families, general return opacity, Usize sizes, and ordinary library composition
are accepted decisions. Algorithm selection and their qualification are remaining
work, not unresolved votes between old and new semantics. Named access views and
narrow hooks follow the qualification gate above, not an unconditional commitment
to ship that mechanism. A concrete counterexample can reopen a contract; change
this owner explicitly before implementing another meaning.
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

### Deliberate boundaries

No general inferred effect-row/authority-summary language, transport-only callable
protocol, exposure-specific retyping, allocation-reusing origin reset, nested higher-
rank polymorphism, general associated type-level functions, pattern guards, or
implicit dynamic objects is part of this initial core. These decisions bound the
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
