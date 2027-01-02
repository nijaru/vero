# 2. Ownership and Borrowing

## Values, storage, and `Copy`

Mutable Value Semantics gives each ordinary value an owner. A place is a
binding or an addressable part of a value, such as a field, tuple member, or
element. Exclusive access to a place gives direct access to its value.
An assignment through that place changes the value seen by its owner.

`Copy` is a positive structural guarantee the compiler verifies. Copying
duplicates the bits of a value without taking ownership away from the
original or running user hooks, including reference-count operations.
A type with custom `Drop` cannot be `Copy`. An aggregate can be `Copy`
only if its fields or variant payloads meet the same guarantee. A copy
of a dependent view preserves its source dependencies. Copying an
existing valid aggregate preserves its field values and grants no
field access beyond the aggregate's declared visibility.

An owning position acquires a fresh value, copies a proved `Copy` value,
or moves an affine value. A generic type with no `Copy` bound is treated
as affine. A read alone never transfers an owner.
The result of `take x` is a value, not the place `x`. Neither
`increment(mut (take x))` nor `(take x) = 2` is valid, even for an
integer. Use `increment(mut x)` or `x = 2` to change the original.

<a id="borrowing-at-call-sites-and-implicit-exclusive-reborrowing"></a>
<a id="call-preparation-and-exclusive-reservations"></a>

## Three parameter intents

| Declaration | Access in the body | Call syntax |
| --- | --- | --- |
| `x: T` | Read-only borrow for the call, extended by a dependent result if needed | `f(x)` |
| `mut x: T` | Exclusive access to writable storage | `f(mut x)` for a writable place |
| `take x: T` | Ownership of the value | `f(take x)` for a named affine place, or `f(x)` for a fresh expression or proved `Copy` value |

A read borrows without a semantic copy, clone, retain, or transfer. The
compiler chooses whether to pass the argument in registers or through
storage. The parameter intent is part of the callable's checked interface.

```vero
fn increment(mut count: int) {
    count += 1
}

fn reset_and_count(mut count: int) {
    count = 5
    increment(mut count)
}

fn example() -> int {
    var count = 0
    reset_and_count(mut count)
    return count
}
```

A parameter that can replace its argument needs a destination for
the replacement. A literal, constructor, call result or newly formed
view is not a writable place. This rule follows the parameter declaration,
including through generic and indirect calls. It does not depend on
whether the current implementation actually replaces the argument.

For example, to advance a trimmed cursor, first store the trimmed text
in the cursor that should keep the change. Passing `rest.trim()` directly
would leave `rest` unchanged.

```vero,run
fn advance(mut rest: Str) {
    let (_, tail) = rest.split_once(" ").or_trap()
    rest = tail
}
fn main() {
    var rest: Str = "  api 503"
    rest = rest.trim()
    advance(mut rest)
    assert(rest == "503")
}
```

A name, field or index never gets an implicit mutable copy. Write
`mut` to lend a writable place, including when converting an array or
list to a mutable span.

A subcall reborrows a borrowed place. An exclusive reborrow suspends
conflicting parent access until the child loan ends, including when the
child loan is carried by a returned view. A `mut` parameter must be fully
initialized on every ordinary exit, including failure. Replacing a value
leaves its new value in the original place.

`reader.read(mut buf[n..])` lends an exclusive subrange directly. Check
bounds once and preserve the original backing dependency. Replacing a
stored descriptor is a different operation: for `mut dst: view mut [u8]`,
bind `var tail = mut buf[n..]` and pass `mut tail`. Replacing `tail`
changes that view, not the length of `buf`.

For built-in operations that lend either shared or exclusive access,
the expression selects the loan. `xs.split_at(i)` lends shared halves;
`mut xs.split_at(i)` lends exclusive halves. The same distinction applies
to `try_slice`, map values, and table and device buffer spans. For an exclusive
traversal, mark the source: write
`for value in mut map.values() { ... }`. Neither the binding's `var` nor
an expected result type selects exclusive access.

Ordinary dot calls borrow as declared. `cursor.next()` needs a writable cursor
when the method declares `mut self`. The same exclusivity and lifetime
checks apply as for a written `mut` argument. A method cannot implicitly
move a named affine receiver. Use `(take input).lines()` to transfer
a named stream or `stdin().lines()` to transfer a fresh one.
A proved `Copy` receiver is copied and remains available. A named affine
place requires explicit `take` in any written consuming argument,
including the receiver of a qualified call (`Finish.finish(take x)`),
even on its last use. Within a body, an owned affine result can leave
through an explicit `return`.

Parenthesized variant constructors take their payload arguments. Write
`Some(take text)`, `Err(take cause)` or `.Input(take cause)` for a named
affine value, just as for a consuming function. A fresh expression
(`Some(text("ok")?)`) or a proved copy (`Some(7)`) needs no marker.
This rule applies even when another branch supplies the result type.
It does not apply to patterns: `Err(cause)` binds a payload there.

A direct `return cause` or `fail cause` has no argument list. Like a
tuple element or a field in a brace literal, the expression is already
in an owning position. It can move an owned value, never a borrowed one.

The receiver or callee is evaluated first. Each supplied argument is
evaluated and its access or ownership acquired strictly left to right in
written order. Each loan starts at that argument, with no reservation
phase. Thus `update(mut xs, xs.len())` conflicts, and evaluating the
length into a local first is valid. If a later argument exits early, the
call is abandoned. Acquired loans end and prepared owners are dropped in
reverse acquisition order before crossed lexical cleanup. Completed
effects and transfers stay completed.

Two places can be read together. Exclusive access forbids all competing
access to overlapping storage for the duration of the loan. No independently
usable stored pointer in safe value data aliases an exclusive place. A
parent loan suspended by a reborrow provides no competing access. This
gives LLVM the access facts for `noalias` where valid, scalar
replacement, and vectorization.

### Range parameters and views

`xs: [T]` borrows contiguous initialized elements for reading. `mut xs: [T]`
lends exclusive element access. An array, list or compatible view supplies
the range without allocating or copying elements. The element type can
infer `T`. An exclusive view can be reborrowed for reading; overlapping
writes wait until the shared loan ends. `mut` at the call authorizes the
exclusive borrow. Neither form grants permission to replace the caller's
descriptor or resize the owner.

`[T]` is a parameter form, including in callable signatures. It cannot be
a local, field, result, generic argument or `take` parameter. To keep a
range as a value use `view [T]` (shared, `Copy`) or `view mut [T]`
(exclusive, noncopyable). Moving the latter transfers the loan, not the
elements. Both remain dependent on their backing. `mut dst: view [T]`
permits replacing a shared descriptor, not writing through it. Replacing
an exclusive descriptor requires `mut dst: view mut [T]` and appropriate
writeback bounds. A `var` binding alone never upgrades shared access.

```vero
fn prefix(xs: [u8], n: int) -> view [u8] from xs { return xs[..n] }
fn reset(mut dst: view [u8] <= value other, other: view [u8]) { dst = other }
```

### Read text views

Where a read context expects `Str`, `Text` and `TextBuilder` can supply
it without an explicit `.str()`. This borrows the same bytes as `.str()`,
with the same backing dependency, and does not allocate, copy bytes, or
retain the owner. It does not infer `Str` for an unconstrained type parameter
or satisfy a `mut` or `take` argument. A view of a locally owned value
cannot escape that owner, even through a dependent return.

<a id="origins-elision-and-variance"></a>
<a id="unified-first-class-references"></a>

## Dependent views

`view struct` and `view enum` declare nominal products and sums that can
contain views. `Str`, `view [T]`, `view mut [T]`, `TableSpan[T]`, and
`MutTableSpan[T]` are built-in dependent views. They give direct access
through ordinary field and index syntax. The checker tracks which storage
backs each view and whether access is read-only or exclusive.

A dependency travels with a view through assignments, copies, calls, and
returns. It also travels through `Option`, `Result` (including fallible returns),
tuples, arrays, and the active payload of a dependent enum. A generic instantiation inherits the
restrictions of any view it carries. A wrapper provides no way to hide
a dependency from the checker.

A value with a scoped dependency can live in a local scope or in a
view aggregate within that scope. It cannot be stored in an ordinary
struct, a `Box` or an escaping closure. A list or deque can retain a
`Copy` view, as can a map for either its keys or its values. The collection
then depends on the view's backing. See [independent storage](03-data-and-containers.md#independent-storage).

A borrow-backed result can return to the caller when its source remains
valid there. During a view’s lifetime, the checker rejects any mutation,
replacement, clear, move, or destruction that would invalidate it or
conflict with its access. Disjoint mutation remains legal. A loan can end
at its last use, independently of the source owner's lexical cleanup.

A direct read of `row.key` need not keep the backing of `row.value`
live. The fields must have independent backing, and no remaining path
may use `row.value`, including a back edge, a deferred read, or a
read through another view. Passing `row` to a function uses the whole
record even if the current implementation reads only `key`. A method
can instead declare a [regional read](#named-disjoint-regions-partial-self-borrowing).
For example, `fn name(read(header) self) -> Str from value self.key`
can read every field in `header` during the call. Only `key` supplies
the result’s backing. Changing the result source alone does not narrow
what the method can read.

If `key` is private, a public getter can instead declare
`fn name(read(header) self) -> Str from value self`. The result can
inherit backing from any field in `header`, but not from a field outside
that grant. The caller can replace the receiver and keep the result
if the inherited backing survives. With `from self`, the result can also
borrow the receiver’s `header` storage, so replacement must wait.

Literal-backed views such as `"hello"` of type `Str` and `b"..."` of type
`view [u8]` have program-long validity. Copies and subviews of that
storage retain this validity. A view proved to have program-long validity
can be captured by an [`own` closure](06-callables-and-erasure.md#closures-and-captures)
when the environment cannot later acquire a scoped dependency. This is
a proof about a capture, not a guarantee about its type. Even a list of literals has type
`List[Str]`, which does not promise [independent storage](03-data-and-containers.md#independent-storage).

<a id="output-origin-elision"></a>
<a id="loan-retention-across-interfaces"></a>

### Return dependencies

A result that can carry a view can name its possible backing sources.
Write `from ()` to promise that no scoped dependency escapes through the
result. A caller can then discard the input owner before using the result.
For example, `label` can return either literal, but not `s` or a slice of it.

```vero
fn after_prefix(line: Str, prefix: Str) -> Str? from line {
    return line.strip_prefix(prefix)
}

fn suffix(s: Str, offset: int) -> Str {
    return s.slice(offset..)
}

fn label(s: Str) -> Str from () {
    return if s.is_empty() { "empty" } else { "present" }
}
```

`after_prefix` reads two strings but only `line` backs the result. A
caller can release the owner of `prefix` immediately after the call.

Without a clause, a signature can imply a source in two cases:

- A direct view (`Str`, `view [T]`, `view mut [T]` or `dyn`) can borrow the sole
  eligible input if that input is read or mutable.
- Returning the input's own type can forward its dependencies. Thus
  `fn keep[T](take x: T) -> T` implies `from value x`: the result can
  keep views already carried by `x`, never borrow its destroyed storage.
  A read or mutable input supplies the ordinary `from x` bound.

Apply these rules inside tuples, `Option` and `Result`, including `!`.
In `fn decode[E](line: Str) -> Str ! E` only the success can depend on
`line`. Replacing `E` with a view record does not grant it a source.
Write one explicitly to return an excerpt in that record. Compare
normalized declared types, not private fields, bodies or call-site
substitutions.

Count eligible inputs once for the signature. With zero or several, an
unqualified result has no scoped source. A receiver has no priority:
a method reading both `self` and a `Str` key must write `from self` to
return a view into the receiver alone.

- Count read and mutable inputs, and consuming inputs that can carry
  a view. Do not count scoped callbacks.
- Ignore read inputs of primitive integer, float, `bool` or `Index[N]`
  type. Thus `suffix` retains `s`, not `offset`. Such inputs can still
  be named explicitly. Neither `Copy` nor `Storable` makes an abstract
  input a scalar.

An empty bound applies only to a result that can carry a view. It does
not grant storage permission, waive cleanup, or restrict writes. A
writeback clause (`<=`) still needs at least one source.

A dependency source names an input, or the dependencies of selected
incoming values. Use `from p` for the ordinary conservative form,
`from value p` for inherited dependencies only, and
`from value p.field` or `from value p[*]` to narrow inherited dependencies
to selected fields or elements. Sources can be combined, for example
`from (value p.payload, fallback)`; the existing unparenthesized comma
list is equivalent.

A bare source `p` permits both borrowing the caller's storage accessible
through that parameter and inheriting the dependencies of its incoming
values, including views in reachable cells. A `value` source permits only
inheriting dependencies already carried by the selected incoming value
or values, including reborrowing their existing referents within the
original access permission. It does not permit forming a new dependency
on the selected value's own storage merely because it was read there.
A consuming input can forward the dependencies of the value transferred
to it, but neither form permits a loan into callee-owned storage that
will be destroyed or moved on exit.

The optional selectors on `value` and `shape` sources are checked field names,
tuple field numbers, and `[*]` for all elements of an array, list or
span. Selectors compose, such as `value p[*].payload`; they are not
runtime expressions or a new access permission. A selector must be
well-typed under the declaration's visibility and generic bounds; a
public contract may name only publicly visible projections. Opaque
representations use the whole-value form. Selecting elements through
a descriptor does not by itself inherit the descriptor's access loan:
the selected values supply the dependencies. If a selected value really
depends on that same storage, its dependency still survives.

```vero
view struct Packet {
    data: Array[u8, 8],
    payload: view [u8],
}

fn bytes(p: Packet) -> view [u8] from p {
    return p.data[..]
}

fn payload(p: Packet) -> view [u8] from value p.payload {
    return p.payload
}

fn first(xs: [view [u8]]) -> view [u8] from value xs[*] {
    return xs[0]
}
```

These clauses are upper bounds on dependencies, not on the exact address
or identity of the result. A caller of `payload` or `first` can release
the containing packet or element array if the inherited dependencies
allow it. A caller of a broad `from p` contract must allow the storage
borrow as well, even if a particular implementation only copies an
independently backed view. Type equality between a result and an input's
element is not proof of the narrower guarantee. An opaque function
cannot acquire exclusivity or a definite target merely by naming a
dependency source. A result that lends a subrange carries its actual
access authority, including any independently proved disjointness.

All source terms refer to incoming dependencies and eligible storage
at argument acquisition, not to a name's final contents after mutation.
If a function assigns `src` into `p` and returns that new value, it must
declare `src` as a possible result source (unless already covered by
another declared incoming source). A local copy preserves the
dependencies of the value it read. A call uses its checked public
contract, not the private body; possible dependencies remain protected
until their last use or proof of absence, including within `Option`,
`Result`, and other aggregate results. A wrapper cannot silently narrow
or erase the contract. The return contract never extends the backing
storage.

`-> ViewType from src` returns a view such as `Str`, `view [T]`, or a
`view struct`, possibly carried in a result or aggregate. It borrows
storage or forwards a view dependency. Acquiring an owned non-view
payload follows the ordinary ownership rules. For example,
`-> Option[Box[int]] from self` cannot lend a borrowed box as an owned
payload. Use a [yielding accessor](#yielding-accessors) to project an
arbitrary element of a stable collection. A built-in dependent owner
such as [`ArenaVal[T]`](03-data-and-containers.md#scoped-arena) uses
`from` to name its backing storage and transfers ownership of a value
it already owns.

### Structural forwarding

Use `from shape x` to forward the dependencies of a `Copy` value without
mixing its components. The selected input and the qualified result must
have the same type under the declaration's bounds. Two different type
parameters don't match just because a caller might supply the same type.

```vero
fn first[T: Copy](xs: [T]) -> T from shape xs[*] {
    return xs[0]
}

fn choose[T: Copy](x: T, y: T, flag: bool) -> T from (shape x, shape y) {
    if flag { return x }
    return y
}

fn apply[T: Copy](x: T, f: (arg: T) -> T from shape arg) -> T from shape x {
    return f(x)
}
```

For a pair, the first result member of `choose` can depend on the first
member of either input, not on backing exclusive to a second member. The same
rule applies recursively, including through an unknown `T`. Indexing
joins possible elements, not sibling fields within each element. Two
fields can still share backing. The contract promises neither equal values
nor which input wins. A constant needs no backing.

A generic body must prove this correspondence before specialization.
A call with a common bound, including ordinary elision or `from value x`,
doesn't establish it. Neither does a read after a call that may have
redistributed the value's dependencies. A shape promise can satisfy
the corresponding common bound, not the reverse. In particular, a
callback allowed to swap two strings cannot supply `apply`, even if
its current implementation returns its argument unchanged.

Use shape sources only on results, not writebacks or lending clauses.
A result component can have its own correspondence, for example
`Option[T from (shape x, shape y)]`.

### Component result sources

A trailing common bound on an aggregate covers every dependent component.
For independent results, qualify tuple members, standard wrapper payloads,
or view-struct fields separately. Parenthesize a qualified operand of `!`.
These annotations belong to the function interface, not the identity of a
stored type.

```vero
fn pair(a: Str, b: Str) -> (Str from value a, Str from value b) {
    return (a, b)
}

fn lookup(rows: Str, key: Str) -> (Str from value rows) ! (Str from value key) {
    if rows == key { return rows }
    fail key
}

view struct Row {
    key: Str,
    value: Str,
}

fn row(a: Str, b: Str) -> Row(key from value a, value from value b) {
    return Row { key: a, value: b }
}
```

Bind sources to the immediately enclosing signature. Choose a common bound,
shape sources or component bounds at each node. Do not mix them. An empty bound counts:
`(Str from value s, Str from ())` can release `s` after the first member’s
last use even if the second survives. Apply the ordinary source
elision rule separately to each unqualified dependent component. A sole
consuming input can forward inherited dependencies only. The equivalent
explicit result type for `lookup` is
`Result[Str from value rows, Str from value key]`, with explicit
`Ok` and `Err` construction in the body.

A view struct result writes a parenthesized field list after its type.
Each entry names one field, or a dotted path through nested view-struct
fields, and gives that component's source clause. A field entry may use
`from ()`. Fields not named follow ordinary per-component elision. A
view-bearing field participates in its field entry only: projecting one
field keeps only its declared possible sources, so independent field
backings can be released separately. Named fields must be view-bearing;
a public contract may name only publicly visible fields. The checker
verifies the body against each field's bound, so swapping independently
sourced fields under the unchanged contract is rejected. Field bounds
can also appear inside tuple and wrapper components, such as
`Result[Row(key from value a, value from value b), Error]`. A view struct
without field bounds, and a nominal view enum, keep a whole-result bound.

A caller projects the selected component's possible sources, including
any covering bound. A successful match can discard dependencies exclusive
to absent cases, never completed writes. Joins union possible sources for
each component. An opaque nominal result's bound covers every compatible
projection, including a later field selector through an imported getter.
A wrapper that publishes a broader bound loses precision for its callers.
The checker cannot recover a narrower contract from a private body.

### Lending clauses

`from` describes the returned value. `lends(...)` describes what later
operations on that value can lend. A clause after the result publishes a
guarantee; one on a parameter requires that guarantee from its argument.
The operation path starts at a method and projects through the result:
`next.Some.Ok` selects the success payload, not the error or the whole
cursor. An omitted component keeps its ordinary declared dependency.

```vero,run
enum Err { Bad }
view struct Packets { data: view [u8], pos: int }
impl Cursor[Result[view [u8], Err]] for Packets {
    fn next(mut self) -> Result[view [u8], Err]? from self {
        self.pos += 1
        if self.pos == 2 { return Some(.Err(.Bad)) }
        if self.pos > 4 { return None }
        return Some(Ok(self.data[..self.pos]))
    }
}
fn packets(data: [u8]) -> Packets from data lends(next.Some.Ok from data) {
    return Packets { data, pos: 0 }
}
fn first_long[C: Cursor[Result[view [u8], Err]]](mut scan: C lends(next.Some.Ok from value scan), n: int) -> view [u8]? ! Err from value scan {
    for item in mut scan {
        let bytes = (take item)?
        if bytes.len() >= n { return Some(bytes) }
    }
    return None
}
fn main() {
    let data: Array[u8, 4] = [1, 2, 3, 4]
    var scan = packets(data)
    let .Err(.Bad) = first_long(mut scan, 3) else { trap() }
    let Ok(Some(a)) = first_long(mut scan, 3) else { trap() }
    let Ok(Some(b)) = first_long(mut scan, 3) else { trap() }
    assert(a.len() == 3 and b.len() == 4)
}
```

Here the result of a step can survive another advance because its bytes
come from `data`, not from the mutable position. Removing the parameter
bound leaves only the step loan. Neither the constructor's private body
nor a concrete specialization can supply a missing public guarantee.

In a source, `q.next.Some.Ok` projects the published operation result;
`value q.next` selects dependencies carried by a field named `next` in
`q`. Neither spelling executes a call. In
`f.call(value x from q.next.Some.Ok)`, substitute the projected backing
for the **formal name** `x` in the callable contract. A trait implementation
can rename that parameter without changing its slot. Substitutions compose;
keep any independent receiver dependencies in the result.

A projected trait operation includes the trait arguments selected by the
bound. For example, if `T: Pick[int]`, a projection of `s.pick` on `s: T`
cannot be proved by calling `Pick.[u8].pick`, even if that call is legal.
At a call to the wrapper, substitute the actual types and use the
[same result guarantees as a direct call](05-generics-and-traits.md#coherent-traits-and-associated-members).
An ambiguous projection is an error.

A mutable parameter can permit growth, for example
`mut q: Words <= value label lends(next.Some.Err <= value label)`.
The first bound covers storage writes; the second allows the specified
operation's backing to grow by that source. Neither authorizes unrelated
writes. Check the provider inductively: establish the guarantee at
construction and preserve it across every reachable operation and state
update, including delegated methods and repeated calls. Forwarding a
modified provider requires proof for the modified state.

At a join or dynamic index every possible provider must meet the required
bound. Erasure to a trait or callable keeps only guarantees in the exposed
contract. It cannot recover precision by inspecting the erased provider,
combine unrelated component proofs, or introduce runtime calls for a
projection. A result guarantee is not a guarantee on a nested provider.

### Writable view dependencies

Publishing a dependency into caller-visible storage is a writeback
effect. A writable parameter can change the value in the caller's
place (if passed with `mut`) or change storage through a writable
dependent view it carries. Both use the same dependency rules. Taking
a mutable descriptor transfers the descriptor, not its referent;
writes to external storage reachable through a `take` parameter
are also writeback effects.

```vero
fn save(mut dst: Str <= src, src: Str) {
    dst = src
}

fn replace(mut dst: [view [u8]] <= value src, src: view [u8]) {
    dst[0] = src
}
```

`dst <= src` permits publishing dependencies from the incoming source
into surviving view-bearing storage that the incoming destination grants
permission to mutate. The source forms and source lists are the same
as for `from`, including `value` selectors. A `mut` parameter can
declare this effect for its caller place and writable reachable cells;
a `take` parameter can declare it only for surviving external cells
reachable through its transferred value. A read parameter cannot be a
writeback destination. A generic declaration checks these conditions
against its bounds and signature; an instantiated non-view-bearing
route needs no dependency propagation. Merely marking a destination
does not grant access, permit moving an indexed affine value, or permit
a new self-referential owner.

Without a declared source, a destination may retain or redistribute
its own incoming value dependencies, or receive independent static
values; it cannot acquire another input's dependency or publish a fresh
loan of its own owning storage. Source terms name the incoming values,
not later assignments to parameter names. If a descriptor is rebound
or transferred within a body, writes are attributed to the original
caller-visible storage reached by the current descriptor, not to the
variable holding it. A write to a local owner has no caller writeback
effect; escaping a loan of that owner remains invalid. Every possible
surviving destination must be covered by its own contract, including
a write through a nested view, a yielded place, a forwarded helper, or a
generic/trait call. A published effect does not permit violating
exclusivity or storage eligibility.

At a call, snapshot incoming source dependencies before applying any
writebacks. A source that selects cells reachable through a view uses
the incoming cells, not a stale descriptor-formation snapshot. Effects
are conservative may-publish effects: apply each destination’s sources
to all the places it can write, retaining any incoming dependency that
can remain. This covers swaps, competing destinations, retargeted
descriptors, and completed writes before typed failure. A function
that forwards a newly published dependency must name its original
incoming source; a chain of parameter mutations cannot launder it into
a different source name. Check every ordinary exit, including failure.
No writeback clause promises a definite replacement. A caller that
needs the stronger release guarantee can assign an explicitly returned
replacement value to its own place. The language does not infer a
must-replace contract from a callee body.

Storing a view through a mutable descriptor, or through writeback into an
element place, updates the backing element's stored dependency. A later
read through any descriptor or alias of that backing observes the stored
dependency, including a descriptor formed before the store, so a stored
view cannot outlive its backing through a pre-formed descriptor or a copy
of one of its elements. A copied view retains the dependencies of the value
read, independently of subsequent writes to the slot that contained it.
Replacing a slot neither changes the backing of an earlier copy nor extends
its validity. The checker may conservatively merge possible stored
dependencies when a destination is ambiguous. It may discard an old stored
dependency only to the extent that the write definitely replaces the
corresponding value on every relevant path; uniqueness of an enclosing
aggregate alone does not establish uniqueness of a projected element.

<a id="public-disjoint-splits"></a>

### Disjoint views

Read-only views such as `Str` and `view [T]` are `Copy`. Mutable views
such as `Mut[T]`, `view mut [T]` and `MutTableSpan[T]` are affine and
non-`Storable`. `Mut[T]` borrows one writable place (`Mut.from(mut x)`)
without a length field and exposes its target through `access(mut self)`
(`with mut v = m.access() { ... }`) and `inspect(self)` (`with v = m.inspect() { ... }`).
Because `Mut[T]` carries an exclusive loan tracked by `from`, streaming
adapters such as `json.Writer[S]` can borrow a caller's sink instead of
taking ownership of it. Reborrow a mutable view to narrow access. A checked `mut xs.split_at(i)` yields two disjoint exclusive child views
on success. The checker preserves their established
disjointness and restricts the parent. A failed split yields no
child loans. Two arbitrary runtime indices give no disjointness proof. A span's
index is relative to the start of its current range. Slicing, splitting
and reborrowing preserve actual backing coordinates and access authority;
a constant index into a shifted span is not a constant index into its
owner. A checker that lacks a proved translation conservatively accounts
for all possible cells within the permitted range. A possible target is
not a definite one merely because it is the only target the checker
resolved.

## Yielding accessors

An accessor is an inherent method that lends a receiver place to a caller
body. It borrows its receiver and cannot take ownership of it. Its
parameters use ordinary call acquisition, and its receiver declares
the whole-receiver or [named-region footprint](#named-disjoint-regions-partial-self-borrowing)
required by the accessor. The checker verifies all receiver access,
including the yielded place and cleanup, against that footprint.

```vero
struct Counter {
    count: int,
}

impl Counter {
    accessor always value(mut self) -> mut int {
        yield mut self.count
    }

    accessor always inspect(self) -> read int {
        yield self.count
    }
}
```

Additional parameters follow the receiver as in a method declared
with `fn`. `-> mut V` requires `yield mut place` for a writable place
of type `V` in the exclusive receiver footprint. `-> read V` uses `yield place`
for a readable place of type `V` in the receiver footprint. An activation
can yield at most once. The declaration determines how callers bind the place:

- `accessor always` must yield on every successful path. Use `with`.
  There is no `else`. The guarantee does not imply termination or rule
  out a trap.
- An `accessor always` can declare `-> mut V ! E` or `-> read V ! E`.
  Acquisition can fail **before** yielding. The accessor runs its cleanup,
  skips the caller body and returns the error. If the body produces `T`,
  the whole `with` expression has type `Result[T, E]`. Apply `?` or `catch`
  after the closing brace to handle acquisition. A transfer inside the
  body still targets the caller. A body that cannot fall through uses
  the expected success type, defaulting to `void`. An acquisition error
  cannot carry a view: the projection loan ends before the handler runs.
- Plain `accessor` is infallible but may finish without yielding. Use
  `if let`, even if the current implementation always yields. Callers
  cannot infer a stronger guarantee from the body.

A read accessor on a shared receiver can lend a field that is itself
a view. The receiver can itself be borrowed, for example a shared
owner bound by matching a list element. The original place stays
borrowed through accessor cleanup, even after the last use of the
yielded value. The loan covers the caller body, not an independent
return value. Copying a descriptor, selecting a field of a yielded record or
passing it through a generic helper does not extend that loan. A caller
can keep an independent result such as a byte count or a `text(value)?`
snapshot. To let a caller keep a borrowed result beyond the body, use a
function with a [result source](#component-result-sources) instead.

A mutable accessor can lend an independent field of a view record
through a named region. For example, `mut(stats) self` can lend a
counter as the caller replaces a range view in a separate data region.
The provider cannot access that span, even in deferred cleanup.

Replacing a shared view through a mutable place changes what the
receiver can depend on. For example, after
`with mut name = route.target() { name = owner.str() }`, the caller
must keep `owner` alive as long as the route can still use the new name.
Caller cleanup can change the final value. Provider cleanup can copy it
to a different field. On every exit, including failure, the checker
therefore retains existing backing and adds the final value's backing
to every possible component within the receiver grant. No private field
path is promised.
An enclosing function that publishes the change through a parameter
must declare the corresponding `<=` source.

For user-defined mutable accessors the checker supports this writeback
for `mut Str` and `mut view [T]` when the only parameter is a mutable
receiver with shared backing. It can grant the whole receiver or one
named region. In the latter case, reading an unrelated region need not
keep the replacement alive. Otherwise the granted regions and yielded
type must be independent.

Both forms bind one name. Write `mut` exactly when the projection is
writable. An infallible `with` produces the body's tail value, or `()`
without a tail. A conditional projection uses the ordinary
[`if` arm rules](04-control-and-errors.md#matching-patterns-and-early-exits).
The body acquires its result before cleanup. It can return a copy or a
new owner, but not a loan of the yielded place. A provider can forward
a `yield` through a cleanup-only continuation, not inside a value operand.

```vero
with mut n = counter.value() { n += 1 }
let next = with n = counter.inspect() { n + 1 }

if let mut value = counts.entry(key) {
    value += 1
}
```

For an indexed mutable argument such as `increment(mut xs[i])`, the
receiving call supplies the body. An accessor can itself have an indexed
receiver, as in `with mut n = counters[i].value() { n += 1 }`. Evaluate
and bounds-check the index once before activating the accessor. Inside a
[`defer`](04-control-and-errors.md#late-use-lexical-defer) body, that
evaluation happens when the deferred code runs, not at registration.

When a conditional accessor finishes without yielding, the body is skipped and
any `else` runs. A map miss takes this path. Ordinary checked indexing
traps on an invalid index. On yield, the accessor suspends and the
caller gets direct access to the place under a read or exclusive loan.
Conflicting parent access is frozen for the lifetime of the child loan.
Overlapping nested projections conflict whenever either requires
exclusive access. Arbitrary keys confer no disjointness proof.

On every ordinary exit from the caller body, including fallthrough,
`?`, `return`, `fail`, `break`, and `continue`, the caller first
runs the body's cleanup and ends its child loans. A projection cannot
escape in an outgoing payload. The accessor then resumes its
cleanup-only post-yield path exactly once, before the pending exit
continues. That path cannot yield again, fail, or replace the pending
exit. An early exit during acquisition runs the cleanup for the state
actually acquired. Traps abort without unwinding, including during
cleanup.

## Named disjoint `region`s (partial-self borrowing)

```vero
struct Ledger {
    balance: int,
    limit: int,

    region accounting { balance }
    region policy { limit }
}

impl Ledger {
    fn add(mut(accounting) read(policy) self, amount: int) {
        self.balance = min(self.balance + amount, self.limit)
    }
}
```

### Region rules

The struct declaration verifies that every named region contains only its
own fields, with each field in at most one region. Fields outside named
regions remain available to whole-receiver access. The checker grants a
regional method the declared portions of the receiver and checks every
direct and transitive access against that grant.

`mut(accounting) self` can read and write the accounting region. Reading
another region requires a separate grant, here `read(policy)`.
Actual disjoint regional accesses can coexist. A shared regional read
conflicts with mutation of that region. Whole-receiver access requires
all regions to be available for the requested intent. Whole-value
mutation, transfer, and destruction require them all to be free of loans.

### Regional writeback sources

An inherent method can update two private regions together without
making each depend on both inputs. Put `<=` inside a `mut` grant to
bound the backing that can survive in that region. The caller needs the
region names, not the field layout.

```vero
view struct Entry {
    text: Str,
    file: Str,
    region content { text }
    region origin { file }
}

impl Entry {
    fn set(mut(content <= value line) mut(origin <= value path) self, line: Str, path: Str) {
        self.text = line.trim()
        self.file = path
    }
}
```

`content` may keep views it held on entry, inherit views from `line`, or
receive static values. It cannot acquire backing from `path` **or from the
incoming `origin` region**. Otherwise a second call could copy the first
file name into `text`. The same rule applies in reverse to `origin`.
Neither grant promises to replace the old value.

- A bounded grant names one writable, view-bearing region and a nonempty
  [writeback source list](#writable-view-dependencies), for example
  `mut(content <= (value line, value fallback))`. Sources name other
  parameters, not `self`. A `read` grant cannot publish a writeback.
- A grant without a bound keeps the ordinary rule: it may redistribute
  incoming dependencies from any region the method can access. A clause
  after `self` supplies a common set of additional sources to all writable
  regions. Do not combine that form with bounds inside grants.
- Check the original backing of each surviving write, including writes
  through reachable cells and helpers, on success and failure. If a write
  can reach several regions, it must satisfy each possible destination.
  A caller snapshots the incoming dependencies before applying any effects.
  A broader wrapper loses precision; it cannot hide a possible source.

## Partial field moves and readiness

A partial move out of an owned aggregate makes the selected place
uninitialized. It remains possible to use initialized, disjoint places.
Using the whole value requires restoring full initialization. Partial
moves out of a value with custom `Drop` are forbidden because its cleanup
needs the whole value. The same boundary applies to restoration: after
moving a value with custom `Drop`, assign the **whole** receiver before
writing its fields. A field assignment on an already live receiver is
unchanged. For example, after `drop(take packet.handle)`, assigning a new
`packet.handle` is valid; assigning only `packet.handle.fd` cannot create a
new owner. A plain record or tuple can still be restored field by field.
On an early exit cleanup visits only the fields that are initialized;
no custom hook ever receives a partly initialized `self`.

Assigning through a box requires a live box; it cannot recreate a moved
box by writing into its former payload. When a place has already borrowed
storage to reach an indexed field (for example, `owner.rows[i]` through a
box), that storage stays borrowed throughout evaluation of `i`. If computing the
index needs exclusive access to the owner, compute it first, then index.

Moving out of a borrowed place requires a checked
replacement or a proved restoration before access returns. `replace`
and `swap` keep their places initialized on ordinary exit.

At a control-flow join, a place is definitely initialized only if it
is initialized on every reachable incoming edge. A move on any arm
that reaches the join leaves the place unavailable after the join
unless it was reinitialized on that arm. Initialization checking
does not correlate separate conditionals, even when they test the
same unchanged discriminator. Cleanup still follows the actual
path and destroys only the initialized parts.

<a id="bounded-loan-analysis"></a>
<a id="outcome-conditioned-transfer-summaries"></a>

## Modular place and dependency checking

One polynomial checker tracks places, initialization, access rights,
view dependencies, closure captures, named regions, and outstanding
task and device loans. It uses exported module summaries for intent,
return and writeback dependency sources, and checked access guarantees.
Callers need no private-body inspection or separate proof language.

A scoped closure may read or mutate captured places within its checked
access and dependencies. It cannot escape those places. An owned closure
holds acquired values, using ownership transfer for affine captures and
structural copying where allowed. It carries no non-escaping capture.
A scoped task or device operation may hold a loan until proven
completion. An escaping environment must own its storage and meet the
execution boundary's thread and memory-space requirements.
