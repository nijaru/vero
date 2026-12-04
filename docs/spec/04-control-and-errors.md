# 4. Control Flow, Errors, and Cleanup

## Matching, patterns, and early exits

`match` is exhaustive over enums, booleans, tuples, structs, and integer ranges (`0..=9`).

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

- Local bindings destroy in **reverse declaration order** at block exit (after protecting any outgoing return/break/tail value).
- Call parameters destroy in **reverse parameter-position order** after callee exit.
- Temporary owners created during an expression destroy at the end of the enclosing full expression (or immediately after a boolean/guard condition).
- Last use of a borrow ends the **loan**, never the lexical destruction of the owning variable.
- Traps abort without unwinding; cleanup hooks do not run on a trap.

### Non-publishing `Drop`

Custom destructors implement `trait Drop { fn drop(self: mut Self) }`. Custom `Drop` runs before automatic field destruction (in declaration order). **`Drop.drop` is never directly callable in source and cannot be converted to a callable value**—explicit early disposal uses the consuming prelude function `drop(value)`.

**Non-publication invariant:** A `Drop` implementation **cannot install or retarget a loan-bearing value into storage that survives the destruction.**

- Inside `drop`, code may mutate its own dying subtree and local variables, read external storage, and mutate proven borrow-free external slots (such as counters, flags, or `int` metrics).
- Every call from `drop` is checked transitively across all surviving writable reach—including `mut` references, owned arguments with embedded `mut` fields, interior-mutability handles (`BorrowCell`/`Mutex`), and indirect/erased calls (`dyn`/closures). If surviving writable reach cannot be statically bounded as borrow-free, the call rejects.
- **Why:** Eliminating arbitrary loan publication from `Drop` keeps the borrow checker modular and fast—destruction never invents new cross-slot loan correlations after a carrier dies.
- **Pool/lease pattern and ordinary call loan retention:** Returning a resource to a pool is an explicit operation (`lease.release()` or a scoped helper `pool.with_lease(...)`), reinforced with `@must_use` on `Lease` (or resident-buffer lending where the pool retains ownership). For ordinary calls—including consuming receivers such as `Lease.release(self: Self) -> void`—the caller conservatively retains loans of any inputs that could have been written into surviving writable reach (e.g., releasing a `Lease` carrying `mut b` into `Pool[mut int]` releases the loan on the pool while retaining `b`'s loan inside the pool). Returning `void` or consuming a carrier never erases loans stored in surviving state.
- **Scoped release:** A library helper can hold the owner, lend it to a body, save
  the body's outcome, release the owner, then deliver that outcome. A returned
  `Err` is an ordinary outcome: release occurs before the caller propagates it.
  The outcome cannot retain access incompatible with release, such as a fresh
  borrow of the helper's local owner. A recovery API that returns the actual
  still-held owner on failure must leave it uncompleted on that path. A trap
  still does not unwind.

```vero
@must_use
pub struct Lease[origin p, T] {
    pool: mut[p] Pool[T],
    item: T,
}

impl[origin p, T] Lease[origin p, T] {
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
- Scoped completion helpers (`with_output(writer, body)`) execute `body`, then drain, flush, and explicitly close, reporting body, drain, flush, and secondary release errors distinctly in a typed `OutputError`.
- Retrying failed completion operates on the continuing output handle without replaying already-executed body effects.
