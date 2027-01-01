# 4. Control Flow, Errors, and Cleanup

## Matching, patterns, and early exits

A `match` must cover every possible input. Patterns decompose enums,
tuples, structs, and scalar values, including integer ranges. Only
unguarded patterns establish exhaustiveness. The scrutinee is evaluated
once. Arms are tested in source order, and only the first selected body
runs. An arm body can be a single expression or a block.

An integer pattern `a..=b` includes both endpoints; `a..b` excludes `b`.
Each endpoint is a literal or a named constant of the scrutinee's integer
type. Unsuffixed integer literals use that type, and byte literals such
as `b'0'` have type `u8`. Endpoints must fit in the type, and the range
must not be empty or reversed. Coverage can combine ranges and individual
values: `0..=255` covers every `u8`, but `0..255` omits `255`.

A pattern on a read place borrows its bindings. A `Copy` component can
be copied from such a binding without `take`. The same rules apply
to `match` and to destructuring with `let` or `var`. Moving affine
components out of a named place requires explicit `take`, as in
`var (a, b) = take halves`. A fresh owned scrutinee or initializer
supplies owned components directly. In a guarded match, ownership
acquisition by the pattern occurs after its guard succeeds. A guard
has read access to the matched places and runs at most once per arm.
A false guard leaves the scrutinee ready for the next arm.

`.Case`, `.Case(args)`, and `.Case { fields }` select a case
using an independently known contextual enum type. They work in
patterns and expressions. Missing or ambiguous context is an error.
Use the prelude names `Some`, `None`, `Ok`, and `Err` for the standard
wrappers.

The arms of an `if` with `else` or a `match` share one result type.
Use the enclosing expected type first. Otherwise an independently typed
arm can supply context for a unit case or an unsuffixed number in another
arm, even a preceding one. For example, `if empty { None } else { Some(7) }`
produces `int?` in either arm order. Apply this rule through `Some`:
with `byte: u8`, `if empty { Some(0) } else { Some(byte) }` produces
`u8?`. The literal must fit `u8`; an out-of-range value is an error.
Use the literal’s default type only if no arm supplies a type.

For tuple literals of the same arity, apply this rule at each position
before defaulting numbers. For example,
`if present { (Some(7u8), 2) } else { (None, 0u8) }` produces
`(u8?, u8)`. Evidence for one position cannot determine another.

For the prelude constructors `Ok` and `Err`, infer the success and error
types separately. For example, `if good { Ok(7u8) } else { Err(2) }`
produces `Result[u8, int]`. A result type supplied by context or another
arm can determine either payload. Otherwise both must be inferable:
two `Ok` arms alone do not imply an error type of `never`. This rule
does not infer conversions or apply to functions named `Ok` or `Err`.
The dotted forms `.Ok` and `.Err` still require a known enum or wrapper.

A diverging arm supplies no value type. Two `None` arms still need
context, as does the inner option in `Some(None)`. Inference does not
run either arm early or bring its bindings into another arm.

`if let Pat = expr { ... }` binds the matched places or values in the
successful arm. An optional `else` runs on mismatch. For a
[yielding accessor](02-ownership-and-borrowing.md#yielding-accessors),
`if let mut v = receiver.project(...) { ... }` binds the yielded place
exclusively. The read form uses `if let v = receiver.inspect(...) { ... }`.
If the accessor yields no place, the body is skipped and any `else` runs.
The selected arm supplies the value, as in
`let size = if let row = rows.inspect(key) { row.len() } else { 0 }`.

`let Pat = expr else { ... }` puts successful bindings in the enclosing
scope. The `else` block must leave that scope or diverge. On mismatch,
owned parts of the scrutinee still held by the pattern operation are
cleaned up before `else`. On success, ignored owned fields are
disposed of when the pattern completes.

```vero
let Some(port) = settings.port() else {
    fail .MissingPort
}
```

### Option coalescing

`opt ?? fallback` requires a left operand of type `Option[T]`. It
evaluates that operand once and evaluates the fallback only for
`None`. The fallback can be any expression, including a diverging
expression of type `never` such as `fail .MissingNode`, `return`,
`break`, or `continue`. Type checking, acquisition, view dependencies,
and cleanup follow the equivalent match, with a fresh payload binding.

```vero
match opt {
    Some(value) => value,
    None => fallback,
}
```

Extracting an affine payload as an owner requires a fresh option or
`take opt`. A copied view retains its backing dependency, and the
result must satisfy the same lifetime rules as the match across both
arms. The fallback has the same enclosing control scope as a match arm.

Initialization after `??`, `match`, or `if` follows the
[control-flow join rule](02-ownership-and-borrowing.md#partial-field-moves-and-readiness).
A place moved and left uninitialized on any arm that reaches the join
is unavailable afterward, even in a separate test of the same unchanged
discriminator.

## Loops and scoped iteration

`for { ... }` repeats unconditionally. `for cond { ... }` tests a boolean
before each iteration. `for let Pat = expr { ... }` reevaluates `expr`,
enters with fresh bindings on a match and stops on a mismatch. No failure
is implicitly propagated. For a fallible head use, for example,
`for let Some(x) = read()? { consume(x) }`.

`for pat in source { ... }` evaluates the source once and requires an
irrefutable item pattern. A built-in collection can lend elements for
reading, lend writable places (`for x in mut xs`) or transfer elements
(`for x in take xs`) where the storage supports that access. A fresh
cursor is owned by the traversal; `for item in mut scan` instead advances
a named cursor in place. See [cursor dispatch](05-generics-and-traits.md#scoped-iteration).

`continue` runs iteration cleanup before the next test or step. `break`
stops without requesting another item. Only unconditional repetition can
yield a `break value`; the other forms complete with `()`. Labels such as
`'outer: for { ... }` select the destination of `continue 'outer` or
`break 'outer value`. During source evaluation only enclosing repetitions
are eligible targets. An exit protects outgoing values, cleans up crossed
iterations and drops owned sources, including unvisited elements. The body
is not a callback: `return`, `fail` and `?` retain their enclosing target.

### Recursion and stack bounds

A call in return position is an ordinary call, including a call to the
same function. Vero has no required-tail-call form and does not promise
frame reuse. A backend may eliminate a frame only if it preserves argument
acquisition, live backing storage, the outgoing result and all crossed
cleanup. In particular, `return step(...)` does not run the caller's
`defer` before `step` or drop its remaining owners early.

Use `for` when repetition must not accumulate call frames:
control returns to the `for` head after iteration cleanup. The bound is on
iteration control, not on calls made by the body or condition, storage the
program retains, or the implementation of a user-defined traversal.

## Result-first error handling

`T?` is `Option[T]`. A `Result[T, E]` can
be stored when its payloads permit storage, passed to a function,
matched, propagated with `?`, or recovered with `catch`.

When a function, closure, or test writes `-> T ! E`, a normal `return x`
supplies a `T` and produces `Ok(x)`. `fail e`
supplies an `E` and produces `Err(e)`. `-> ! E` abbreviates
`-> void ! E`. A void success signature permits bare `return` and
fallthrough, both yielding `Ok(())`.

A trait implementation that inherits a requirement's `-> T ! E`
signature also inherits its body rules for success wrapping and `fail`.

An ordinary return supplies the whole declared value. For
`-> Result[T, E]` or an alias of it, write `Ok(x)` to return success.
A closure without a written return type also supplies the whole value
expected by its caller. Only the fallible header above wraps success:
in `-> Result[A, B] ! C`, returning `Err(b)` produces `Ok(Err(b))`.

`fail e` exits with the outer error whenever the enclosing function,
closure or test has a known result type `Result[T, E]`. It checks `e`
directly against `E`. It never infers a result type
or targets a caller across a closure boundary. An unconstrained
`-> T` does not qualify even if a caller chooses a result for `T`.
An option signature uses explicit construction with `Some` or `None`.

```vero
fn id[T](take x: T) -> T {
    return take x
}

enum PortError {
    BadPort(ParseIntError),
    ZeroPort,
}

fn port(s: Str) -> int ! PortError {
    let n = int.parse(s) catch err => fail .BadPort(err)
    if n == 0 {
        fail .ZeroPort
    }
    return n
}
```

Postfix `?` evaluates its `Result` or `Option` operand once and acquires it
under the ordinary move and read rules. A fresh or moved wrapper supplies
owned payloads. A read-borrowed wrapper permits copying a `Copy` payload.
Extracting an affine payload as an owner requires a fresh wrapper or
explicit `take`. Extracted views retain their backing dependencies.

On `Ok`, `?` yields the acquired success payload.
Except in an [untyped entry point](#errors-in-an-untyped-entry-point),
on `Err` it returns the acquired error payload from the enclosing
function, closure, or test as an outer `Err`. The enclosing return type must
resolve to `Result[U, E]`. If the operand's error type is `E`, it
propagates unchanged.

On `Some`, `?` yields the acquired payload. On `None`, it returns `None`
directly from the enclosing function or closure, whose return type must
resolve to `Option[U]` (`U?`).
Propagation uses the outermost wrapper and bypasses success wrapping.
For `Result[T, never]`, `?` extracts `T` in any function, closure, or test
because an error payload cannot exist.

There is no conversion search. For different error types, write the
mapping at the call, for example `int.parse(s) catch e => fail .Number(e)`.
Postfix `?` checks propagation but does not supply an error type to a
constructor passed to `map_err`. For a destination `BatchError[E]` with
case `Input(E)`, write `(take step).map_err(BatchError.[E].Input)?`.
A typed binding supplies the missing context directly:
`let mapped: Result[int, BatchError[E]] = (take step).map_err(.Input)`.

Group nested recovery explicitly: `a() catch _ => (b() catch _ => 0)` or
`(a() catch _ => b()) catch _ => 0` places the second handler at a
different boundary. A block can also delimit a handler.

`expr catch pat => handler` evaluates its result operand once. On `Ok` it
yields the acquired success payload. On `Err` it cleans up abandoned operand
temporaries, binds the error payload with an irrefutable pattern (including
`_`), and evaluates the handler. The handler can be a single expression or a
block. Its value replaces the success payload, or it can diverge, as in
`File.open(path) catch e => fail .File(e)`. Payload acquisition follows
the same rules as match. The handler has the enclosing control scope.
`return`, `fail`, and `?` target the enclosing function, closure, or test.
`break` and `continue` can target the enclosing `for`. A `?` inside the
operand propagates before recovery can inspect an outcome.

`expr.or_trap()` is a compiler-lowered assertion on `Result[T, E]` and
`Option[T]`. On `Ok(v)` or `Some(v)` it yields `v` under the same
acquisition, move, and backing-dependency rules as `catch` and `??`,
forwarding the expected success type into `expr`. On `Err` or `None` it
traps immediately at the `.or_trap()` call site without running cleanup.
Use `.or_trap()` when a failure violates an already-established invariant,
not to handle untrusted input.

Assignments and external effects completed before a failure remain
in effect. Operation-specific refusal guarantees apply to the state
named by that operation.

### Errors in an untyped entry point

Only the designated `fn main()` with no written result can use `?` on
unrelated result types without converting their errors:

```vero
import std.io.stdin

fn main() {
    for line in stdin().lines() {
        let value = int.parse(line?)?
        print(value)?
    }
}
```

On failure, protect the outgoing error, run crossed exit cleanup, then
report the error and exit with status 1. No further iteration runs.
A closure written by the caller is a separate return boundary.
An ordinary helper without a written result, or even `fn main() -> void`,
still returns `void` and cannot propagate a fallible result. The untyped
entry point cannot itself be called or used as a function value.

The checker requires a [reportable error](07-numerics-and-text.md#command-diagnostics)
at each site. This rule does not unwrap `None` or give `fail` an inferred
error type.

## Discarding values

A `Result` cannot be silently discarded. Handle it with `?`, `catch` or
`match`, return it, or bind it for later use. The same requirement applies
to a value of a `@must_use` struct or enum and to the result of a call to
a `@must_use` function or method. A marked trait requirement applies even
when the implementation omits the attribute.

A semicolon does not acknowledge a result. To discard it deliberately,
write `let _ = int.parse(input)` rather than `int.parse(input);`.
Ordinary ownership and cleanup still apply. Some operations require more
than an explicit discard: `let _ =` cannot ignore a task admission result or a [non-void task handle](08-concurrency-and-compute.md#structured-concurrency).

On a successful check, `vero check` and the editor warn when a named
local is initialized directly with a `Result` or `@must_use` value and
its initial value is never read before replacement or scope exit.
Returning, forwarding or explicitly discarding the value counts as a read.
A read on one branch suffices. This check does not track individual fields
or decide whether a handler should have propagated a failure.

The warning does not change destruction. A binding can deliberately keep
an owner alive. Replacing it with `let _` can destroy the value sooner,
and adding `?` can skip later work.

## Named arguments

When a call parameter or record field is already known to be `T?`
and `T` is not itself optional, an exact `T` argument can supply
`Some(value)`. An existing optional passes unchanged. The payload must
be available by value. For a read parameter of type `Str?`, the usual
`Text` or `TextBuilder` view conversion applies before wrapping: the
payload is a `Str` with its original backing, not the owner. Wrapping
does not supply a writable optional place. This rule does not infer an unknown
payload type, convert between numeric types, or insert tags in nested
options, assignments or returns.

A call can supply positional arguments followed by unique `name: expr`
arguments, matched against the declaration's public labels. Evaluation
and acquisition follow written order even when the names reorder the
parameter positions. Statically resolved declarations can supply
[constant values or capture-free callbacks](05-generics-and-traits.md)
for omitted parameters in declaration order. Defaults add no runtime argument
effects. Failed argument preparation follows
[the call acquisition rules](02-ownership-and-borrowing.md#three-parameter-intents).

## Cleanup, non-publishing `Drop`, and explicit completion

### Deterministic lexical cleanup

Each block has one cleanup stack. Reaching an initialized local
registers its destruction. Reaching a `defer` registers its body.
The entries run together in reverse registration order, from the
innermost exited block outward. Destruction disposes of only
initialized parts still owned by that entry. Remaining parameter
owners are dropped after body cleanup in reverse parameter order.

Acquire and protect any tail, return, error, or break payload before
running crossed cleanup. First finish abandoned expressions, including
release of unneeded loans and destruction of prepared temporary owners.
Other temporary owners end at the full expression unless transferred
to a longer-lived owner. Iteration bodies clean up on each ordinary
exit, including `continue`. A labeled transfer crosses only the
scopes between the transfer and its target.

For a copied view, the outgoing value is the descriptor selected before
cleanup. Reassigning the local in a `defer` cannot redirect that result.
The backing itself must still outlive the returned view.

```vero,run
fn choose(first: Str, fallback: Str) -> Str from value first {
    var current = first
    for _ in [1, 2] {
        defer { current = fallback }
        return current
    }
    return first
}
fn main() { assert(choose("a", "b") == "a") }
```

If the first iteration instead executes `continue` after registering the
`defer`, the second iteration can return `fallback`. The result then needs
`from (value first, value fallback)`.

A trap aborts without unwinding. `trap() -> never` raises one explicitly
at the call site. A trap during cleanup stops that cleanup and all
subsequent cleanup.

### Late-use lexical `defer`

`defer expr` and `defer { body }` resolve names at registration and
evaluate them at exit. They act on the bindings identified at that
point, using the values those bindings hold when the deferred code
runs. Registering a defer acquires no argument value or loan by itself.

```vero
fn fill(mut output: List[int]) -> int ! BuildError {
    var added = 0
    defer record_attempt(added)
    append_items(mut output, mut added)?
    return added
}
```

Deferred code must have type `void` and cannot transfer control out of
its body. It runs on every ordinary exit crossing its registration
scope, including fallthrough, `return`, `fail`, `?`, `break`, and
`continue`. It never runs on a trap. The checker must prove that the
deferred accesses are initialized and permitted on every reachable
exit where registration happened, in actual cleanup order. A loan
needed by a deferred use remains protected up to that use.

Outgoing views are protected before cleanup. A return of a view into
a list is rejected if a crossed defer clears the list, even if the
list belongs to the caller.

### Interaction with `scope`

Protect the outgoing payload first. An early transfer requests cancellation
of every task scope it exits before abandoned argument cleanup or any
crossed lexical cleanup, including visit and accessor bodies. Then finish
abandoned preparations and unwind each crossed block in order. Drain
each exited task scope after its local cleanup and before resuming outer
cleanup. A `break` that stays inside a task scope does not cancel
it. Scope-local cleanup runs with the tasks’ outstanding loans still
protected. The scope then establishes
quiescence before outer cleanup or reuse. A local needed by a task
must live through that drain. Requesting cancellation or abandoning
observation of a result leaves the completion obligation in place.
See [structured concurrency](08-concurrency-and-compute.md#structured-concurrency).

### Non-publishing `Drop`

`Drop` receives exclusive access to the dying value. It cannot fail,
suspend, or publish a loan into surviving storage. The loan restriction
follows the loan through calls and through any views or closure captures
that carry it. The checker uses the exported `may_suspend` interface
property for [ordinary calls that can suspend](08-concurrency-and-compute.md#structured-concurrency).
The property is transitive and covers operations that can park a
fiber or block its thread, including stdout/file/process I/O and
implicit destruction of blocking OS or device handles (including
through owning containers). A call or implicit drop is permitted in
user-defined `Drop.drop` only if the checker can establish
`may_suspend = false`, including for imported helpers and every
possible target of an indirect call.
After custom cleanup returns, still-owned fields are
destroyed in reverse declaration order. A type with custom `Drop`
cannot be copied structurally.

Destruction invokes `Drop.drop` implicitly. Source code cannot call
the hook or refer to it as a callable value, including by method lookup,
qualification, or through a generic bound. Use `drop(take x)` to
destroy a named owner early.

### Explicit external completion

`flush`, `close`, and `commit` are explicit fallible operations.
Their interfaces say what has completed and what state is available
after a failure. Dropping a handle releases its owned resources
according to its contract. It never certifies delivery or durability.
