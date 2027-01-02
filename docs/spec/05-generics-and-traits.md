# 5. Generics and Traits

## Check-once generics, inference, and defaults

Declarations and types use brackets: `fn id[T](x: T)` and `Array[u8, N]`.
In an expression, specialize with a dot: `id.[int](3)` or `List.[int].new()`.
`xs[i]` is indexing, even before a call. Inside a generic argument list,
`A[B]` is type application. A bare name can denote a type or constant;
literals need no marker. Prefix a computed argument with `const` to enter
expression grammar: `F.[const xs[0]]` or `Array[u8, const N + 1]`.
The expression must still satisfy constant evaluation and the parameter's
type. Parsing never consults a declaration to choose the bracket grammar.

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
requirements of signature types. For an otherwise unconstrained `T`,
accepting or returning `List[T]` entails `T: Storable`. With `T: Copy`,
the element already meets the [collection rule](03-data-and-containers.md#independent-storage).
The function can then accept `List[Str]`, but cannot assume that `T` is
independent. The same rule applies to deque elements and to both map keys
and values. Map keys also require `Equal` and `Hash`.
A generic nominal declaration
exports the requirements imposed by independent fields without exposing
their names. For example, `Reader[R]` can wrap a borrowed input, but an
ordinary struct with a `Reader[R]` field requires `R: Storable`. The same
requirement follows from `List[Reader[R]]`. A local `List.[T].new()`
cannot impose a requirement on callers:
declare `T: Storable` or `T: Copy` if neither follows from the signature. Check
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
    return where(line)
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
`(T) -> void` and `() -> T`, `send(|n| { let _ = print(n) }, || -> u8 { return 3 })` gives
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
fn apply[T, R: Storable](project: (T) -> R, x: T) -> R { return project(x) }
fn widen(x: u8) -> int { return x.widen.[int]() }

fn main() {
    let first = apply(widen, 7)
    let second = apply(|x: u8| x.widen.[int](), 8)
    let byte: u8 = 9
    let third = apply(|x| x.widen.[int](), byte)
    assert(first + second + third == 24)
    assert(apply(|x| x.widen.[int](), 9u8) == third)
    assert(apply(|xs| xs[1].widen.[int](), [0, byte, 2]) == third)
}
```

A generic traversal can require `C: Cursor[Item]`. Check its body against
that bound; neither the provider's representation nor a particular
specialization supplies extra methods or stronger lending guarantees.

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
them with `comptime for v in values { ... }`. This form checks the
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
`T.Error`. Paths such as `T.Source.Error` and `Self.Source.Error` resolve
one segment at a time. Each name must be unique among the bounds on the
preceding type, including bounds added by `where`. To name the trait
explicitly, write `type[T.Source as Trait[Args]].Error`.

A trait method without a receiver is an associated function. It can be called
as `T.name(...)` when `T`'s declared bounds uniquely provide it; the call is
checked once against those bounds and dispatched per instantiation. A method
with a receiver is called on a value, or qualified with the trait name and an
explicit receiver. An ambiguous or undeclared associated name rejects.
Dot lookup does not choose between trait implementations by typing the
remaining arguments. If both `Encode[u8]` and `Encode[int]` supply `code`,
write `Encode.[u8].code(s, 3)` to give `3` the intended type. Spell the
receiver access explicitly, as in `Write.[int].put(mut s, 3)`.

An implementation belongs in the defining module of the trait or the nominal
type. Aliases do not change ownership of an implementation. Implementations
must be disjoint for all allowed substitutions, and their binders must be
determined by the trait and implementing type. An implementation method can
inherit omitted parameters, binders, and result annotations from the
substituted trait signature. Types, call permissions, and `<=` sources for
each writeback destination must agree. Source order does not matter.

The trait sets a maximum on the possible sources of each result component.
An implementation can narrow that set with `from` and can publish stronger
result [lending guarantees](02-ownership-and-borrowing.md#lending-clauses).
Omitting the `from` clauses inherits the trait's sources. Write `from ()`
to promise independence.

When the receiver type and trait arguments select an implementation at
the call site, both dot and qualified calls use its declared result
guarantees. Widening them can break callers even if the body stays the
same. Calls through a type parameter's bound, an opaque type, or `dyn`
use the exposed contract. An inherited default supplies the trait's
guarantees. Neither inspecting a body nor specializing a generic caller
can strengthen these promises.

```vero,run
trait Select {
    fn choose(self, a: Str, b: Str) -> Str from (value a, value b)
}
struct First {}
impl Select for First {
    fn choose(self, a: Str, b: Str) -> Str from value a { return a }
}
fn keep(a: Str, scratch: Str) -> Str from value a {
    return First {}.choose(a, scratch)
}
fn main() {
    var scratch = text("temporary") catch _ => trap()
    let saved = keep("stable", scratch.str())
    scratch = text("reused") catch _ => trap()
    assert(saved == "stable")
}
```

Here `keep` can promise that its result never borrows `scratch`. Changing
the receiver to a parameter `s: S` with `S: Select` would require covering
both inputs, since another implementation could return `scratch`.

A method declared `-> T ! E` returns `Result[T, E]` even when `E` resolves
to `never`. Direct, qualified, generic and erased calls preserve the same
outer result. [Postfix `?`](04-control-and-errors.md#result-first-error-handling)
then extracts `T` without a possible failure. If `T` is optional, that
`?` leaves the option intact.

```vero,run
fn main() {
    let value: int? = None
    let copy: int? = value.try_clone()?
    assert(copy == None)
}
```

<a id="public-proof-forwarding"></a>

Across module boundaries, callers use the declared access modes, `from`
and `<=` dependency effects (including source selectors), and checked
disjoint projections. A wrapper can forward these
guarantees when its own body establishes them.

## Scoped iteration

The single user-defined traversal protocol is:

```vero
pub trait Cursor[Item] {
    fn next(mut self) -> Item? from self
}
```

For a user-defined source, `for item in …` requires a unique
`Cursor[Item]` implementation or bound. The loop calls that trait's
`next` on concrete, generic and erased sources. An inherent method or
another trait's `next` neither enables traversal nor changes which step
the loop calls. For a custom step, write
`for let Some(item) = source.next() { ... }` instead. Built-in storage
and ranges use direct traversal and need no cursor implementation.

Advance once per step until `None`. `Some(item)` enters the body. With
`Cursor[Result[T, E]]`, even `Some(Err(e))` is an item. Use
`let x = (take item)?` to propagate or match it to recover. `item?` alone
requires a `Copy` result. The producer specifies whether an
error advances. A method returning `Item? ! E` instead needs an explicit
head such as `for let Some(x) = scan.next()? { ... }`.

A step loan from `self` must end before another advance and cannot escape
the traversal. A stronger [lending guarantee](02-ownership-and-borrowing.md#lending-clauses)
can tie an item to independent backing. A named cursor advanced with
`mut` remains positioned after the last requested item on `break`.

```vero
struct Counter { pos: int }
impl Cursor[int] for Counter {
    fn next(mut self) -> int? {
        if self.pos >= 3 { return None }
        self.pos += 1
        return Some(self.pos)
    }
}
fn main() {
    var scan = Counter { pos: 0 }
    for n in mut scan { assert(n == 1); break }
    assert(scan.next() == Some(2))
}
```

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
output type. `Simd[T, N]` implements the homogeneous arithmetic and bit
traits of its lane `T`. Every `SimdLane` supports `Add`, `Sub`, `Mul` and
`Div` as a scalar and in a vector. The sealed `Real` bound implies those
four traits and `Neg` for both scalars and vectors. Open operator bounds alone do not
promise `pure` or `portable` implementations.

Vector comparisons produce `Mask[N]`, not a scalar answer. They do not
supply `Equal`, `PartialOrder` or `Order`. At width one the ordinary
scalar rules apply because `Simd[T, 1]` is `T`.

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
use `T: Copy`. Integer comparisons can establish an inclusive range
or an exact value inside an arm. A true `and` establishes both operands;
a false `or` establishes both negations. `not` reverses the outcome.
For example, `W >= 1 and W <= 64` proves a valid SIMD width in the true
arm. An ordinary runtime `if` does not provide this evidence.

A bounded parameter also supplies a range: `const W: Index[64]` makes
`const W + 1` a valid width. The proof requires a nonempty range and
representable intermediate results. Specialization selects the arm
without rechecking the generic body.

Each arm satisfies the surrounding access and result contract. Only the
selected arm executes or contributes code.

`comptime for i in L..N` uses a half-open range of compile-time `int`
endpoints. An omitted start is zero. Evaluate the endpoints in order
for each expansion, including when they depend on an enclosing compile-time
induction binding. Expand in increasing order, with no iterations if
`L >= N`. The checker checks the body once with `L <= i < N` and an
inductive invariant on ownership across iterations, initialization, and loans.
The invariant holds at entry and on every back edge, including `continue`.
The continuation accounts for every exit, including zero iterations.

The native compiler limits required `comptime for` expansion to 16,384
iterations across the program. Exceeding the limit produces an
`implementation_limit` diagnostic. Exhausting an optional unrolling
budget skips that optimization.
