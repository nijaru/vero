# 4. Control Flow, Errors, and Cleanup

## Matching, patterns, and early exits

`match` is exhaustive over enums, booleans, tuples, structs, and integer ranges (`0..=9`).

`if let Pat = expr { ... }` may have an `else { ... }` arm. It evaluates
`expr` once and applies ordinary pattern matching. Pattern bindings are
scoped to the successful arm. Ordinary `match` cleanup applies, so exclusive
payload loans local to the arm end by the time that arm exits.

- **Reference matching:** Matching on `ref T` or `mut T` adjusts automatically so binding leaves receive `ref Field` or `mut Field` descriptors without copying or moving affine payloads.
- **Contextual enum cases:** `.Case`, `.Case(args)`, and `.Case { fields }` resolve from an independently known contextual enum type in patterns, expressions, and constructor function values (e.g., `result.map_err(.Read)`, `let .Ok(v) = res else { ... }`). Ambiguous or unconstrained `.Case` diagnoses; it never searches all visible enums or falls back to the prelude.
- **Pattern guards:** `pat if cond => body` evaluates `cond` under shared access to matched bindings. Guard failure preserves the scrutinee without moving affine fields; each arm's guard runs at most once.
- **Early-exit declarations:** `let Pattern = expr else { diverge }` binds variables into the enclosing scope on match and requires the `else` block to diverge (`return`, `break`, `continue`, or trap). On mismatch, any unmatched owned head value is disposed of before entering `else`; on match, ignored owned payloads (such as `_` in `Some(_)`) dispose at pattern completion.
- **Loops:** `loop { ... }`, `while cond { ... }`, `while let Pat = expr { ... }`, and `for pat in iterable { ... }` (elaborating through `IntoIterator` / `Iterator`). Loops may be labeled (`'outer: loop { break 'outer val }`).

## Result-first error handling

Recoverable failure uses ordinary `Result[T, E]` and `Option[T]` values—there is no second throwing-function channel.

- **Explicit construction:** `Ok(v)` and `Err(e)` construct outcomes explicitly; there is no implicit success lifting or inferred error union.
- **Postfix `?`:** Evaluates its operand once, yielding the success value or exiting the enclosing function/closure with the residual via `std.ops.Try` and `std.ops.FromResidual`.
  - Standard `Result[T, E]` propagates only into the **same `E`** (with permitted origin adaptation). Use `.map_err(.Variant)` or `catch` to convert errors explicitly—never hidden `From` chains.
  - Standard `Option[T]` propagates only into `Option`; use `.ok_or(...)` / `.ok_or_else(...)` to cross to `Result`.
  - Infallible extraction: when `E` is `never` or a publicly uninhabited wrapper (e.g., `(never, T)`), `?` extracts `T` directly into any return type without a runtime failure path or trap.
- **Lexical `catch`:** Recovers a `Result` locally without introducing a closure or capture boundary:

```vero
let summary = report_document(document, keep, output) catch failure => {
    return Err(.Report { document, failure })
}
```

`expr catch pat => { handler }` evaluates `expr`; on `Ok(v)` it yields `v` (preserving `expr`'s expression region); on `Err(e)` it finishes failed-operand cleanup, binds `e` via an irrefutable pattern `pat` (identifier, wildcard, tuple, or single-variant/struct destructuring), and evaluates `handler` in the enclosing scope. `return` and `?` target the enclosing function or closure; `break` and `continue` can target its enclosing loop. A `?` inside the operand still propagates before `catch` can see a result; `catch` does not introduce a new propagation boundary.

Returning `Err`, propagating with `?`, and handling with `catch` do not undo
completed assignments, calls, or I/O. Cleanup disposes of owners still in
scope; it does not restore earlier state. An operation can offer its own
unchanged-on-refusal contract, for example by preparing updates and reserving
space before publishing them. Such a guarantee applies only to the state the
operation names, not to all effects of the enclosing expression. See the
[batch log accumulator](../../examples/README.md#skip-a-rejected-log-file).

## Named arguments and explicit-slot pipes

- **Named arguments:** Calls accept a positional prefix followed by unique `name: expr` arguments matching declared public labels. Expressions evaluate strictly in **written source order**, then deliver to parameter positions. Parameters with constant defaults may be omitted on statically identified declarations. After a positional pack, fixed parameters must be named; see [typed packs and defaults](05-generics-and-traits.md#check-once-generics-inference-and-defaults).
- **Explicit-slot pipe `|>`:** Optional left-associative call composition requiring **exactly one** `_` argument slot in an eagerly evaluated call on the RHS:

```vero
input
    |> parse(_) catch err => { return Err(.Parse(err)) }
    |> summarize(data: _, limit: 100)
```

The LHS evaluates and prepares once *before* any RHS subexpression, under the receiving call's parameter plan (including shared-input borrow or direct exclusive reservation). `_` is an argument slot, not a variable: `x |> _.foo()`, `x |> f(cond and g(_))`, `x |> f(_, _)`, and `x |> f()` all reject.

## Cleanup, non-publishing `Drop`, and explicit completion

### Deterministic lexical cleanup

For fallthrough and control transfers, determine the destination and prepare
and protect any outgoing tail, return, residual, or break value before
crossing a cleanup boundary. Cancel abandoned call reservations before
crossed lexical cleanup begins. Then leave crossed blocks from innermost to
outermost.

- Each block has a cleanup order. A successful declaration adds its
  initialized bindings and a reached `defer` adds its body. On exit, process
  these entries in reverse declaration or registration order. Dispose of only
  the initialized parts of owners still in the block.
- A function cleans its body before destroying remaining parameter owners in
  reverse parameter-position order.
- Temporary owners end at the enclosing full expression, including at
  completion of a boolean condition or guard. On early exit, dispose of
  abandoned temporaries at the crossed expression boundary. The outgoing
  value has already been separated from those temporaries.
- A loop's iteration block exits on each fallthrough or `continue`.
  A labeled transfer cleans only the blocks it crosses.
- Last use may end a loan earlier than the owner's lexical destruction.
  An outstanding use in a deferred body counts as a use at exit.
- A trap terminates without unwinding. If a trap occurs during cleanup,
  later cleanup entries and any pending scope drain do not run.

### Late-use lexical `defer`

`defer { body }` registers a block for the current lexical block.
`defer expr` registers one expression with the same semantics. Registration
resolves names to the lexical bindings visible at that statement and checks
types in that context. Registration takes no borrow, moves no value, and
evaluates no part of the body, including calls and index expressions.
Shadowing later creates a new binding. The registration still refers to the
original binding.

A reached registration executes once on each exit that crosses its block,
including fallthrough, `return`, failure propagation by `?`, `break`, and
`continue`. Earlier exits that never reach it and traps do not execute it.
Its cleanup position interleaves with destruction. Owners declared later
are cleaned up first, then the deferred body runs, then earlier owners
are cleaned up. Each completed iteration executes its own registrations.

A deferred body must have type `void`. Control cannot leave it through
`return`, `break`, `continue`, or a propagating `?`. A loop declared inside
the body can use its own `break` and `continue`. An infallible `?` is ordinary
extraction. A nested function or closure has its own control boundary.
To handle a fallible operation at cleanup, handle its outcome inside the body.

Check each deferred use in the state at its cleanup position on every
reachable registered exit, including the effects of entries that ran
earlier in cleanup order.

- **Intervening access.** A temporary borrow after registration is permitted
  if its conflicting access has ended when the deferred access occurs.
  If the body will use an existing reference descriptor, that future use
  participates in ordinary loan liveness between registration and cleanup.
- **Readiness.** A deferred read, borrow, or acquisition requires the entire
  accessed place to be initialized and ready at that use on every reachable
  exit. A conditional move or suspended child on even one such exit prevents
  that use. A whole-record use requires every field to be ready. A use of a
  disjoint ready field can proceed after a partial move of another field.
  Repair before every affected exit can restore readiness.
- **Reassignment.** A deferred use sees the value currently in its resolved
  slot. Ordinary assignment destroys the previous value according to
  [Chapter 2](02-ownership-and-borrowing.md#partial-field-moves-and-readiness).
  Cleanup uses the replacement, including any loans carried by it.
- **Outgoing borrows.** Check the deferred body with the outgoing value's
  access already protected. Reject if cleanup would move, destroy, replace,
  or otherwise access a place incompatibly with a borrow in that value.
  The restriction also applies to a returned error or a loop break value.
- **Calls at exit.** `defer { lease.release() }` consumes the lease at exit
  and checks the call's ordinary loan transfers at that point. Loans installed
  into surviving storage remain live according to the public call contract.
  The non-publication rule for custom `Drop` does not restrict an ordinary
  deferred call. A defer *inside* a custom destructor is still subject to
  that destructor's restrictions.

```vero
fn reset_at_exit(count: mut int) {
    defer { count.* = 0 }
    let child = mut count.*
    child.* += 1
}
```

The child's access ends before the deferred write. In contrast, returning
`ref count.*` with that same registration would protect a shared loan across
the write and fail the exit check.

#### Interaction with `scope`

A `scope` body cleans its local declarations and defers before draining its
tasks. An internal defer checks against task loans still live at its cleanup
position. It cannot rely on the upcoming drain to unlock a place. Any
intervening explicit join can end task access according to its own contract.
Crossing the scope on fallthrough, `return`, `?`, `break`, or `continue`
drains all remaining tasks before outer cleanup proceeds. A defer registered
in an enclosing block therefore runs after that drain, with completed task
loans released. See [structured concurrency](08-concurrency-and-compute.md#structured-concurrency).

`errdefer` is omitted because an error is an ordinary value. A block can
yield, handle, translate, or store an `.Err` without an error-specific exit
channel. Use `match` or `catch` when cleanup depends on a particular outcome
and `defer` for work required on every lexical exit.

### Non-publishing `Drop`

Custom destructors implement `trait Drop { fn drop(self: mut Self) }` and
run before automatic destruction of fields in declaration order. Source can
neither call `Drop.drop` directly nor turn it into a callable value. Use the
consuming prelude function `drop(value)` for early disposal.

Custom `Drop` cannot install or retarget a loan-bearing value into storage
that survives the destruction. It can mutate the dying subtree and its
locals, read external storage, and write to proven borrow-free external
slots such as counters. Check the restriction transitively for calls,
including access through owned arguments with embedded references, interior
mutability, and indirect calls. Reject a call when its surviving writable
reach cannot be bounded as borrow-free. This keeps destruction from
introducing new cross-slot loan correlations after its carrier dies.

Use a consuming `lease.release()` call to return a loan-bearing item to a
pool. When a lease returns an item of type `mut int`, the loan on the pool
can end while the pool retains the loan carried by that item. Returning
`void` does not erase a loan written into a survivor. The caller accounts
for those effects under [Chapter 2](02-ownership-and-borrowing.md#loan-retention-across-interfaces).

A scoped helper can own a lease, lend it to a body, save the outcome,
release the lease, and deliver the outcome. Release happens before the
caller can propagate an `Err`. The outcome cannot retain access
incompatible with release, including a fresh borrow of the helper's local
owner. A refusal that promises to return the still-held owner must leave it
uncompleted on that path.

```vero
@must_use
pub struct Lease['p, T] {
    pool: mut['p] Pool[T],
    item: T,
}

impl['p, T] Lease['p, T] {
    pub fn release(self: Self) {
        let Lease { pool, item } = move self
        pool.free = Some(item)
    }
    pub fn get_mut(self: mut Self) -> mut T { mut self.item }
}
```

### Explicit external completion

`Drop` is best-effort local resource release, **never** a completion or durability proof. `flush`, `finish`, `close`, and `commit` are explicit fallible operations:

- Buffered writers discard unflushed bytes on `Drop` without flushing or hiding I/O errors.
- A scoped completion helper can run a body and complete its output within one call. Each helper defines which steps run on each outcome and how it reports their failures.
- Retrying failed completion operates on the continuing output handle without replaying already-executed body effects.
