# Next-core language contract

Status: accepted contract for the next CPU core, not a description of current
implementation or a stability milestone. [language.md](language.md) remains the authority for
programs accepted by the current compiler. [constitution.md](constitution.md)
owns purpose and design constraints; this document owns the concrete rules
below. Changes to these rules are explicit design changes. Native qualification
does not establish language soundness. Section 12 distinguishes accepted combined
contracts from remaining investigations; settle a new relationship before dependent
implementation. Scoped omissions and conservative compiler limits are not permanent
language bans.

The core is a readable value language with checked ownership and borrowing.
Ordinary inspection should not consume data. Taking ownership, obtaining
exclusive access, allocating, and completing a fallible resource operation
must remain distinguishable.

## 1. Scope and source conventions

The next core covers ordinary functions and methods, nominal data, generic
abstraction, callbacks, synchronous owned resources, byte/text processing, and
fixed-width arithmetic. It does not require concurrency, source FFI, hardware,
freestanding execution, package publishing, or self-hosting. Those boundaries
remain in the [roadmap](roadmap.md).

Source is UTF-8; identifiers are ASCII. Keep `#` comments, braces, `fn`, `pub`,
`struct`, `enum`, `let`, `var`, `mut`, `move`, `if`, `else`, `match`, `while`,
and `return`. Add ordinary loop control, type aliases, implementation blocks,
and generic requirements as specified below. Do not add synonymous spellings.

Newlines or semicolons separate statements. Outside expression parentheses and
argument/type-argument lists, a newline ends an expression; do not guess
continuation from the next line's operator. Parenthesize continued expressions.
A trailing newline before `}` preserves the final expression's value; an
explicit semicolon discards it. The formatter must preserve this distinction.
Declaration headers treat newlines as whitespace until their body or signature
terminator; this includes generic bounds and `where`. Newlines may precede a
required block opening or the `else` of the immediately preceding if. They do
not permit a separate statement between that block and else. `else if` is
ordinary nested branching, equivalent to `else { if ... }`, not a separate
control-flow or ownership operation. A record constructor in an `if`, `while`,
or `match` condition/scrutinee must be inside parentheses or call arguments:
`if (Flag { value: true }).value { ... }`. Its ungrouped braces would otherwise
start the required control-flow body.
An alias has no body: its required target may start on the next line, and
newlines may occur within a continued type or before `where`. A newline after
its complete target and bounds terminates the declaration.
`#[must_use]` and `#[no_copy]` are inert struct/enum attributes, placed before
`pub` when present. They may appear together in either order, each at most once.
Unknown, malformed, duplicate, or misplaced `#[...]` forms diagnose rather than
becoming comments. Ordinary `#` comments remain available; no general attribute,
macro, or compile-time execution facility is introduced. Transparent aliases
cannot introduce either nominal marker.

Calls, operands, captures, and written record initializers evaluate once,
left-to-right. Binary `&&` and `||` short-circuit. Lexing uses maximal munch,
but parsing follows the grammatical position: `&&T` in a type is two shared
references, and prefix `&&place` is two shared borrows; binary `a && b` remains
logical-and. Spaced `& &T` and `& &place` have the same meanings. Mandatory
spacing is not a semantic requirement. A reference to a temporary descriptor
is still expression-local; compact spelling does not extend its lifetime.

Named functions have explicit parameter and result types. Infer local types,
including missing collection/Result components, origin variables, and contextual
numeric literals, from initializers, later uses, and declared contracts within
one function. A binding has one type: later constraints can resolve holes, not
retype a value or introduce a conversion. Conflicting uses diagnose; unresolved
components require an annotation rather than a guessed element/error type.
Expected callable contracts may supply anonymous-function parameter/result types
and logical passing modes. Named interfaces remain explicit and independently
checkable; do not infer exported relationships from function bodies. Diagnostics
identify the unresolved component or the competing constraints. Type inference
never changes ownership acquisition, capture permissions, or cleanup to repair
later uses.

Sequential local declarations may shadow earlier bindings. Resolve an initializer
before introducing its new binding identity. Shadowing does not destroy the old
value or end its loans; ordinary lexical cleanup still applies. Names within one
parameter list or destructuring pattern must remain distinct.

Relative file imports keep quoted paths and filename-stem aliases. Permit an
explicit `as name` alias. `import std.io` selects a shipped standard module,
not package search or arbitrary build execution. Register the complete
canonicalized source graph before checking bodies. Import cycles are allowed
because imports run no initialization; recursive layout and specialization
have separate checks. Declaration order does not affect visibility.

`pub` exports declarations. Record fields are private to their defining module
unless individually `pub`; exporting a type does not export its representation.
External construction and complete destructuring require access to every
field. Public enum variants are accessible through their exported enum.
Public contracts cannot name private field paths or inaccessible nominal/trait
identities, including through aliases, bounds, or public variant payloads.
Private fields inside an exported nominal type are allowed; they are not part
of its public interface. No top-level executable initialization, build scripts,
overload resolution, or implicit conversions between unrelated nominal types
are introduced.

## 2. Values, storage, and copyability

Separate three facts:

1. The value's type and any borrowing it contains.
2. Ownership of ordinary storage, or access through a loan.
3. Whether a binding may be replaced and its owned storage modified.

`let` creates an immutable binding; `var` creates writable storage. Neither
is a deep-freeze or a storage-retention operation. Moving a value out of a
`let` into a `var` changes binding permissions, not identity or allocation.

Copyability is structural and nonallocating. Fixed-width scalars, shared
borrow descriptors, and function pointers are Copy. A nominal struct/enum is
Copy exactly when every owned field/payload type is Copy, it has no custom Drop,
and its declaration is not marked `#[no_copy]`. Check every variant, not only
an active payload. Phantom arguments do not affect this classification; owned
fields do. Unique owning containers, exclusive borrow descriptors, closures
with affine captures, and non-Copy nominal values are affine.
A large Copy record can still be expensive to copy. Copying a borrow descriptor
preserves its obligations; Copy does not mean owner-free or lifetime-free.
`Copy` is checked by the compiler, not a user method that can conceal cloning.

`#[no_copy]` makes every instantiation of its declaration affine independently
of destruction. It adds no layout, runtime hook, or cleanup use; ordinary field
cleanup still applies. Types without custom Drop retain consuming destructuring
and eligible owned-field transfers below, subject to visibility and pattern rules.
Owning aggregates
inherit a field's affinity and transparent aliases preserve it, but `&Permit`
remains Copy when Permit is not. Copy bounds cannot override the marker, including
for zero-sized or uninhabited types. Transfers invalidate source availability
even when lowering relocates bits without emitting cleanup.

The marker prevents mechanical duplication, not reconstruction from public
fields or repeated construction of public enum variants. A one-shot domain
handle needs controlled construction and an operation that takes it; read access
remains repeatable. `#[must_use]` independently requires handling, not successful
completion or linear use. Neither marker implies the other.

Owning bindings, constructor fields, taking arguments, returns, owned block
results, and `?` acquire their values: proven-Copy storage copies; affine owners
transfer, including the bounded record-field transfers below. Existing and fresh
owners follow the same rule. `move` remains an explicit acquisition operator, but
an ownership-receiving context does not require it. A later use never changes a
required transfer into a borrow or clone; it diagnoses use of moved storage.
Dynamic/indexed partial extraction and holes in borrowed affine storage remain
outside this contract.

### Owned record-field transfers

Acquisition may transfer an initialized field along a statically resolved path
containing only owned record-field edges. The root must be owned: a local, taking
parameter, fresh owned temporary, or owned capture under consuming invocation.
No strict ancestor made partial may have custom Drop, including through aliases.
Moving a whole leaf with its own Drop is allowed; copying a proven-Copy leaf
makes no hole and does not require hook-free ancestors. `#[no_copy]` alone does
not prevent extraction. Visibility remains unchanged.

A reference, owning indirection such as Box, collection/index, variant-payload
edge, or unknown type representation is not an owned record-field edge. Automatic
dereferencing cannot conceal crossing one. Consuming matching may first produce
an owned record payload, to which this rule then applies. Unconstrained T permits
whole-field transfer, not traversal inside T. Symbolic acquisition stays frozen:
a later Copy or Never specialization cannot restore a transferred field or rescue
an invalid declaration body.

A field transfer leaves its ancestor records structurally owned but partially
initialized. Initialized siblings remain usable as places; a whole partial
record cannot be read, borrowed, passed, or transferred. Whole-record transfer
instead removes ownership of that subtree. Do not project through an entirely
missing ancestor: after moving `h.inner`, only a complete `h.inner` replacement
can restore it, not assignment to `h.inner.item`. After moving h, only whole-binding
reinitialization can restore h. Having no missing fields does not by itself restore
ownership of a moved zero-field record.

Whole-owner loans block conflicting field extraction. Disjoint sibling storage
may permit it, but does not prove independence of their referents or cleanup.
Preserve actual loans, suspension, readonly exposure, lineage, and caller-slot
anchors. Transfer or repair neither retargets an existing child nor grants authority
its descriptor lacked. A borrowed read capture remains non-owning during consuming
invocation; repeated-call access cannot leave environment holes.

Remaining fields of a fresh temporary receive normal full-expression cleanup.
An extracted owner may escape with independently valid embedded dependencies;
a borrow into the temporary may not. Retaining sibling places and optionally
repairing them is the additional composition this rule provides, not merely a
shorter spelling of complete consuming destructuring.

A descriptor move transfers its capability, not ownership of its referent.
Call adjustment may instead create a fresh reborrow as specified below; explicit
`move` selects descriptor transfer rather than that adjustment. No operation may
extract an affine referent from borrowed storage without leaving it initialized.

Whole writable storage may be reinitialized after a move. An owned partial record
may fill an exact field hole or replace a retained partial subtree with a complete
value of its declared type. Every strict ancestor must remain structurally owned.
Repair requires ordinary writable binding/capture permission; cleanup's temporary
authority does not authorize repairing an immutable binding or capture. Borrowed
field replacement still requires a fully initialized parent.

Evaluate the RHS first, then check destination access and displaced cleanup against
the held value. Destroy initialized displaced contents before installation; skip
old destruction only on paths where the target is absent. If preparation diverges
or propagates an error, perform no replacement, but do not undo its transfers or
effects. Exit cleanup uses the resulting remaining state.

Continuing-path joins distinguish definite initialization, definite absence, and
conditional initialization, correlated with actual loan/capability alternatives.
Conditional presence is not absence: reads/transfers require definite initialization;
assignment destroys an existing old owner on exactly the paths where it exists.
Loop backedges must likewise prevent repeat extraction of an unrestored field.
Whole-record availability requires retained ownership and initialization of every
field on every continuing path.

The checked primitive `replace[T](mut target: T, move value: T) -> T` exchanges
an initialized place with a prepared value and returns the old owner without
destroying it. The target is initialized on every continuing edge; no exchange
occurs if argument preparation exits. It requires nonconflicting exclusive
access and preserves embedded origins. `swap[T](mut left: T, mut right: T)`
exchanges two nonoverlapping initialized places without cloning or allocation.
These primitives allow a Drop wrapper to extract an owned optional field by
replacing it with None before calling a consuming finish. Neither permits an
uninitialized hole or bypasses a suspended exclusive capability.

### Parameter access

| Declaration | Access | Parameter binding |
|---|---|---|
| `x: T` | Read-only, non-owning access to a prepared value | Immutable |
| `mut x: T` | Exclusive borrow of caller storage | Writable |
| `move x: T` | Take value; Copy values may copy | Immutable |
| `move mut x: T` | Take value; Copy values may copy | Writable |

Use exactly `move mut`, not `mut move` in declarations. The resolved parameter
contract determines acquisition at `f(buffer)`: read, exclusively borrow, or take.
An explicit `move buffer` may select acquisition before argument preparation.
Mutable arguments require a writable place. Writability of a taken parameter's
local binding is a body permission, not an additional caller obligation:
`move x: T` and `move mut x: T` have the same taking contract.

### Read preparation

An unmarked parameter has one logical read contract across concrete functions,
generic functions, traits, and callables. Separate that interface from caller
preparation and body permissions:

- At the argument's evaluation point, after signature-directed adjustment, the
  checked caller snapshots the value when Copy is proved for the instantiated
  **parameter value type**. Otherwise it lends shared access to its storage.
  A Copy outer descriptor does not prove its affine referent Copy. Preparation
  finishes before later arguments; copied descriptors retain their actual loans.
- The body always receives immutable, non-owning access. Its own declaration's
  type facts may justify acquiring a copy; an unconstrained T cannot be acquired
  merely because the caller supplied a snapshot. Read exposure clamps embedded
  exclusive authority. The body cannot assume private snapshot storage or
  disjointness from other read inputs, even when it knows the type is Copy.
- The caller's preparation is frozen during checking. A symbolic caller lacking
  Copy evidence keeps its lending plan at every specialization. Substituting a
  Copy type does not repair rejected argument evaluation, grant body permissions,
  or change checked capture/pattern decisions.

This preserves ordinary scalar snapshot timing without making concrete and
generic reads different callable conventions. Uniform shared reads instead
would reject safe `increment(n, n)` calls whose second argument can be an
independent snapshot. Moving such a call into an unknown-T generic context still
requires Copy evidence if independence is needed; the model does not promise
complete abstraction transparency or unmeasured performance improvements.

Read does not promise the original caller slot's identity or an escaping storage
origin. Explicit references/views express those relationships. Fresh affine
arguments remain caller-owned prepared values, lent during invocation and cleaned
up in the ordinary order on completion or abandonment. Read introduces neither
callee ownership nor new source-level MustUse acknowledgements for compiler
preparation temporaries; it does not erase obligations on source results.

### Call preparation and exclusive activation

Calls evaluate their receiver and arguments once, left-to-right. Implicit
exclusive loans created by signature-directed argument preparation reserve their
resolved storage during preparation and activate together immediately before
invocation. This applies to ordinary functions, methods, mutable callable
environment access, replace, and swap, not only builtins or the first argument.
An automatically created exclusive reborrow uses the same phases; explicit
`&mut` expressions still create ordinary active loans, and explicit `move` still
acquires its value at its evaluation point.

- A reservation protects storage identity and initialization. Conflicting moves,
  replacement, destruction, writes, and exclusive access during preparation
  diagnose; temporary shared reads are allowed.
- Activation requires all argument preparations to have completed and every
  conflicting shared or exclusive dependency to have ended. A copied value may
  survive, but its embedded loans remain real dependencies. Copying a descriptor
  never erases a borrow into the destination.
- Preparation does not invoke the callee or perform its mutations. If preparation
  exits through return, `?`, or divergence, no activation or invocation occurs.
  Cancel the abandoned call's reservations, not actual retained descriptor loans;
  prepared owners receive the existing ordered cleanup. Cleanup effects during
  continuing preparation must also respect the reservation.
- Reservation and activation preserve original places, descriptor-slot identity,
  readonly exposure, and parent/child lineage. They neither manufacture exclusive
  authority nor prematurely destroy an owner to end a conflict.

Consequently `items.push(items.len())`, copying an independent Copy element with
`items.push(items.at(0))`, and equivalent free-function calls are accepted when
no conflicting dependency survives to activation. Returning a reference into
items as an argument does not qualify merely because evaluating the expression
has finished. These rules change access timing, not evaluation order, copying,
allocation, ownership acquisition, or cleanup order. Compiler support is pending;
the current compiler's eager exclusive access is not the intended restriction.

Logical parameter modes and body permissions are declaration-checked; caller
snapshot/lend preparation is checked at each call under that caller's facts.
Both survive specialization. Physical copying is allowed only when
observationally equivalent; the backend must not recompute semantic access from
the specialized representation.

**Implicit read/mut parameter-storage loans are call-local.** They cannot be
the origin of an escaping reference. An API that lends storage beyond the call
uses an explicit reference or borrowed-view parameter type. Borrowed values
already carried by an argument may be forwarded with their declared origins.

```vero
fn size(data: Bytes) -> U64 { data.len() }
fn append(mut data: Bytes, byte: U8) -> Unit { data.push(byte) }
fn normalize(move mut data: Bytes) -> Bytes { data }

fn identity[T](move value: T) -> T { value }
fn ref_identity[T](value: &T) -> &T { value }

# Invalid: implicit parameter-storage access cannot escape.
# fn bad[T](value: T) -> &T { &value }
```

Taking an exclusive descriptor makes its referent authority available; its
binding need not be writable to modify the referent. An unmarked read of an
exclusive descriptor cannot exercise exclusive referent access. Making a
shared descriptor's binding writable never grants access to modify its referent.

## 3. Borrow types, origins, and loans

Use references and contiguous borrowed slices:

```text
&'a T                 shared reference
&'a mut T             exclusive reference
Slice['a, T]          shared contiguous slice
SliceMut['a, T]       exclusive contiguous slice
```

`&place` creates a shared loan; `&mut place` creates an exclusive loan and
requires writable authority. `*reference` denotes the referent place; it is
not an ownership extraction. Field and method access may dereference references
automatically. Ordinary calls and methods use the same signature-directed
reference adjustment: a shared-reference parameter can borrow a referent place;
a taking exclusive-reference parameter can exclusively borrow a writable
referent or reborrow an existing exclusive descriptor. Explicit `move` transfers
an existing descriptor instead. Read access cannot supply exclusive authority.
A mutable descriptor-slot parameter requires an existing writable descriptor
slot; adjustment never substitutes referent access for slot mutation or invents
a temporary writable slot. These are checked call operations, not general
reference coercions in bindings, constructors, or returns. Excess descriptor
shells may be dereferenced to the declared argument type, subject to availability
and read/exclusive access checks. This never acquires an affine borrowed referent
or removes a readonly restriction.

Origins describe validity regions, not owner identities or physical addresses.
`'a: 'b` means `'a` outlives `'b`. `T: 'a` means embedded borrows in `T` remain
valid throughout `'a`; a reference or slice for `'a` requires that property
of its referent/element type. `'static` describes actual static storage.
Well-formed explicit input types supply their implied outlives assumptions to
the body, including elided input origins. Nominal field well-formedness creates
corresponding requirements on every instantiation. Output well-formedness must
follow from those assumptions and declared bounds; it does not silently add
new caller requirements inferred from the body. The same rule applies inside
higher-ranked callable binders, where input well-formedness restricts the fresh
origins for which the invocation is permissible.
These facts remain in checked types and substitutions until lowering; origin
parameters have no runtime representation.

Track loans separately: provenance places, shared/exclusive authority,
parent/child relationships, and uses. Two values with the same origin need
not alias; different origin names do not prove disjointness.

### Origin syntax and inference

Origin parameters use apostrophe names in existing bracket syntax. Explicit
bounds use `where`; aggregate definitions expose the origins their fields use.

```vero
pub struct Entry['a] {
    pub piece: ByteView['a]
}

fn push_view['a](mut saved: List[ByteView['a]], piece: ByteView['a]) -> Unit {
    saved.push(piece)
}

fn choose['a, 'b, 'out](left: ByteView['a], right: ByteView['b], first: Bool)
    -> ByteView['out]
where 'a: 'out, 'b: 'out {
    if first { left } else { right }
}
```

For declarations, each omitted origin in an explicit input reference/view is a
distinct implicit origin parameter. Elide an output origin only when there is
exactly one distinct incoming origin in those explicit types. Implicit
parameter-storage loans are not candidates. Otherwise require named origins.
Nominal type definitions must declare field origins; local annotations may
use `'_` or omit origins for inference. Do not add a second `from` contract
notation: elision handles the simple cases and named origins handle storage.

```vero
fn prefix(data: ByteView, end: U64) -> ByteView { data.slice(0, end) }
fn field(row: &Row) -> &Bytes { &row.payload }
fn forward['a](entry: Entry['a]) -> ByteView['a] { entry.piece }
```

`field` borrows a field through the incoming reference. `forward` copies a
borrowed descriptor and does not retain a borrow of the Entry descriptor's
storage. Borrowing a local owner, a copied parameter slot, or an owner taken
and destroyed by the function cannot escape. A temporary owner may support an
immediate expression-local read; it is not silently retained by a binding,
returned borrow, capture, or collection insertion.

### Storage and variance

Use derived **origin-only variance**, not arbitrary physical-type subtyping.
Adaptation preserves nominal identities, physical type constructors, logical modes,
and representation. Both endpoint applications satisfy all well-formedness and
bounds, including alias-carried and phantom requirements. Actual provenance,
DATA, readonly exposure, suspension, and cleanup relationships remain unchanged.
Erasing origins is not evidence that an adaptation is valid.

For `'long: 'short`, covariance permits long-to-short origins; contravariance
reverses that direction; invariance requires agreement:

| Constructor or stored position | Relationship |
|---|---|
| Shared reference / Slice | Covariant in its origin and permitted relationships within the referent/element |
| Exclusive reference / SliceMut | Covariant in its own origin through transfer/reborrow; invariant referent/element type |
| Owned fields, payloads, List, Box | Propagate the component relationship |
| Callable ordinary read or taking input | Contravariant, subject to invocation-domain and entitlement checks |
| Callable mutable caller-slot input | Invariant |
| Callable result | Covariant, preserving promised access and retention |

Infer each nominal declaration's variance once from all stored fields/payloads,
including private fields, stored callable contracts, and their invocation
requirements. Compose nested relationships and solve recursive declarations to
a fixed point. Mixed positive/negative occurrences are invariant. Unused
representation parameters impose no variance constraint, but their instantiation
requirements still apply. Do not count ordinary methods as stored function fields:
a mutator such as `.push(T)` does not make an owning List invariant. Check methods,
trait implementations, and Drop once under declaration bounds; instantiate their
checked contracts and effects uniformly, without specialized source rechecking.
No-copy and custom Drop do not by themselves impose invariance. Trusted primitives
must declare any additional storage/access constraints.

An entire `List[ByteView['long]]` owner may transfer as
`List[ByteView['short]]`; the old owner becomes unavailable and the destination
may subsequently store short views. A live loan into its storage blocks that
transfer. A shared view of the long list may adapt to a shared view of the short
list when both types are well formed, including `'short: 'view` for the shared
loan's origin. It cannot invoke a mutating receiver or replace elements.
In contrast, `&mut List[ByteView['long]]` cannot become
`&mut List[ByteView['short]]`: the continuing original slot remains long-typed.
Exclusive descriptor origins may shorten, but their referent type stays unchanged.
Owning a wrapper also does not own an external slot reached through its stored
exclusive reference; that referent's invariance protects writes during both
ordinary use and Drop.

Readonly exposure does not erase invariant positions or create a different nominal
instantiation. For example, a shared view of a list of exclusive descriptors may
shorten their own origins, but cannot reinterpret a mutable ByteView slot's stored
origin. Ordinary shared projections remain available. Exposure-specific
reinterpretations through otherwise invariant components are deferred, not
claimed universally unsafe.

Callable polarity is not sufficient by itself. Under fresh rigid destination
invocation binders, the destination's assumptions must imply every source
invocation requirement: explicit bounds, input-implied well-formedness, and typed
outlives requirements. Then prove admitted prepared inputs satisfy source access
entitlements, and source results/effects satisfy destination minima and a checked
machine entry. Bound and free origins stay distinct; no implicit fixed-to-universal
conversion is introduced. These domain requirements also constrain inferred
variance of stored callable fields.

For example, `for['call] fn(x: &'call ByteView['short]) -> ByteView['call']`
cannot become the same signature over `ByteView['long]`. The source may return
a captured short view using its input-implied `'short: 'call`; the destination's
`'long: 'call` does not establish that requirement. Endpoint well-formedness,
matching result spelling, or preserved graphs cannot repair the advertised
universal promise.

A local inferred origin must satisfy the destination's uses, not simply take
the maximum origin of its first initializer. Storage constraints apply to
owned arguments, returned types, captures, and writable destinations. Invocation
ending does not end a loan that an argument's declared type permits the callee
to store. Conservative retention follows the signature, not inspection of the
callee's body. `clear()` does not by itself promise origin release while the
same typed collection remains in use. Whole replacement, destruction, or proven
end of aggregate use can release its obligations.

Owning an aggregate containing borrows owns its allocation/fields, not every
referent. Moving it preserves the embedded loan obligations. Initially reject
self-referential owner-plus-borrow aggregates, including heap-backed cases;
no hidden allocation, pinning, or reference counting repairs them.

### Exclusive access and reborrowing

An exclusive reference may create a shorter exclusive child loan, suspending
conflicting parent access. It may create shared children, suspending parent
writes and exclusive access. Compatible shared reads remain possible. A shared
loan cannot manufacture exclusivity. Copying a shared child preserves these
restrictions.

```vero
let whole = &mut data
edit(&mut *whole)
whole.push(66)
```

Pure descriptor relocation preserves its suspension and children. Passing an
exclusive descriptor to a callee entitled to exercise it requires unsuspended
authority: `edit(move parent)` is invalid while a shared child is live, even if
moving the descriptor to another local would preserve that child's loan.
A function may consume an exclusive descriptor and transfer justified access
into returned child descriptors; the loan lineage survives without requiring
that local descriptor slot to survive. The caller cannot regain conflicting
owner access until all retained children end. Dropping any descriptor does not
destroy its referent.

At a call boundary, substitute incoming capabilities into the signature's
origin relationships. A returned/stored borrowed component conservatively
retains every compatible explicit incoming capability or embedded loan that
the declared relationship permits it to depend on. Call-local implicit
parameter-storage loans are not eligible. A selector may therefore retain both
possible parents, even though its runtime reference points to only one.
Distinct exclusive peer outputs receive distinct opaque loan capabilities with
a callee-checked disjointness guarantee; their parent candidate sets may overlap.
They can be used independently but all keep conflicting incoming access suspended.
A continuing writable descriptor slot, including a replaced slot, may instead
be a checked parent or child of a returned descriptor. Preserve that lineage:
the child is usable while conflicting parent access remains suspended until
the child ends. Replacing a slot never retargets children of its previous value.

```vero
fn replace_parent['a](mut parent: &'a mut I64, move replacement: &'a mut I64)
    -> &'a mut I64 {
    parent = move replacement
    &mut *parent
}
```

The returned child suspends the replacement now stored in `parent`, not the
discarded descriptor. Authority relationships must be justified on every
returning path. If alternatives disagree, permit only access justified by all
of them; unknown relationships cannot grant independent exclusive access.
Conservative input candidate sets justify retention, not authority lineage or
disjointness. Origin equality proves neither. Recursive calls cannot assume
unverified outgoing guarantees.

Concrete calls may use additional all-exit facts proved for their checked body.
Abstract trait and callable calls use only the interface's minimum guarantees,
not stronger facts from a particular implementation or later specialization.
Every implementation must prove that minimum on all continuing exits.

Abstract invocation also requires the interface's incoming access entitlement,
not merely ownership of a transported descriptor. Record that requirement
symbolically and discharge its substituted descriptor exercise and writable-slot
obligations against the actual capability graph before lowering. A live exclusive
child can block shared referent access; a shared child blocks exclusive exercise.
Opaque T does not make an abstract callback transport-only. Concrete, checked
transport may preserve a suspended parent without exercising it, but an ordinary
taking-reference callable interface permits exercise and requires usable authority,
even if its particular target is identity. Do not infer a transport-only abstract
promise from `fn(move T) -> T` or private target facts. Unsupported entitlement
or effect relationships diagnose rather than acquiring invented permissions.

Coexisting exclusive outgoing peers require a verified disjoint, usable minimum;
merely retaining every candidate parent does not establish it. An unknown relationship
between a continuing mutable slot and an output conservatively suspends
conflicting access rather than granting independent authority. Modes and origins
alone do not encode arbitrary lineage promises. No public private-field summary
or general guarantee language is introduced initially: a relationship beyond the
supported minimum needs a reviewed contract before abstract callers may rely on
it.

Record fields may be proven disjoint. Collection indexes overlap
conservatively; unequal runtime indices do not prove disjointness. Safe slice
splitting primitives check their split bounds and establish disjoint child
capabilities. Several exclusive peer outputs must be proved disjoint by the
callee; continuing-slot parent/child relationships must prove suspension
instead. Neither is guessed from equal or different origin parameters.

## 4. Nominal data and ordinary containers

Records have named fields; variants may have zero or one record/value payload.
Use payload records for multiple named components. Nominal identity is declaration
identity plus arguments. Transparent aliases use `type`; they introduce no new
identity or conversion. Reject recursive alias expansion, including expansion
through indirection; recursive data requires nominal declaration identity.

The standard collection vocabulary shares one model:

```vero
type Bytes = List[U8]
type ByteView['a] = Slice['a, U8]
type ByteViewMut['a] = SliceMut['a, U8]
```

`List[T]` owns contiguous element storage. `Box[T]` owns one indirectly stored
value. Empty lists do not allocate. Growth and Box construction allocate
explicitly through documented operations. No element boxing or cloning is
introduced to repair ownership. Zero-sized elements retain logical identity,
length, alignment, and cleanup obligations even without payload bytes.

Collection lengths, capacities, and offsets are `U64`. The target may have a
smaller addressable limit; reject impossible capacity/layout rather than wrap.
Index operations evaluate their index once. Core library contracts include:

| Operation | Contract |
|---|---|
| `.len()` | O(1), `U64` |
| `.at(index)` with `T: Copy` | Copy element; trap out of bounds |
| `.get(index)` | `Option[&T]`, no allocation |
| `.get_mut(index)` | `Option[&mut T]`, no allocation |
| `.view()` / `.view_mut()` | Shared/exclusive slice of initialized elements |
| `.slice(start, end)` | Checked end-exclusive borrowed slice |
| `.try_slice(start, end)` | Same slice or typed bounds error |
| `.set(index, move value)` | Checked replacement; destroy old element before installation |
| `.push(move value)` | Transfer initialized element; may grow; fatal allocation convenience |
| `.try_reserve(additional)` | Typed allocation/capacity failure; contents unchanged |
| `.try_push(move value)` | `Result[Unit, PushError[T]]`; failure returns the uninserted value |

`PushError[T]` is an ordinary record with public `item: T` and
`error: AllocationError` fields and no custom Drop on the wrapper. Consuming
complete destructuring recovers both fields without allocation or destruction
of T. It imposes no Copy, borrow-free, static, or no-Drop restriction on T;
structural Copy and MustUse propagation remain ordinary rules.

Growth prepares all required payload and owner metadata before publishing a
successful change. Reservation promises space for the stated additional insertions
without another allocation, including metadata for zero-sized elements. Refusal
preserves the existing owner, contents, and capacity. For try_push, success transfers
the prepared item into exactly one initialized element; refusal transfers it into
Err.item instead. These are branch-qualified alternatives, not two independently
usable owners. Preserve actual loans, suspension, readonly exposure, lineage,
and eventual cleanup effects on either path. Neither path resets the continuing
list's type/origin obligations.

Refusal reporting and error packaging allocate nothing and do not run the item's
destructor. Freeing unpublished allocator storage is not element destruction.
Argument evaluation and later ordinary cleanup are outside that operation's
promise: explicitly discarding PushError may run T's Drop, which may allocate or
write through caller-reachable slots. Ordinary replacement/set likewise retains
its destruction effects; it is not the no-Drop exchange of replace/swap.
Fallible constructors cover every allocation they perform, not only payload
growth; constructing their typed failure must not require another successful
allocation. No promise covers OS termination, and no implicit allocator parameter
is required in every signature.

Element borrows prevent growth, removal, replacement, or destruction of
conflicting storage. `.at` returns a copied value under its ordinary Copy bound;
affinity does not change its result kind.
The reference-returning methods use explicit reference receiver contracts;
method receiver adjustment supplies the corresponding loan.

Permit recursive definitions through references, List, or Box when physical
inline layout is finite. Reject direct infinite inline layout and type-growing
recursion that requires infinitely different concrete layouts. Copyability and
layout use separate graph analyses; encountering a recursive declaration is
not by itself an error. Recursive specialization must have a demonstrably finite closed instance graph.
Type changes are not themselves a reason to reject a cycle: finite permutations
and resetting an argument to a fixed concrete type can stabilize. For example,
`visit[T](value: T, remaining: U64)` may recurse as `visit[U8](0, remaining - 1)`;
only the initial and U8 instances are needed. Unbounded instance/layout growth
must diagnose. Establish the recursive component's finite behavior under its
symbolic parameters and declared bounds, including unused declarations; a favorable
Copy/Never substitution cannot rescue an invalid body. This does not require proving
runtime termination, rechecking specialized source, or assuming a runtime branch
removes a checked type edge.
Origin arguments may reborrow for shorter calls. A compiler unable to establish
an otherwise valid finite case reports an implementation limit, not a permanent
ban on type changes or a language-wide arbitrary recursion-depth rule.

## 5. Matching, destructuring, and control flow

**Plain `match` reads.** Evaluate the scrutinee once. Pattern binding kinds are
chosen at symbolic declaration checking and frozen through specialization:

| Match form | Payload binding | Owner effect |
|---|---|---|
| `match value`, nominal-typed operand | T if Copy is proved; otherwise `&T` | Preserve owner |
| `match reference`, reference-typed operand | Shared `&T`, including Copy payloads | Preserve owner; inspect incoming view |
| `match move value` | Owned T, including embedded loans | Consume owned scrutinee |
| `match mut place` | `&mut T`, including Copy payloads | Preserve owner; exclusively borrow |

Choose value or view inspection from the operand's checked type **before**
automatic dereferencing. Reference aliases and explicit `&place` use view
inspection. Nested record leaves inherit that choice; expected result types
never switch it. A nominal-typed dereference remains value inspection:
`match reference` binds `&I64`, while `match *reference` copies an I64 payload.
This is a value/view distinction, not a test of whether internal storage is owned.

View matching borrows actual nominal referent storage through incoming authority,
not an arm-local reference-descriptor slot. It permits scalar field lending:

```vero
enum Reading { Count(I64) }
fn lend(value: &Reading) -> &I64 {
    match value { Reading.Count(n) => { n } }
}
```

A stored descriptor payload binds a reference to that descriptor slot. Copying
`*binding` preserves the stored descriptor's referent origin; borrowing its slot
does not acquire that origin. Plain matching through an exclusive reference
still creates shared bindings and preserves readonly clamps and parent suspension.
It does not infer mutable matching or recover embedded exclusive authority.

Unknown T under nominal value inspection remains `&T` at Copy specialization;
view inspection binds `&T` with or without a Copy bound. Mutation, replacement,
movement, and destruction conflict with live payload loans. Copied payloads
retain only their own embedded dependencies. Prefix borrowing and view matching
do not extend temporary-owner lifetimes or turn implicit call-local parameter
storage into an escaping origin. A snapshot acquired from a temporary's Copy
field, or a copied descriptor with an independently valid referent, may escape;
a loan into the temporary itself may not.

Move matching requires an owned nominal value, not a reference descriptor;
`match move reference` diagnoses. Moving an affine `*reference` also diagnoses
because it would extract borrowed storage. Mutable matching requires a nominal
place or an explicit dereference (`match mut *reference`); it never guesses
whether the descriptor slot or its referent was intended. Types with custom
Drop cannot undergo consuming record or enum-payload destructuring. Fresh
owned values may be moved explicitly; no match clones a payload.

```vero
match message {
    Message.Data(data) => { inspect(*data) },
    Message.Empty => { () }
}

match move message {
    Message.Data(data) => { consume(data) },
    Message.Empty => { () }
}
```

Arms remain braced and exhaustive, with no fallthrough. A final `_ => { ... }`
arm explicitly covers every remaining variant without binding a payload. It is
optional: without it, every inhabited variant must be named. A catchall opts
out of diagnostics when new variants are added; use named arms when that reminder
matters. Duplicate arms, multiple catchalls, and arms after a catchall diagnose.
A catchall with no remaining inhabited variant is still checked, but contributes
no continuing edge or result type, like a written impossible constructor arm.

A plain or mutable catchall preserves the scrutinee and acquires no payload
binding; mutable matching still requires writable nominal storage. A consuming
catchall transfers the whole scrutinee into an anonymous arm-local owner, like
`let _ = move value`, rather than destructuring it or dropping it before the
arm body. Normal and early arm exits clean up that owner after later arm locals.
Whole-value discard therefore permits custom Drop; consuming constructor
patterns still cannot destructure its owner. `_` does not clone, release loans
early, or suppress cleanup, and remains an anonymous binding in `let _` and
constructor payload patterns such as `Err(_)`.
Branch result types must agree except for nonreturning paths.

Whole-record bindings use ordinary acquisition: Copy records copy; whole affine
records transfer. An explicit `move` is optional:

```vero
let Packet { header, payload } = packet
let Envelope { packet: Packet { payload: data, .. }, .. } = envelope
```

Fields may bind names or nested irrefutable record patterns. The same record
patterns compose inside variant payload patterns, inheriting the match's read,
consuming, or mutable access. List every field exactly once, in any written
order, or use one `..` remainder to bind omitted fields anonymously in declaration
order at that position. `_` and omitted components retain ownership until lexical
cleanup like `let _`; a remainder does not create a partial move. New leaf bindings
are created in written order. `var` makes the resulting bindings writable.
Owning patterns decompose the acquired aggregate into leaf bindings; unlike §2
field transfers, they do not retain that aggregate's sibling places for repair.
Copy acquisition preserves the source; read/mutable patterns do not consume
operand storage. Owning patterns cannot destructure types with custom destruction;
use valid field replacement or a library-provided consuming operation. External
patterns obey field visibility.

`if` and `match` are expressions. `while` has a Boolean condition and a
Unit-valued body; `break` and `continue` target the nearest loop. `loop` is an
expression with a Unit-valued continuing body: its `break value` expressions
must agree in type; with no reachable break it has type `Never`. A continuing
non-Unit tail such as `loop { 1 }` is rejected, not silently discarded.
`break` in a while carries no value. Nested loops
may use explicit apostrophe labels, such as `'outer: loop { ... }`,
`break 'outer value`, and `continue 'outer`. There is no general goto.

Every control-flow edge carries its initialization, loan, and cleanup state.
Join only continuing paths. Loop fixed points include entry, fallthrough, and
all continue/backedges; break exits join at the loop result. Validate code in
constant-condition branches too. Returning or diverging operands preserve
completed preparations but do not invoke the unfinished enclosing operation.

`Never` is an uninhabited type and may appear in source contracts. A function
returning Never must have no continuing return path. A Never operand ends that
path. No dummy value represents divergence.

Inhabitation uses the least fixed point of nominal definitions: a record needs
all fields inhabited; an enum needs an inhabited alternative; Box/reference
needs an inhabited referent. Lists/slices are inhabited by their empty form
regardless of element type. Symbolic type parameters are possibly inhabited
unless their declared facts prove otherwise. `match value {}` has type Never
only for a proved uninhabited scrutinee. `Result[Never, E]` needs only Err coverage
when E may be inhabited; generic `Result[T, E]` still needs Ok and Err. Written
impossible arms are checked but do not supply continuing edges. Specialization
does not rescue an incompletely checked generic match.

Reachability is structural, not constant-value prediction. `loop { if false {
break 1 } }` still has a potentially continuing break and is integer-valued;
`while true` remains a Unit-valued statement. An unconditional loop with no
structurally continuing break is Never. This agrees with checking invalid
constant-condition branches instead of silently deleting them.

## 6. Generics, methods, and requirements

Use bracket arguments for types, origins, and explicit call specialization:

```vero
struct Pair[T] { first: T, second: T }
fn duplicate[T: Copy](value: T) -> Pair[T] {
    Pair[T] { first: value, second: value }
}
let pair = duplicate[U64](3)
```

Check bodies against symbolic parameters and declared bounds before
specialization. An unconstrained T grants no copying, arithmetic, equality,
or arbitrary methods. Generic substitution preserves embedded origins, access
modes, and cleanup. Infer generic arguments from call arguments and expected
results;
ambiguous applications require annotation. Do not inspect particular future
call sites to rescue an invalid generic declaration.

### Declaration-scoped applications

Each bracket application belongs to its written declaration/path segment:
`Type['owner].method['call](...)` applies the type's binders separately from the
method's. A function or method exposes only its explicitly named declaration
binders, in declaration order. Receiver and implementation binders follow the
resolved target; elided input origins are inferred, not appended as invisible
call-site slots. `value.method['call](...)` specializes the method, not its
implementation. The same rule applies to `Trait[T].member[U](...)`.

An explicit vector has one argument per exposed binder; `_` requests inference
for a type slot and `'_` for an origin slot. Omitting the vector infers all its
arguments. Check kinds, bounds, actual suppliers, and expected results; conflicting
or ambiguous applications diagnose. No application may flatten binders from
different declarations or change a declaration's frozen logical passing kinds.

User methods are ordinary functions in `impl` blocks. Their explicit `self`
parameter has the same modes as any other parameter. Inherent methods belong
to the type's defining module. Associated functions use `Type.name(...)`;
methods use `value.name(...)`. Fields and inherent members retain their
uniqueness rules; fields cannot collide with inherent methods, and enum variant
constructors cannot collide with inherent members. Trait member sets
are separate, as specified below. Do not select overloads by argument type or
import order.

```vero
impl Counter {
    pub fn get(self: Counter) -> I64 { self.value }
    pub fn add(mut self: Counter, amount: I64) -> Unit {
        self.value = self.value + amount
    }
}

impl[T] Pair[T] {
    pub fn first['a](self: &'a Pair[T]) -> &'a T
    where T: 'a { &self.first }
}
```

Method receiver adjustment is specified by the receiver's declared value type
and access, not a guessed method name:

| Receiver contract | Adjustment |
|---|---|
| `self: T` / `mut self: T` | Ordinary Copy/shared access or exclusive place access |
| `move self: T` / `move mut self: T`, owning T | Acquire the owner; explicit `(move value)` is optional |
| `self: &'a T` | Shared descriptor copy or fresh shared borrow of a T place |
| `self: &'a mut T` | Shared read of an existing exclusive descriptor only; no exclusive referent use |
| `move self: &'a mut T` | Fresh exclusive reborrow of a writable referent, or explicit transfer of a descriptor |
| `mut self: &'a mut T` | Exclusive access to an existing writable descriptor slot; no automatic temporary-slot adjustment |

The ordinary mutable lending contract is therefore
`fn get_mut['a](move self: &'a mut List[T], index: U64) -> Option[&'a mut T]`.
A call on an owning list creates the fresh descriptor without moving the list;
a call through an owned exclusive descriptor reborrows it. A descriptor viewed
only through shared read access cannot supply that authority. Returned loans
descend from the adjusted referent loan, never the temporary receiver slot.
Ordinary reference-typed arguments receive the same adjustment as receivers.

Taking an owning receiver acquires its value at `value.method(...)`; explicit
`(move value).method(...)` remains available. Evaluate the receiver before all explicit arguments and
retain its call/result loans. Taking a method as a value requires an explicit
closure; no hidden bound-method environment is created.

Use small nominal `trait` requirements with complete signatures, modes, and
origins. Self denotes the implementing type; bracket parameters/bounds scope
over the trait and its signatures, while method parameters/binders scope over
that method. `impl Trait for Type` supplies methods; parameterized nominal
implementations use `impl[T] Trait for Wrapper[T]`. Trait visibility and public
signature checks follow ordinary declaration rules. Generic calls resolve
statically through declared bounds. Require the trait or nominal implementing
type to be local and reject overlap. No implicit protocol objects, vtables,
runtime casts, blanket specialization, or user-defined operator selection
are introduced.

An implementation inherits the requirement's logical parameter modes. Its
concrete Copy knowledge permits body-local copying, not an assumption that an
abstract caller snapshotted its input. Caller preparation follows the selected
interface and that caller's evidence. Writability
of an owned parameter's local binding may differ: taking ownership already permits
moving it into writable local storage. This does not change exclusive caller-slot
access or environment invocation requirements. Other signature facts match after
substituting Self/types and renaming origin binders, including bounds, caller-visible
parameter/environment modes, and result relationships. Member
names are unique within each trait and within a type's inherent member set.
Different traits, and inherent versus trait members, may share a name. Unqualified
lookup with multiple candidates diagnoses ambiguity; argument types and imports
do not choose among them. `Trait.method(receiver, ...)` selects that trait
requirement; `Type.method(receiver, ...)` selects an inherent method, with its
receiver passed explicitly, or an inherent associated function. Qualification
preserves ordinary signature-directed argument adjustment and visibility.
Generic parameter lookup considers only declared bounds; nominal lookup considers
inherent and implemented members, not imports. Reserved Drop hooks retain their
special restrictions and are not made directly callable by qualification.
Trait inheritance, associated types, and default methods are outside this core;
explicit trait parameters and callbacks cover the intended initial abstractions.
`Copy`, `Drop`, `Self`, primitive types, and syntax keywords are reserved core
names. Standard containers, aliases, Result/Option, and their constructors are
prelude declarations with resolved identities, not name-shaped backend rules.

```vero
trait Equal {
    fn equals(self: Self, other: Self) -> Bool
}
impl Equal for Counter {
    fn equals(self: Counter, other: Counter) -> Bool {
        self.value == other.value
    }
}
fn same[T: Equal](left: T, right: T) -> Bool { left.equals(right) }
```

## 7. Callables and closure environments

A function pointer type is `fn(x: T) -> U`, including logical parameter modes,
origin binders, and input/result relationships. It is Copy and has no capture
environment. A capturing closure does not coerce to it. Choosing a function-pointer
representation permits an indirect call; generic concrete callables do not
require that representation. Owned parameter binding writability is local to the
body; caller-slot exclusivity and environment access remain interface obligations.

The callable contract describes **prepared inputs**, not the target declaration's
recipe for adjusting raw argument expressions. Calls prepare operands using the
selected caller interface, then deliver their checked values/access to the target.
Compatibility requires matching value types, logical modes, bounds, origin binders
and free origins, environment access, and supported outgoing minimum guarantees.
Every input admitted by the interface's preparation and access requirements must
satisfy the target's checked incoming authority and storage requirements (§3).
Equal types/modes/origins alone do not establish this. Preserve actual capability
graphs, caller-slot anchors, readonly exposure, suspension, and cleanup effects.

A generic callable alias introduces no nominal identity or hidden Copy-dependent
read convention. Its expanded value types and logical modes compose normally:

```vero
type Observer[T] = fn(x: T) -> Unit
fn observe[T](x: T) -> Unit {}
let aliased: Observer[I64] = observe[I64]
let direct: fn(x: I64) -> Unit = observe[I64]
```

Both interfaces read; an I64 caller prepares a snapshot. The generic body still
cannot acquire unconstrained T. A symbolic caller with unknown T lends instead,
and its checked plan is not revised by specialization.

### Prepared-input boundary and native representation

Direct named calls retain their declaration-owned reference adjustment: a taking
opaque T receives a whole value, while a written taking-reference parameter may
create a child reborrow. Binding a function value to an ordinary explicit function
type selects that type's caller interface, not a new body or a source-rechecked
wrapper. For example, in a scope with a fixed available origin `'a`:

```vero
fn identity[T](move value: T) -> T { value }
let via: fn(move value: &'a mut I64) -> &'a mut I64 =
    identity[&'a mut I64]
```

An ordinary `via(parent)` prepares a child, then identity transports that already
formed descriptor unchanged. Direct `identity(parent)` transports the parent;
`via(move parent)` explicitly transfers it too. The first preserves the parent
slot but suspends conflicting access while the child lives. None changes the
checked generic body or manufactures independent authority. An abstract call
still requires its interface's exercise entitlement, not identity's weaker
concrete transport facts. A mutable descriptor-slot interface always requires
the original writable slot, never a fresh temporary.

Transparent callable aliases use their expanded interface types for preparation.
An explicitly reference-shaped interface can adjust before invocation; a symbolic
T caller without that shape keeps its checked whole-value plan. Neither aliases
nor views turn a descriptor with a fixed origin into a universally quantified
callback. Input-origin binders, free captured origins, and result relationships
must actually match.

Compatible native targets must share a complete checked machine-entry contract;
logical read equality does not equate the current value and pointer ABIs. A
canonical readonly-address read entry provides a correct baseline: a pointer to
a checked snapshot or to the lent source serves the same immutable, non-owning
body. Addressable temporaries, memory traffic, and indirect-call costs remain
unmeasured. Other representations or explicit checked-IR adaptations are allowed
only when observationally equivalent, preserving preparation timing, loans, and
cleanup. No guessed ABI bridge, hidden allocation, specialized source rechecking,
or stable public ABI is implied.

Callable bounds describe environment access separately from argument access:

```text
F: fn(move x: T) -> U          read environment, take argument
F: mut fn(x: T) -> U           exclusive environment access
F: move fn(move x: T) -> U     consume environment and argument
```

These are nonlending environment contracts: ordinary read, mutable caller-place,
or taking access to Self. Read preparation follows the caller-evidence rule in §2;
it may snapshot a proven-Copy environment, never invent an escaping storage origin.
Mutable access requires writable storage or usable exclusive access; consuming
access acquires the environment once. Explicit `(move callback)(...)` remains
available. Read-to-mutable-to-consuming compatibility requires the complete input,
result, and retention relationships to survive; it is not an upgrade rule for
lending results. A consume-only environment cannot satisfy repeated invocation.
Do not change invocation mode to make a body or subsequent use valid.

### Contextual closures and captures

Capturing closures have concrete anonymous nominal types. Expected callable
contracts may supply omitted parameter/result types and parameter passing modes,
including the same logical read mode under generic and concrete contracts.
Written annotations and modes must agree; a pretyped named function is not
rechecked as a contextual closure or silently ABI-adapted. Without sufficient
context, require missing parameter annotations; an unambiguous body may supply
the result type.

An omitted capture list infers read captures only: Copy when proved at declaration
checking, shared borrowing otherwise. Collect free bindings in first lexical-use
order, including uses in nested closures. Never infer ownership or exclusive
capture to satisfy mutation, extraction, or escape. Those needs require an
explicit complete list. An explicitly written list is exhaustive, even if empty;
reject undeclared captures and construct listed captures in written order.
Capture construction is a retention boundary, not invocation-time read
preparation. Its copy/borrow decision uses the closure declaration's facts and
stays frozen; callers cannot turn a borrowed capture into an owned snapshot.
Capture modes distinguish inspection, exclusive access, and ownership:

```vero
let larger = fn [limit](value: I64) -> Bool { value > limit }
var count = 0
var observe = mut fn [mut count](value: I64) -> Unit { count = count + 1 }
let take = move fn [move input]() -> Bytes { input }
```

An unmarked capture copies only when Copy is proved; otherwise it retains a
shared borrow. `mut name` retains exclusive access; `move name` owns the value;
`move mut name` owns writable captured storage. Unlike implicit parameter loans,
capture loans live with environment uses/cleanup. They never extend the
underlying validity: moving from an affine read parameter or capturing mutable
access without existing writable authority diagnoses. In particular, inferring
a read capture of an exclusive descriptor does not authorize `*descriptor`
mutation; do not invent an exclusive reborrow or descriptor transfer to repair
it. Explicit capture permissions must justify the operation.

For an anonymous `fn` without a declared or contextual reference receiver,
infer the least environment invocation mode its body requires under these capture
permissions. `mut fn`, `move fn`, and reference receivers explicitly constrain
access; they are not capture-all mutation/move markers.
Expected callable bounds check invocation compatibility without changing the
captures. Body bindings access capture referents under the resolved environment
authority.
Read invocation cannot mutate owned captures or exercise captured exclusive
authority. Mutable invocation cannot leave captured storage uninitialized;
consuming invocation may extract owned captures under §2's owned-field rules.
Capture bindings do not upgrade borrowed storage to ownership; repair still
requires the capture's writable permission.

Treat environments as records for origin constraints, copyability, relocation,
and destruction. Returning/storing a closure preserves captured dependencies.
No heap promotion, boxing, reference counting, or owner lifetime extension
makes it escape. Generic storage and named callable records remain available;
concrete opaque callable returns also hide an anonymous environment without
erasing its contracts.

Higher-ranked origin contracts use an explicit binder for bounds and pointers:

```text
F: for['call] fn(value: &'call T) -> &'call T
for['call] fn(value: &'call T) -> &'call T
```

The requirement holds for every fresh invocation origin satisfying input
well-formedness and explicit binder bounds, not just one observed call. Check
the body with fresh rigid origins; prove output well-formedness under those
assumptions. It cannot retain invocation-local references in longer-lived
captures or storage. Fixed external origins are independently declared.

Named function origin binders remain universally quantified when taking the
function as a value; explicit origin specialization produces a fixed instance,
not a universal callback. Elided origins in function-pointer/callable signatures
and closure input types use the ordinary input/output elision rules and introduce
invocation binders. Explicit named free origins remain fixed. A closure's capture
origins are not output-elision candidates. A local explicit `'_` result origin
may be inferred from its captures/expected type, without extending those loans.

```vero
let identity_ref: for['a] fn(value: &'a I64) -> &'a I64 = ref_identity[I64]

# In a scope declaring 'saved:
let fixed = fn [piece](value: &I64) -> ByteView['saved] { piece }
# fixed cannot satisfy a callback promising output from every input origin.
```

Copying a captured shared view can return its declared external origin:

```vero
fn example['saved](piece: ByteView['saved]) -> U64 {
    let forward = fn [piece]() -> ByteView['saved] { piece }
    forward().len()
}
# Invalid without a declared or contextual lending receiver:
# let bad = fn [move input]() -> ByteView['_] { input.view() }
```

First-order origin-polymorphic calls are included; nested higher-ranked callables
and polymorphic type quantification are not. Captured external origins remain
separate from invocation borrowing.

### Reference receivers and environment lending

Methods, named callable records, and anonymous environments use the same ordinary
reference-receiver relationships. A lending callable writes its receiver first:

```text
F: fn(self: &Self) -> ByteView
F: fn(move self: &mut Self) -> ByteViewMut
F: for['env, 'input] fn(self: &'env Self, input: ByteView['input])
    -> Pair[ByteView['env], ByteView['input]]
```

Self denotes the implementing callable type in a bound, the anonymous environment
in a closure, or the hidden concrete type in an opaque return. The receiver is
supplied by invocation: callers write `callback()`, not `callback(&callback)`.
Explicit lending receivers use shared references or taking exclusive references;
`move self: &mut Self` grants ordinary exclusive referent access, not ownership
of the environment. Nonlending forms keep the existing fn/mut fn/move fn shorthand.
Reject redundant environment modifiers alongside an explicit receiver. An
ordinary function-pointer type has no environment Self; use an ordinary explicit
parameter for a pointer to a named receiver method instead.

```vero
fn viewer(move input: Bytes) -> impl fn(self: &Self) -> ByteView {
    fn [move input](self: &Self) -> ByteView { input.view() }
}
```

Receiver adjustment borrows actual callable storage, even if the environment is
Copy. It may copy the prepared reference descriptor, not snapshot the environment
and lend from that temporary. An owned environment is movable before invocation;
its returned view keeps the receiver loan live. Shared results prevent conflicting
mutation, replacement, movement, and destruction. Exclusive results also suspend
conflicting shared access. Mutable receiver adjustment uses the same reservation
and activation rules as ordinary methods. No self-reference, pinning, allocation,
or lifetime extension is introduced by lending.

The receiver's ordinary input well-formedness supplies Self: 'env for each
permissible invocation. Retain exact-one-explicit-input-origin output elision,
including an explicit receiver; hidden capture origins are not candidates and
there is no receiver priority. Multiple input origins require a named result
relationship. Independent environment/input results retain their own origins and
capabilities rather than a synthetic common lifetime.

An expected declared lending interface may supply an omitted receiver contract,
without introducing an unwritten user-visible self binding. Do not infer lending
from a body's escape needs. Receiver access never enlarges capture construction
or binding permissions: mutable Self cannot bypass an immutable owned capture or
a shared capture's readonly clamp. Consuming invocation cannot lend storage it
destroys; it may return owned captures or independently valid external descriptors.

A named record's ordinary `call` method satisfies the matching receiver/access,
origin, entitlement, and result contract, including reference-receiver lending.
Hidden representation expansion cannot change elision or turn its fixed external
origins into invocation binders. Abstract calls retain the interface's minimum;
a private body returning an external view does not remove a publicly permitted
environment dependency.

### Concrete opaque callable returns

Accept a return-position opaque callable whose representation is one hidden
concrete type, not a caller-chosen type or an erased interface. The closed form
is `-> impl fn(value: I64) -> Bool`; `mut fn` and `move fn` describe the public
environment requirement in the same way as callable bounds.

```vero
fn above(limit: I64) -> impl fn(value: I64) -> Bool {
    fn(value) { value > limit }
}
```

Expose the callable's argument/result types, logical modes, invocation origins,
and declared bounds. The hidden environment does not expose Copy merely because
its private representation is Copy. For each opaque return position and generic
instantiation, all paths producing that position have the same concrete type;
Never paths supply no competing type. Distinct closure literals do not become
one type just because their callable signatures agree. Native specialization
uses the concrete representation; no boxing, heap allocation, reference counting,
or vtable is required by opacity.

Write permitted hidden dependencies as `impl['saved, T] fn(...) -> ...`:
the optional mixed list names existing origin and type parameters, introducing
no binders. Origin entries authorize retained references/views for those origins;
type entries authorize retained owned families of T, including aggregate
occurrences. Listing T is not a Copy, borrow-free, or static bound. An explicit
captured `&'a T` uses the declared 'a dependency and implied T: 'a validity; it does
not need a redundant T entry solely because T is behind that loan. Signature
mentions and code specialization do not automatically authorize owned T capture.
A closed form permits no nonstatic captured origins or unlisted owned parameter
families. Static borrows still preserve their actual capability graphs.

```vero
fn forwarder['saved](piece: ByteView['saved])
    -> impl['saved] fn() -> ByteView['saved] {
    fn [piece]() -> ByteView['saved] { piece }
}
fn once[T](move value: T) -> impl[T] move fn() -> T {
    move fn [move value]() -> T { value }
}
```

The list is permission, not evidence of actual presence, multiplicity, DATA,
representative loans, or peer independence. Actual construction transports those
facts and readonly/suspension restrictions. Generic bodies justify every capture
under declaration facts; capturing a local T parameter's slot cannot escape even
when T: 'static. Type-family capture also transports ordered cleanup authority and
effects, including writes through caller-reachable slots and changed contents when
an uninvoked environment dies. Outlives evidence alone does not establish harmless
destruction. Unsupported family effects diagnose rather than requiring Copy for
all opaque factories.

External capture dependencies and fresh invocation binders are separate:
`impl['saved] for['env] fn(self: &'env Self) -> ByteView['env]` may hold saved
borrowing while lending its owned state. Listed origins/type families remain
independent. Proving the opaque value outlives a use region requires validity of
every permitted retained dependency there; listing 'saved alone is not the
assertion Hidden: 'saved. Invocation-output elision never infers hidden capture
permissions or extends their lifetime.

Publish the opaque family's checked variance from its hidden stored representation
and public ordinary argument/result and invocation-domain requirements, not from
capture-list membership. Treat the distinguished receiver's Self as the environment
being adapted, not an independent contravariant input; check receiver access and
its invocation domain directly. Nonreceiver type occurrences follow ordinary
variance. This public property grants neither field access nor Copy; changing a
hidden representation can change variance and thus break callers. Infer once
under declaration bounds, not from favorable instantiations.

Allow opaque callable leaves within ordinary return-type applications, such as
`Result[impl['saved] fn() -> ByteView['saved], IoError]`. Each syntactic opaque
position has its own hidden identity per declaration and generic instantiation.
All producing paths for that position agree on one concrete type; an error or
Never path supplies no alternative for an absent position. Nested constructors
do not erase dependencies, introduce dynamic sums of closure types, or allocate.
Factories, including unused ones, are checked once; specialization substitutes
checked representation and proofs without rechecking source.

Opaque field/alias types, argument-position opacity, general opaque trait returns,
and trait requirement opaque returns remain outside this surface. Lending opaque
callables use the same reference-receiver contract as named records and closures.

## 8. Cleanup and fallible completion

Ordinary exits, including return, `?`, break, continue, and replacement, destroy
initialized owners exactly once. Transferred results and moved bindings are
excluded. Every affine value and every value of a `#[must_use]` nominal type
must be bound, propagated, returned, or explicitly operated on. Result carries
that marker even for Copy payloads. The marker propagates through record/enum
fields and transparent aliases; wrapping does not erase it. The nominal attribute
syntax and diagnostics are specified in §1. MustUse does not change Copy eligibility
or add cleanup; `#[no_copy]` independently controls affinity.
A semicolon does not silently handle a must-use value.

Cleanup order is defined:

- Locals: reverse declaration order.
- Taken parameters: after locals, reverse parameter order.
- Record fields: declaration order, skipping transferred/absent fields on each path.
- List elements: ascending index order.
- Closure captures: written list order, or first lexical-use order for an inferred list.
- Unbound temporaries: reverse completion order at the end of the full expression.

Prepared operands are retained through invocation, result preparation, or the
early exit that prevents invocation. Unwind the interleaved lexical and
expression cleanup regions from innermost to outermost, with the above order
inside each region. A nested argument block's locals therefore clean up before
operands prepared outside that block; active expression temporaries clean up
before earlier locals in the enclosing lexical region. Taken parameters belong
to the outer function region. Borrow last use is not destruction. Returning an
owned value transfers it before source cleanup. Traps, allocator termination,
host panic, and process termination do not unwind and promise no cleanup.
On the hosted route, defined traps use status 70 and a best-effort source-located
message. Process status and diagnostic transport are hosted policy, not requirements
on a future embedding or freestanding runtime.

`Drop` is a reserved compiler-recognized trait. A defining module may supply
one `drop(mut self: Type) -> Unit` implementation, checked as ordinary code.
Generic Drop must cover every instantiation under exactly the nominal type's
bounds; no extra Copy bound, conditional or specialized implementation changes
its affinity. For example `impl['a, T] Drop for Wrapper['a, T]` inherits Wrapper's
bounds. It makes the type affine and runs before automatic field cleanup. It
cannot be called explicitly, consume self, move out fields, or return an error.
It may replace fields with valid initialized values, including through replace.
Cleanup temporarily has writable authority even for an immutable owning binding.
A trap in drop terminates hosted execution without unwinding; there is no
double-unwind mechanism.

A retained partial record has no parent hook to run; cleanup destroys only its
currently initialized descendants, including on whole overwrite and early exit.
Return acquisition precedes this cleanup, which must remain compatible with the
frozen result and surviving caller storage. A remaining guard can exercise an
external parent suspended by an extracted child; sibling storage disjointness does
not make that cleanup safe. Unknown-family cleanup retains ordered effects rather
than acquiring a Copy-only exemption.

Destruction is an implicit use. A custom destructor conservatively uses the
whole value, including borrowed referents; those dependencies remain valid
through its call. Generated field-only cleanup does not dereference plain
borrow descriptors. Generic cleanup retains the obligations of its substituted
type. Do not end loans merely because explicit source reads ended.

Fallible flush, finish, close, and commit remain ordinary explicit operations.
Dropping a resource does not certify successful completion. A consuming finish
controls resource cleanup on both branches and consumes the caller's capability
unless it explicitly returns a still-live resource. Neither consumption nor an
error proves successful external release, completed output, or durability.
Returning ownership with an error is not proof that it is still live or retryable:
close can release a handle before reporting failure. Retry requires an API
guarantee of a valid live state, whether the operation borrows or returns the
resource. Native close handling must obey the target's actual release/interruption
contract; never blindly retry a possibly released descriptor. `#[must_use]` does
not enforce successful completion. No implicit asynchronous completion is
inferred from call return, cancellation, or drop.

## 9. Numbers and bit operations

Provide `I8`, `I16`, `I32`, `I64`, `U8`, `U16`, `U32`, `U64`, `F32`, and `F64`.
Signed integer bit interpretation is two's complement. Bool is not numeric.
No mixed-type numeric operations or implicit numeric conversions are introduced.
Each named function body, including its local closure bodies, is one local
inference region. Later uses/assignments and declared call signatures constrain
earlier numeric literal bindings; do not inspect other function bodies. Solve
those constraints before defaulting unconstrained integers to I64 and floats
to F64. `let x = 1; use_u8(x)` infers U8; inconsistent I64/U8 uses diagnose.
Bindings keep one type, not a type per use. Type annotations fix it immediately.

Integer literals are mathematical values until selected. Context may choose
an integer or floating type; this is literal typing, not conversion of a runtime
value. Reject an integer literal outside its selected integer range. Unary
negation of a literal, with harmless parentheses, participates before range
checking (`-(128)` can be I8 minimum). A minus is a prefix operator, not part
of the literal token: `-1.wrapping_add(2)` means `-(1.wrapping_add(2))`, while
`(-1).wrapping_add(2)` calls the method on negative one. Negating an already typed I8 minimum
still traps. Support decimal, `0x`, `0b`, and separators only between digits.

Floating literals use decimal digits with a fractional part or exponent:
`0.1`, `1.0`, `1e3`, `1.5e-2`. Require digits on both sides of a decimal point;
`.5` and `1.` are not floating literals. Exponent signs are permitted. Round
the mathematical literal directly to the selected format, nearest ties-to-even;
ordinary inexact literals are valid. Diagnose finite literals rounding to
infinity; underflow rounding to signed zero is valid. Explicit library constants
construct infinity and NaN.

For integer operators:

| Operation | Meaning |
|---|---|
| `+ - *`, signed unary `-` | Exact result; trap if unrepresentable |
| `/` | Truncate toward zero; trap on zero or signed MIN / -1 |
| `%` | Dividend-signed remainder; trap only on zero |
| Signed MIN % -1 | Zero, even though the quotient is unrepresentable |
| `&`, `|`, `^`, `~` | Fixed-width bit operations |
| `<<`, `>>` | Checked count; left discards high bits, signed right sign-extends |

Unsigned unary negation diagnoses. Shift counts may be any integer type;
negative counts or counts at least the left width trap. This explicit operator
contract does not authorize general mixed-type arithmetic. `try_shl/shr` return
a typed error; `wrapping_shl/shr` and rotates reduce a nonnegative count modulo
width. Left shift is a bit operation, not checked multiplication.

Primitive methods `try_add/sub/mul/div/rem/neg` report `NumericError` rather
than trap for arithmetic failure. Wrapping add/sub/mul/neg reduce modulo width;
saturating versions clamp. Explicit wrapping division maps MIN / -1 to MIN;
saturating division maps it to MAX; neither makes division by zero valid.
Numeric errors distinguish overflow, zero divisor, out-of-range conversion,
invalid shift, and inexact conversion.

`U8.from(x)` traps unless an integer value is representable;
`U8.try_from(x)` returns a range error. `wrapping_from` reduces modulo width;
`saturating_from` clamps, including negative-to-unsigned inputs. Equivalent
operations exist for each integer destination. Bool conversion is not numeric.

Floating point uses IEEE binary32/binary64, nearest ties-to-even, gradual
underflow, signed zero, infinity, and NaN. Float operators are `+ - * /`, unary
minus, and comparisons; `%` and bitwise operators are integer-only. Floating
operations do not trap for these values. Comparisons follow IEEE behavior. No
implicit reassociation, fusion, or fast-math relaxation is permitted; `mul_add`
requests fusion. NaN payloads are not a portable contract.

| Conversion | Spelling and failure |
|---|---|
| Integer to float | `F32.round_from(x)` permits nearest rounding; `try_from` requires exactness |
| Float to float | `round_from` rounds, permitting overflow to infinity; exact `try_from` reports OutOfRange for finite overflow or Inexact for precision loss/NaN |
| Float to integer | `from_trunc`/`try_from_trunc` truncate toward zero, then check finiteness/range; trapping/typed OutOfRange respectively |
| Exact float to integer | `try_from` rejects nonfinite/out-of-range values and reports Inexact for an in-range fractional value |

Exact conversions with floating destinations preserve signed zero and same-signed
infinity; NaN cannot satisfy exactness. Integer destinations have no signed zero:
exact float-to-integer conversion accepts either floating zero as integer zero,
and rejects infinity/NaN as out of range. There is no implicit float/integer conversion or
unchecked backend cast. Targets unable to preserve these contracts diagnose
rather than relax them.

Operator precedence, high to low: postfix calls/fields/`?`; prefix operators;
`* / %`; `+ -`; shifts; bitwise `&`; `^`; `|`; comparisons; `&&`; `||`.
Comparisons do not chain. The formatter parenthesizes bitwise/comparison mixtures
for readability. Equality applies to primitive Bool/numeric values; user value
equality is an explicit trait method, not implicit field traversal or pointer
identity.

## 10. Bytes and validated text

`Bytes` and ByteView represent arbitrary bytes; they imply no text validity.
`Text` owns valid UTF-8 bytes behind private fields. `TextView['a]` borrows valid
UTF-8 bytes. These are library contracts over the same ownership/origin model.

`"é"` is a static TextView, validated at compilation. `b"é"` is a static ByteView
of its UTF-8 encoding; byte literals additionally permit arbitrary `\xNN` bytes.
Neither allocates. Keep the existing escapes; do not interpret source literals
through locale or normalization. Conversion to byte access is explicit
`.as_bytes()` and creates a constant-time borrowed descriptor.

Lengths and offsets count bytes, not characters. `.len()` is O(1) and returns
U64 for both text and bytes. Text has no constant-time character-indexing claim.
`.count_scalars()` scans explicitly. Grapheme segmentation, normalization, and
replacement decoding are separate library operations.

`TextView.validate(view)` scans once, allocates nothing, and returns either a
TextView with the same source origin or Utf8Error. Report the first invalid
sequence's starting byte offset, including a truncated final sequence. Reject
overlong encodings, surrogates, and values beyond U+10FFFF. Already validated
text is not silently rescanned.

`Text.from_bytes(move bytes)` validates without copying and returns Text or an
InvalidText error owning the rejected bytes and validation error. `into_bytes`
consumes Text and transfers its storage. Explicit copy constructors allocate.
Raw mutable byte access is not exposed from Text. Appending validated text
preserves UTF-8 without rescanning existing content.

Byte slicing checks bounds. Text slicing also checks UTF-8 boundaries at both
endpoints without scanning the intervening text. `.try_slice` returns bounds
or boundary failure; `.slice` traps on either. No implicit text allocation,
index cache, normalization, or lossy decoding repairs invalid input.

## 11. Errors, hosted entry, and I/O

Result and Option are ordinary generic library enums. Result construction uses
explicit Ok/Err; success is not implicitly lifted. `?` takes a Result value,
extracts success, or returns an error of exactly the enclosing error type.
This is an explicit consuming operation; it cannot take affine payloads from a
read-borrowed Result. Error conversion is an ordinary match or `map_err` call,
not an implicit union, allocation, universal boxed error, or exception.

Payload-variant and record constructors may be statically resolved callable
values. Record arguments follow field declaration order; constructor values obey
ordinary construction visibility. Variants without payloads remain enum values
when named. Callable signatures derive from declaration binders and owned
payload/field contracts: taking acquisition remains taking under generic
substitution, even when a concrete payload can copy. They create no bound-method
environment or
implicit adaptation. An ordinary consuming `map_err` acquires the Result and
callback environment, permitting consuming invocation. It invokes the callback
once, with a taking error argument, only on Err; Ok forwards its success owner
unchanged and cleans up the unused callback. Callback/environment cleanup follows
the ordinary rules.

```vero
let input = io.read_file(path, limit).map_err(AppError.Input)?
```

This explicitly chooses the error adapter. A consuming match remains available
when reporting, recovery, or application policy requires more than conversion.
Adapters do not add implicit From conversion, error unions/erasure, or success
lifting.

Library errors preserve actionable structured causes. An I/O error identifies
operation and native error category/code without requiring an allocated message;
a file limit, UTF-8 failure, capacity error, and parse error are not all IoError.
Do not retain or copy path/input bytes unless the declared error owns them.
Fallible allocating operations report allocator refusal/capacity overflow;
infallible conveniences may terminate. OS process termination is not recoverable
through an allocation-result promise.

Hosted `main()` has no parameters and returns Unit, I64, Result[Unit, E], or
Result[I64, E]. E may be any closed, sized value whose actual embedded borrows
are static, including static references/views, scalars, records, enums, and owned
containers. A wrapper is not required solely to hide a static descriptor. A type
bound alone does not prove that a borrowed value comes from static storage. Unit success exits zero; I64 success must be 0–255 or trap
with status 70. Err exits one after normal cleanup. Generated reporting is
best-effort, nonallocating, and names the qualified error type plus its outer
variant for an enum; non-enum errors get only the type name. It does not format
payloads or invoke user methods. Applications choose richer reporting explicitly.
Drop the returned error after reporting. Reporting failure does not change the
selected status, but a trap during Drop terminates with trap status as usual.

The standard library owns I/O names, argument access, errors, and writer
abstractions; public free functions are not permanently compiler-reserved
operations. The compiler owns only necessary checked primitives and trusted
runtime boundaries, identified before lowering. `check` executes no build or
user initialization code.

Keep exact-byte and decimal-plus-LF flushed print conveniences. Exact output
and flushing are success guarantees, not atomicity guarantees. A printing error
may follow partial output or a failed flush after all bytes were written; it
provides no retry offset, so retrying the original input may duplicate output.
Also provide
explicit owned writers and buffered writers. `buffered(writer, capacity)` takes
its writer and is fallible; allocation failure returns the still-valid underlying
writer in its error.
Their contracts distinguish:

- `write(input) -> Result[U64, WriteError]`: accepted count, possibly a prefix.
- `write_all(input) -> Result[Unit, WriteError]`: all accepted or an error carrying
  the cumulative accepted count for this input.
- `flush() -> Result[Unit, IoError]`: success drains pending bytes downstream and
  the underlying flush succeeds; failure retains the unaccepted suffix and any
  underlying pending state for another flush.
- `finish()`: consuming fallible completion, including required close.
- File synchronization: explicit durability operation, not flush or drop.

WriteError contains a cause and `accepted: U64`, bounded by this invocation's
input length on either write form. Acceptance includes bytes stored in a live
writer buffer, not only those submitted to the OS. A primitive failed syscall
with no progress reports zero; a buffered failure after acceptance reports that
progress. Nonempty zero-progress writes produce a NoProgress error, not an
infinite write_all loop. Empty writes succeed with zero.

When a buffer retains accepted bytes, it copies them into owned storage rather than
retaining a temporary caller view after the call. Direct downstream writes need
no intermediate buffer copy. A buffer may flush when full. At each layer, submission
means acceptance by the next writer, not necessarily by the OS. Retain only the
suffix that the next writer has not accepted; that writer owns any accepted bytes
still pending in its own buffer. For nested buffers, an inner acceptance of six
out of eight bytes leaves two in the outer buffer, not eight or zero.

After a write/write_all error, the caller may retry only the unaccepted input suffix
while the writer remains alive, not the original input. Previously accepted bytes
remain the writer's responsibility until flushing or declared discard. A repeated
flush drains retained state and retries underlying flush even when the outer
buffer is empty; it does not invite resubmission of caller input.

Dropping a standard buffer **does not initiate flushing**: discard its pending
bytes and ordinarily destroy the underlying writer. Standard owned sinks release
handles best-effort; a user-defined underlying writer retains its declared cleanup
effects. Consuming finish failure performs its specified cleanup/release attempt
and leaves no usable writer unless the error explicitly guarantees a live returned
resource. It does not promise successful external release, and an error owning a
released representation cannot make retry safe.

Provide scoped buffered-resource helpers as ordinary library APIs. On callback
success, explicitly complete the resource and return the callback's success only
if completion also succeeds. On callback failure, the helper does not initiate
flushing or commit: discard pending buffer contents and perform the resource's
specified cleanup. Already-emitted bytes are not rolled back. If completion fails
after callback success U, ordinarily destroy U unless the declared error explicitly
returns it; its destructor effects do not disappear when success is withheld.

Typed errors preserve the first failed requested stage as the primary callback or
completion cause and relevant progress. If subsequent explicit release also reports
failure, retain it separately without allocating to package the error. Best-effort
cleanup errors do not replace the primary typed cause; traps retain the termination
policy in §8. These helpers add no flushing/commit policy to Drop; user-defined
cleanup still follows its ordinary checked effects. Returning a recoverable
resource requires an explicit validity guarantee.

Callback results cannot retain borrows of owned storage the helper destroys.
Independently valid external results remain allowed, but their loans must also be
compatible with completion and cleanup effects on external referents. Merely
pointing outside the writer does not establish that compatibility. Durability
remains a separate explicit choice.

Argument indexes and read limits use U64, like collection counts. Reject limits
unaddressable on the target without truncation. Decimal unsigned printing covers
the full U64 range with the same LF/flushing contract as signed printing. Reads
cap accepted bytes and detect excess; the cap alone is not a claim about peak
allocation or downstream growth.

## 12. Checked representation and validation

One checked program carries declaration/nominal identities, symbolic types and
bounds, logical parameter modes, checked caller preparations and invocation
entitlements, origin substitutions, storage projections,
initialized state, loan identity/authority/lineage, embedded loans, callable
captures and call access, cleanup uses, and resolved operations. Lowering must
not reconstruct these facts from source spelling or erase them before their
obligations have been discharged.

A next-core implementation is complete only when the real entry points exercise
the combined contracts. Permanent conformance cases should cover at least:

| Program relationship | Required outcome |
|---|---|
| Owned writable parameter modifies and returns its buffer | Same owner transfers; no clone; local writability does not change caller compatibility |
| Nested read during mutable function/method argument preparation | Accept when the read ends before activation; preserve evaluation order |
| Prepared mutable call with retained overlapping borrow or receiver-invalidating argument | Reject; Copy does not erase embedded dependencies |
| Abandoned call / cleanup during argument preparation | No invocation; preserve acquisition and ordered cleanup effects |
| Finite type-changing recursive specialization | Accept proved finite closure; reject unbounded growth |
| Static descriptor versus a wrapper containing it as entry error | Same validity requirement; no arbitrary top-level descriptor exclusion |
| Generic/concrete read callable composition | One read interface; caller-evidence snapshot/lend; no body upgrade |
| Generic read parameter returning reference to implicit slot | Reject for every specialization |
| Abstract callback given a suspended descriptor | Reject missing exercise entitlement; pure concrete transport may remain valid |
| Explicit reference getter returning field/element | Preserve incoming origin |
| Copying a descriptor-valued field | Preserve referent, not container-slot, origin |
| List/record storing a view from a shorter owner | Reject any use after owner end |
| Generic identity/push of a borrow-containing value | Preserve embedded obligations |
| Shared child of exclusive reference | Parent writes blocked until child ends |
| Exclusive child or disjoint peer outputs | Enforce suspension/disjointness and resumption |
| Replaced exclusive slot and returned child | Preserve checked lineage; suspend replacement parent |
| Plain match versus match move/mut | Inspect, consume, or exclusively access as declared |
| Value versus reference-operand matching | Copy proved value payloads; lend view payloads from actual referent storage |
| No-copy nominal without Drop | Transfer, reject duplication/Copy bounds, retain ordinary destructuring and field cleanup |
| Owned record-field transfer / exact-hole repair / missing ancestor | Retain sibling places; reject whole partial use and projection through a moved ancestor |
| Conditional field ownership at join or loop backedge | No repeated extraction; cleanup/overwrite destroys each present owner exactly once |
| Extracted child versus remaining guard cleanup | Preserve caller-slot anchors, lineage, and ordered effects; reject incompatible cleanup |
| Fresh owned temporary field versus borrow into temporary | Transfer owner with valid dependencies; no temporary lifetime extension |
| Early ?/break/continue after prepared owning operands | Correct continuing state and cleanup |
| Destructor reads a borrowed field | Owner survives through cleanup use |
| Contextual closure parameters and read captures | Preserve expected logical modes; no inferred ownership/exclusivity repair |
| Closure captures/call modes/escaping result | No erased borrow, hidden heap, or repeated consume-only call |
| Concrete / nested opaque callable return | One hidden type per position; complete origin/family dependencies and cleanup; no lifetime extension |
| Callable receiver lending versus external descriptor forwarding | Retain actual environment only when permitted; preserve independent external origins |
| Owner/shared-view origin adaptation versus mutable-slot reinterpretation | Accept justified structural variance; reject changed continuing slot contracts |
| Higher-ranked callable adaptation with weaker input-implied bounds | Reject widened invocation domain lacking source requirements |
| Trait member collision / scoped specialization | Explicit qualification; declaration-owned binder vectors |
| Abstract exclusive outgoing descriptors | Prove interface minimum; do not export stronger private facts |
| Higher-ranked callback tries storing invocation-local borrow | Reject |
| Recursive owned tree versus infinite inline layout | Accept finite indirection; reject infinite representation |
| Try-push allocation failure / consuming error recovery | Owner/contents/capacity unchanged; exactly one branch-qualified item owner; nonallocating packaging, no item destruction |
| Integer boundary, MIN / -1, MIN % -1, negative shift | Defined trap/result/zero behavior |
| Invalid UTF-8 and text slicing boundary | Defined error, no replacement or hidden scan |
| Custom application entry error / broken buffered output | Typed handling and explicit completion semantics |
| Scoped completion / resource returned on error | Success follows completion; retry requires a live-state guarantee |
| Nested buffered writers after partial acceptance / failed inner flush | Each layer owns its accepted bytes; repeated flush never duplicates caller input |
| Completion failure after callback success | Ordinary success-value cleanup and external-loan effects remain checked |
| Later local List/Result component constraints | One type per binding; unresolved/conflicting constraints diagnose |

These are semantic obligations, not a soundness proof. Qualification uses
independently specified results, invalid counterparts, native execution, and
source-located diagnostics. Formatting and structured diagnostics use the same
parsed/checked authority.

### Combined design reviews before dependent implementation

Logical reads, prepared-input callables, reference-preserving matching, nominal
no-copy, bounded owned-record field transfers, origin-only variance, receiver
lending, and dependency-bounded opaque returns above are accepted combined
contracts, not delivered compiler support or proof of an optimal whole language.
The prior blanket invariance and named-record
lending limits are not compatibility commitments. Implementation must preserve
invocation domains, actual capability graphs, and ordered cleanup effects; a
missing proof or unsupported representation diagnoses honestly.

Reopen an affected contract when a concrete counterexample or workload shows an
unjustified restriction, authority gap, or unacceptable cost. Record that change
at this owner before dependent implementation; unrelated investigations do not
block settled work.

### Investigations, not accepted conveniences

An allocation-preserving consuming reset to a fresh empty collection state may
reduce retained-origin bookkeeping. This is not a privileged `clear()` rule or
an accepted automatic loan-release effect. Before adopting an API, establish how
it destroys elements under their old obligations, rejects live element borrows,
preserves allocation, and rebinds only justified origins without arbitrary element
retyping. Ordinary `clear()` retains the typed dependency contract in §3.

Exposure-specific readonly adaptations through invariant components and broader
opaque surfaces remain deferred as specified in §§3 and 7. These scope boundaries
do not justify rejecting the ordinary origin adaptation, lending, or nested
callable returns accepted above.

### Deliberate boundaries

This core defers self-reference/pinning, dynamic/indexed partial moves, implicit
erased callables, nested higher-ranked callable types, trait specialization/objects,
source foreign/raw access, concurrency, and external asynchronous retention.
These are scoped omissions, not claims that safe coherent designs are impossible
or unwanted forever. Unbounded inline layout and unbounded native specialization
remain actual rejection conditions. Do not silently approximate unsupported
relationships. Future external operations must keep access outstanding
until actual completion; cancellation/drop alone cannot imply quiescence.

The contract is ready to guide implementation of the scoped core, not a claim
that all systems-language design is settled. Algorithm choice, internal layouts,
specialization strategy, and runtime implementation remain flexible within the
observable rules. Qualification must verify them; it may reveal contract issues
that require explicit correction rather than compatibility workarounds.
