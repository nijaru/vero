# 6. Callables and Erasure

Examples in this chapter specify Clean-Slate Vero source.

## Callables and function values

A function name such as `square` passes directly to a compatible callable
parameter. A closure uses `|x| expr`, `|x: int| { ... }`, or `|| { ... }`
with no parameters. Parameter types can come from the expected signature.

Postfix `?` propagates from any closure whose result has the same
error type `E`, including a contextually typed closure or one with an
explicit `Result[T, E]` return type. On `T ! never`, it extracts `T`
in any closure. Only `fail` and automatic `Ok` wrapping require a
written `-> T ! E` header, including its void abbreviation. For
example, a contextually typed closure can return
`|x| Ok(parse_page(x)?)`. A closure's own `return` exits that closure.

### Escape and call permissions

Escape and invocation are independent. An unqualified `(T) -> R` parameter
is scoped, serial, and repeatedly callable. It can be forwarded to another
scoped parameter. Its environment stays valid through the call that accepts
it. A callee cannot store it in surviving state, return it, or invoke it
after that call. A scoped closure requires no heap allocation.

| Form | Permission |
|---|---|
| `(T) -> R` | Repeated serial calls, including mutation of captured places when the closure has exclusive access. |
| `mut (T) -> R` | Repeated calls with exclusive access to callable state. The caller provides writable storage for a concrete mutable callable. |
| `once (T) -> R` | At most one call. Invocation consumes the callable and permits moving captured owners out. |
| `own (T) -> R` | An owned environment that supports repeated calls through shared access. |

`own` also combines with the explicit modes as `own mut (T) -> R` and
`own once (T) -> R`. An owned closure that updates its environment
requires the mutable mode unless it consumes the environment. A read-callable value can adapt to a serial mutable
call. Both repeated call modes can adapt to a single call. Adaptation
preserves escape permission and does not duplicate captures. Independent
concurrent use needs a separate thread-safety proof.

### Registrar-bound task callables

The intrinsic `s.spawn` accepts a zero-argument, single-use task callable
bound to that particular `Scope` registrar. Its environment may own
captures or borrow places whose backing storage survives through that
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

`fnptr(A) -> R` is a `Copy` code pointer with an empty environment.
A function or capture-free closure can supply one when the signature and
ABI match. Use it for homogeneous tables, or use the explicit
[foreign ABI](09-representation-and-tooling.md#foreign-interfaces) form for
a C callback.

## Closures and captures

A scoped closure infers shared or exclusive access from the body. It can
read and mutate disjoint outer places.

```vero
items.each(|x| {
    total += x
    .More
})
```

The closure borrows a separate accumulator while the traversal borrows
the items. Capturing an overlapping mutable place rejects at formation,
including a conflict with an earlier argument loan or another capture.
Consuming an outer owner requires an owning capture and a single-use
call.

An `own` closure copies each captured `Copy` value and moves other
captured owners when it forms. Moving out of a borrowed input rejects at
formation. An escaping environment needs independently owned captures
or views with program-long validity. Literal-backed views such as
`"ok"` and `b"..."` have program-long validity, including their copies
and subviews, and may be captured in an `own` closure. Runtime-backed
views keep their scoped dependencies and cannot escape. See
[dependent views](02-ownership-and-borrowing.md#dependent-views).

A concrete owned closure can be stored in a field of generic type `F`.
`Box[own (T) -> R]` explicitly allocates and erases a compatible owned
environment.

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

`opaque own (T) -> R` returns a closure with an owned environment.
An opaque dependent view can use `from param` like any other view result.
That dependency bounds the result's use. Hiding the type preserves its
access and cleanup rules.

<a id="dynamic-dispatch-dyn-trait-and-erased-callables"></a>

## Dynamic dispatch

`dyn Trait` gives runtime dispatch through a fixed trait interface.
`Box[dyn Trait]` owns the erased value and destroys it through its
runtime metadata. A borrowed parameter of type `dyn Trait` grants
scoped dispatch without allocation. Its declaration determines shared or
exclusive access. An erased borrowed result still follows its declared
`from` dependency.

A dynamically dispatched method has a fixed signature after the trait's
arguments and ordinary associated types used by that signature are
resolved. A dispatchable method cannot introduce a type parameter or
require the caller to know the concrete receiver's size or identity.
Public structural guarantees used across the boundary must be part of
the erased interface. Erased callables preserve their call mode, result
dependencies, and ABI just as statically dispatched callables do.
