# 4. Control Flow, Errors, and Cleanup

Examples in this chapter illustrate the language design.

## Matching, patterns, and early exits

A `match` must cover every possible input. Patterns decompose enums,
tuples, structs, and scalar values, including integer ranges. Only
unguarded patterns establish exhaustiveness. Scrutinees are evaluated
once. Arms are tested in
source order, and only the first selected body runs.

A pattern on a read place borrows its bindings. A fresh owned scrutinee
or an explicit `take` supplies an owner for decomposition. Ownership
acquisition by the pattern occurs after its guard succeeds. A guard
has read access to the matched places and runs at most once per arm.
A false guard leaves the scrutinee ready for the next arm.

`.Case`, `.Case(args)`, and `.Case { fields }` select a case
using an independently known contextual enum type. They work in
patterns and expressions. Missing or ambiguous context is an error.

`if let Pat = expr { ... }` binds the matched places or values in the
successful arm. An optional `else` runs on mismatch. For a
[yielding accessor](02-ownership-and-borrowing.md#yielding-accessors),
`if let mut v = receiver.project(...) { ... }` binds the yielded place
exclusively. The read form uses `if let v = receiver.inspect(...) { ... }`.
If the accessor yields no place, the body is skipped.

`let Pat = expr else { ... }` puts successful bindings in the enclosing
scope. The `else` block must leave that scope or diverge. On mismatch,
owned parts of the scrutinee still held by the pattern operation are
cleaned up before `else`. On success, ignored owned fields are
disposed of when the pattern completes.

```vero
let .Some(port) = settings.port()
else {
    fail .MissingPort
}
```

### Option coalescing

`opt ?? fallback` requires a left operand of type `Option[T]`. It
evaluates that operand once and evaluates the fallback only for
`.None`. Type checking, acquisition, dependencies, and cleanup follow
the equivalent match, with a fresh payload binding.

```vero
match opt {
    .Some(value) => value,
    .None => fallback,
}
```

Extracting an affine payload as an owner requires a fresh option or
`take opt`. A copied view retains its backing dependency, and the
result must satisfy the same lifetime rules as the match across both
arms. The fallback has the same enclosing control scope as a match arm.

## Loops and scoped iteration

`loop` repeats its block. `while condition` retests its condition
before each iteration. `while let Pat = expr` re-evaluates its head,
binding the successful pattern for that iteration and stopping
on mismatch.

| Loop head | Requirement | Access |
| --- | --- | --- |
| `for x in xs` | `Each` | Borrow the source for reading and bind an item for reading |
| `for mut x in xs` | `EachMut` | Borrow the source exclusively and bind each yielded mutable place |
| `for x in take xs` | `EachTake` | Transfer the source to the loop and bind owned items |
| `for x in mut reader` | `EachStream` | Borrow a stateful source exclusively and bind the item from each step |

Each loop head selects its corresponding scoped iteration trait ([Chapter 5](05-generics-and-traits.md#scoped-iteration)). The selected form determines the source access
and permitted item acquisition. The source is prepared once. An
iteration step may stop or yield one item to the loop body. `Control`
represents continuation or exit when the body hands control back to
the iteration protocol. A yielded place or dependent view is scoped
to the current step. The cursor can resume or reuse its buffer only
after the body, its cleanup, and its item loans have finished. An
owned item can be transferred out. On loop exit, iteration cleanup
finishes before the enclosing block continues or exits. A consuming
loop disposes of any owned elements it still holds.

`break` leaves a loop. `continue` starts its next iteration. A
label names the loop to the transfer, as in `'outer: loop { ... }`
and `break 'outer`. A `loop` expression can yield a value from
`break value` or `break 'outer value`. `while` and `for` have
value `()` on ordinary completion.

## Result-first error handling

`T ! E` is the type `Result[T, E]`. It is an ordinary value that can
be stored when its payloads permit storage, passed to a function,
matched, propagated with `?`, or recovered with `catch`.

When a function or closure writes `-> T ! E`, a normal `return x`
or tail expression supplies a `T` and produces `Ok(x)`. `fail e`
supplies an `E` and produces `Err(e)`. `-> ! E` abbreviates
`-> void ! E`. A void success signature permits bare `return` and
fallthrough, both yielding `Ok(())`.

A trait implementation that inherits a requirement's `-> T ! E`
signature also inherits its body rules for success wrapping and `fail`.

A signature written as `-> Result[T, E]`, a type alias, or a generic
`-> T` uses ordinary return expressions and explicit result
construction. It does not enable `fail` or success wrapping, even
if its return type resolves to a result. A signature written as
`-> Result[A, B] ! C` wraps exactly one outer layer, so `Err(b)`
in a normal return becomes `Ok(Err(b))`.

```vero
fn id[T](take x: T) -> T {
    x
}

fn port(s: Str) -> int ! ConfigError {
    let n = parse_port(s) catch err => {
        fail .BadPort(err)
    }
    if n == 0 {
        fail .ZeroPort
    }
    n
}
```

Postfix `?` evaluates its result operand once and acquires it under
the ordinary move and read rules. A fresh or moved result supplies
owned payloads. A read-borrowed result permits copying a `Copy`
payload, but `?` cannot move an owned `Box[T]` out of a read-borrowed
`Result[Box[T], E]` or extract an affine error for propagation from
such a borrow. On `Ok`, `?` yields the acquired success payload.
On `Err`, it returns the acquired error payload from the enclosing
function or closure, whose result must have the same
`E`. Propagation returns the outer `Err` directly, irrespective of the
spelling of the result signature. Conversion requires explicit code.
For `T ! never`, `?` extracts `T` in any function or closure because
an error payload cannot exist.

`expr catch err => { ... }` evaluates `expr` once. On success it yields
the success payload. On failure it cleans up abandoned operand
temporaries, binds the error payload, and evaluates the handler for
a replacement success value or an exit. The handler has the enclosing
control scope. `return`, `fail`, and `?` target the enclosing
function or closure, and `break` and `continue` can target the
enclosing loop. A `?` inside the operand propagates before recovery
can inspect an outcome.

Assignments and external effects completed before a failure remain
in effect. Operation-specific refusal guarantees apply to the state
named by that operation.

## Named arguments

A call can supply positional arguments followed by unique `name: expr`
arguments, matched against the declaration's public labels. Evaluation
and acquisition follow written order even when the names reorder the
parameter positions. Omitted parameters can use constant defaults on
statically resolved declarations. Defaults add no runtime argument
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

A trap aborts without unwinding. A trap during cleanup stops that
cleanup and all subsequent cleanup.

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
    added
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

On an ordinary exit from a task scope, scope-local cleanup runs with the
tasks' outstanding loans still protected. The scope then establishes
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
fiber or block its thread. A call is permitted in `Drop` only if
the checker can establish `may_suspend = false`, including for
imported helpers and every possible target of an indirect call.
After custom cleanup returns, still-owned fields are
destroyed in reverse declaration order. A type with custom `Drop`
cannot be copied structurally.

### Explicit external completion

`flush`, `close`, and `commit` are explicit fallible operations.
Their interfaces say what has completed and what state is available
after a failure. Dropping a handle releases its owned resources
according to its contract. It never certifies delivery or durability.
