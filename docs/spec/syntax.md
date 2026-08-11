# Syntax

## Syntax goals

- colon + indentation blocks as the single canonical block style
- minimal punctuation
- keywords over sigils
- Python/Nim/F#-lightweight readability without Python semantics
- strict avoidance of C++/Rust visual noise (no `::`, no `<>`)
- static, compiled semantics
- **fully expression-oriented** control flow and function bodies
- clear visual distinction between data assembly (`{}`) and function execution (`()`)

## Block syntax decision

Kero uses **colon + indentation** for blocks. Braces are reserved for data assembly; `end` is not used.

```text
fn classify(code: I32) -> Str:
    if code == 200:
        "OK"
    else:
        "Error"
```

This choice has no backend or binary-performance implication: the parser produces the same AST a brace- or `end`-delimited syntax would. The cost is localized to the frontend — layout tokenization, parser recovery, indentation diagnostics, formatter/LSP support — and is accepted because readable, low-punctuation systems code is part of Kero's identity. The lexer emits `INDENT`/`DEDENT`-style virtual tokens so the grammar and later compiler phases remain ordinary.

The formatter is authoritative: spaces are canonical, mixed indentation is rejected or auto-fixed, and checked-in code should never rely on visually ambiguous layout.

## Naming conventions

| Category | Convention | Example |
|----------|-----------|---------|
| Types | PascalCase | `I32`, `String`, `List[T]`, `Result[T, E]` |
| Protocols | PascalCase | `Hash`, `Eq`, `Clone` |
| Functions/methods | snake_case | `parse_config`, `hash`, `new` |
| Variables/fields | snake_case | `retry_count`, `host`, `len` |
| Constants | SCREAMING_SNAKE | `MAX_RETRIES`, `PI` |
| Enum variants | PascalCase | `Ok(value)`, `Err(error)`, `Int(v)` |
| Modules | lowercase | `net.http`, `fs` |
| Attributes | `@snake_case` | `@c_layout`, `@align[64]`, `@derive[...]` |

PascalCase for all types (including primitives like `I32`, `Bool`) matches the Mojo backend convention and avoids a two-tier naming system. Users can alias if they prefer lowercase: `type i32 = I32`.

Platform-native types:
- `Int` — platform-native signed integer (like Rust's `isize`, Mojo's `Int`)
- `UInt` — platform-native unsigned integer
- Fixed-width integers are `I8`, `I16`, `I32`, `I64`, `I128` and
  `U8`, `U16`, `U32`, `U64`, `U128`; floating-point types are `F32` and `F64`.
  `Byte` is a prelude alias for `U8`, so byte-oriented APIs have one canonical
  spelling while fixed-width arithmetic remains explicit.
- `()` — unit type (the empty tuple). Functions with no return value return `()`. `-> ()` (or `Void`) may be omitted.
- `Void` — readable alias for `()`. Use `Void` in signatures where it reads better; use `()` as a value (`Ok(())`).
- `Never` (written `!`) — the bottom type, for computations that do not return (see [The `Never` type](#the-never-type)).
- Use `I32`/`I64` when a specific bit width is required.

## Modules and imports

Kero uses Python's readable import syntax, backed by strict, Go-like file path resolution to ensure predictable tooling.

```text
import fs
from net.http import Server, request
```

Wildcard imports (`from fs import *`) are **not supported**. Always import specific names. This prevents namespace pollution and makes dependencies explicit — every name in a file can be traced to its source.

## Namespacing

To eliminate visual noise, Kero uses the dot `.` for all scope and namespace resolution. There is no `::` operator.

```text
# Correct
let server = net.http.Server.new()

# Incorrect (C++/Rust style)
# let server = net::http::Server::new()
```

Enum variants are namespaced under the enum name:

```text
enum Expr:
    Int(value: I64)
    Add(left: Box[Expr], right: Box[Expr])
    Name(text: Str)

# Inside match, use unqualified names
match expr:
    Int(_) => "integer"
    Add(_, _) => "addition"
    Name(_) => "name"

# Outside match, use qualified names
let x = Expr.Int(42)
let is_int = match expr:
    Expr.Int(_) => true
    _ => false
```

## Expression orientation

Kero is **fully expression-oriented**. Every construct evaluates to a value:

- `if` / `else`, `match`, and blocks are expressions.
- **A function body is an expression. Its final expression is the return value.** No trailing `return` is required or expected.
- `return` exists only as an **early-exit** control-flow operator. It is not the normal way a function yields its result.

Why fully expression-oriented? Kero has no semicolon-as-statement-marker footgun (unlike Rust's `x` vs `x;`). Indentation defines blocks. Forcing `return` on every function while `if`/`match` already evaluate to values was an asymmetry with no benefit. Unifying blocks, functions, closures, and match arms under one rule — *a block evaluates to its last expression* — removes the "is this an expression or a statement?" question entirely.

```text
# Body is an expression; trailing value is the result; `return` = early exit only
fn dot(a: List[F32], b: List[F32]) -> F32:
    assert a.len == b.len
    var sum = 0.0
    for i in 0..a.len:
        sum += a[i] * b[i]
    sum                       # trailing value = return

fn classify(code: I32) -> Str:
    if code == 200:
        "OK"
    else:
        "Error"

fn find(items: List[I32], target: I32) -> I32?:
    for i in 0..items.len:
        if items[i] == target:
            return Some(items[i])   # early exit still allowed
    None                             # trailing value

# Void functions: the trailing expression is a side-effecting call (no value)
fn log(msg: Str) blocking using log: Logger:
    log.write(msg)
```

The same rule governs blocks, closures, and match arms. A statement whose
value is unused (for example, a function call returning `()`) is fine. Bare
discard of `Result[T, E]`, `Optional[T]`, `Task[T, E]`, or a type marked with
the fixed `@must_use` attribute is a compile error; these values carry control,
progress, or authority information that must not disappear silently. Other
unused non-`()` values remain warning-level. `let _ = expression` is the
explicit general discard form and acknowledges the intentional drop. An
unfinished `Task` remains illegal even under `let _ =`: a cold task may use the
standalone `consume(task)` task-discard form, while a started task must be
awaited or owned by a structured task group. `consume` of any other must-use
value is still value-producing and must be bound or wrapped in `let _ =`.

An empty block has type `()`. Bindings, assignment statements, `defer`, and loops that
finish normally also produce `()`. `for` and `while` do not support
value-carrying `break` in v0; use a local result or an early `return`. An `if`
without `else` is accepted only when its taken branch has type `()`, with an
implicit unit-valued else path. Otherwise every branch is required.

The value-producing branches of `if` and `match` must unify to one type after
`Never` coercion; Kero does not insert numeric, optional, result, ownership, or
allocation conversions to make branches agree. A block's non-final non-`()`
expression is an unused-value diagnostic, not an alternative return
convention. The diagnostic is an error for the must-use categories above and a
warning otherwise.

Observable expression evaluation follows source order. A call evaluates its
callee/receiver first, then explicit arguments left-to-right; named arguments
already appear in declaration order. Operators evaluate left operand before
right. Struct fields evaluate top-to-bottom, match/if-let scrutinees evaluate
once before testing, and assignment evaluates the destination place before the
right-hand value. Capability overrides evaluate in their written declaration
order before the call starts; const defaults require no runtime evaluation.
Backends may reorder only when the effect and alias analyses prove the change
unobservable under these semantics.

## The `Never` type

`Never` (aliased as `!`) is the bottom type. Expressions that do not return normally have type `Never`: `return`, `break`, `continue`, `abort()`, infinite loops, and calls to `extern` / `noreturn` functions.

`Never` coerces to any type, so diverging branches never break expression typing:

```text
fn parse_or_die(s: Str) -> I32:
    match s.parse[I32]():
        Ok(n) => n
        Err(_) => abort("not a number")   # Never coerces to I32

let x: I32 = if cond:
    compute()
else:
    exit(1)                                # Never coerces to I32
```

This is required for expression-oriented code: without `Never`, a `match` arm that early-returns could not sit next to a value-producing arm.

## Bindings and Expressions

- `let` for immutable bindings (preferred)
- `var` for mutable bindings

These keywords describe the writability of the local place, not the value's
ownership or representation. A `let` place and its ordinary projections cannot
be assigned, passed to a `mut` parameter, or used to originate a mutable borrow.
The value may still be read, shared-borrowed, copied when its type is `Copy`, or
moved/consumed when the ownership rules permit it. A `var` place is writable and
may be passed to a `mut` parameter or used to originate a mutable borrow when
the checker proves exclusive access. Neither keyword implies `Copy`, ownership,
uniqueness, thread safety, or a particular storage lifetime.

Every safe binding is initialized when introduced. Kero has no implicit zero
value and no readable uninitialized local. Struct construction initializes
every field explicitly or through a const field default before the value
exists. Definite-initialization analysis covers branches and early exits.

Low-level code that must allocate storage before constructing a value uses the
compiler-known `MaybeUninit[T]` library type. Writing it is safe; assuming it is
initialized and reading/dropping the contained `T` requires either a
compiler-proved initialization path or `unsafe`. `MaybeUninit[T]` itself never
drops a `T`. FFI out-pointers use the same explicit wrapper rule rather than
creating a temporarily invalid ordinary value.

```text
# if/else as an expression
let status: Str = if code == 200:
    "OK"
else:
    "Error"

var retry_count = 0
```

## Constants and global storage

`const` names a compile-time value. It has no stable address, performs no
allocation or I/O, and is substituted where used. `static` names one immutable
program-lifetime storage location with a stable address.

```text
const DEFAULT_PORT: I32 = 8080
const HEADER_LEN: Int = size_of[Header]

static EMPTY_UUID: [Byte; 16] = [0; 16]
static REQUESTS: Mutex[U64] = Mutex.new(0)
```

A `static` initializer must be a const expression, its type must be `Sync`,
and its value must have compiler-proven trivial drop; static destructors never run. There is no
`static mut`. Mutable process-wide state is explicit data behind `Mutex` or an
atomic type with named memory order, while the `static` binding itself remains immutable. Fallible or
runtime initialization belongs in `main` or an explicit one-time library cell,
never in hidden module initialization.

Standard atomic zero/default constructors and `Mutex.new(const_value)` are
const-capable when their contained value is const and trivial-drop; acquiring or
using the synchronization object remains a runtime operation.

## Layout rule (multi-line expressions)

Kero is indentation-based. At delimiter depth zero, a newline normally ends the
current logical statement. A statement continues only when one of these
syntactic conditions holds:

- `(`, `[`, or `{` remains open, except that a colon which introduces a suite
  always emits the suite's `NEWLINE`/`INDENT`, even inside a delimiter;
- the previous line ends in an operator, comma, or another token that requires
  a following operand; or
- the next more-indented line begins with the postfix continuation token `.` or
  `?.`, as in a fluent chain.

Mere indentation never joins two otherwise complete expressions. A leading-dot
continuation must be adjacent to its base expression and all lines in the chain
use one continuation indent. Binary operators are written at the end of the
previous line or inside delimiters; they do not gain a second leading-operator
form. There is no line-continuation backslash.

```text
let result = server
    .routes
    .get(req.path)
    .map(fn(h) => h(req))

let cfg = Config {
    host: "localhost",
    port: 9090,
}
```

Trailing closures and match arms use the same rule: the suite-introducing colon
is a real layout boundary, while ordinary commas and operators may still
continue an expression inside delimiters. This keeps the documented closure
form readable without allowing indentation alone to change grouping.

A physical line never contains more than one statement, though one logical
statement may span several lines under the continuation rules above. Semicolons
are not part of Kero. This keeps formatting, source maps, and generated edits
structurally simple.

### Grammar disambiguation commitments

The lexer emits ordinary punctuation plus layout tokens; it does not guess
semantic types. The parser resolves reused punctuation from grammatical
position:

- `[` at the start of a type parses a fixed array form `[T; N]`. Borrowed views
  use `Span[T]` and owned growable storage uses `List[T]`; bare `[T]` is not a
  v0 type. In expression position,
  non-empty postfix `[...]` produces one neutral bracket-application syntax node
  because `f[T]()` and `items[i]` cannot be distinguished for all const-generic
  and indexing expressions without name information. Resolution classifies
  that node as compile-time arguments on a generic declaration or runtime
  indexing on a value; invalid or multiply valid classifications are local
  errors. Empty postfix `[]` is the distinct dereference form for `Box[T]`,
  the only compiler-known owning indirection type in v0. It produces a
  borrow-tied view: shared in a read context and exclusive only when a mutable
  `Box` place is used as a mutable place. It never moves the element; use
  `consume(box).into_inner()` for that transfer. `Shared`, `Weak`, `RawPtr`,
  and `dyn` values do not accept `[]`; their access APIs or unsafe pointer
  operations are explicit. Empty `[]` is therefore a `Box`-only v0 operation,
  not a general indirection operator. Formatting and recovery operate on the
  neutral node and never need a symbol table. Array literals begin a primary
  expression and cannot occupy postfix position without a separator.
- `!` is prefix logical negation in expression grammar, the standalone `Never`
  alias in atomic type grammar, and the infix `Result` constructor only between
  complete type expressions. `T!E` is not a special lexer token.
- `r"…"`, `'…'`, `b'…'`, and `f"…"` are distinct literal prefixes recognized
  before identifier tokenization; whitespace separates an identifier from a
  following literal.
- `using` in a function/test header introduces requirements, `region` starts
  the dedicated allocator statement, and `using` inside call parentheses
  introduces named capability overrides. These positions do not overlap.
- `async let` starts a scoped child task; `async with TaskGroup[...]() as group:`
  starts a structured nursery. Neither form is a generic expression prefix.
- `blocking` is a declaration-level public effect, while `nosuspend:` is a
  lexical assertion block. They are independent: a call may block without
  suspending, and an async call may suspend without blocking the host thread.
- `@name` immediately before `for` or `while` is a loop label; an `@name`
  attached to a declaration is an attribute. No other label or attribute
  position is accepted.
- A trailing closure begins only with `fn` immediately after a completed call
  expression whose selected signature has a final callable parameter. Before
  type checking it parses as a trailing-closure candidate; resolution either
  confirms that shape or reports one local diagnostic.

The normative grammar must encode these distinctions directly and the
formatter must round-trip each form without symbol-table feedback.

## Functions

Functions use `fn` with explicitly typed boundaries. Parameters are **borrowed by default** — no annotation needed. Use `mut` for exclusive mutation and `owned` for ownership transfer.

Ordinary recursion is allowed, but v0 does not promise tail-call elimination or
constant stack use. `Drop`, `defer`, error paths, and foreign boundaries can
make a tail call observably non-tail; an optimizer may eliminate a call only
when the cleanup and ownership semantics remain unchanged. Programs that need
bounded stack use write an iterative loop or an explicit work stack.

The body is an expression (see [Expression orientation](#expression-orientation)). Markers that change control flow or capability appear in the header in this order:

`fn name(params) [async] [blocking] [-> RetType] [using caps] :` + indented body.
Line wrapping may occur before `using`, but does not introduce a second header
form.

If a function has no return value, the `-> ()` (or `-> Void`) may be omitted. `fn foo():` is equivalent to `fn foo() -> ()`.

```text
fn dot(a: List[F32], b: List[F32]) -> F32:
    assert a.len == b.len
    var sum = 0.0
    for i in 0..a.len:
        sum += a[i] * b[i]
    sum

fn log(msg: Str) blocking:              # -> () omitted
    print(msg)

# Async marker goes AFTER the parameter list, BEFORE the arrow (Swift-style)
fn fetch(url: Str) async -> Str!NetError:
    let response = await http.get(url)?
    await response.text()

# Capability requirements go in a trailing `using` clause (see Errors & Effects)
fn write(path: Str, data: Span[Byte]) blocking -> ()!IoError using fs: FileSystem:
    fs.write(path, data)?
    Ok(())
```

### Closures

Closures use `fn`. Because `{}` is reserved for **data assembly**, closure bodies never use braces — they use `=>` (single expression) or an indented block (multi-line), exactly like function definitions. This keeps the data/exec distinction clean.

```text
# Single-expression closure
let doubled = numbers.map(fn(x) => x * 2)

# Multi-line closure — indented block, no braces
let mapped = numbers.map(fn(x):
    let temp = x * 2
    temp + 1
)

# Async closures use the same marker position as named functions; `blocking`
# may follow `async` when the callable can block a host thread.
let fetch_one = fn(url: Str) async -> Response!NetError:
    await http.get(url)
```

Calling an async closure creates a cold `Task[T, E]`, exactly like calling a
named async function. Async closures may be passed to non-escaping structured
APIs such as `TaskGroup.spawn` through the compiler-supplied
`AsyncCallableOnce` bound; they do not satisfy ordinary effect-safe generic
`Callable*` bounds. Converting one to the stored `Closure` wrapper is deferred
because storage needs an explicit cancellation and task-lifetime contract.

`await` drives its operand before propagation is applied. Thus
`await source.read()?` means `(await source.read())?`; propagation before the
await requires explicit parentheses such as `await (task?)`. This precedence
keeps task construction, suspension, and error propagation distinct in both
source and expanded diagnostics.

### Capture lists

Closures that capture state from the enclosing scope declare how each capture is accessed. Because `{}` is data-only, the capture list uses **brackets** placed immediately after `fn`:

```text
var count = 0

# Capture 'count' by mutable reference
let increment = fn[mut count]():
    count += 1

# Capture 'multiplier' by value (copy)
let scale = fn[copy multiplier](x):
    x * multiplier

# Capture 'buffer' by shared borrow (read-only)
let summarize = fn[borrow buffer]():
    buffer.len
```

Capture conventions:
- `[copy x]` — capture by value. `x` must implement `Copy`.
- `[mut x]` — capture by mutable reference. The closure can modify the original.
- `[borrow x]` — capture by shared reference (read-only).
- `[owned x]` — capture by move; the closure takes ownership.

Every capture in an explicit list must name its mode; an omitted mode is not a
shorthand. Closures without a capture list may still capture `Copy` values
implicitly, but capturing non-`Copy` or mutable state requires an explicit list.
This keeps aliasing intent visible to both humans and generated edits. `copy`
is contextual inside capture brackets and remains available as an ordinary
identifier elsewhere.

Lexical providers used by a closure are ordinary captures for source visibility
and ownership checking. A non-`Copy`, `mut`, or `owned` provider must therefore
appear in the explicit capture list with its mode. The compiler-injected
`Cancellation` provider is the sole v0 exception; it is a structured-task
input, not an ambient capture available to arbitrary closures.

### Function pointers and callable values

`fn(Args) -> Output` in a type position is a thin, non-capturing function
pointer. A non-capturing closure may coerce to it. A capturing closure has an
inferred concrete type and is accepted by a generic callable parameter when it
belongs to the effect-safe `Callable*` family; it is not silently stored behind
a function pointer or heap-allocated merely because it captures.

```text
protocol CallableOnce[Input, Output]:
    fn call_once(self: owned, input: Input) -> Output

protocol CallableMut[Input, Output]: CallableOnce[Input, Output]:
    fn call_mut(self: mut, input: Input) -> Output

protocol Callable[Input, Output]: CallableMut[Input, Output]:
    fn call(self, input: Input) -> Output

fn map[T, U, F](items: Span[T], f: F) -> List[U] where F: Callable[T, U]:
    ...

type Comparator = fn(I32, I32) -> Ordering  # code pointer only
```

The v0 `CallableOnce`, `CallableMut`, and `Callable` protocols are deliberately
the effect-safe callback family. A conforming value is synchronous, does not
declare `blocking`, has no `using` requirements, and leaves no caller-unsafe
obligation. Its body may still allocate or contain locally audited unsafe code;
those facts remain implementation metadata or are contained by the callable's
own safe wrapper. This keeps a generic callback such as `map` from silently
introducing a host-thread block or an ambient dependency into its caller.

Async callables use the compiler-supplied `AsyncCallableOnce[Input, Output, E]`
family instead. Its call operation constructs a `Task[Output, E]`; the compiler
recognizes an `async` function or closure as that family rather than as an
ordinary `CallableOnce`. Structured APIs such as `TaskGroup.spawn` use this
bound explicitly. A blocking or capability-bearing callback must be passed to
an API whose concrete signature declares that contract; v0 has no general
effect-polymorphic generic callback bound. Providers needed by a generic
callback must be captured as values with explicit ownership and transfer facts.

Ownership qualifiers in a function type are part of the pointer signature:
`fn(T)` means a shared borrow, while `fn(mut T)` and `fn(owned T)` require the
corresponding call contract. A function or non-capturing closure coerces to a
thin pointer only when parameter ownership, `async`/`blocking` effects,
capabilities, and result types all match; no ownership or effect is erased at
the coercion boundary. Capturing but effect-safe callables remain generic over
the matching `Callable*` protocol. Async callables use `AsyncCallableOnce`,
while blocking or capability-bearing callbacks require a concrete
effect-bearing API; v0 has no generic effect-polymorphic callback bound.

An ABI-qualified pointer is written `extern "C" fn(...)`. It is the only
function-pointer form accepted across an `export "C"` boundary and must use
the same C-layout parameter/result restrictions as the export itself: no
generic parameters, `async`, capabilities, arbitrary borrowed or dynamic
values, Kero `Result`/`Optional`, or captures. Compiler-known `Str`, shared or
mutable `Span`, and raw-pointer descriptors remain permitted C ABI views. The
optional `blocking` marker is part of the Kero pointer contract: an unmarked
pointer is an unsafe no-block promise, while a marked pointer propagates
`blocking` to its callers. Calling through any `extern "C"` pointer requires
an `unsafe:` block because the foreign target may violate no-unwind, aliasing,
or the declared effect contract. Other ABI strings are rejected for function
types in v0; ordinary `fn(...)` remains a Kero calling-convention pointer.

Direct foreign declarations and foreign pointer values have different default
evidence. An unannotated `extern` declaration is opaque and therefore
conservatively `blocking`; it may not be coerced to an unmarked no-block pointer.
Such a coercion requires an audited `@assume_no_block` declaration (or an
equivalent Kero export) and remains an unsafe contract. A declaration marked
`blocking` coerces only to a `blocking` pointer. No conversion erases or invents
the effect marker.

Callable protocols have one logical `Input` type. A one-parameter closure uses
that parameter type directly; a zero-parameter closure uses `()`; and a closure
with multiple parameters uses their tuple `(A, B, ...)`. The compiler supplies
the call adapter, so ordinary source still writes `f(a, b)` rather than manually
constructing a tuple. Kero does not need variadic generic protocol parameters to
model callable arity in v0.

Every synchronous, effect-safe closure implements `CallableOnce`; it additionally
implements `CallableMut` when it does not consume captured state, and `Callable`
when it neither consumes nor mutates captured state. The compiler supplies the
consuming adapters required by these protocol refinements. A direct call uses
the least-consuming available mode: an immutable binding can call a
`Callable`, a `var` may call a `CallableMut`, and consuming a closure uses
`CallableOnce`. Generic APIs state which behavior they need instead of guessing
from a closure's spelling. An `async` closure instead implements the
compiler-supplied `AsyncCallableOnce` family; a closure with a `blocking` marker
or a named capability requirement is rejected by the ordinary `Callable*`
bounds rather than having that obligation erased.

Passing a closure to a generic `F: Callable...` parameter keeps its compiler-
generated environment inline and does not allocate. An API that must store a
reusable effect-safe callback accepts `F: Callable[Input, Output]` and calls
`Closure.new(callback)` to produce the standard-library owning wrapper
`Closure[Input, Output]`. This explicit conversion erases a `Callable` and
allocates its owned environment through the active allocator; there is no
implicit closure-to-`Closure` coercion. One-shot callback APIs remain generic
over `CallableOnce` in v0; an erased one-shot callback wrapper is deferred.
`Closure` implements `Send` or `Sync` only when its captured environment
satisfies the corresponding bound. `Closure.new` rejects async, blocking, and
capability-bearing callables in v0. Heterogeneous stored async handlers and
router registries are deferred until an owning async-erasure contract specifies
task storage, cancellation, provider capture, `Send`, and teardown behavior.

Closure call mode and closure-value duplication are separate properties. An
inferred concrete closure type is affine unless the compiler can derive `Copy`
for its entire stored environment: every stored capture must be `Copy` and
`TrivialDrop`, no capture may be mutable, and duplication may not copy nominal
authority or a resource obligation. A shared-borrow capture retains its
ordinary source anchor in every duplicate. Whether the closure implements
`CallableOnce`, `CallableMut`, or `Callable` does not by itself make the closure
value copyable. The erased, allocation-owning `Closure[Input, Output]` wrapper
is always affine even when the concrete callback passed to `Closure.new` was
copyable.

### Trailing closures

When a function's last parameter is a closure, it can be written outside the parentheses. The `fn` keyword after `)` is the trailing-closure marker.

```text
# Regular closure argument (inside parens)
router.get("/health", fn(req) => Response.new(200, "OK"))

# Trailing closure — reads like control flow
router.get("/health") fn(req) =>
    Response.new(200, "OK")

# Multi-line trailing closure
server.on_connect() fn(conn):
    log(f"New connection from {conn.addr}")
    conn.authenticate()?
    conn.serve()
```

### Deferred: `use` continuations

Gleam-style `use pattern <- call` continuations are deferred to v1+. Trailing closures cover v0 callback needs without adding another control-flow-looking construct.

### Named and optional arguments

Function parameters can have default values. Callers can pass arguments by name
in declaration order. Positional arguments must precede named arguments. The
formatter preserves declaration order so generated edits remain stable.

In v0, parameter and stored-field defaults are const expressions. They may
reference earlier const parameters but may not allocate, suspend, use a
capability, inspect runtime state, or move a caller value. The compiler embeds
the normalized default in the public API fingerprint and supplies it at the
callee boundary, so changing a published default is reported as a behavioral
API change rather than silently changing already-built callers. Runtime or
fallible defaults use an explicit constructor/builder.

```text
fn connect(
    host: Str,
    port: I32 = 8080,
    timeout: I32 = 30,
    retries: I32 = 3,
) -> Connection!NetError:
    ...

# All equivalent:
connect("localhost")
connect("localhost", port: 9090)
connect("localhost", port: 9090, retries: 1)
```

## `defer` and `errdefer`

`defer` schedules an expression to run when the current lexical block exits, in LIFO order, regardless of how the block exits.

`errdefer` schedules cleanup that runs **only on the normal error-return path**
— when the block exits via `?` propagation or an early `return Err(...)`. It
also runs for `None` propagated by `?` or an explicit `return None`; it does
not run on success or on a trap. This is the key tool for "own on success,
clean up on failure" resource handling that plain `defer` cannot express.

```text
fn load(path: Str, arena: mut Region) blocking -> Tree!IoError using fs: FileSystem:
    let raw = arena.alloc(4096)
    errdefer arena.reclaim(raw)        # only runs if we error out below

    let n = fs.read(path, raw)?        # if this errors, errdefer fires
    Ok(parse(raw, n, arena))           # success: errdefer skipped
```

`defer` and `errdefer` are primarily for resource cleanup — closing files, releasing locks, freeing handles, undoing partial work. They execute in the scope of the block, so all bindings they reference must still be alive. They cannot capture `owned` values that have already been moved.

Their action must be synchronous, nonblocking, and return `()`: `await`, `?`,
`blocking` calls, task creation, and a fallible cleanup result are rejected.
Cleanup that itself can fail or block must be performed as ordinary control
flow before leaving the scope, with the enclosing callable declaring
`blocking` when required. Allocation, unsafe operations, and named capability
requirements in a cleanup action remain part of the enclosing effect summary;
`@no_alloc` and unsafe checks do not stop at the implicit boundary.

## Uniform Function Call Syntax (UFCS)

Any free function `f(a, b, c)` can be called as `a.f(b, c)`. The two spellings are interchangeable. This eliminates the method-vs-function distinction at the call site and lets you write fluent chains without baking every helper into the type.

```text
# These are identical
process(data, scratch)
data.process(scratch)

# Fluent chains over free functions
let result = source
    .trim()
    .parse[Config]()
    .validate()
    .render()
```

Lookup is deliberately not priority-based. For `a.f(args)`, the compiler
forms one candidate set from visible free `f(a, args)` functions and methods
available for the static type of `a`. Exactly one candidate must type-check;
zero candidates is an unknown-call error and more than one is an ambiguity
error. The diagnostic lists the competing fully qualified declarations and
shows how to disambiguate. This avoids a hidden “methods win” or “imports win”
rule that would make refactors change meaning.

## Deferred: pipe operator `|>`

The pipe operator is deferred to v1+. UFCS covers the common pipeline case while preserving one primary chaining style in v0:

```text
data
    .parse[Config]()
    .validate()
    .render()
```

## Data types and instantiation

Kero strictly separates data layout (`struct`) from function execution.

- **Definition:** indentation-based using `struct`.
- **Instantiation:** uses **curly braces `{}`** to denote data assembly. Because Kero uses indentation for control flow, braces are exclusively reserved for data — a high-signal visual marker.
- **Visibility:** fields are private by default. Use `pub` for an exported
  stored field.
- **Default values:** fields may have defaults; omitted fields use them at construction.

Every stored type must have a finite statically known layout unless it is an
explicit dynamically sized `dyn` value behind an owner/borrow. Direct recursive
struct or enum fields are rejected. `Box[T]`, `Shared[T]`, `List[T]`, or another
explicit indirection breaks recursion; the compiler never inserts hidden boxing
or allocation. User-defined stored fields cannot use `borrow` or `mut` ownership
qualifiers in v0; stored fields are owning by default (an explicit `owned`
marker is accepted only as redundant documentation). The standard-library
`Str` and `Span[T]` view types are compiler-known exceptions with fixed hidden
borrow relationships; user-defined borrowed-field types remain deferred.

```text
struct Buffer:
    pub data: RawPtr[Byte]
    pub len: Int
    pub cap: Int
    internal_state: I32

# Struct instantiation uses {}
let buf = Buffer {
    data: ptr,
    len: 0,
    cap: 4096,
}

# Static constructor functions use ()
let buf2 = Buffer.with_capacity(4096)
```

### Struct field defaults

```text
struct Config:
    host: Str
    port: I32 = 8080
    timeout: I32 = 30
    retries: I32 = 3

let c1 = Config { host: "localhost", port: 8080, timeout: 30, retries: 3 }
let c2 = Config { host: "localhost" }                 # port=8080, timeout=30, retries=3
let c3 = Config { host: "localhost", port: 9090 }     # timeout=30, retries=3
```

### Struct update syntax

Fields can be copied from an existing value using `..base`. Specified fields override; omitted fields use the base. The base is moved (or copied if `Copy`).

`..base` must be the first entry. The base expression is evaluated once, then
explicit field expressions are evaluated top-to-bottom. A field overridden by
an explicit expression is not first moved out of the base; all remaining fields
move or copy into the result together. This avoids hidden partial moves and
gives construction one source-order evaluation rule.

```text
let base = Config { host: "localhost" }
let prod = Config { ..base, host: "prod.example.com", port: 443 }
# host="prod.example.com", port=443, timeout=30, retries=3 (from base)
```

### `@derive` for boilerplate elimination

Plain value types can auto-derive common protocol conformances at compile time
(zero runtime cost). Derive targets: `Copy`, `PartialEq`, `Eq`, `PartialOrd`,
`Ord`, `Hash`, `Debug`, `Clone`, `Default`.

```text
@derive[PartialEq, Debug]
struct Point:
    x: F64
    y: F64

@derive[Eq, Debug]
enum Color:
    Red
    Green
    Blue
    Custom(r: U8, g: U8, b: U8)
```

`@derive` uses compiler-known structural metadata. It does not expose general
reflection or a user-defined macro system merely because the standard derives
are available. The set of derivable protocols is fixed and compiler-recognized;
user-defined derivation macros and reflection-driven generation are deferred to
later comptime metaprogramming.

`@derive[Eq]` requires every stored field to implement `Eq` and also provides
`PartialEq`. `@derive[Ord]` requires `Ord` fields and provides the corresponding
partial protocols. `@derive[PartialEq]` is available for records containing
floats; `@derive[Hash]` fails when a field does not implement `Hash`.
`@derive[Copy]` requires every field to be `Copy` and the type to have trivial
drop; it fails for a type with a custom destructor.

`Default` is an explicit protocol with `fn default() -> Self`. A struct may
derive it when every field has a default value or implements `Default`; an enum
may derive it only when its declaration has exactly one `@default[Variant]`
attribute naming the default variant. Kero never silently chooses the first
enum variant. The attribute is declaration-level so the marker remains visible
to the parser and to API compatibility tooling.

## Tuples

Tuples are structural product types, written as parenthesized, comma-separated types.

```text
let pair: (I32, Str) = (42, "hello")
let n = pair.0     # 42
let s = pair.1     # "hello"

let one: (I32,) = (42,)  # trailing comma distinguishes a one-tuple from grouping
```

Tuples follow the same move/copy semantics as structs. A tuple is `Copy` if all its element types are `Copy`. The empty tuple `()` is the unit type (alias `Void`).

## Destructuring

Destructuring binds tuple or struct fields to individual names. It works in `let` bindings and function parameters.

### Tuple destructuring

```text
let (a, b) = (1, 2)         # a = 1, b = 2
let (x, _, z) = (1, 2, 3)   # skip middle element with _
```

### Struct destructuring

```text
struct Point:
    x: F64
    y: F64

let Point { x, y } = Point { x: 1.0, y: 2.0 }
let Point { x: my_x, y: my_y } = p
let Point { x, .. } = p     # discard y
```

### Function parameters

```text
fn distance(Point { x, y }: Point) -> F64:
    (x * x + y * y).sqrt()
```

Destructuring is irrefutable — the pattern must match. For refutable patterns, use `match`.
Binding an owned value to the wildcard with `let _ = expression` explicitly
discards it and runs its destructor at that statement boundary; this is the
canonical way to acknowledge an intentionally unused non-`()` result.

### Refutable bindings with `let-else`

`let-else` is the compact form for a refutable binding whose failure path must
leave the current scope. The scrutinee is evaluated once, successful bindings
remain visible after the statement, and the `else` suite must have type
`Never`—for example, it may `return`, `break`, `continue`, propagate with `?`,
or call a diverging function.

```text
let Some(config) = load_optional_config() else:
    return Err(ConfigError.Missing)

let Ok(header) = parse_header(bytes) else:
    return Err(ParseError.InvalidHeader)
use_header(header)
```

Named places are inspected through shared borrows. A destructive form must say
`consume(place)`; a failed destructive match drops the consumed value and the
original binding is not available in the `else` suite. The construct elaborates
to a single `match` with a diverging failure arm; it does not introduce a
second guard or continuation system.

## ADTs and pattern matching

Algebraic Data Types use the `enum` keyword. Exhaustive `match` is the primary way to model domain logic. `match` is an expression.

```text
enum Expr:
    Int(value: I64)
    Add(left: Box[Expr], right: Box[Expr])
    Name(text: Str)

let result = match expr:
    Int(v) => v
    Add(a, b) => eval(a[]) + eval(b[])
    Name(n) => lookup(n)
```

### Pattern ownership and exhaustiveness

Patterns have one ownership rule. Matching a named place (`match value` or
`if let Pattern = value`) borrows that place for the duration of the match and
binds non-`Copy` payloads as shared borrows. Matching an owned temporary—or an
explicit `consume(value)`—moves payloads into the pattern. This makes inspection
the default and makes a destructive match visible.

```text
match message:                  # borrows message; text is borrow Str
    Text(text) => print(text)
    Quit => ()

match consume(message):         # consumes message; text is owned String
    Text(text) => save(text)
    Quit => ()
```

Irrefutable `let` destructuring follows the same rule for its right-hand side.
In v0, one pattern may not mix moved and borrowed non-`Copy` fields from the
same aggregate; split the operation into a borrow or an explicit move first.
Every alternative of an or-pattern must bind the same names with the same types
and ownership modes. Guarded arms do not contribute to exhaustiveness, so a
match using guards still needs an unguarded covering arm.

Guards use a two-phase rule. Pattern testing and guard evaluation borrow the
scrutinee and expose non-`Copy` bindings as shared borrows, even in
`match consume(value)`. A guard may not mutate or consume those bindings. Only
after the guard succeeds does the selected arm receive the owned payloads. This
prevents a failed guard from partially moving a value needed by later arms.

`consume(value)` transfers the whole value into the match operation before
testing. In a refutable `if let`, a failed destructive match drops the consumed
value and the `else` branch cannot use the original binding. Code that needs the
value after a failed test must inspect it with the default borrowed form first.

### Enum methods

Enums define methods with the `fn Enum.method()` syntax, identical to structs.

```text
enum Color:
    Red
    Green
    Blue
    Custom(r: U8, g: U8, b: U8)

fn Color.is_primary(self) -> Bool:
    match self:
        Red | Green | Blue => true
        Custom(_, _, _) => false
```

### Pattern features

```text
# Guards
match n:
    Int(v) if v > 0 => "positive"
    Int(v) if v < 0 => "negative"
    Int(_) => "zero"

# Or-patterns
match token:
    Plus | Minus => "additive"
    Star | Slash => "multiplicative"

# Nested destructuring
match response:
    Response.Ok(Data(items)) =>
        process(items)
    Response.Err(error) =>
        handle_error(error)

# Variable binding with as
match expr:
    Int(value) as whole =>
        inspect_integer(whole, value)
    _ => ()
```

## Numeric literals

An unsuffixed numeric literal takes an expected numeric type when one is
available and the value is representable; this is literal typing, not an
implicit runtime cast. Without an expected type, a plain integer literal
defaults to `Int` and a plain float literal defaults to `F64`. A suffixed literal
has exactly the suffix type and must still be representable.

```text
let x = 42        # type: Int
let y = 3.14      # type: F64
```

Use suffixes to specify a concrete type:

```text
let x = 42I32     # type: I32
let y = 42I64     # type: I64
let z = 3.14F32   # type: F32
```

### Radix prefixes and separators

```text
let hex = 0xFF
let bin = 0b1010
let oct = 0o77
let million = 1_000_000
let bits = 0b1111_0000_1010_0101
```

### Integer overflow

Safe integer arithmetic traps on overflow in every build profile. Build mode
never changes a program's arithmetic result. The optimizer may remove a check
when it proves the operation cannot overflow; wrapping, saturating, and
fallible behavior remain explicit when that proof is unavailable or a different
contract is intended:

- `.wrapping_add(b)` — wrap (two's complement), no check.
- `.checked_add(b)` — returns `Int?`; `None` on overflow.
- `.saturating_add(b)` — clamps to the type's min/max.

The same family exists for `sub`, `mul`, `neg`, `shl`, `shr`. Explicit casts that can lose data use `.cast()` (trap) or `.try_cast()` (`Optional`), unchanged.

Integer division or remainder by zero, and a shift count outside the operand's
bit width, trap in every build profile. No integer operation has a
build-mode-dependent result.

### Floating-point semantics

`F32` and `F64` follow IEEE 754 binary floating-point semantics. Floating-point
division by zero produces the corresponding infinity or `NaN`; it does not use
integer trap rules. `NaN != NaN`, all ordered comparisons with `NaN` are false,
and `-0.0 == 0.0` is true.

Floating-point types implement `PartialEq` and `PartialOrd`, but not `Eq`,
`Ord`, or `Hash`. This prevents `NaN` and signed zero from quietly breaking
hash-map and ordered-map invariants. Use `total_cmp` when an algorithm needs a
deterministic total ordering of float bit patterns; it is an explicit algorithm
choice, not the meaning of ordinary `==` or `<`.

Float-to-integer `.cast()` traps, and `.try_cast()` returns `None`, for `NaN`,
infinity, or an out-of-range value.

Ordinary scalar float expressions preserve source evaluation order and IEEE
NaN, signed-zero, infinity, and gradual-underflow behavior. The optimizer may
not reassociate operations, contract multiply-plus-add, flush subnormals, or
assume finite values merely because optimization is enabled. `mul_add` requests
one fused operation explicitly. Relaxed/reassociated math belongs to an
explicit numerical or future bulk-execution policy whose lowering report names
the changed laws; it is never a build-profile surprise. A backend that cannot
preserve the selected contract rejects the target or requires an explicit
relaxed policy.

## Strings

All strings are UTF-8 encoded. Three distinct concepts:

| Type | Description | Ownership |
|------|-------------|-----------|
| `String` | Owned, growable, heap-allocated | Yes |
| `Str` | Borrowed, validated UTF-8 view | No |
| `Rune` | One Unicode scalar value (not a grapheme cluster) | `Copy` |
| `Span[Byte]` | Borrowed raw byte view (no validity guarantee) | No |
| `List[Byte]` | Owned growable raw byte buffer | Yes |

Separating `Str` (validated text) from `Span[Byte]`/`List[Byte]` (raw bytes)
prevents accidentally handing bytes to a text API. `String` auto-borrows to
`Str` at call sites.

```text
let greeting: Str = "hello"              # string literal is Str
let name = String.new("Alice")           # owned, growable

fn greet(name: Str):                     # clearly text
    print(f"Hello, {name}")

let raw: List[Byte] = read_bytes()       # clearly not text
```

`String` is **not** FFI-safe — convert to `Str` or `Span[Byte]` for C interop.

### Escape sequences

| Sequence | Meaning |
|----------|---------|
| `\n` | newline |
| `\t` | tab |
| `\\` | backslash |
| `\"` | double quote |
| `\0` | null byte |
| `\u{XXXX}` | Unicode codepoint (hex) |

### Multi-line strings

Triple quotes `"""..."""` produce a multi-line string. Leading whitespace relative to the closing `"""` is stripped.

```text
let query = """
    SELECT id, name
    FROM users
    WHERE active = true
    ORDER BY name
    """
```

### Rune and byte literals

Bare single quotes produce a `Rune` value containing exactly one Unicode
scalar. The `b` prefix produces a `Byte` value containing exactly one byte;
there is no separate `Char` type. Keeping the prefixes explicit prevents an
ASCII-looking source literal from silently changing between text and raw-byte
APIs.

```text
let lambda: Rune = 'λ'
let newline: Byte = b'\n'
let a: Byte = b'a'        # 97
```

`r"…"` is a raw `Str` literal. Backslashes have no escape meaning inside it;
the delimiter must be closed by the matching double quote. Raw strings are
text, not bytes, and a raw byte buffer uses `Span[Byte]`, `List[Byte]`, or
`b'…'` literals.

```text
let raw: Str = r"raw\ntext"
```

`Str.runes()` iterates Unicode scalar values without allocating, and
`Str.graphemes()` is the explicit standard-library operation for user-visible
grapheme clusters. Neither is random access. The Unicode data version used by
the standard library is pinned in the toolchain manifest, so segmentation and
normalization do not vary silently between machines.

### Formatted strings and deferred structured templates

The committed interpolation prefix is:

- **`f"..."`** — **formatted** string. Eagerly produces a `String`. Common case.

The proposed **`t"..."`** structured-template form remains evidence-gated. Its
goal is to retain literal segments and typed interpolation values for a consumer
such as SQL, HTML, or structured logging, but it is not part of the v0 grammar
until ownership of interpolated values, heterogeneous storage, allocation,
consumer binding, and escape behavior have one complete contract. A prefix
alone can never make an untyped sink safe.

```text
let name = "Alice"
let age = 30
print(f"{name} is {age} years old")        # eager String

print(f"hex: {value:02X}")                  # format specifiers
```

Byte indexing, not character indexing:

```text
let s: Str = "café"
s[0]    # b'c' (byte 0)
# s.len is 5 (bytes), not 4 (characters)
```

`Str.bytes()` exposes a shared `Span[Byte]`. `Str.slice(byte_range)` returns
`Str?`: it yields `None` for out-of-bounds offsets or offsets that are not UTF-8
scalar boundaries. `slice_unchecked` requires `unsafe` and a caller proof of
bounds and boundaries. `String` mutation APIs preserve UTF-8 validity; raw byte
mutation is available only through an explicit validation/reconstruction
boundary. Thus byte-oriented performance APIs cannot silently create an invalid
safe text value.

## Array literals and fixed-size arrays

An array literal has a known element count, so its default inferred type is a
fixed inline array. Without an expected type, `[1, 2, 3]` has type `[Int; 3]`
and performs no heap allocation. When the expected type is `List[T]`, the same
literal may initialize an owning growable list through the active `alloc`
capability; an explicit `List.from(...)` constructor is available when the
allocation boundary should be obvious in source. When the expected type is
`[T; N]`, a literal with exactly `N` elements initializes that fixed array.
This makes the cost-free representation the default while keeping ordinary
list construction concise in typed APIs.

```text
let numbers = [1, 2, 3]       # type: [Int; 3]
let names: List[Str] = ["a", "b", "c"]
let values = List.from([1, 2, 3])

let magic: [Byte; 4] = [0x7F, 0x45, 0x4C, 0x46]  # contextual fixed array
```

Fixed-size arrays use `[T; N]` syntax. They are stack-allocated (or inline in structs), have a compile-time-known length, and implement `Copy` when `T` is `Copy`.

```text
let buffer: [Byte; 256] = [0; 256]
let header: [Byte; 4] = [0x7F, 0x45, 0x4C, 0x46]   # ELF magic

struct Packet:
    header: [Byte; 4]
    payload: [Byte; 1024]
```

`[T; N]` has a `.len` field (always `N`, compile-time constant) and supports indexing. It does not support push/pop (fixed size).

The repeat form `[value; N]` evaluates `value` once. It is valid only when
`value` is `Copy` (or `N` is zero or one); affine initialization with repeated
construction uses an explicit `from_fn` helper so each element's ownership is
visible.

## Type aliases

```text
type i32 = I32                       # lowercase alias
type UserId = U64                    # alias; not a distinct type
type Callback = fn(I32) -> ()        # shorten complex types
type Handler = fn(Request) async -> Response
```

## Range operators

Two range operators. `..` is exclusive (the common case), `..=` is inclusive.

| Operator | Meaning | Example |
|----------|---------|---------|
| `..` | exclusive (`start <= x < end`) | `0..len` |
| `..=` | inclusive (`start <= x <= end`) | `0..=9` |

```text
for i in 0..len:
    print(items[i])

match n:
    0..=9 => "single digit"
    10..=99 => "double digit"
    _ => "large"

for i in (0..len).step(2):
    print(items[i])
```

Why exclusive `..` as default? Python, Mojo, and Rust all use exclusive ranges. The common loop case is `0..len`.

## Iteration

`for pattern in iterable:` evaluates `iterable` once. A named collection is
iterated through its shared `iter()` view by default; payloads are therefore
borrowed for the iteration. `for pattern in consume(collection):` visibly uses
the owned `into_iter()` path and may move elements. Ranges, `Span`, fixed
arrays, and `List` provide both appropriate paths.

Each iteration creates fresh pattern bindings. A closure or child task that
captures an iteration binding captures that iteration's place, never one loop
slot whose value changes on the next iteration. The binding and any borrow it
contains remain subject to the ordinary closure and task escape rules.

Compiler-known standard-library cursors provide borrowed iteration for `Span`,
fixed arrays, and collections, while `for pattern in consume(collection)` uses
an owned cursor. This distinction is part of the built-in elaboration rather
than a hidden collection copy.

User-defined iteration is narrower in v0. A user-defined owned source may
provide an `into_iter()` cursor implementing the standard `Iterator` value
protocol with an associated `Item` and a mutable `next() -> Item?`. That item
is always a value-level result; it cannot be a cursor-tied borrow. The shared
`iter()` side of the protocol is reserved for compiler-known standard-library
views in v0, so a user type cannot introduce a borrowing `Iterable` whose
associated item has a relationship the v0 type rules cannot express. General
user-defined borrowing iterators are deferred with the broader borrow-return
relation. There is no implicit collection copy, materialization, or async
iteration in v0. Callback-style combinators remain the current safe zero-copy
escape hatch, but this is an active design boundary rather than a final answer:
multi-source fluent pipelines such as a borrowed `zip(...).map(...).collect()`
must be compared against compiler-known cursors and a general hidden-
provenance view relation before a permanent iterator model is selected.

## Region blocks

`region` creates a bump-allocated memory arena bound to a lexical block and
sets it as the active `alloc` capability. Values allocated within default to
the region.

```text
region scratch:
    let ast = parse(source)        # allocates into scratch
    let ir = lower(ast)            # allocates into scratch
    optimize(ir)
# live values drop, then scratch storage is released in bulk
```

Region-allocated values cannot escape the block. Returning a reference to a region-allocated value is a compile error. See [memory.md](memory.md).

## Non-suspending blocks

`nosuspend:` is a lexical assertion that the suite cannot suspend. The checker
rejects `await`, `async let`, `async with`, and any call whose public effect may
suspend. It is useful for lock callbacks, low-level cleanup, and code that must
remain on a synchronous executor path. `nosuspend` does not imply the absence
of host-thread blocking; a separate `blocking` effect records that cost.

```text
nosuspend:
    mutex.with_lock(fn(mut state):
        state.update()
    )
```

## Loop control flow

### `nobreak`

An optional `nobreak` clause on `for` and `while` runs only if the loop completed without `break`:

```text
for item in items:
    if item.is_target:
        break
nobreak:
    print("Target not found")
```

This replaces Python's confusing `for/else`.

### Labeled break and continue

Labels use `@name` before the loop.

```text
@outer for i in 0..10:
    @inner for j in 0..10:
        if i + j > 15:
            break @outer
        if j == 5:
            continue @inner

@retry while attempts < 3:
    let result = try_connect()
    if result.is_ok():
        break @retry
    attempts += 1
```

Note: `@` is used both for loop labels (before a loop) and for attributes (on declarations). The position disambiguates: a label immediately precedes `for`/`while`; an attribute precedes/attaches to a declaration. The grammar is unambiguous.

## Generics

Generics use `[]` (compile-time parameters), distinct from `()` runtime arguments. This matches Mojo's convention and avoids `<>` parsing ambiguity in editors and LLMs.

```text
# Type parameters
fn map[T, U, F](items: Span[T], f: F) -> List[U] where F: Callable[T, U]:
    ...

# Trait bounds (inline)
fn sort[T: Ord](items: mut Span[T]):
    ...

# Complex bounds (where clause)
fn zip_merge[T, U, V](a: List[T], b: List[U], f: fn(T, U) -> V) -> List[V] where T: Copy, U: Copy:
    ...

# Value parameters (compile-time)
fn process[const N: Int](buffer: [Byte; N]):
    ...
```

Static generic and protocol calls are monomorphized (or equivalent inlined
specializations) and introduce no hidden allocation, boxing, runtime type
dictionary, or vtable lookup. Identical generated bodies may be deduplicated
as an optimization. Runtime dispatch is present only where the source writes
an explicit `dyn` value.

### Associated types

Protocols can declare associated types. This covers the common container-abstraction case without higher-kinded types.

```text
protocol Container:
    type Element
    fn len(self) -> Int
    fn get(self, index: Int) -> borrow Element?
```

### Higher-kinded types

Higher-kinded types (`Functor`, `Monad`) are deferred to v1+. Associated types and built-in `map`/`flat_map` cover the common cases.

### Methods on generic types

```text
struct List[T]:
    data: RawPtr[T]
    len: Int
    cap: Int

fn List[T].new() -> List[T]:
    ...

fn List[T].push(self: mut, value: owned T):
    ...

fn List[T].get(self, index: Int) -> borrow T?:
    ...
```

### Copy, Clone, Drop

`Copy` and `Drop` are built-in protocols. Built-in scalar values such as `Int`,
`F32`, `Bool`, and raw pointers are `Copy`; duplication is automatic with no
`.copy()` call. Tuples and fixed arrays are structurally `Copy` when their
elements are. User-defined structs and enums are affine by default even when
their representation is flat; they opt in with checked `@derive[Copy]`. This
prevents a small authority token or foreign handle wrapper from becoming
copyable accidentally. Every value participates in deterministic
drop elaboration, but only resource-owning types implement a custom `Drop`;
other types are compiler-known `TrivialDrop`. A `Copy` type must be
`TrivialDrop`, so duplicating a value can never duplicate a destructor
obligation. For explicit deep copy of non-`Copy` types, use `Clone`.

```text
protocol Copy                         # implicit duplication for flat data
protocol Clone:                       # explicit deep copy for any type
    fn clone(self) -> Self
protocol Drop:                        # custom destructor for resource-owning types
    fn drop(self: mut)
```

User-defined `Drop` and `Copy` are mutually exclusive. Fields are destroyed in
reverse initialization order after the containing type's `drop` method runs;
the method may inspect or mutate still-live fields but may not move them out.
`Clone` does not imply `Copy` or `TrivialDrop`.

`Result[T, E]` and `Optional[T]` follow the same conditional-copy rule as
structural aggregates: they are `Copy` only when every payload and error
component is `Copy` and `TrivialDrop`; otherwise they are affine. Their
must-use obligation is independent of copyability, so even a `Copy` optional or
result must be explicitly acknowledged when intentionally discarded.

Protocols that require copyable or destructible types must declare it:

```text
fn process[T: Copy](items: List[T]):
    let first = items[0]   # copied, not moved
    ...
```

## Ownership conventions

- `let` / `var` describe the local binding.
- Parameters are **borrowed by default**. `mut` grants exclusive in-place mutation; `owned` transfers ownership.
- At the **call site**, no marker is needed for a borrowed or `mut` parameter;
  the compiler checks that a `mut` argument is a mutable place. Passing a named
  non-`Copy` place to an `owned` parameter or owned receiver requires
  `consume(place)`. Fresh temporaries move directly.
- Method receivers may use shorthand because the receiver type is named by `fn Type.method`: `self` (borrowed), `self: mut`, or `self: owned`.
- `consume(x)` forces a move and ends `x`'s lifetime explicitly. It is valid
  only for an affine place; using it on a `Copy` place is a redundant-use error.
- An owned use of a `Copy` value copies and leaves the source usable. `?` and
  ordinary owned arguments follow this rule; only affine values are consumed.
- Lifetimes are not user-visible in v0: the compiler infers them or emits an
  error. There is no `'a` syntax in the initial language; a later explicit
  lifetime feature requires an evidence-gated design revision.

```text
fn Buffer.push(self: mut, b: Byte) -> ():
    if self.len == self.cap:
        self.grow()
    self.data[self.len] = b
    self.len += 1

var buf = Buffer.with_capacity(10)
buf.push(5)                  # no call-site annotation needed

fn consume_value(v: owned Buffer):     # takes ownership
    ...

consume_value(consume(buf))            # buf moved here

# Receiver shorthand: the receiver type is known from `Type.method`.
fn Buffer.clear(self: mut):
    ...
```

See [memory.md](memory.md) for the full borrow/region rules.

## Type inference

Kero uses Rust-style inference: **explicit at boundaries, inferred locally**.

### Explicit (required)

- Function signatures — all parameters and return types
- Struct fields — all field types
- Protocol requirements — all method signatures
- Constants — type annotation required
- FFI functions — all types explicit

### Inferred (optional)

- Local variables — `let x = expr`
- Closure parameters — inferred from context
- Generic type parameters — inferred from arguments

## Type modifiers

`borrow`, `mut`, and `owned` are ownership modifiers in parameter and return
types. A postfix `?` applies to the whole modified type, so `borrow T?` means
`(borrow T)?`: an optional borrowed `T`. Parentheses may be used when they make
an API easier to scan.

```text
fn first(items: Span[T]) -> (borrow T)?:
    items.get(0)
```

## Type casting

- `as` — one of the closed, compile-time safe widenings below.
- `.cast()` — potentially-lossy; traps if the value does not fit.
- `.try_cast()` — fallible; returns `Optional[T]`.
- No implicit casts. `I32 + I64` is a compile error.

The v0 safe-cast relation is deliberately small and target-independent:

| Source family | Safe `as` targets |
|---|---|
| `I8`, `I16`, `I32`, `I64`, `I128` | a strictly wider signed integer in the same family |
| `U8`, `U16`, `U32`, `U64`, `U128` | a strictly wider unsigned integer in the same family |
| `F32` | `F64` |
| any type | itself (an explicit no-op cast) |

`Int` and `UInt` are target-width types and have no portable cross-type safe
casts; use `.cast()` or `.try_cast()` when converting them. Signed/unsigned
integer changes, integer/float changes, narrowing conversions, and all
user-defined or protocol conversions are not `as` casts in v0. They require a
named conversion or the checked `.cast()`/`.try_cast()` operations. A cast
target consumes its complete type, including ownership and optional/result
suffixes, so `(value as T)?` is the propagation form while `value as T?` casts
to an optional target.

```text
let x: I32 = 42
let y: I64 = x as I64          # safe widening

let big: I64 = 999_999_999_999
let small: I32 = big.cast()    # TRAP: overflows I32
match big.try_cast():
    Some(n: I32) => f"fits: {n}"
    None => "too large for I32"
```

## Foreign declarations

Foreign interfaces are explicit. `extern "C"` and `extern "mojo"` declarations
are unsafe boundaries; a safe Kero wrapper owns validation, error translation,
allocation, and thread-safety contracts.

```text
extern "C" fn read(fd: I32, buffer: mut Span[Byte]) -> I64

@assume_no_alloc
extern "mojo" fn fast_dot(a: Span[F32], b: Span[F32]) -> F32
```

Calling an extern declaration requires `unsafe:` unless a checked Kero wrapper
has restored the contract. Only ABI-stable types may appear in `extern "C"`
signatures. `String`, `List`, regions, captured closures, protocols, and
`Shared`/`Weak`, tasks, and platform-width integers are not C ABI types. See
[Backend](../backend.md#c-abi-boundary).

A shared `Span[T]` import is read-only and non-capturing; a `mut Span[T]`
import may mutate elements but remains non-capturing. Those declarations are
unsafe promises about the foreign implementation. Retaining or ownership-taking
C APIs use raw pointers and an explicit wrapper protocol instead of pretending
to accept an ordinary borrowed view.

Kero exports a C entry point explicitly:

```text
export "C" fn kero_version() -> I32:
    1
```

An export is synchronous, non-generic, capability-free, and restricted to the
same C-ABI types as an import. It may not return `Result`, a general `Optional`,
a borrow, or a dynamic protocol value; nullable `RawPtr[T]?` retains its defined
C pointer representation. Other recoverable failures use an explicit status
code and out-pointer or a C-layout result structure. No Kero trap or unwinding operation may cross a C
export boundary: if one reaches the boundary, the process aborts. `extern "C"
fn(...)` is the only callback type accepted by C exports and cannot capture
Kero state. Because an export has no `blocking` marker, its body is checked as
nonblocking; a host-thread-blocking call is rejected unless it crosses an
audited `@assume_no_block` foreign boundary. This keeps C callbacks from hiding
an executor-host cost in an otherwise synchronous ABI.

## Optional chaining, null coalescing, and `if let`

`T?` is sugar for `Optional[T]`. `?.` safely accesses a field/method on an
optional and maps exactly one layer; it never flattens nested optionals. `??`
provides a default and is right-associative. Both forms are one short-circuiting
match: the receiver/left side is evaluated once and the right side is evaluated
only for `None`.

Named affine operands are borrowed by default for `?.` and cannot move a
payload invisibly. Moving a payload out of a named optional uses
`consume(optional) ?? fallback` or `match consume(optional)`; a fresh call
result may be propagated without a redundant marker.

```text
fn find(...) -> I32?:
let name: Str? = get_name()
let len = name?.len ?? 0
```

`if let` binds a refutable pattern and enters the block only if it matches, with flow-narrowing in scope. It covers the "unwrap and continue, or do something else" case that `?` (which propagates) does not.

```text
if let Some(x) = opt:
    process(x)                # x bound, narrowed

if let Ok(cfg) = parse(data):
    run(cfg)
else:
    fallback()
```

## The `is` operator

At runtime, `is` tests whether an enum value has a named variant, returns
`Bool`, and enables flow-sensitive variant narrowing in the matching branch. It
does not bind variables—use `match` or `if let` for binding. General runtime
type tests and downcasts from `dyn` are absent in v0 because they require a
separate type-identity and failure contract. `comptime if T is Protocol` is a
compile-time conformance query, not runtime RTTI.

```text
fn handle(value: Expr):
    if value is Expr.Int:
        # value narrowed to Expr.Int here
        print(f"Integer: {value.value}")
    else:
        process(value)
```

## Operator precedence

Tightest to loosest. Within a row, equal precedence is left-associative unless
noted. Comparisons and ranges are deliberately non-associative: at most one
operator may appear without parentheses.

| Precedence | Operator | Associativity |
|-----------|----------|--------------|
| 1 (tightest) | `.` `[]` `()` `?.` | left |
| 2 | `-` (unary) `!` (logical NOT) `await` | right |
| 3 | `as` cast; `?` propagation | cast left; postfix on completed operand |
| 4 | `*` `/` `%` | left |
| 5 | `+` `-` | left |
| 6 | `..` `..=` | — |
| 7 | `==` `!=` `<` `>` `<=` `>=` `is` | non-associative |
| 8 | `&&` | left |
| 9 | `\|\|` | left |
| 10 | `??` | right |

`&&` and `||` short-circuit and are not overloadable; they always operate on `Bool`.
Assignment is statement-only and therefore has no expression precedence. A
compound assignment evaluates its destination place once, evaluates the right
side once, applies the corresponding operator, and writes the result back; it
does not require a separate `AddAssign`-style protocol in v0.
`consume(place)` is a primary expression rather than a general unary operator,
so member and call suffixes may follow it. `await` uses a restricted operand
production and then accepts the outer `?` propagation suffix; this special
postfix step is why `await task?` means `(await task)?`, while a `?` inside
parentheses propagates before the await.

## Operator overloading

Operators are syntactic sugar for protocol methods. No new operators can be defined — only existing ones overloaded.

| Operator | Protocol | Method |
|----------|----------|--------|
| `+` | `Add` | `fn add(self, other: Self) -> Self` |
| `-` | `Sub` | `fn sub(self, other: Self) -> Self` |
| `*` | `Mul` | `fn mul(self, other: Self) -> Self` |
| `/` | `Div` | `fn div(self, other: Self) -> Self` |
| `%` | `Rem` | `fn rem(self, other: Self) -> Self` |
| `-` (unary) | `Neg` | `fn neg(self) -> Self` |
| `!` | `Not` | `fn not(self) -> Self` |
| `==` | `PartialEq` | `fn eq(self, other: Self) -> Bool` |
| `<`, `>`, `<=`, `>=` | `PartialOrd` | `fn partial_cmp(self, other: Self) -> Ordering?` |
| `[]` | `Index` | `fn index(self, at: I) -> borrow T` |
| `[]=` | `IndexMut` | `fn index_set(self: mut, at: I, value: owned T)` |

Not overloadable: `&&`, `||`, `.`, assignment operators, `?`, `??`, `?.`, `as`.

For `PartialOrd`, a missing comparison (`None`, as with `NaN`) makes each
ordered operator false. Generic code that requires a total ordering must bound
its type by `Ord` and call `cmp` or use an ordered collection.

Arithmetic protocols are borrowed by default in v0. That keeps ordinary
expressions readable, but it is not the guaranteed ownership/performance path
for large affine values: a borrowed `Add` implementation cannot reuse a named
operand's unique storage. Libraries may provide explicit consuming and
in-place methods for those cases; their names and generic composition remain a
library/API review question across big integers, matrices, strings, and owned
buffers. Callers show a transfer with `consume` or use the `mut` receiver.
Kero does not add ownership-overloaded operator dispatch.

## Protocols and extensions

Abstraction uses `protocol`. Types conform using the `extend` keyword: `extend Type: Protocol` reads as "extend Type, conforming to Protocol"; `extend Type:` (no protocol) adds methods. A protocol declared `unsafe protocol P` requires `unsafe extend Type: P` for a user-written or otherwise non-derivable conformance; compiler-derived structural conformances remain safe and implicit. The modifier is an implementation promise, not a way to disable ordinary ownership or type checking.

In protocol methods, `self` follows the same rules as function parameters: borrowed by default, `mut` for mutation, `owned` for consumption.

```text
protocol Hash:
    fn hash(self, state: mut Hasher)

protocol PartialEq:
    fn eq(self, other: Self) -> Bool

protocol Eq: PartialEq                 # equality is reflexive

protocol PartialOrd: PartialEq:
    fn partial_cmp(self, other: Self) -> Ordering?

protocol Ord: Eq, PartialOrd:
    fn cmp(self, other: Self) -> Ordering

# HashMapKey requires both a stable equivalence relation and Hash.
protocol HashMapKey: Hash, Eq

unsafe protocol Send
unsafe protocol Sync

extend Expr: Hash:
    fn hash(self, state: mut Hasher):
        match self:
            Int(v) =>
                state.write_u8(0)
                v.hash(state)
            Add(a, b) =>
                state.write_u8(1)
                a.hash(state)
                b.hash(state)
            Name(n) =>
                state.write_u8(2)
                n.hash(state)

# Adding methods without conforming to a protocol
extend Buffer:
    fn is_empty(self) -> Bool:
        self.len == 0
```

Non-derivable unsafe protocol conformances are explicit at the declaration
site:

```text
unsafe extend RawHandle: Send
```

The compiler still checks layout, ownership, and method signatures. Only the
cross-thread or other protocol invariant that cannot be derived structurally
is delegated to the author, and tooling reports that promise in the API
fingerprint.

### Conditional conformance

```text
# List[T] is only Eq when T is Eq
extend List[T]: Eq where T: Eq:
    fn eq(self, other: Self) -> Bool:
        if self.len != other.len:
            return false
        for i in 0..self.len:
            if self[i] != other[i]:
                return false
        true
```

Protocols declared without explicit `Copy` or `Drop` bounds do not assume those capabilities.

### Coherence

A conformance is valid only when the current package defines the protocol or
the nominal type being extended. Two conformances may not overlap after generic
substitution. Kero has no import-order-dependent extension resolution and no
downstream override of a foreign protocol on a foreign type.

This orphan-and-overlap rule makes method lookup, incremental compilation, and
published APIs deterministic. A one-field nominal `struct` is the v0 wrapper
for adapting a foreign type to a local protocol; `type` aliases do not create a
new nominal type or bypass coherence. A dedicated transparent `newtype` ABI
promise is not part of v0.

### Hashing and collection order

`Hash` writes a value's structural representation into a caller-provided
`Hasher`; it does not return a globally reusable `U64`. Equal `Eq` values must
write the same sequence. `Map[K, V]` and `Set[T]` require `HashMapKey` and use
a per-instance keyed hasher chosen by the runtime, so their iteration order is
unspecified and must never be serialized or used for reproducible output.

`OrderedMap[K, V]` and `OrderedSet[T]` require `Ord` and provide deterministic
key order. Programs that need stable output choose an ordered collection or
sort explicitly; programs that need hash-table throughput accept the
unspecified order and keyed collision resistance. A stable persistent hash is a
separate serialization-library contract, never an accidental by-product of
`Hash`.

### Dynamic protocol values

Protocols are statically dispatched through generic bounds by default. Runtime
polymorphism is available only through an explicit `dyn` type, which makes the
vtable dispatch and erased concrete layout visible in source.

```text
protocol Logger:
    fn write(self, message: Str)

fn emit(logger: borrow dyn Logger, message: Str):
    logger.write(message)             # virtual call

let logger: Box[dyn Logger] = Box[dyn Logger].new(FileLogger.open("app.log")?)
emit(logger[], "started")
```

`dyn Logger` is dynamically sized and may appear only behind `borrow`, `Box`,
or `Shared`; `Box[dyn Logger]` makes both allocation and dynamic dispatch
visible. A `dyn` protocol must have all protocol parameters specified, no
associated types in v0, no static or generic methods, no `async` methods, and
no method that takes or returns concrete `Self`. The compiler diagnoses the
first non-dynamic-compatible member at the protocol declaration and suggests a
generic bound or a separate object-safe protocol. Dynamic protocol values are
not C ABI types and never acquire a stable vtable ABI by accident.

Dynamic protocol values are non-null. `borrow dyn Logger`, `Box[dyn Logger]`,
and `Shared[dyn Logger]` always contain a concrete value; absence is written as
an explicit optional such as `(borrow dyn Logger)?`. Kero has no interface state
whose erased type is present while its concrete pointer is silently null.

## Compile-time constructs

`comptime` is a modifier for constructs that execute at compile time. It
applies to `if`, `for`, and `assert`. Its evaluator is deterministic and
resource-bounded: it
has deterministic inputs, no arbitrary build-time IO, and reports a source
location when a resource limit is exceeded. Fixed `@derive` does not require
user-visible reflection.

```text
comptime if T is Numeric:
    # only included when T is Numeric

comptime for i in 0..4:
    process_lane(i)

comptime assert size_of[Header] == 16
```

Comptime-reachable code may inspect const values and ranges, query protocol
conformance, and use `size_of`/`align_of`; `size_of[T]` is the allocation stride
of `T`, including tail padding required for an array of adjacent `T` values,
while `align_of[T]` is its required alignment. These are target- and layout-
aware facts, not host-language `sizeof` guesses. Comptime cannot enumerate
fields or methods or generate declarations in v0. It may not use `async`,
`using` capabilities, foreign calls, unsafe operations, mutable statics, or
host environment state. A future target-query surface may expose only the
declared build target. Integer widths, layout, and floating-point evaluation use
that declared target's Kero semantics rather than the compiler host's native
types or math library. Its allocations are compiler temporaries, never runtime
allocation. The build manifest fixes step, memory, recursion, and
generated-code-size limits; exceeding one is a deterministic compilation error
with the expansion path. This keeps specialization inspectable and reproducible
instead of turning it into an untracked build-script language.

Compile-time inspection obeys ordinary visibility and package boundaries.
Generic code cannot reflect over another package's private fields or make
hidden layout part of its semantic input. Fixed derives are generated in the
defining module, where private representation is already in scope; downstream
code sees only the resulting public conformances and methods.

`@` attributes are a fixed, compiler-recognized set (`@derive`, `@c_layout`,
`@align[N]`, `@inline`, `@no_alloc`, `@assume_no_alloc`, `@assume_no_block`,
`@must_use`, `@non_exhaustive`, `@default`). `@inline` is an optimization request on a
callable and is therefore a backend/toolchain hint rather than a Kero semantic
guarantee; it never changes observable semantics, ABI, or the validity of a
program, and the backend may ignore it. The attribute may move out of the
portable language set after the provider controls are settled. `@must_use`
applies only to a
`struct` or `enum`; applying it to a type alias is rejected because an alias
cannot change the identity of its target. Aliases inherit the target's
obligation. The attribute makes bare expression-statement discard of that type
a compile error; `let _ = expression` remains the explicit general escape
hatch. A function's
result is must-use only when its static result type is marked (including the
built-in `Result`, `Optional`, and `Task` types). This type-level rule survives
calls through generic and function-pointer values; `@must_use` on a callable,
parameter, field, or expression is rejected. Nested payloads do not mark an
unmarked outer type. User-defined attribute macros are deferred to later
comptime metaprogramming.

`@assume_no_block` is restricted to foreign declarations and is an unsafe
promise that the boundary does not host-thread-block. Checked Kero functions
must use the `blocking` header effect instead of this attribute.

`@align[N]` applies to a stored type or static, where `N` is a positive
power-of-two const value at least as large as the natural alignment. It changes
layout and therefore participates in public ABI fingerprints. Kero has no
source-level `@register_passable`: register versus memory passing is a target
ABI/lowering decision and cannot change value or ownership semantics.

`@c_layout` fixes C field order, alignment, and padding for ABI-safe fields. It
does not imply packed layout. Packed structs are absent from safe v0 because an
ordinary field borrow could be misaligned; foreign packed data is decoded from
bytes or accessed through explicit unsafe unaligned operations.

## Assertions

`assert` evaluates a `Bool` expression and traps if false in every build
profile. It is a semantic invariant, not a debug-only hint. `debug_assert`
checks only in debug profiles and is elided in release; its condition must have
no observable effects (no mutation, ownership transfer, I/O, suspension,
unsafe operation, or capability use), so removing it cannot change a correct
program's behavior. An assertion message is evaluated only after its condition
has failed, so a formatted diagnostic does not allocate on a successful path.
Inside `@no_alloc`, an assertion message must itself be allocation-free, such as
a static `Str`; a formatted `String` message is rejected even though it would
run only on the trapping path.

```text
assert a.len == b.len
assert index < self.len, f"index {index} out of bounds"
debug_assert offset <= buffer.len
```

## Doc comments

`#` is a line comment. `##` is a **doc comment** — included in generated documentation and queryable via `kero doc`. Doc comments support fenced runnable examples (see [tooling.md](../ecosystem/tooling.md)).

```text
## Returns the element at `index`, or `None` if out of bounds.
##
## Example
## ```kero test
## let x = list.get(0)
## assert x == Some(first)
## ```
fn get(self, index: Int) -> borrow T?:
    ...
```

## Error handling

Kero uses typed errors via `Result[T, E]`. `T!E` is the preferred surface sugar for `Result[T, E]`; the canonical generic form remains valid where it is clearer. The `?` operator unwraps success or early-returns the error; it also propagates `None` from `Optional` (early-returns `None`).

```text
fn parse_config(path: Str) blocking -> Config!IoError using fs: FileSystem:
    let data = fs.read(path)?
    let config = json.parse(data)?
    Ok(config)
```

See [errors-and-effects.md](errors-and-effects.md) for the full model, capability passing, and trap vs. propagation semantics.

## Testing

The `test` keyword embeds tests directly in source. A test header follows the
same control-flow order as a function after its name:

`test "name" [async] [blocking] [-> ()!E] [using caps] :`

A bare test returns `()` and therefore cannot use `?`. A fallible test declares
its error type and returns `Ok(())` on success. An async test is awaited by the
runner. Capability requirements remain explicit and are supplied by the test
harness or a lexical `with` inside the body. Tests do not receive an inferred
error union or hidden dynamic-error conversion.

```text
test "buffer resizing":
    var buf = Buffer.with_capacity(1)
    buf.push(10)
    buf.push(20)
    assert buf.len == 2

test "loads config" -> ()!ConfigError using fs: FileSystem:
    let config = load_config("testdata/app.toml")?
    assert config.port == 8080
    Ok(())
```

## Formatting and indentation

Canonical style is spaces.

1. The parser may accept tabs and spaces under strict rules.
2. The formatter rewrites to spaces by default.
3. Mixed indentation is an error or auto-fix.
4. Checked-in code follows canonical formatting.
