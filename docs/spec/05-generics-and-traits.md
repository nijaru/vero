# 5. Generics and Traits

## Check-once generics, inference, and defaults

Functions, types, traits, and implementations can bind types and compile-time
constants, as in `[T: Equal, const N: int = 16]`. Check each generic body once
using its declared bounds and signature well-formedness constraints,
including those imposed by [SIMD types](07-numerics-and-text.md#portable-simd).
That check fixes method selection, copy and move
decisions, access, dependencies, and cleanup. Specialization substitutes into
the checked body. It cannot discover a new member or make an invalid body valid.
Generic type parameters bind only to concrete, statically sized types, never to
bare [`dyn Trait`](06-callables-and-erasure.md#dynamic-dispatch). `Box[dyn Trait]`
is a concrete owner type and can bind a generic type parameter.
Built-in raw pointers and their pointee casts also accept the opaque
[`CVoid` pointee](09-representation-and-tooling.md#foreign-interfaces).

A type parameter without an independence guarantee may carry scoped
dependencies. Normalize aliases and apply the public well-formedness
requirements of signature types. For example, `mut xs: List[T]` entails
`T: Storable`, as does returning `List[T]`. A generic nominal declaration
exports the requirements imposed by independent fields without exposing
their names. A local `List[T].new()` cannot impose a requirement on callers:
write `T: Storable` if the signature does not already entail it. Check
these obligations at calls. An implementation cannot strengthen the
requirements of a trait method. Associated types may declare bounds,
for example `type Error: Storable`.

Const generic parameters bind values of `bool`, `int`, `uint`, the
fixed-width integers `i8` through `i64` and `u8` through `u64`, or
`Index[N]`. This keeps float representations such as negative zero
and NaN bit patterns out of type identity.

For a direct function or method call under `?` or `catch`, the expected
value type constrains the success type, not the error type. For example,
`let bytes: List[u8] = List.from([1, 255])?` checks both literals as
`u8`. A value of 256 is rejected at the literal. No narrowing conversion
is inserted. The same rule applies to the payload of an option under `?`.

Type and constant defaults apply after inference from explicit arguments and
local constraints. A named parameter can also have a declaration-checked
constant default such as `limit: int = 100`. An optional parameter can
default to `None` or `Some` of a scalar constant expression. For example,
omitting `limit: int? = None` passes no limit; supplying `limit: 0` or
`limit: Some(0)` passes zero. Only a call through a resolved declaration can omit that
argument.

A scoped read callback can default to a plain function or a capture-free
closure. The defining module checks it against the parameter signature,
even if every caller supplies an override. The default cannot refer to
another parameter or infer a missing type argument. Its body runs only
when the callee invokes it.

```vero
fn accepts(line: Str, where: (Str) -> bool = |_| true) -> bool {
    where(line)
}

fn main() {
    assert(accepts("INFO"))
    assert(not accepts("INFO", where: |s| s.starts_with("WARN ")))
}
```

A callback signature can supply local constraints. In this example,
`widen` fixes `T` to `u8` and `R` to `int`, so the caller need not
repeat either type. A closure can supply the same information. Conversely,
a later argument can supply a closure's parameter type. Match arguments
to parameters by label or position first. A local, an integer range,
a suffixed number, or a boolean, byte, text or byte-string literal
supplies its type without evaluating the argument. An unsuffixed number
does not supply a default type at this step: in the second call below,
the closure determines the type of `8`.

A later callback can supply types for an earlier one. Use the signature
of a named non-generic function or a local callable, or the written
parameter and result types of a closure. For example, if `send` takes
`(T) -> void` and `() -> T`, `send(|n| { let _ = print(n) }, || -> u8 { 3 })` gives
`n` the type `u8`. With `|| 3u8` instead, the checker would have to inspect
a later body to infer `n`. Annotate `n` or bind the second closure to a
local before the call.

An array literal can supply its length and element type together. Set
aside unsuffixed numbers for this step. At least one element must remain,
and every remaining element must supply the same independently known
type under these rules. For example, `[0, 2, 3u8]` and `[3u8, 2, 0]`
both supply `Array[u8, 3]`; `[0, 2, 3]` does not choose `int` for an
earlier callback.

Apply this rule recursively to [nested arrays](03-data-and-containers.md).
A nonempty row of unsuffixed numbers can take its type from another
row. For example, `[[0, 1], [2, 3u8]]` supplies `Array[Array[u8, 2], 2]`
in either row order. The ordinary element check still verifies row
lengths and numeric bounds. Leave text owners and boxes to that check
because the expected type can request borrowing or erasure.

These deductions do not authorize an implicit span conversion to a bare
type parameter. Arguments are still checked and acquired in written order,
including any expressions in range bounds.

```vero
fn apply[T, R: Storable](project: (T) -> R, x: T) -> R { project(x) }
fn widen(x: u8) -> int { x.widen[int]() }

fn main() {
    let first = apply(widen, 7)
    let second = apply(|x: u8| x.widen[int](), 8)
    let byte: u8 = 9
    let third = apply(|x| x.widen[int](), byte)
    assert(first + second + third == 24)
    assert(apply(|x| x.widen[int](), 9u8) == third)
    assert(apply(|xs| xs[1].widen[int](), [0, byte, 2]) == third)
}
```

A known source type can supply item and error types through a
[scoped iteration](#scoped-iteration) bound. This works with or without
a callback:

```vero
import std.collections.Each

fn count[T](xs: some Each[T], p: (T) -> bool) -> int {
    var total = 0
    for x in xs { if p(x) { total += 1 } }
    total
}

fn cells[T, Row: Each[T]](rows: some Each[Row]) -> int {
    var total = 0
    for row in rows { for _ in row { total += 1 } }
    total
}

fn main() {
    assert(count(1..5, |x| x > 2) == 2)
    assert(count(p: |x| x > 2, xs: 1..5) == 2)
    assert(cells([[1, 2], [3, 4]]) == 4)
}
```

In `cells`, the outer array determines `Row`, then the row determines
`T`. Before checking each argument and before applying defaults, match
iteration bounds against the known sources' published implementations
or declared bounds. A unique compatible match can fill missing types.
Repeat while new types become known. Deductions from different sources
must agree.

In the second `count` call, the range supplies `Range[int]` before the
checker reaches its bounds. A later function call is not checked early
to provide context. If a source
offers both `Each[int]` and `Each[bool]`, a caller can select one with
a type argument or an annotated callback. The checker never chooses
between them by trying the callback body.

### Variadic packs

A trailing generic binder such as `...T: Display` introduces a pack of
zero or more types. Each type must satisfy the declared element bounds;
the types need not be the same. An ordinary function or inherent method
can have one pack parameter. The binder needs at least one bound. Neither
the binder nor the parameter can have a default. The parameter
`values: ...T` borrows its arguments for reading. Neither `mut` nor `take`
is valid, and the pack cannot be a backing source in `from` or `<=`.

```vero
import std.io.IoError

fn log[...T: Display](values: ...T, sep: Str = " ") -> ! IoError {
    print(...values, sep: sep)?
}

fn main() {
    log("count", 3, sep: ": ")?
}
```

Evaluate and acquire arguments left to right in written order. If preparation
exits early, ordinary call cleanup releases earlier acquisitions.
Forward the pack to another pack parameter with `other(...values)`,
expanding its elements in order at that argument position, or visit
them with `comptime for v in values { ... }`. Such a loop checks the
element against the pack bounds and visits each element in order, with
zero visits for an empty pack. A pack is not a first-class value and
requires no runtime container or erasure. Fixed parameters after the
pack are named-only.

### Inline bounded parameters

`mut target: some Store[Row]` introduces a fresh, inference-only binder
`S: Store[Row]` and declares exclusive access to a target of type `S`.
`pred: (Row) -> bool` likewise introduces a fresh binder for a scoped
callable. Each occurrence stands on its own. Use a named binder such as
`[T: Trait]` to share a type between parameters or project an associated type
in a result. Inference-only binders occupy no explicit argument slots.

## Coherent traits and associated members

A trait declares method requirements, default bodies, and ordinary associated
types such as `type Error`. A uniquely resolved projection can be written
`T.Error`. Use `type[T as Trait[Args]].Error` to name the trait explicitly.

A trait method without a receiver is an associated function. It can be called
as `T.name(...)` when `T`'s declared bounds uniquely provide it; the call is
checked once against those bounds and dispatched per instantiation. A method
with a receiver is called on a value, or qualified with the trait name and an
explicit receiver. An ambiguous or undeclared associated name rejects.

An implementation belongs in the defining module of the trait or the nominal
type. Aliases do not change ownership of an implementation. Implementations
must be disjoint for all allowed substitutions, and their binders must be
determined by the trait and implementing type. An implementation method can
inherit omitted parameters, binders, and result annotations from the
substituted trait signature. Any explicit annotations must agree, including
call permissions, result dependencies, and the error type. Compare `from`
and `<=` sources as sets for each result component or writeback destination.
Reordering sources is harmless; dropping one changes the contract. A call
to a trait method uses the trait's contract even on a concrete receiver.
If the method's error type resolves to `never` at the call, the method
returns its success type directly. A generic body where the error is
still abstract checks the fallible call once; specialization preserves
that result shape.

<a id="public-proof-forwarding"></a>

Across module boundaries, callers use the declared access modes, `from`
and `<=` dependency effects (including source selectors), and checked
disjoint projections. A wrapper can forward these
guarantees when its own body establishes them.

## Scoped iteration

The core loop rules use `Each` as the name of the scoped visitation
protocol. The loop head selects exactly one trait requirement.

```vero
pub enum Control { More, Stop }

pub trait Each[Item, E = never] {
    fn each(self, visit: (Item) -> Control) -> void ! E
}

pub trait Pull[Item, E = never] {
    fn next(mut self) -> Item? ! E from self
}

pub trait EachMut[Item, E = never] {
    fn each_mut(mut self, visit: (mut Item) -> Control) -> void ! E
}

pub trait EachTake[Item, E = never] {
    fn each_take(take self, visit: (take Item) -> Control) -> void ! E
}
```

| Loop | Required trait | Access and traversal |
|---|---|---|
| `for x in xs` | `Each` | Borrow a stable source and read its items. |
| `for x in mut cursor` | `Pull[Item]` | Read successive items with `next()`. |
| `for x? in mut cursor` | `Pull[Item, E]` | Read with `next()?`, propagating step errors. |
| `for mut x in xs` | `EachMut` | Borrow a stable source exclusively and update each yielded place in situ. |
| `for x in take xs` | `EachTake` | Acquire the source and transfer ownership of each visited item. |

For a concrete cursor, both `c.next()` and a pull loop use an inherent
`next` first, otherwise the `Pull` implementation. With `E = never`,
`next` returns `Item?`. An inherent method can specify a more precise
loan than the trait, as [JSON cursors](../stdlib/json.md) do.

For visiting loops the checker rejects a missing or ambiguous witness for the selected trait.
Traversal never copies or acquires a source to supply a missing entry.
In a consuming loop, `break` preserves items already transferred out of
the body. Body cleanup disposes of any item still owned there, and the
producer destroys the unvisited suffix exactly once.

Each visit finishes before another begins. A dependent item such as
`Str`, `Span[u8]`, or a `view struct` carries a fresh scoped loan.
The visitor may read, reborrow, or project during the visit and may save
an independent owned value. Any value that still depends on the visit
must die before control returns to the producer. The producer may then
reuse its buffer.

The loop prepares its source once, before starting traversal. A
`break` or `continue` in the source targets an enclosing loop under
the [loop rules](04-control-and-errors.md#loops-and-scoped-iteration).
In a visiting loop, body fallthrough and local `continue` yield
`.More`. A `break` yields `.Stop`. A `return`, `fail`, failing `?`, or
transfer to an outer loop saves any outgoing payload and yields `.Stop`.
The outgoing value cannot depend on the visit. A terminating path may
move an enclosing owner or return an unrelated view. A loop body is not
a callback capture boundary. After any required cancellation, visit cleanup runs before
producer cleanup, then the saved transfer resumes. A directly supplied
visitor closure has its own return boundary.

The checker requires the producer to handle every result from `visit`
before another invocation or a fallible step. After `.Stop`, the only
permitted path is immediate successful termination with registered cleanup,
or forwarding the stop through a checked traversal helper. A reachable
subsequent visit, failure, or other traversal work on that path rejects,
including through helpers and deferred cleanup. During stop-sensitive
cleanup, the checker rejects recognized stream advancement and unresolved
callbacks or trait dispatch. A helper receiving `visit` must preserve this
contract in its checked interface.

A pull loop stops by not calling `next` again. The deciding item has
already been consumed. Effect checking tracks `Pull.next` and JSON cursor
steps (`json_cursors`) so a visiting producer cannot advance a cursor
in stop-sensitive cleanup.

A function that consumes a loop without forwarding a visitor can run an
ordinary callback in its enclosing `defer`. At that point the producer has
finished cleanup. The same callback in a forwarding helper’s stop-sensitive
cleanup requires a proven non-advancing target. A scalar argument alone
is not proof: the callback can capture a stream.

For example, a filter can skip an item with `.More` and otherwise
forward the visitor's decision unchanged:

```vero
fn positives(xs: some Each[int], visit: (int) -> Control) {
    xs.each(|n| if n > 0 { visit(n) } else { .More })
}
```

Both the adapter and the receiving helper must preserve the stop
contract. A parameter of type `(int) -> R` does not establish that
contract just because one caller chooses `R = Control`. A helper that
returns successful `void` can hide a stop, so the caller cannot assume
it may resume traversal after the call.

### Fallible loops

Pull loops yield `void`. The `?` on the binding propagates errors from
individual steps, including the final check for EOF.

For visiting loops the selected trait determines the loop's result type.
With `E` known to be `never`, the loop yields `()`. Otherwise it yields `Result[void, E]`,
preserving the producer's result after cleanup. Apply `?` or `catch` to
the completed loop expression to propagate or handle its error. A `?`
on the source expression extracts the source before traversal begins.
An outgoing transfer from inside the body resumes after producer
cleanup, before either operator can act on a loop result.

```vero
import std.fs.File
import std.io.IoError

fn print_lines(mut file: File) -> ! IoError {
    for line? in file.lines() {
        print(line)?
    }
}
```

### Traversal helpers

- On `Each` and `Pull`, `any(pred)` stops at the first true result
  and `all(pred)` at the first false result. On exhaustion they return
  false and true respectively. Producer errors propagate. A stopped
  stream resumes after the deciding item.
- `Each.find(pred, visit_match)` calls the continuation during the first
  matching visit. `Pull.find(pred)` returns the match borrowed from the
  cursor. On both traits `find_map(project)` stops at the first `Some` and
  returns that independently owned result. Both distinguish absence
  from a producer error. On `Pull`, either helper leaves the cursor
  immediately after the matched item. Unread buffered input stays intact
  for the next traversal.
- A stable collection can offer a yielding read or mutable `accessor`
  for an arbitrary element type. The place is available only within
  the accessor body. An API returning an actual view may instead use
  `Option[View] from self`. A pull cursor can offer
  `next(mut self) -> Option[Item]` for lookahead, resumption, and `zip`.
  A refillable cursor uses `from self` and must wait for the loan to end.
  A stable cursor may use `from value self` to forward shared backing
  without borrowing its position. Exclusive reborrows still exclude
  conflicting access. A consuming cursor can instead return the item
  and a successor together.
- `fold` passes the owned accumulator and a borrowed item to each step.
  `try_fold` also permits typed step failure. If both the producer and the
  step can fail, `Result[Result[Acc, F], E]` distinguishes a producer error `E`
  from a step error `F`. The first failure stops traversal and preserves
  completed effects. See the [collection APIs](../stdlib/collections.md#stdcollections).

Statically dispatched traversal adapters specialize into the producer’s
loop. A `filter`–`map`–`fold` chain must not require a heap iterator,
clone, intermediate collection or virtual call. An `Each` map lends its result during the visit.
`Pull.map` requires `from value item`: `next` drops the item slot before
returning the mapped value. Both `Each` and `Pull` provide
[lazy `filter` and `map`](../stdlib/collections.md#traversal-search), `fold` and
`try_fold`. Adapters preserve the source's traversal mode. A stream
adapter borrows a named source exclusively or owns a fresh or explicitly
transferred source. Stopping it consumes the deciding item, not the
remaining input.

## Closed structural derives

`@derive(Copy, Clone, Equal, Order, Hash, Debug, Zeroable)` selects from
a fixed set.
Generated bounds follow fields and enum payloads. Derivation checks those
requirements at the type declaration, using conditional bounds for generic
fields where needed.

| Derive | Generated behavior |
|---|---|
| `Copy` | Copies each component and preserves any dependencies. Requires every component to be `Copy` and the type to have trivial destruction. |
| `Clone` | Explicitly clones components in declaration order. |
| `Equal` | Compares the case and active fields in declaration order. |
| `Order` | Requires `Equal`. Orders cases by declaration order and fields lexicographically. |
| `Hash` | Requires `Equal`. Hashes the case and active fields in declaration order. Equal values hash alike. |
| `Debug` | Streams the case or type name and calls `Debug` on each active field, stopping at the first sink error. |
| `Zeroable` | Lets the defining module opt a struct or enum into [zero initialization](08-concurrency-and-compute.md#memory-spaces-and-transfer). Requires a defined `Transfer` representation and zeroable fields or zero-case payload. |

Standard aggregates can supply structural implementations without a
derive. For example, arrays and lists compare lexicographically when
their elements implement `Order`. Maps and sets compare by contents,
not iteration order. `TryClone` is a fallible interface with an associated
`Error`, not a derive. Either `Copy` or `Clone` satisfies a `TryClone`
bound without fixing its associated error. See [core traits](../stdlib/core.md#core-traits).

## Fixed operator traits and scalar const fn

`std.ops` defines the fixed operator traits. Arithmetic uses `Add`,
`Sub`, `Mul`, `Div`, `Rem`, and `Neg`. Bit operations use
`BitAnd`, `BitOr`, `BitXor`, `BitNot`, `Shl`, and `Shr`.
For nominal operands these are homogeneous operations on `Storable`
values. There is no overload search, implicit conversion or arbitrary
output type. Built-in scalar, Index and SIMD rules are unchanged.
Compound assignment evaluates its left place once before the right operand.
The right operand may read that place (`x += x`, `i += offsets[i]`) but
cannot move it, change it, or invalidate its storage. The write requires
exclusive access, so an overlapping borrow cannot survive the update.
If the right operand fails and propagates the error, no write occurs.
`==` calls `Equal.eq` and `!=` negates it. Ordering operators test
`PartialOrder.partial_cmp`, with all ordering predicates false for
an unordered pair. `Order` supplies the total-order implementation of
`PartialOrder`. Floats use built-in IEEE equality and partial ordering.
See [core trait signatures](../stdlib/core.md#core-traits). Assignment and
short-circuit boolean operations are built in.

### Bounded compile-time evaluation

A `const fn` can run in a constant expression or at runtime. Constant
evaluation admits deterministic scalar operations, deterministic control
flow including loops, and calls within the same ceiling. It uses the
selected target’s arithmetic. The current compiler allows 100,000 steps
and a call depth of 64 per scalar evaluation. Exceeding either bound at
compile time reports `implementation_limit`.

`comptime if` predicates are limited to the following forms.

- Compile-time boolean expressions over `const` parameters, literals,
  and `const fn` calls.
- Target equality queries of the form `target.os == ...`,
  `target.arch == ...`, or `target.space == ...`, using a value of the
  corresponding kind.
- Capability queries of the form `T implements Trait`, such as
  `T implements Copy`.

The checker checks both arms once under the facts established by their
outcomes. For example, the true arm of `comptime if T implements Copy` can
use `T: Copy`.
Each arm satisfies the surrounding access and result contract. Only the
selected arm executes or contributes code.

`comptime for i in L..N` uses a half-open range of compile-time `int`
endpoints. An omitted start is zero. Evaluate the endpoints in order
for each expansion, including when they depend on an enclosing compile-time
induction binding. Expand in increasing order, with no iterations if
`L >= N`. The checker checks the body once with `L <= i < N` and an
inductive invariant on loop-carried ownership, initialization, and loans.
The invariant holds at entry and on every back edge, including `continue`.
The continuation accounts for every exit, including zero iterations.

The native compiler limits required `comptime for` expansion to 16,384
iterations across the program. Exceeding the limit produces an
`implementation_limit` diagnostic. Exhausting an optional unrolling
budget skips that optimization.
