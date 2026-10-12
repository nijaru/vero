# Implemented language subset

This reference describes the implemented CPU subset. The language is unstable
and incomplete; [core-design.md](core-design.md) specifies the accepted core
being implemented. Unsupported forms produce diagnostics.

## Source and declarations

Source is UTF-8. Identifiers use ASCII letters, digits, and underscores, with no
leading digit. `#` starts a line comment, except for the exact nominal attribute
`#[must_use]`. Other `#[...]` forms currently remain comments, including
`#[no_copy]`; they do not enforce affinity. The accepted core reserves these
forms for checked nominal attributes and diagnostics, but support is pending.
Braces delimit blocks; indentation has
no meaning. Newlines or semicolons separate statements. A final expression is
a block's value even with a trailing newline; a semicolon discards that value.
Use parentheses to continue a multiline expression.

`vero fmt SOURCE` prints a formatted copy of one parsed file. `--check` exits 1
when layout would change; `--write` replaces that file after successful parsing
and staging. The two flags conflict. It does not load imports, type-check bodies,
or invoke native tools. Malformed syntax produces the ordinary source-located
parser/lexer diagnostic and leaves the input unchanged.

Formatting uses four-space indentation and LF line endings, retains comment text,
literal spellings, explicit semicolons, and expression newline boundaries, and
collapses blank lines. It lays out blocks and declaration members without
reordering written fields or arguments. Bitwise/shift operands of comparisons
are parenthesized, as are comparison operands of bitwise operations; existing
whole-expression parentheses are not added again. It does not introduce
line-width-based wrapping. Replacement follows symlinks to a regular file,
preserves permission bits, and detects changed contents before installation; it
is not a concurrent editor lock.

```vero
fn write(input: ByteView) -> Result[Unit, IoError] {
    print_view(input)
}

fn main() -> Result[I64, IoError] {
    var data = bytes()
    data.push(75)
    write(data.view())?
    Ok(0)
}
```

Functions have explicit parameter and return types. Declaration headers allow
newlines through their types and `where` bounds, up to the body. An alias target
may start after a newline and continue through a qualified name or type arguments;
a newline after its complete target and bounds ends that declaration. `let` binds
immutable storage; `var` permits assignment and exclusive mutation. Type annotations
are optional when the initializer or local type/origin constraints supply
an unambiguous type. Missing List/Result components may resolve from later local
insertions, assignments, or declared call contracts. Each binding keeps one type;
conflicting or recursively infinite constraints diagnose, and unresolved components
require an annotation. Only numeric literals have default types. Named interfaces
remain explicit. `return value` exits early; `return` returns `Unit`.
`()` is the unit value.

Sequential declarations may shadow a name in the same block, including with a
different type. The initializer sees the previous binding: `let n = n + 1`
introduces a fresh binding only after evaluating its RHS. Shadowed owners keep
their ordinary lexical cleanup and any retained loan dependencies; shadowing
neither replaces nor destroys their storage. Names within one parameter list or
one complete destructuring pattern must be distinct, except anonymous `_` leaves.

Records and variants are nominal:

```vero
pub struct Row { pub start: I64, pub end: I64 }
pub enum Error { Invalid(I64), Empty }
```

Construct records with named fields, such as `Row { end: 3, start: 0 }`.
All fields must occur exactly once; initializer evaluation follows written
order. Construct variants with `Error.Invalid(2)` or `Error.Empty`.
Record fields are private to their defining module unless individually `pub`.
Exporting a record does not export its representation; external construction
requires every field to be accessible. Public enum variants are accessible
through the exported enum. Public fields, function signatures, and variant
payloads cannot expose private nominal types. Private fields may use private
types inside an exported opaque record.

Borrow-free nominal types may recurse through `List`, including mutually
recursive records and enums. Inline fields and variant payloads must have finite
layout. References to these owned trees use ordinary loan rules; references
which recursively contain further descriptors, and owned recursive schemas with
borrowed components, remain unsupported. Custom Drop hooks run for every actual
node, before its fields and ascending list elements, within the supported
borrow-free, shared-borrowing, or finite owned exclusive contracts below.

Transparent aliases use `type Buffer = Bytes` or `pub type Items = List[Bytes]`.
They introduce no new type identity, conversion, copyability, or cleanup exception.
Forward references and imported aliases resolve in the defining module;
recursive alias expansion diagnoses even through references or containers.
Aliases to records and enums also work in construction and patterns, preserving
field privacy and any fixed origin arguments. Public aliases cannot expose
private nominal identities.

Aliases can declare origins: `type Ref['a] = &'a I64`. Applications specify
all origin arguments, including local `'_` inference. Constructors and patterns
infer alias origins from the surrounding type or supplied values; unconstrained
arguments diagnose. Value applications can also specify the full vector, as in
`Family['static] { tag: "A" }`, `Choice['_].Full(value)`, and
`let Family['_] { tag } = value`. Brackets follow the declaration name, before
fields or a variant name. The same syntax works for nominal types and enum
patterns; aliases to `Result` support qualified `.Ok` and `.Err` constructors
and patterns. Explicit arguments remain invariant with the surrounding type,
including phantom parameters; `'_` may infer from context or actual suppliers. An alias can add bounds after its target, such as
`type Gate['a] = I64 where 'a: 'static`. These obligations survive nested
expansion and unused parameters: inputs assume them, outputs prove them, and
local uses check them. Input-origin elision considers only the expanded type,
not unused alias arguments.

Aliases also accept rigid type parameters and mixed type/origin vectors in
written declaration order:

```vero
type Identity[T] = T
type Fallible[T, E] = Result[T, E]
type Ref['a, T] = &'a T where T: 'a
fn read['a](value: Ref['a, I64]) -> I64 { *value }
```

Alias applications in declaration types and function signatures require explicit
type arguments. Local alias annotations, constructors, and patterns can omit the
vector or use `_` in a type slot and `'_` in an origin slot. Initializers, later uses, and expected constructor
results constrain these arguments, for example `let n: Identity[_] = 7` or
`var items: Identity = list(); items.push(7)`. Repeated parameters must agree;
unused or otherwise ambiguous arguments diagnose. Member lookup still needs a
known target type; an unknown identity-alias argument cannot guess a member's
namespace from its name. Nested aliases substitute checked type templates,
not source bodies. Substitution preserves the actual type's borrowing, affinity,
MustUse obligations, and destruction. A `T: 'a` bound requires its embedded
borrows to remain valid throughout `'a`, even when T disappears from the target.
Erased type arguments still obey type admissibility, bounds, and public visibility.

Aliases can require `Copy` with `type CopyValue[T: Copy] = T` or
`type CopyValue[T] = T where T: Copy`. Nested and erased arguments retain this
requirement; inferred arguments must satisfy it after their types are known.
Custom Drop hooks, including those in an argument's owned fields, make that
argument non-Copy. A Copy bound does not discard MustUse: an alias of a Copy
`Result` still requires handling or explicit discard.

Alias declarations cannot capture function origins or infer `'_`; targets must
use declared parameters or `'static`. Parameterized implementations and arbitrary
trait requirements remain unimplemented.
The compiler limits expanded types and their retained argument/bound terms to
65,536 nodes, checked before written or inferred argument duplication.

Records and enums accept the same mixed type/origin binders and Copy/type-outlives
requirements:

```vero
struct Hold[T] { value: T }
enum Maybe[T] { Some(T), None }
fn main() -> I64 {
    let a: Hold[_] = Hold { value: 7 }
    let b = a
    match Maybe[I64].Some(a.value + b.value) {
        Maybe[I64].Some(n) => { n },
        Maybe[I64].None => { 0 }
    }
}
```

Fields and payloads determine each instance's Copy, cleanup, borrowing, MustUse,
and inhabitation properties. `Hold[I64]` copies; `Hold[Bytes]` moves and drops its
payload. A phantom type argument does not add storage or cleanup, but still obeys
bounds, admissibility, visibility, and ambiguity checks. Local nominal annotations,
constructors, and patterns may infer type arguments; headers require explicit
vectors. Concrete borrowing arguments retain their actual loans and authority.
Native layouts use the actual field/payload types, not a shared erased layout.

Recursively parameterized data and implementations on parameterized records or
enums still diagnose as unsupported.

### Generic functions

Functions accept rigid type parameters, mixed type/origin binders in written
order, and `Copy` or type-outlives requirements:

```vero
fn identity[T](move value: T) -> T { value }
fn reference[T](value: &T) -> &T { value }
fn copied[T: Copy](value: &T) -> T { *value }
fn main() -> I64 {
    let n: U8 = identity(7)
    I64.from(copied(reference(&n)))
}
```

Calls can omit the argument vector, provide a complete vector such as
`identity[U8](7)`, or infer a type slot with `identity[_](7)`. Arguments and expected
results constrain types; erased arguments still must resolve and obey their
bounds. Origin slots use `'_`, not `_`. Inherent methods and associated functions
can declare their own type binders on a supported implementation target.

Every declaration is checked independently, including unused bodies. An
unconstrained T grants no arithmetic, copying, equality, or arbitrary member
lookup. A `Copy` bound permits copying but does not erase MustUse. Inputs supply
their declared well-formedness facts; outputs must prove their requirements
without new caller bounds. Local borrowing may justify a call or application
for that checked region, not an unproved `T: 'static` requirement.

Passing, reference adjustment, pattern acquisition, and reachability are frozen
at declaration checking. An unconstrained read remains borrowed even when T
specializes to I64. A taking T specialized to an exclusive reference transports
its whole descriptor rather than gaining an implicit reborrow. Copy or Never
substitution cannot rescue an invalid body or incomplete match. Native code
substitutes concrete types into checked operations; it does not recheck source.

Whole-value transfer preserves actual embedded borrows, readonly exposure,
suspended parents, cleanup dependencies, and original caller slots. Fixed
field/output routes can distinguish multiple occurrences of the same T, including
whole-value exchange. This does not grant access inside unknown T. Dropping or
overwriting unknown non-Copy T remains unsupported because cleanup may mutate
caller-reachable storage. Whole-family output through enum payload or collection
element roles, and outputs choosing different input families on different paths,
also diagnose `T010`. These limits do not restrict whole transfer to Copy or
borrow-free arguments; the contents of a transferred opaque T retain their graph.
Recursive calls must preserve type instantiations around each cycle; changing,
growing, dropping, or duplicating type coordinates is unsupported. This is the
current instance validator's conservative limit, not a permanent prohibition on
[demonstrably finite specialization](core-design.md#4-nominal-data-and-ordinary-containers).

`import "rows.vro"` loads a file relative to the importing source. Its
filename stem supplies the ASCII alias; `import "rows.vro" as records` chooses
an explicit alias. Exported names use `rows.parse` or `records.Index`. `pub` exports
a declaration. Files are canonicalized and checked once; duplicate aliases are
rejected. Import cycles are allowed because imports execute no initialization.
The complete graph is registered before checking declarations and bodies.
Visibility is independent of declaration order. There is no package search or
build script.

`import std.text` loads the embedded text library with alias `text`;
`import std.text as words` chooses another alias. It is parsed and checked as
ordinary source in the same program, once per source graph. `std.alloc` is also
shipped and loaded as part of the prelude to define `Bytes.try_reserve`;
`import std.alloc` makes its error names available through alias `alloc`.
Unknown standard modules diagnose. A quoted file path, even one named
`std/text.vro` or `std/alloc.vro`, remains an ordinary user module and gains no
trusted operations. In-memory `check_source` supports standard imports without a project
path; relative file imports still require one.

Builtin type names (including reserved `Never`), `Ok`/`Err`, and free builtin
function names cannot be declarations or import aliases. Local bindings may
shadow these names in value expressions.

## Types and access

Types include `Unit`, `I8`, `I16`, `I32`, `I64`, `U8`, `U16`, `U32`, `U64`,
`F32`, `F64`, `Bool`, `Bytes`, `ByteView['a]`, `TextView['a]`, `&'a T`,
`&'a mut T`, `IoError`, `NumericError`, `Utf8Error`, `SliceError`, `List[T]`,
`Result[T, E]`, records, enums, and `Never`.
`Never` has no values and may appear in source contracts. A function returning
it must have no continuing return path.
There are no implicit conversions. `Bytes` and `List[T]` own storage;
aggregates containing either are affine. Scalars and all-copy aggregates are
copyable. `ByteView` and `TextView` are copyable read-only descriptors, not
owners. Only TextView promises valid UTF-8.
Shared references are Copy; exclusive references are affine. Neither owns or
destroys its referent.

Parameter access is explicit at the declaration:

```vero
fn size(input: Bytes) -> U64 { input.len() }
fn append(mut input: Bytes, byte: U8) -> Unit { input.push(byte) }
fn consume(move input: Bytes) -> U64 { input.len() }
fn extend(move mut input: Bytes) -> Bytes {
    input.push(65)
    input
}
```

An unmarked parameter reads: affine arguments borrow, copyable arguments copy.
In a generic declaration, that decision uses declared bounds and stays frozen
through specialization, as described [above](#generic-functions). This is the
current declaration-selected Copy/shared split, not the accepted unified
[read contract](core-design.md#read-preparation): caller-evidence preparation and
uniform non-owning read bodies remain unimplemented.
`mut` borrows writable storage exclusively. `move` takes ownership of an affine
argument into an immutable binding; `move mut` takes it into writable storage.
Copyable arguments still copy in either taking form. Use canonical `move mut`,
not `mut move`. All ByteView arguments borrow their referent storage regardless of
how their descriptors are passed. A `move mut` ByteView descriptor may be replaced
without modifying its read-only referent or invalidating copied descriptors.
Mutably borrowed descriptor slots may be replaced under their declared origin
contract; this does not grant mutation of a shared descriptor's referent.

Calls use ordinary expressions: `append(buffer, 65)` and `consume(buffer)`.
The current checker activates exclusive argument loans eagerly, so nested reads
such as `items.push(items.len())` or `append(items, items.at(0))` can diagnose
`B002` even when staging the copied argument separately succeeds. The accepted
[phased call contract](core-design.md#call-preparation-and-exclusive-activation)
removes that restriction; compiler support is pending.
The declared contract selects borrowing or ownership acquisition. Bindings,
constructor fields, taking arguments, return and break values, block results,
`?`, and consuming matches acquire values: Copy storage copies; whole affine
owners transfer. Existing and fresh owners follow the same rule. `move` remains
an optional explicit acquisition operator; later uses never turn a required
transfer into borrowing or cloning.
A moved owner cannot be read or transferred until its whole writable storage
(`var`, `mut`, or `move mut`) is reinitialized by assignment. Assigning a field
still requires an initialized record, including after evaluation of the RHS.
The accepted [owned-field transfer contract](core-design.md#owned-record-field-transfers)
permits bounded extraction and repair of retained owned records; it is not yet
implemented, and does not relax initialization of borrowed storage.
The RHS receives type context without reading its destination. It evaluates
first; only if it returns is the target evaluated once, the old value destroyed,
and the new value installed. The RHS may therefore repair a moved descriptor or
parent before target access. A nonreturning RHS skips the target entirely. If the
target exits, the prepared RHS still receives ordinary cleanup. After branching,
an owner must be initialized on every continuing path.
`replace[T](target, value)` exchanges an initialized writable place with an
owned value and returns the displaced owner without destroying it. `swap[T](left,
right)` exchanges two nonoverlapping initialized writable places and returns Unit.
Omit `[T]` to infer it from the places. Embedded origins must agree invariantly;
these operations do not convert values, clone owners, or allocate heap storage.

```vero
var payload = bytes()
let old = replace[Bytes](payload, bytes())
let _ = move old
```

Targets and values prepare left-to-right, with exclusive storage reservations
active during later preparation. No exchange occurs if preparation returns,
propagates an error, or diverges. A moved target cannot be repaired by replace;
use whole assignment to reinitialize it first. Replacement values acquire
ownership whether existing or fresh; explicit `move` is optional. Borrow-containing values retain
both their dependencies and suspension through exchange. Moving a suspended
exclusive descriptor does not grant access to its referent. These checked
primitives also work in generic functions within the supported
[whole-family relationships](#generic-functions).

Checking also supports assignment through direct finite reference choices such
as `if first { &mut left } else { &mut right }`: cleanup and installation use
one chosen destination, leaving the other owner unchanged. Every choice must
satisfy the original pointer's DATA, exclusive-access, and lifetime obligations.
An ordinary call with one mutable argument through such a choice also keeps its
effects and result on one chosen destination. This includes taking or mutably
passing an explicit root exclusive reference; a writable descriptor slot remains
distinct from its original referent. Argument preparation
still checks every alternative, and other arguments retain their original
reservations. Neither operation establishes which destination later uses of that
pointer select; non-root reference choices, independent multiple choices, and
opaque or repeated-address summaries may still diagnose conservatively.

Whole-record bindings acquire every field:

```vero
let Packet { header, payload } = move packet
var Packet { payload: data, header: _ } = make_packet()
let Envelope { packet: Packet { payload: data, .. }, .. } = move envelope
```

A field can bind a name or a nested complete record pattern. List every field
exactly once, in any order, or use one `..` per record pattern. The remainder
binds omitted fields anonymously, in declaration order at its written position;
it does not permit partial moves. `field: name` renames a binding; `field: _`
retains an unwanted owner for lexical cleanup. Leaf bindings are created in
written order, including remainder fields; cleanup reverses that order. `var`
makes each binding writable. Copy records copy;
whole affine records transfer, with optional explicit `move`.
External patterns require access to every field. Descriptor fields retain their
loans and suspension relationships; relocation does not grant referent access.
Partial moves are currently rejected, including the bounded owned-record transfers
accepted in core design. Consuming borrowed parameters or borrowed list elements
without initialized replacement remains forbidden.

Views stay tied to their live owner. A live view prevents overlapping mutation
or transfer; proven disjoint record fields may be used independently. Last use
can end borrowing within an expression without destroying storage: a scalar
argument such as `view.len()` does not retain the view's borrow through later
arguments. Passing the view itself retains its call loan through later
arguments and the invocation.

Retained loan identities join the actual continuing paths; assigning a descriptor
replaces its old loan roots. Loop joins include entry and backedges, including
the zero-iteration exit. Loops are checked conservatively, even when conditions appear constant.
A possibly moved owner must be reinitialized before its next read or transfer,
including on subsequent iterations.

Bind an owner before retaining a borrow. A temporary may support an immediate
expression-local read, but cannot be retained by a binding or borrowed result.
Scope exits check live retained loans, including loop backedges; reusing a local
binding in another iteration does not revive an earlier borrow.

### Inherent methods

Records and enums can define ordinary functions in `impl` blocks
in their defining module. Transparent aliases preserve that nominal identity.
Member names must be unique across all implementation blocks and cannot collide
with fields or variant constructors. Members are private unless individually
`pub`; public signatures obey the usual type-visibility rules.

```vero
struct Counter { value: I64 }
impl Counter {
    fn new(value: I64) -> Counter { Counter { value: value } }
    fn get(self: Counter) -> I64 { self.value }
    fn add(mut self: Counter, amount: I64) -> Unit {
        self.value = self.value + amount
    }
    fn peek['a](self: &'a Counter) -> &'a I64 { &self.value }
}
```

Implementations may bind origins and declare outlives bounds:

```vero
struct Row['data] { view: ByteView['data] }
impl['data] Row['data] {
    fn new(view: ByteView['data]) -> Row['data] { Row { view: view } }
    fn read(self: Row['data]) -> ByteView['data] { self.view }
}
```

Implementation bounds must establish the target's well-formedness and remain
obligations at calls. The receiver must match the complete implementing type,
including its origin vector. A type prefix constrains those origins even when
an associated function returns an unrelated type. Bodies are checked against
rigid declaration origins, not rechecked for particular callers.

An associated function has no `self` parameter and uses `Counter.new(1)`.
A method's first parameter is explicitly named and typed `self`, and uses
`counter.get()`. Its receiver copies or borrows according to the declared pass
kind, before explicit arguments evaluate. `mut self: Counter` requires writable
storage. Taking an owning receiver acquires it at `counter.method()`;
`(move counter).method()` remains an explicit alternative.

Reference argument adjustment follows the same signature rules for methods,
ordinary functions, and associated functions:
- `self: &Counter` copies a shared descriptor or borrows the referent shared.
- `self: &mut Counter` reads an existing exclusive descriptor without granting
  exclusive referent use.
- `move self: &mut Counter` reborrows a writable referent exclusively, or accepts
  an explicitly moved descriptor. It does not move an owning Counter.
- `mut self: &mut Counter` borrows an existing writable descriptor slot; it
  never invents a temporary slot.

Returned references retain the adjusted referent's loans, not an implicit
parameter-slot loan. Shared descriptor routes remain read-only. Extra reference
shells may dereference to the declared argument type. A taking exclusive-reference
argument reborrows an existing descriptor; explicit `move` transfers it instead.
Writable descriptor-slot arguments retain their original slots and cannot receive
invented temporaries. Adjustment is call-local, not a general coercion for
bindings, fields, or returned values.
Methods can declare origins and accept explicit declaration-scoped vectors,
such as `counter.peek['_]()`. Only the method's written binders appear, in
declaration order; implementation origins follow the resolved receiver type,
and elided input origins remain inferred. A type prefix and its member can
both have applications: `Gate['static].new['_](...)`. The first vector
belongs to the type or alias; the second belongs to the function.
`Type.method(receiver, ...)` also calls an inherent method with an explicit
receiver and the same signature-directed adjustment as dot syntax.

Taking a method as a value requires an explicit closure, which is not implemented.
Type-parameterized implementations and general trait implementations remain
unsupported; the compiler-known Drop hook is described below. See [core design §6](core-design.md#6-generics-methods-and-requirements)
for the accepted generic and trait application contract.

### References and function origins

`&place` borrows shared storage. `&mut place` requires writable authority and
creates exclusive access. `*reference` denotes storage, not an owned value.
Field access and method lookup follow references automatically. Reference
receiver acquisition still obeys the declared adjustment above.

```vero
struct Row { payload: Bytes }
fn field(row: &Row) -> &Bytes { &row.payload }
fn edit(move value: &mut I64) -> Unit { *value = *value + 1 }
fn prefix(input: ByteView, end: U64) -> ByteView { input.slice(0, end) }
```

Taking an exclusive descriptor permits referent mutation even through an
immutable binding. An unmarked read of an exclusive descriptor cannot exercise
exclusive authority. A writable shared descriptor slot still cannot modify its
referent. Shared children suspend parent writes; exclusive children suspend
conflicting parent reads and writes. Parent access resumes after the children's
last use. Moving a descriptor to another local preserves these obligations;
passing it to an exercising callee requires unsuspended authority. Record fields
can be disjoint; collection indexes overlap conservatively. Exclusive selections
through `if` or `match` preserve their relationships with current descriptor
locals across alternatives. Loops retain only relationships valid at entry and
on every backedge; a reused call site does not give old and new results the same
peer guarantees.

Function origin binders and outlives bounds express borrowing across calls:

```vero
fn choose['a, 'b, 'out](a: &'a I64, b: &'b I64, first: Bool) -> &'out I64
where 'a: 'out, 'b: 'out {
    if first { a } else { b }
}
fn save['a](mut target: ByteView['a], source: ByteView['a]) -> Unit { target = source }
```

Calls may explicitly supply the function's written origin binders, for example
`choose['static, 'static, 'static](value, other, true)` when both references
have static provenance. Arguments follow declaration order; elided input origins
are inferred and do not occupy explicit slots. A function with one named origin
and one elided input takes a one-origin vector. Omitting the vector infers all
its arguments. Caller-bound names and `'static` fix an argument; `'_` retains
ordinary call inference. Supplied origins still require all signature bounds
and actual borrow suppliers to hold; they grant no DATA or access authority.
Type arguments use the same declaration-scoped application syntax for
[generic functions](#generic-functions), transparent aliases, checked
`replace`/`swap` primitives, and parameterized records/enums.

Each omitted input origin is distinct. An omitted output origin requires exactly
one distinct origin in explicit incoming references/views, including embedded
shared descriptors in nominal fields, Lists, and Results. Implicit read/mut
parameter-storage loans cannot escape. `'static` requires static provenance;
local annotations may omit origins or use `'_` for inference. Inferred local
borrows must cover their actual uses, not the entire binding's lexical scope.
Returned and stored descriptors conservatively retain all compatible incoming
candidates permitted by the signature, even if the body always chooses one.
Mutably borrowed descriptor storage preserves its origin requirements.
Exclusive outputs need body-checked transport to remain usable beneath a
retained caller ancestor. Private facts also describe relationships between a
returned descriptor and current mutably borrowed slots. These apply to the
current invocation, not an older result retained across another call. The facts
are independent of declaration order; recursive cycles without grounded
outgoing authority cannot establish them.

Records, enums, Lists, and Results may contain Views, shared references to
finite referent types, or further aggregates with such borrows. Copies, moves,
projections, calls, and mutation preserve retained component loans. Origin arguments in these applications are
invariant; contextual inference does not erase a rigid element or payload type.
Fresh construction and local inferred origins may resolve from context.
Invariant applications tied by a repeated origin parameter share their inferred
constraints; a later rigid requirement checks every supplying borrow. Declared
outlives bounds also remain in force when inferred arguments are fixed by later
uses, without turning outlives into equality. Standalone descriptor copies may
shorten independently. `?` checks escaping error origins
and may shorten an extracted shared success descriptor without reinterpreting a
rigid Result application.

```vero
fn wrap['a](input: ByteView['a]) -> Result[ByteView['a], Unit] { Ok(input) }
fn save['a](mut target: Result[ByteView['a], Unit], input: ByteView['a]) -> Unit {
    target = Ok(input)
}
```

Constructing empty `Bytes` or `List[T]` allocates no payload or owner metadata.
First insertion may allocate; `push` remains a fatal-allocation convenience.
`Bytes.try_reserve` provides explicit fallible reservation, including owner
metadata. Empty byte copying and empty text append also need no allocation.

A list owns its allocation and stored descriptors, not their referents. `push`
retains the inserted value's loans; moving a list retains its obligations.
Copying a stored ByteView or shared reference with `at` does not borrow the list's
descriptor slot. Borrowing owned element data, however, prevents conflicting
list growth or movement. Direct insertion and signature-permitted callee stores
cannot retain temporary owners; bind the owner first.

```vero
fn append['a](mut saved: List[ByteView['a]], value: ByteView['a]) -> Unit {
    saved.push(value)
}
fn first['a](saved: List[ByteView['a]]) -> ByteView['a] { saved.at(0) }
```

Nominal declarations name every field or payload origin. Their bounds include
well-formedness requirements from all fields and variants, even inactive or
phantom positions. Inputs supply these assumptions; outputs must prove them
without inventing caller requirements from the body.

```vero
struct Link['a, 'b] where 'a: 'b {
    first: ByteView['a]
    second: ByteView['b]
}
fn first['a, 'b](value: Link['a, 'b]) -> ByteView['b] { value.first }
```

Local annotations may use `Link['_, '_]` or omit its arguments. Constructors
infer arguments from context and the supplying borrows. An unresolved phantom
argument requires an annotation; outlives alone does not choose it. Existing
nominal applications remain invariant, including phantom arguments. This is a
compiler limitation, not the accepted [origin-only variance](core-design.md#storage-and-variance)
contract: owner transfer and shared views should permit proved relationships,
while mutable referent types remain invariant. Direct projection retains the
selected component; opaque calls conservatively retain every signature-compatible
candidate. Field replacement preserves sibling
loans and must satisfy the whole application's requirements. A value cannot
retain a borrow of its own destination storage, including an owned sibling
field. Whole replacement therefore cannot free a payload that its replacement
still borrows.

References may point to Views, Lists, Results, and nominal values containing
shared descriptors. Records and nested references may also contain exclusive
descriptors. A descriptor copy
forwards its data loans; borrowing its slot retains the slot's storage instead.
For `&'slot Link['a, 'b]`, input well-formedness supplies `'a: 'slot` and
`'b: 'slot`, not their converses.

```vero
fn copy['slot, 'a, 'b](row: &'slot Link['a, 'b]) -> ByteView['a] { row.first }
fn slot['slot, 'a, 'b](row: &'slot Link['a, 'b]) -> &'slot ByteView['a] {
    &row.first
}
```

Dereferencing reads current owner contents, not a snapshot captured when the
reference was created. A precise write to local or referenced storage replaces
only its component; uncertain destinations and opaque callee stores retain all
possible contents. Caller-owned contents keep their stored borrows live through
the callee, even after its last use of the target pointer or borrowed slot. A
precise replacement can release those borrows.
A live reference keeps the referent's embedded loans live even after the owner's
last direct use. Copying a stored descriptor does not keep its container alive.
Temporary containers can lend an immediate read, but their slots cannot escape.

Records containing exclusive descriptors are affine. Whole-record relocation
preserves their loans and suspension; it does not extract an individual affine
field. Readonly parameters can read their referenced data but cannot mutate it.
Taking or exclusive calls require unsuspended DATA for every referenced leaf,
including through nested references. Lifetime evidence without actual Ex DATA
may relocate, but exercising or passing that exclusive component diagnoses rather
than fabricating authority. Every continuing alternative must justify DATA;
joining a real descriptor with lifetime-only evidence does not make the latter
usable. Calls use checked all-exit DATA guarantees and preserve missing supplier
obligations instead of treating absent inputs as static values. Unverified recursive
returns cannot bootstrap those guarantees. Finite owned payloads carry
DATA guarantees conditioned on their physical presence. Known inactive payloads
are distinct from active lifetime-only values; an initialized selected root can
discharge that guard without inventing a supplier, address, or exclusive permission.
Opaque calls still discard selected-tag knowledge. Private lineage and directed
access guarantees are likewise conditioned on the relevant roles existing. These
proofs preserve suspension and correlated alternatives without guessing owners or
manufacturing DATA for an inactive descriptor. Every declared exclusive occurrence
is checked before inactive roles are removed from physical call preparation. A
structurally checked selected arm may use a valid conditional proof even when the
scrutinee is known empty; that does not create a physical pointer.

Exclusive descriptor slots can be rebound without retargeting surviving children
of their old value. A callee may replace a referenced slot and return a child of
its new value; that child suspends conflicting access through the updated parent.
Rebinding an outer pointer preserves obligations in its original caller storage.
Exclusive descriptors in finite enum/Result payloads are supported, including
payloads accessed through references. Every reference ancestor must preserve DATA
validity; a root reference cannot invent its referent's stored descriptors or lineage.
Empty forwarding needs no physical supplier; active missing DATA diagnoses `B002`.
Exclusive collection elements and recursive referent schemas remain unsupported.
Recursively parameterized data, parameterized implementations, and generic
slices are not implemented. Generic functions retain the
[family relationship and cleanup limits](#generic-functions) above.
ByteView and TextView use dedicated descriptor types rather than ordinary
generic library aliases. The current parser treats `&&` only as logical-and,
so nested reference tokens must be separated (`& &T`, `& &place`). Compact
nested-reference syntax in type/prefix positions is accepted in
[the source contract](core-design.md#1-scope-and-source-conventions) but unimplemented.

## Expressions, control flow, and errors

Calls, operands, and record initializers evaluate left-to-right. `&&` and `||`
short-circuit; bitwise operators and equality evaluate both operands.
Arithmetic and ordering operands have one matching numeric type; bitwise and
remainder operands are integers. `==` and `!=` accept matching numeric or Bool
operands. Shift counts can have any integer type independently of the left
operand. Logical operands are Bool.
Precedence, high to low: postfix calls/fields/`?`; prefix `- ! ~` and
borrow/dereference/move; `* / %`; `+ -`; `<< >>`; `&`; `^`; `|`;
`== != < <= > >=`; `&&`; `||`. Comparisons cannot chain; group them explicitly.
Prefix `&` borrows a place; infix `&` is integer bitwise-and.

`if condition { value } else { value }` and `match` are expressions.
`else if condition { value }` chains ordinary nested branching, with the same
result typing and cleanup as `else { if ... }`. Record constructors in an
`if`/`while` condition or `match` scrutinee must be grouped, as in
`if (Flag { value: true }).value { ... }`, or occur inside call arguments;
ungrouped braces start the control-flow body. `while`
is a statement with a Boolean condition and a Unit-valued continuing body.
`loop { ... }` is an expression whose result comes from its reachable `break`
values, which must agree in type. Bare `break` supplies Unit. A continuing loop
body must be Unit: `loop { 1 }` diagnoses rather than discarding its tail.
With no reachable break, a loop has type Never.

`break` and `continue` are terminating statements targeting the nearest loop.
While breaks cannot carry a written value, even `()`. Apostrophe labels select
an enclosing target: `'outer: loop { ... }`, `'scan: while condition { ... }`,
`break 'outer value`, and `continue 'scan`. Labels have their own lexical
namespace within each function; a while target includes its condition.
Transferred break values retain ownership and loan obligations.

Match arms are braced and exhaustive. A final `_ => { ... }` arm explicitly
covers remaining variants without binding a payload. Without a catchall, every
inhabited variant must be named. Named arms preserve the compiler's reminder
when a new variant is added; a catchall deliberately opts out. Duplicate arms
and arms after a catchall diagnose. A variant's single payload can bind a
name or a nested complete record pattern:

```vero
match result {
    Ok(value) => { value },
    Err(error) => { match error {
        Error.Invalid(offset) => { offset },
        Error.Empty => { 0 }
    } }
}
```

Plain `match` preserves the scrutinee. A proved-Copy payload is copied; an affine
payload binds a shared reference. Reference scrutinees are dereferenced for
inspection. Payload references may escape an arm only when their owner outlives
the result; references to copied pattern bindings cannot escape their arm.
Unlike the accepted [view-matching contract](core-design.md#5-matching-destructuring-and-control-flow),
a reference operand currently still copies proved-Copy leaves. Borrowing the
scrutinee explicitly does not yet enable scalar payload lending.

`match move value` acquires an owned scrutinee and transfers its selected
payload, including embedded loans. Fresh owned values are accepted; reference
descriptors and borrowed affine storage cannot be consumed. `match mut place`
requires writable nominal storage and binds an exclusive payload reference,
even for Copy payloads. Use `match mut *reference` to select a referent explicitly.
Neither reading nor mutable matching clones or clears the owner. Their catchalls
introduce no payload binding. A consuming catchall transfers the whole value to
an anonymous arm-local owner, retains its loans through the arm, and destroys
it after later arm locals on normal or early exits. This whole-value discard
can run custom Drop without destructuring its representation. `_` still means
an anonymous binding in `let _` and payload patterns such as `Err(_)`.

Record patterns compose inside payloads, for example
`Event.Data(Packet { header, payload: Body { bytes, .. }, .. })`.
Each leaf inherits the match mode: plain matching copies proved-Copy leaves and
shares affine leaves, `match move` acquires them, and `match mut` binds exclusive
references even for Copy leaves. Named whole-payload bindings remain valid.
Remainders obey the same leaf rules and field privacy as explicit fields.
Consuming nested record patterns cannot destructure a type with custom Drop;
binding that entire field as a name still transfers its whole owner.

Empty enums are uninhabited. A record needs inhabited fields, an enum needs an
inhabited alternative, and a reference needs an inhabited referent. Lists remain
inhabited through their empty form. Matches cover only inhabited alternatives:
`Result[Never, E]` needs only `Err` when `E` is inhabited. Written impossible arms,
including a catchall with no remaining inhabited variants, are still checked,
but contribute no continuing state or result type.
`match value {}` is allowed only for a proved uninhabited scrutinee.

Branch value types must agree, except for nonreturning paths. A return inside a
mandatory operand ends that path before the enclosing resolved operation runs;
earlier operands have already evaluated. Nonreturning conditions never select a
branch or enter a while body. A break during condition evaluation can still exit
that while; a continue returns to its header. Only continuing paths contribute
state to later joins. Loop headers include entry, fallthrough, and all continues;
exits include actual breaks. Impossible arms and unevaluated operand suffixes
cannot supply loop exits or result types.
Reachability is structural: `while true` remains Unit-valued, not a proof of
divergence, and `loop { if false { break 1 } }` is integer-valued.

`Result[T, E]` has explicit `Ok(value)` and `Err(error)` construction.
`operation()?` extracts success or returns the same error type from the current
function; success is never implicitly lifted into a result. Results must be
handled, propagated, returned, or explicitly ignored with an anonymous binding
such as `let _ = operation()`. Put `#[must_use]` before a struct or enum
declaration (before `pub`, when present) to require the same handling for its
values. The marker propagates through record fields and enum payloads, including
wrapped Results and transparent aliases; an empty variant does not erase it.
References do not inherit their referent's marker. Marking a Copy type does not
change its copyability, access, or cleanup. Other `#` forms remain comments;
this is not a general attribute or macro facility.

Unused affine expressions likewise need an explicit use or binding. An anonymous
affine binding takes ownership like any other binding and retains it until its
lexical scope ends.

Integer literals support decimal, lowercase `0x` hexadecimal, and lowercase
`0b` binary prefixes. Underscores may occur only between digits of that radix;
suffixes are not supported. Each function body is one inference region:
annotations, later uses and assignments, and declared call signatures constrain
literal bindings before unconstrained integers default to I64 and floating
literals to F64. Integer literals may select a floating type from context; this
is literal typing, not conversion of an already typed runtime integer. For example,
`let n = 255; consume_u8(n)` selects U8. Inconsistent I64/U8 uses diagnose;
a binding cannot change type between uses. Other function bodies are not inspected.
Hypothetical source still contributes type constraints, not runtime loan evidence.

Range checking follows selection and mathematical literal negation, including
harmless parentheses: `let n: I8 = -(128)` is valid minimum. Negating a bound
minimum is an arithmetic operation and still traps. Unsigned unary negation
diagnoses, including `-0` and `-(0)`; explicit negation methods follow their
stated policies. Postfix precedence also applies to literals:
`-1.wrapping_add(2)` is `-(1.wrapping_add(2))`; use `(-1).wrapping_add(2)`
for a negative receiver.

Integers have their named fixed width. Signed representations are two's complement.
Ordinary operator overflow, division/remainder by zero, and signed minimum
negation trap even in optimized output. Signed division truncates toward zero;
remainder has the dividend's sign. Signed MIN / -1 traps, while MIN % -1 is zero.
Bitwise `& | ^ ~` operate on the complete bit pattern. Left shift discards high
bits without an overflow trap; signed right shift sign-extends and unsigned
right shift zero-fills. Negative counts and counts at least the left width trap
after both operands evaluate.

Integer `wrapping_add/sub/mul/neg` methods reduce modulo width;
`saturating_add/sub/mul/neg` clamp to the type's range. Signed `wrapping_div`
maps MIN / -1 to MIN; `saturating_div` maps it to MAX. Neither permits division
by zero. Binary arithmetic methods require the receiver's type; negation takes
no argument. Receivers copy before argument evaluation, including through references.

Integer `try_add/sub/mul/div/rem/neg` methods return
`Result[ReceiverType, NumericError]` rather than trap for arithmetic failure.
`try_shl/shr` return the same type with `InvalidShift` for invalid counts.
Errors are ordinary values, matched or propagated with `?`; results require
explicit use or discard. `NumericError` variants are `Overflow`, `ZeroDivisor`,
`OutOfRange`, `InvalidShift`, and `Inexact`. Signed MIN / -1 reports Overflow;
MIN % -1 succeeds with zero. Unsigned `try_neg` succeeds only for zero.
Left shifts still discard high bits rather than report arithmetic overflow.

`wrapping_shl/shr` and `rotate_left/right` accept any integer count and return
the receiver's type. They reduce nonnegative counts modulo width; negative
counts trap after operand evaluation. Right shift retains the receiver's signed
or unsigned interpretation. Rotations preserve the complete bit pattern.

Every integer destination provides static `from`, `try_from`, `wrapping_from`,
and `saturating_from` methods, also available through transparent aliases.
`U8.from(x)` traps unless an integer source fits U8; `U8.try_from(x)` returns
`Result[U8, NumericError]`, with OutOfRange on failure. Wrapping conversions
reduce modulo destination width; saturating conversions clamp, including
negative-to-unsigned inputs. Sources are typed independently: `U8.try_from(300)`
converts an I64 literal and returns an error rather than rejecting a U8 literal.
Each takes one read-copy argument; Bool and references are not numeric inputs.

Indexing, slicing, and byte writes check their storage bounds. Byte elements
are U8; collection lengths, offsets, argument indexes, and file limits are U64.
`print_u64` prints unsigned counts without narrowing; `print_i64` prints signed
values. Hosted exit statuses remain I64. Signed inputs to nonnegative APIs
require an explicit checked conversion, such as `U64.from(value)` (trapping)
or `U64.try_from(value)` (typed NumericError).

Floating literals contain decimal digits with a fractional part or exponent:
`0.1`, `1.0`, `1e3`, and `1.5e-2`. Decimal points require digits on both sides;
`.5` and `1.` are not floating literals. Separators occur only between digits,
including exponent digits. Literals round directly to the selected F32 or F64
format, nearest ties-to-even, rather than through a wider intermediate. Finite
literals rounding to infinity diagnose; underflow to signed zero is valid.
Large integer literals, including hexadecimal and binary spellings, can select
a floating format without clipping their mathematical value to a machine integer.

F32/F64 operators are `+ - * /`, unary minus, and IEEE comparisons. Division by
zero, infinity, NaN, signed zero, and gradual underflow do not trap. NaN compares
unequal to every value, including itself; ordered comparisons with NaN are false.
`F32.INFINITY`, `F64.INFINITY`, and their `NAN` constants are also available through
transparent aliases; unary minus constructs negative infinity. NaN payloads are
not portable. Integer wrapping/saturating/fallible methods do not accept floats.

Ordinary float operations do not reassociate or fuse. `a.mul_add(b, c)` explicitly
requests one fused multiply-add in the receiver's format. Its receiver copies
before argument evaluation, as for integer methods. Mixed F32/F64 operations
and implicit numeric conversions diagnose. Float printing is not implemented.

Float destinations provide `round_from` and `try_from` for integer or floating
sources. `F32.round_from(x)` rounds to nearest, ties-to-even, permitting finite
overflow to infinity. `F32.try_from(x)` returns `Result[F32, NumericError]` and
requires exactness: finite floating overflow reports OutOfRange; precision loss
or NaN reports Inexact. Identity/widening conversions preserve signed zero and
same-signed infinity exactly; NaN never satisfies exactness. F64 provides the
same methods, including through transparent aliases.

Integer destinations also accept floats through exact `try_from`, or explicitly
truncating `from_trunc`/`try_from_trunc`. Truncating forms discard the fractional
part toward zero before range checking, trapping or returning OutOfRange for
nonfinite/unrepresentable results. Exact `try_from` first checks the original
value's range and then reports Inexact for an in-range fractional value.
`U8.try_from(-0.5)` reports OutOfRange, while `U8.try_from_trunc(-0.5)` succeeds
with zero. `U8.try_from(255.5)` reports OutOfRange; `U8.try_from(1.5)` reports
Inexact. Negative zero converts exactly to integer zero.

Conversion destinations do not choose the source width/format. Unconstrained
source literals still default to I64 or F64 within their permitted family;
`F32.round_from(0.1)` converts a default F64 value, whereas `let n:F32=0.1`
rounds the mathematical literal directly to F32. Concrete runtime sources
must belong to the method's family: integer `from`/`wrapping_from`/
`saturating_from` remain integer-only, and truncating methods are float-only.
All conversions take one ordinary read-copy argument and evaluate it once.

## Bytes and builtins

A quoted literal is a static UTF-8 `TextView`; a byte-prefixed literal such as
`b"é"` is a static `ByteView`. Neither allocates. Supported escapes are `\n`,
`\r`, `\t`, `\0`, `\\`, `\"`, and two-digit hexadecimal `\xNN`. Decoded text
literals must be valid UTF-8: `b"\xff"` is legal but `"\xff"` diagnoses.
No normalization or replacement decoding occurs.

Both descriptors have U64 byte lengths: `"é".len()` is 2, while
`"é".count_scalars()` explicitly scans and returns 1. Use `.as_bytes()` for
constant-time byte access or byte I/O, such as `print_view("é".as_bytes())`.
Byte buffers and ByteView imply no text validity.

`TextView.validate(raw)` takes a ByteView and returns
`Result[TextView['a], Utf8Error]` with the input's origin. It scans once, allocates
nothing, and does not copy the input. `Utf8Error.InvalidSequence(offset)` carries
a U64 offset to the first invalid sequence's starting byte, relative to the
supplied view. This includes truncated final sequences; overlong encodings,
surrogates, and values beyond U+10FFFF are rejected. The error retains no bytes.
Successful views prevent conflicting source mutation or destruction while live.
Use `.as_bytes()` explicitly when revalidating existing text; ordinary text
operations do not silently validate again.

Transparent TextView aliases can name validation; their origin applications
must agree with the returned view. Omitted alias origins infer from the input,
while independent phantom origins retain their own bounds. A statically fixed
text alias cannot validate nonstatic storage into a static view.

TextView results conservatively retain compatible ByteView, TextView, and
explicit referenced byte-owner inputs under the declared origin relationships.
Calls do not inspect the callee's choice or validation body. Give unrelated
inputs independent origins when they must not be candidates for a returned view.
Generic Slice/SliceMut representations are not implemented yet.

`.slice(start, end)` returns an end-exclusive borrowed view of the same kind;
`.try_slice(start, end)` returns that view in a Result with SliceError. Byte
slicing permits arbitrary byte endpoints. Text slicing checks UTF-8 boundaries
at both endpoints without rescanning the intervening text. Both operations check
`start <= end <= len` first, using the full U64 offsets. Empty text slices still
require a valid boundary; the end-of-view offset is a valid boundary.

`SliceError.Bounds` reports invalid bounds. `SliceError.Boundary(offset)` reports
a non-boundary endpoint relative to the supplied TextView, choosing start before
end when both are invalid. Bounds failure takes precedence. These errors retain
no input storage. `.slice` traps on either failure; `.try_slice` returns it.
Neither operation allocates, copies bytes, or ends the successful view's source
loan. Byte slicing cannot report Boundary.

| Operation | Result/contract |
|---|---|
| `bytes()` | Empty owned `Bytes` |
| `list()` | Empty owned `List[T]`; infer T from context or later local constraints |
| `argument(index)` | `Result[Bytes, IoError]`; U64 index, native executable is argument 0 |
| `read_file(path, limit)` | `Result[Bytes, IoError]`; read-only ByteView path and U64 byte limit |
| `print_view(view)` | `Result[Unit, IoError]`; exact bytes, flushed |
| `print_i64(value)` | `Result[Unit, IoError]`; I64 decimal plus LF, flushed |
| `print_u64(value)` | `Result[Unit, IoError]`; full-range U64 decimal plus LF, flushed |

`IoError` variants are `Argument`, `Open`, `Read`, `TooLarge`, and `Write`.
Out-of-range argument indexes return `Argument`, including high U64 values.
A file limit whose detection byte (`limit + 1`) overflows U64 or exceeds the
target's addressable storage returns `TooLarge` before opening the path. A read
detects a byte beyond the cap rather than silently truncating; an empty file
succeeds with limit zero. The cap bounds accepted bytes, not peak allocation.
Negative source inputs diagnose unless explicitly checked-converted; a failed
conversion is a numeric trap/error, not an IoError. Unix arguments and paths
preserve bytes.

Printing guarantees exact output and flushing on success, not atomic writes.
`IoError.Write` may follow partial output or a failed flush after all bytes were
written. It carries no progress count; retrying the original input can duplicate
output. Progress-bearing writers are not implemented.

| Method | Receivers | Contract |
|---|---|---|
| `.len()` | Bytes, ByteView, TextView, List | U64 byte/element length |
| `.as_bytes()` | TextView | ByteView with the same origin, no allocation or validation scan |
| `.count_scalars()` | TextView | U64 Unicode scalar count, explicit scan |
| `.at(index)` | Bytes, ByteView | Byte as U8 |
| `.at(index)` | List | Copyable item by value; affine item lent read-only for projections/read calls |
| `.view()` | Bytes | Read-only ByteView of the owner |
| `.slice(start, end)` | Bytes, ByteView, TextView | Borrowed ByteView or TextView; trap on invalid bounds/text boundaries |
| `.try_slice(start, end)` | Bytes, ByteView, TextView | `Result[ByteView/TextView, SliceError]` with the same source origin |
| `.push(value)` | Mutable Bytes, List | U8 byte or transferred item; may grow storage |
| `.try_reserve(additional)` | Mutable Bytes | `Result[Unit, alloc.AllocationError]`; U64 additional byte count |
| `.set(index, byte)` | Mutable Bytes | Bounds-checked replacement with a U8 byte |

Byte reads and writes use the ordinary U8 type and its arithmetic/conversion
rules. Out-of-range literals diagnose; wider or signed values require an
explicit conversion such as `U8.from(value)` or `U8.try_from(value)` before a
write. Use `print_u64(U64.from(byte))` or `print_i64(I64.from(byte))` for decimal
printing. `Bytes` still has a dedicated owned representation; it is not yet a
transparent alias of `List[U8]`.

Collection indexes and slice endpoints are U64, including `.set`'s index.
Integer literals infer that type from the operation; signed values need an
explicit checked conversion. Bounds checks use the complete unsigned value
before computing an address. Use `print_u64(length)` for counts without a
signed conversion. Nonzero element storage must fit the target's addressable
allocation limit. Zero-sized list counts
retain their full U64 range and trap rather than wrap at the maximum.

Mutable list-element access is not implemented. Shared descriptors in nominal
values and containers retain their referent loans. Owning collections use the
hosted allocator. List growth and infallible byte operations still terminate on
allocation failure.

`Bytes.try_reserve(additional)` is an ordinary checked library method. Import
`std.alloc` to name `alloc.AllocationError.OutOfMemory` or
`alloc.AllocationError.CapacityOverflow`. On failure, the owner, capacity, and
contents remain unchanged. On success, the current length is unchanged and
there is space for that many additional byte insertions without another
allocation. Reserving zero does not allocate. Impossible capacities return an
error rather than wrapping or trapping; allocator refusal is recoverable, OS
termination is not. Reservation requires exclusive receiver access even for
zero or a request that will fail, so live views still prevent the call.

```vero
import std.alloc
fn main() -> Result[Unit, alloc.AllocationError] {
    var buffer = bytes()
    buffer.try_reserve(3)?
    buffer.push(65)
    buffer.push(66)
    buffer.push(67)
    Ok(())
}
```

Fallible List growth, `try_push`, and other fallible allocating constructors are
not implemented. The [accepted collection contract](core-design.md#4-nominal-data-and-ordinary-containers)
requires nonallocating rejected-item packaging and ordinary consuming recovery
of arbitrary T, including its real loans and cleanup effects; existing variant/
element family-route limitations do not justify a Copy-only API.

### Owning text

`std.text.Text` is an ordinary affine record with private Bytes storage, not a
new runtime object or a builtin type name. Use `text.Text` after importing
`std.text`, or a transparent local alias such as `type Text = text.Text`.

| Operation | Contract |
|---|---|
| `Text.new()` | Empty valid text; uses the current Bytes owner handle |
| `Text.from_bytes(move bytes)` | `Result[Text, text.InvalidText]`; validate once and transfer the same storage on either branch |
| `Text.from_view(view)` | Explicit allocating copy of valid TextView bytes |
| `(move text).into_bytes()` | Consume Text and transfer its Bytes without validation or copying |
| `.len()` / `.count_scalars()` | U64 byte length / explicit scalar scan |
| `.view()` / `.as_bytes()` | Borrow TextView / ByteView from an explicit reference receiver, without revalidation |
| `.slice(start, end)` / `.try_slice(start, end)` | Same borrowed text slicing contracts and SliceError as TextView |
| `.append(part)` | Writable Text receiver; copy validated TextView bytes onto the existing owner, possibly growing its allocation |

`InvalidText` is an ordinary affine record with public `bytes: Bytes` and
`error: Utf8Error`. Recover both with consuming destructuring:
`let text.InvalidText { bytes, error } = move rejected`. The error does not
retain a view into those bytes. Unhandled entry errors report `std::text.InvalidText`
and destroy its rejected owner normally.

Text exposes no raw mutable byte access. Its views prevent conflicting mutation,
transfer, or destruction until their last use. Appending preserves UTF-8 without
rescanning existing content. Source and destination must not overlap; appending
a live view of the same Text diagnoses rather than secretly copying it first.
An explicit `Text.from_view` copy can provide an independent source. Copying and
growth use the hosted allocator and retain its current fatal-allocation policy.
The empty constructor allocates neither owner metadata nor byte payload.

## Cleanup and execution limits

Ordinary exits, including typed-error returns and loop jumps, drop initialized
owners without cloning. Break values transfer before cleanup. Break and continue
unwind only crossed lexical and expression regions; an inner operand-loop
preserves preparations outside its target. Locals drop in reverse declaration order; record fields in declaration
order. Taken parameters follow locals in reverse parameter order; list elements
use ascending index order. Unbound temporaries drop in reverse completion order
at the end of their full expression. Borrow last use is not a destruction point.
Explicit fallible output flushes are distinct from cleanup; fallible finalization
APIs are not implemented.

A defining module may implement the compiler-known `Drop` trait:

```vero
struct Resource { number: I64 }
impl Drop for Resource {
    fn drop(mut self: Resource) -> Unit {
        let _ = print_i64(self.number)
    }
}
```

The hook makes the type affine, including through enclosing fields and payloads.
It runs before automatic field/payload cleanup, with writable access even for an
immutable owning binding. It cannot be called explicitly, take self, move out
fields, or return an error. Consuming destructuring of its type is forbidden;
replace initialized fields instead. Transferring a whole owner does not destroy
it, and replace/swap do not call the hook on relocated values.

Origin-only Drop implementations must cover every nominal origin exactly once
and inherit exactly the nominal bounds; specialized targets and added bounds
are rejected. Records and enums may have custom Drop with shared borrowed
references or views, including finite payload and collection paths. Records and
enums may also carry exclusive references through finite owned payloads and fields.
Exclusive references permit referent mutation and caller-slot updates under ordinary
call authority and lifetime checks. Cleanup requires DATA whenever a role exists
and cannot exercise an exclusive parent suspended by a retained child. Shared
access through an outer reference remains shared, even when it exposes an
exclusive descriptor. The destructor conservatively
uses the whole value, even with an empty body: referents remain valid until its
actual cleanup, not merely until the last explicit read. Pending temporary
receivers retain these dependencies through their full expression. Hook checking
uses the ordinary exclusive receiver contract; owning an immutable binding still
permits its cleanup, but never grants mutation through a shared reference.

Shared-only hooks may inspect or modify their owned payload and collection
storage through ordinary checked access. Their shared referents remain read-only.
Inactive payloads and empty collections need no manufactured descriptor evidence;
generated cleanup calls hooks only for actual values, after the enclosing hook,
and observes any payload changes it made. Checking tracks finite owned enum/Result
tag possibilities through value flow and joins alternative cleanup effects after
the enclosing hook. Unknown mutable calls discard prior tag knowledge; borrowed
and element retention summaries alone do not prove exclusive authority. Signature effects
may conservatively retain dependencies across possible payload/element schemas; this is not proof
of active presence, element count, or independent exclusive authority. Conditional
exclusive cleanup checks finite active alternatives independently, then joins before
later fields. If any exclusive descriptor is reachable, Element dependencies remain
unsupported, including through references. Finite referenced payloads use ordinary
ancestor validity and entitlement checks; recursive borrowed schemas remain restricted. Automatic cleanup does not dereference plain
borrow descriptors. General traits and parameterized Drop implementations remain
unsupported. Generic functions can transfer unknown affine owners without
invoking their cleanup; [unknown cleanup effects](#generic-functions) remain a
restriction on their bodies.

`main()` has no value or type parameters and returns `Unit`, `I64`,
`Result[Unit, E]`, or `Result[I64, E]`. Unit success exits zero; I64 success must be 0–255 or trap.
E may be any supported closed, sized value other than a reference or view;
embedded borrows must be static, including inside inactive enum payloads. An
origin argument cannot remain a function parameter even when it is phantom.
Scalar, record, enum, and owned-container errors need not be IoError. The top-level reference/view
exclusion is a compiler limitation scheduled for removal under the accepted
[entry contract](core-design.md#11-errors-hosted-entry-and-io); genuinely static
descriptors must not need an otherwise unnecessary wrapper.

An entry error exits 1 after reporting its canonical type name and, for an enum,
its outer variant to stderr. It does not print payloads or invoke user formatting.
For example, an imported `errors/fault.vro` enum reports
`errors::fault.Failure.Read`, regardless of the import alias; transparent type
aliases use the canonical type name. Builtins report names such as `IoError.Open`
and `NumericError.Inexact`. Reporting uses static labels and allocates no message.
The returned error is destroyed after reporting, with the normal Drop/field order
and hosted argument context. Reporting failure does not change status 1; a trap
in Drop still exits 70. Defined traps report their reason and a source
`path:line:column` to stderr, best-effort, then exit 70. Columns count source bytes.
The location identifies the failing operation, including inside imported functions
or Drop; an invalid hosted exit status identifies the main body. Executables retain
these labels without reading source files at runtime. Traps, host panic/allocator
abort, and process termination have no cleanup guarantee.

## Accepted core work not yet implemented

Phased implicit exclusive call access, compact nested-reference syntax, finite
type-changing recursive specialization, and static descriptor entry errors are
accepted but unimplemented. Unified logical reads with caller-checked snapshot/lend
preparation, prepared-input callable compatibility and invocation entitlements,
reference-preserving plain-match bindings, and nominal `#[no_copy]` with checked
attribute diagnostics are also accepted but unimplemented. In particular, writing
`#[no_copy]` today is only a comment, not a nonduplication guarantee.
Bounded owned-record field transfers, conditional remaining-field cleanup, and
exact-hole repair are also accepted but unimplemented; complete destructuring
remains the delivered way to recover owned fields.
Derived origin-only variance with invocation-domain checks, explicit callable
reference-receiver lending, mixed origin/type-family opaque dependency lists, and
nested opaque callable return leaves are also accepted but unimplemented. The
compiler has no anonymous lending/opaque-return support; intended syntax is not
an executable example. Their [combined contracts](core-design.md#combined-design-reviews-before-dependent-implementation)
replace the former design-review questions, not the current checker behavior.
Unrelated investigations do not block settled work, and existing rejection is
not a compatibility commitment.

Full generic family relationship/cleanup support, parameterized implementations,
recursively parameterized data, and general traits with qualified member composition,
contextual closures/read captures, concrete opaque callable returns,
constructor callable values, `map_err`, and scoped resource-completion helpers
are unimplemented. Their accepted
contracts belong to [core design](core-design.md), not to restrictions preserved
for compatibility with this compiler.

Recursive borrowed schemas and general collection lending remain incomplete.
Pipes, general iterators, shared ownership, foreign calls, concurrency, hardware
access, and freestanding execution are outside this subset; not all are accepted
next-core features. See the [roadmap](roadmap.md) for priorities and open
investigations and [backend](backend.md) for host/target limitations.
