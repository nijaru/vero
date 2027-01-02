# 6. Callables and Erasure

## Callables and function values

A safe native function or `fn(...)` pointer passes directly to a compatible
callable parameter. An `unsafe fn` or `extern "C" fn` — whether by name or
function pointer — cannot pass directly to a safe callable parameter such as
`(T) -> R`; wrap the call in a closure that establishes the preconditions
inside an `unsafe` block. A function's ABI and safety also govern which
[function pointer type](#function-pointers) it can supply. A closure uses
`|x| expr`, `|x: int| { ... }`, or `|| { ... }` with no parameters. Parameter
types can come from the expected signature.

A positional enum variant without its argument list is a capture-free
callable. `Failure.Input` takes each payload field by `take`, in declaration
order, and returns `Failure`. The ordinary callable rules check argument
intent and result backing. A unit variant remains a value; a named payload
requires a record construction. An inherent method cannot share a variant's
name: `Failure.Input` and `Failure.Input(cause)` must select the same
constructor.

When the expected callable's result fixes the enum, `.Input` suffices.
Otherwise qualify the variant and supply any unresolved type arguments.
For example, `let saved: Result[int, Failure] = read().map_err(.Input)`
provides that context. In `read().map_err(Failure.Input)?`, `?` alone
does not fix the operand's error type.

A block-bodied closure must `return` its non-unit result explicitly.
An expression-bodied closure supplies the expression itself.
A closure has its own [return boundary](04-control-and-errors.md#result-first-error-handling).
If the caller expects `(int) -> Result[bool, Error]`, the closure can use
`|n| { if n < 0 { fail .Negative }; return Ok(n == 2) }`. Both `fail` and
a failed `?` exit the closure, not the caller. Only a written
`-> bool ! Error` on the closure lets its body return a bare `bool`.
Without that header, an expression body such as `|n| check(n)` passes the
whole result through. This holds even when the expected callable type
uses `!`. Compare three equivalent successes:

```vero,check
fn read() -> int ! int { return 3 }
fn invoke(f: () -> int ! int) -> Result[int, int] { return f() }
fn main() {
    assert(invoke(|| read()) == Ok(3))
    assert(invoke(|| { return read() }) == Ok(3))
    assert(invoke(|| -> int ! int { return read()? }) == Ok(3))
}
```

A contextual result alone does not wrap a bare integer:

```vero,reject
fn invoke(f: () -> Result[int, int]) -> Result[int, int] { return f() }
fn main() { let _ = invoke(|| { return 3 }) }
```

### Action restrictions

An ordinary function makes no promise about observable actions. A
`pure fn` or `pure` callable may mutate private locals and storage
reached through its explicit exclusive (`mut`) invocation parameters:
equal initial inputs—including the initial contents of explicit
exclusive arguments—produce equal normal results and equal final
contents of those arguments, with no other observable external actions
and no mutation of captured state. Neither termination nor freedom from
traps follows: checked integer overflow still traps. A `portable fn`
has different requirements; neither modifier implies the other. Write
`pure portable fn` to publish both [guarantees](08-concurrency-and-compute.md#operational-ceilings).

A trailing `via action` after the result, dependencies and predicates
permits the function to invoke that scoped serial parameter in addition
to pure work. The actual callback may have effects. Invoking a different
parameter of the same type, reading a clock, or adding a log in the
wrapper violates the restriction. This does not promise a call count,
order, or that the callback runs. Constructing a callback in the caller
is separate from invoking it in the wrapper.

The checker follows direct calls to private helpers, including recursive
groups, without exporting an inferred guarantee. An unrestricted public
callee is not sufficient even when its current body is pure. Forwarding
through another `via` declaration requires the original parameter in
the designated argument slot. Names on supplied arguments do not change
that slot. Restrictions apply to deferred work and implicit cleanup too.

A parameter such as `score: pure (int) -> int` requires a pure invocation.
A function supplied by name must declare `pure fn`. An inline closure
and a scoped closure literal passed by its local name receive the same
purity check, including their captures and private callees. For example,
`let add = |x: int| x + offset` can supply `score` with a read capture.
The binding must type-check on its own: the call cannot infer `x` for it.
A pure callback can supply an unrestricted slot. An unrestricted
callback parameter cannot supply a pure slot.
The promise says nothing about constructing or releasing the environment.

**Current checked subset.** The checker accepts integer, floating-point,
SIMD, and boolean computation, string views, indices, arrays, shared
and (for `pure`) explicit mutable spans, ranges, tuples, options, and
results with supported components. Non-view structs and enums
also qualify when every field and variant payload qualifies and the type
has no custom `Drop`. This does not authorize a user-defined comparison.
The checker admits scoped callbacks
and lending a bare generic or non-view struct input. For example, an
owned closure can lend a captured table to a private lookup helper even
if the table's destructor records its release. The helper cannot take
and discard that table: cleanup would then run during invocation.

Supported built-in calls include
length, emptiness, element lookup, span formation, numeric parsing,
numeric/SIMD/math operations, and drop of supported values. The checker rejects captured
mutation or captured mutable views in `pure` closures, mutable
parameters in `via` functions, unverified storage or cleanup, unsafe
blocks, indirect dispatch other than the named callback or a checked
pure callback, and forming closures inside restricted code.

### Escape and call permissions

Escape and invocation are independent. An unqualified `(T) -> R` parameter
is scoped, serial, and repeatedly callable. It can be forwarded to another
scoped parameter. Its environment stays valid through the call that accepts
it. A callee cannot store it in surviving state, return it, or invoke it
after that call. A scoped closure requires no heap allocation.

A callable adaptation or erasure must preserve the dependency effects
its caller can observe. A function or trait method with a `from` or
`<=` contract cannot be converted to a function pointer or erased
callable interface that cannot express that contract. Callable and safe
native pointer signatures can name invocation inputs and use the same
[result sources](02-ownership-and-borrowing.md#component-result-sources)
and writeback clauses as named functions. For example:

```vero
fn apply(s: Str, f: (x: Str) -> Str from value x) -> Str from value s {
    return f(s)
}
```

Names here bind by position within the callback signature; renaming
them does not change compatibility. A sole eligible input in `(Str) -> Str`
supplies the ordinary broad result source, not a capture. Write
`(x: Str) -> Str from ()` for a callback that returns no scoped dependency,
including from its captures. Name invocation inputs to attach a trailing
clause to the callback; a clause after an unnamed callable belongs to the
enclosing signature. Each call substitutes fresh actual inputs. Adaptation
can widen possible sources but cannot discard one, add access authority
or hide publication. Calls through a generic bound use only the bound’s
published guarantees.

At formation, the checker can account for a scoped closure copying a
view from one capture to another. Publishing a new dependency from an
invocation argument into a surviving capture requires a contract for
that invocation. Instead, return a dependent result or pass an explicit
writable argument with a writeback clause. No callable mode or capture
may extend the lifetime of an invocation-local value.

| Form | Permission |
|---|---|
| `(T) -> R` | Repeated serial calls, including mutation of captured places when the closure has exclusive access. |
| `mut (T) -> R` | Repeated calls with exclusive access to callable state. The caller provides writable storage for a concrete mutable callable. |
| `once (T) -> R` | At most one call. Invocation consumes the callable and permits moving captured owners out. |
| `own (T) -> R` | An owned environment that supports repeated calls through shared access. |

`own` combines with the explicit modes as `own mut (T) -> R`,
`own once (T) -> R`, and `pure own (T) -> R`. Group a scoped or owned
callable parameter before `+ Send` and/or `+ Share`, as in
`f: (once () -> B) + Send`, `score: ((int) -> int) + Share`, or
`f: (pure own (int) -> int) + Send`, to require transfer or concurrent
sharing of its environment; `+ Share` requires shared serial invocation
and forbids exclusive (`mut`) captures. A scoped callable with `+ Send`
or `+ Share` remains valid only through the call that accepts it and
cannot be registered on an outer `Scope` whose drain may outlive that call.
An owned closure that updates its environment
requires the mutable mode unless it consumes the environment. A
read-callable value can adapt to a serial mutable call. Both repeated
call modes can adapt to a single call. Adaptation preserves escape
permission and does not duplicate captures. Independent
concurrent use needs a separate thread-safety proof.

An owned callable parameter acquires the environment, even when the
callee can invoke it repeatedly. Passing a named noncopyable callable to
an owned or single-use parameter requires `take`. Fresh literals and plain
functions need no transfer marker. A scoped closure cannot
supply an owned parameter.

```vero
fn twice(f: own (int) -> int) -> int {
    return f(1) + f(2)
}

fn main() {
    let offset = 4
    let add = take(offset) |n: int| n + offset
    assert(twice(take add) == 11)
}
```

### Registrar-bound task callables

`s.spawn` takes a single-use task closure bound to that particular
`Scope` registrar. Pass the closure alone, `s.spawn(|| work())`, or
supply one input before it, `s.spawn(take input, |item| work(take item))`.
The closure takes exactly the supplied input, if any. Its parameter
infers the type and `take` intent from the input. An explicit annotation
must agree.

The closure may own captures or borrow places whose storage survives through that
registrar's drain. Preparing the environment acquires its owned captures.
On admission the registrar takes the prepared environment
and protects its outstanding loans through task cleanup and drain.
An owning capture and a cross-worker exclusive capture require `Send`.
Shared captures require `Share`. Exclusive loans must be disjoint from
concurrent access, including the caller's.

An ordinary scoped callback parameter is usable only within the call
that accepts it. Forwarding it, including capturing it in another
closure, into a task that can outlive that call rejects. The intrinsic
checks the dependency on the actual registrar across module boundaries.
See [structured concurrency](08-concurrency-and-compute.md#structured-concurrency).

### Function pointers

Function pointers are `Copy` code addresses with empty environments.
`fn(Args) -> R` is safe native, `unsafe fn(Args) -> R` is unsafe native,
and `extern "C" fn(Args) -> R` uses the
[target C ABI](09-representation-and-tooling.md#foreign-interfaces).
Calling either of the latter types requires an `unsafe` block, by name
or through a pointer.

A function supplies a pointer of the same signature, ABI, and safety.
A capture-free closure can supply a matching safe native pointer.
A block tail, `if`, `match`, `comptime if` or loop `break` supplying a
callback must produce a storable value. For example,
`apply(10, if b { |x| x + 1 } else { dec })` uses the callback signature
to infer `x` and selects a function pointer. A scoped callable parameter
or a closure that borrows its environment cannot escape this way. An
owned callback can instead carry one concrete environment, but different
environments cannot join as a pointer.

A pointer value can widen its declared set of result sources. For example,
a pointer returning `Str from ()` can supply a callback that allows the
result to depend on its input. Likewise, a [structural forwarding](02-ownership-and-borrowing.md#structural-forwarding)
promise `from shape x` can widen to `from value x`, not vice versa.
A writable pointer slot requires an exact
signature: widening it would let the callee store a function that breaks
the original contract.

A safe native pointer can also coerce to a matching unsafe native
pointer. Converting an unsafe native or C pointer to a safe native
pointer rejects. Differing ABIs never coerce.

## Closures and captures

A scoped closure infers shared or exclusive access from the body. It can
read and mutate disjoint outer places. Without a contextual signature,
the [ordinary elision rule](02-ownership-and-borrowing.md#return-dependencies)
applies to its invocation parameters. To wrap a borrowed string in a
different record, pass the closure to a parameter such as
`f: (x: Str) -> Row from value x` or declare a named function with that
source.

```vero
fn sum(items: [int]) -> int {
    var total = 0
    let add = |x: int| { total += x }
    for item in items { add(item) }
    return total
}
```

The closure borrows a separate accumulator and the traversal borrows
the items. Capturing an overlapping mutable place rejects at formation,
including a conflict with an earlier argument loan or another capture.
Consuming an outer owner requires an owning capture and a single-use
call.

A simple local binding can name a scoped closure literal. It forms one
environment at the binding, not a fresh environment at each use. The
binding can invoke the closure or pass it to compatible scoped parameters.
Write the argument types on the literal or give the binding a callback
signature. For example, `let add: (pure (int) -> int) + Share = |x| x + offset`
checks purity and sharing at the binding, even before a call. This
annotation constrains a fresh literal; it does not erase its environment
or change how it captures. The invocation mode must match the literal:
write `once` on both for a single-use binding.

```vero
var total = 0
let add = |n: int| { total += n }
add(2)
add(3)
assert(total == 5)
```

The binding must use `let`; it need not be writable to mutate a captured
place, and it cannot be reassigned. The capture loans last through the
closure's last possible use, including uses in other scoped closures,
later iterations and deferred calls. Calling or forwarding a scoped
closure that borrows a place mutably — or an opaque scoped callback
parameter — requires exclusive access to that binding, so it cannot be
passed twice to one call or combined with another live capture of it.
Read-only local closures remain shareable. Here a read of `total`
between the two calls would conflict with the exclusive capture.
Disjoint places remain accessible.

Naming the literal does not make a scoped callable an ordinary stored
value. It cannot be copied to another binding, placed in an aggregate,
returned, or captured by an owned closure or a spawned task. Naming it
does not change its invocation mode or the [stop protocol](05-generics-and-traits.md#scoped-iteration).

Write `take place` to transfer a place. Parentheses after `take` start
a capture list, even across whitespace.
`take(names) |params| body` explicitly lists the owned captures. For
example, `take(offset) |n: int| n + offset` copies a `Copy` offset at
formation; an affine capture transfers ownership. A capture list must
introduce a closure. Moving out of a borrowed input rejects at
formation. An escaping environment needs independently owned captures
or views with program-long validity. Literal-backed views such as
`"ok"` and `b"..."` have program-long validity, including their copies
and subviews, and may be captured in an owned closure. Runtime-backed
views keep their scoped dependencies and cannot escape. See
[dependent views](02-ownership-and-borrowing.md#dependent-views).

A concrete owned closure can be stored in a field of generic type `F`.
Call such a field explicitly, as in `(bag.callback)(1)`.
Use a [direct callable result](#return-position-opaque-types) when every return
path produces the same concrete environment type. When a factory chooses
between different types at runtime, return `Box[own (T) -> R]`:

```vero
fn adjust(amount: int) -> Box[own (int) -> int] ! AllocationError {
    return if amount == 0 { Box.new(own |x| x)? }
    else { Box.new(take(amount) |x| x + amount)? }
}
```

The result type supplies the closure parameter types through `?`.
`Box.new` allocates for a nonempty environment. Erasing a compatible concrete box
reuses that allocation and requires `take` for a named owner. Calls
dispatch indirectly. The interface retains parameter intents and backing
requirements. `Box[own mut (T) -> R]` requires exclusive access to call;
`Box[own once (T) -> R]` consumes the box on invocation. Use `pure own`
to require pure invocation, and group the signature before `+ Send`
and/or `+ Share` — as in `Box[(pure own (int) -> int) + Send]` — to
publish transfer or concurrent sharing guarantees on the erased box.
Because a boxed callable is a concrete type, it can be named by a type
alias and lent by shared access to a `pure fn` when its signature is
`pure`. Taking ownership of the box inside `pure fn` still rejects,
because releasing its hidden captures may run arbitrary cleanup.

A closure that moves a capture out during invocation is `once`-callable.
If it is dropped without being called, it destroys the initialized
captures. After a call, cleanup destroys any remaining initialized
captures. Borrowed access and result dependencies are checked at each
invocation against the resolved signature. `vero inspect` shows capture
places, inferred intents, and formation moves.

## Return-position opaque types

`opaque Trait` in a result hides one concrete type chosen by the definition.
Every return path uses that same type for a given instantiation. The body
may use its generic inputs to build the type. Callers use the published
bounds and structural guarantees, and code generation can specialize
against the concrete representation without boxing or virtual dispatch.

A direct callable result hides one concrete environment without boxing.
The factory must supply an owned callable. Use `mut` for mutable invocation
or `once` for consuming invocation. A dependent result still needs a
factory `from` clause; owning the environment does not extend its backing.

```vero
fn capped(limit: int) -> (pure (int) -> int) + Send {
    return take(limit) |x| if x > limit { limit } else { x }
}

fn main() {
    let score = capped(7)
    assert(score(9) == 7)
}
```

Here `pure` restricts invocation, not the factory. Group the signature
before `+ Send` and/or `+ Share` to promise that the environment can cross
a worker boundary or be invoked concurrently through shared access.
The provider must prove these markers even without a worker caller. Without
them, callers cannot rely on the hidden environment being transferable or
shareable. `+ Send` alone does not grant overlapping calls, and `+ Share`
requires shared serial invocation.

When both operations can fail, read the two calls separately:

```vero
enum Setup { NegativeLimit }
enum Score { NegativeInput }

fn prepare(limit: int) -> (pure (int) -> Result[int, Score]) + Send ! Setup {
    if limit < 0 { fail .NegativeLimit }
    return take(limit) |x| {
        if x < 0 { fail .NegativeInput }
        return Ok(if x > limit { limit } else { x })
    }
}

fn main() {
    let Ok(rule) = prepare(6) else { trap() }
    let Err(.NegativeInput) = rule(-1) else { trap() }
    let Ok(6) = rule(9) else { trap() }
}
```

`prepare(6)` can fail with `Setup`. The callback returns the whole
`Result[int, Score]`. Even without `+ Send`, a trailing `! Setup`
belongs to the factory. An alias may name the invocation result. The
hidden environment belongs to the factory, so write the callable
directly in its return position, not in an alias or inside `Result`.

<a id="dynamic-dispatch-dyn-trait-and-erased-callables"></a>

## Dynamic dispatch

`dyn Trait` gives runtime dispatch through a fixed trait interface.
[`Box.new(take v)?`](../stdlib/memory.md#box) produces a `Box[T]`, which
can coerce to `Box[dyn Trait]` without another allocation. Only the
successful owner is erased. The erased box owns and destroys its value
through runtime metadata.

A parameter `x: dyn Trait` or `mut x: dyn Trait` borrows a concrete `T`
or the payload of a `Box[T]` with shared or exclusive access, respectively.
The coercion requires the corresponding access and allocates nothing.
For a `Box[T]` argument, the box and its payload are separate
candidates. When both implement the requested trait interface, the
coercion is ambiguous and rejects. When exactly one implements it,
the coercion borrows that place. The same rule applies to
`mut Box[T]` passed to `mut dyn Trait`.

Bind associated types by name and append `+ Send` and/or `+ Share`
to a dyn-compatible trait, as in
`Box[dyn Store[Error = StoreError] + Send]`. The concrete type must satisfy
the trait, its associated type bindings, and every stated marker. Only
markers published by the erased interface are available through it.

`Box[dyn Trait + M]` reborrows as `dyn Trait + M'`, and
`mut Box[dyn Trait + M]` reborrows as `mut dyn Trait + M'`, when
`M'` is a subset of `M`. The reborrow keeps the payload, associated type
bindings, and vtable, hiding extra markers for the duration of the call.
Adding a marker absent from `M` requires proof.

A borrowed erased place has opaque layout and a dynamic concrete type.
Its permitted operations are trait method calls and reborrowing to an explicit
`dyn Trait` parameter, which preserve the hidden type, destructor, and original
markers. Whole-value assignment, `take`, `swap(mut a, mut b)`, and
`replace(mut a, ...)` reject on such places. A bare `dyn Trait` cannot
instantiate a generic type parameter `T`, so passing a borrowed `dyn Trait`
place where a generic `T` or `mut T` is expected rejects. Whole boxes of the
same `Box[dyn Trait + M]` type are concrete statically sized owners and can
bind generic parameters, be swapped, or be replaced because each carries its
own vtable and the same marker guarantees.

A dyn-compatible trait has fixed signatures for its vtable methods after
substituting trait arguments and binding the associated types they use.
`Drop` and the built-in marker traits `Copy`, `Storable`, `Send`, `Share`, `Transfer`,
`Zeroable`, and `SimdLane` are never dyn-compatible and cannot head a `dyn`
type.
Destruction metadata is independent of trait dispatch and never exposes
the `Drop.drop` hook as a callable method.
Dispatch accepts `self` and `mut self` with the corresponding access, and
`take self` through an owned `Box[dyn Trait]`. Static and generic methods
stay outside the vtable and require a concrete implementing type to call.
A vtable method cannot otherwise require the concrete `Self` type or its
layout. Erased calls preserve access modes, ABI, `from` dependencies (including
`value` selectors), and `<=` writebacks.

A vtable method can accept a repeated or `once` scoped callback when the
same substitutions fix its invocation signature. For example, a method
`fn sell(mut self, price: int, approve: once (int) -> bool ! Refusal) -> int ! Refusal`
can be called as `shop.sell(price, |p| Ok(p <= limit))` through either a
trait bound or a `dyn` receiver. The capture layout need not be known to
the implementation. An input such as `(Self) -> bool` still requires the
hidden concrete type and prevents dynamic dispatch.

The callback retains its input modes, `from` sources, `<=` writebacks,
failure type and restrictions such as `pure`. Dispatch borrows its environment
without allocating a box. Forwarding `once` transfers the same permission:
the entire call chain can invoke it at most once, even on failure. If no
one invokes it, the last recipient drops the transferred captures. In either
case each owned capture is consumed or dropped exactly once, and capture
loans end as for a direct call.
