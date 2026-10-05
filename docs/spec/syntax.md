# Syntax

This document is normative for the single-threaded **general-program-v0**
source profile. The parser may temporarily recognize deferred forms listed in
`docs/grammar.md`, but those forms are not valid source and carry no portable
semantics. Concurrency, dynamic dispatch, public FFI, user-selected allocation
regions, source capability injection, and hardware syntax remain later design
domains.

## Syntax goals

- brace-delimited blocks as the single canonical block style, with a bare `{}` block as the anonymous scope
- minimal punctuation beyond scope braces
- keywords over sigils
- lightweight readability with systems-grade explicit scope
- strict avoidance of C++/Rust visual noise (no `::`, no `<>`)
- static, compiled semantics
- **fully expression-oriented** control flow and function bodies
- `Path {` assembles data; a bare `{` opens a code block

## Block syntax decision

Kero uses **braces** for blocks. Braces carry meaning; indentation is formatter-owned style and never carries meaning. `end` is not used.

```text
fn classify(code: I32) -> Str {
    if code == 200 {
        "OK"
    } else {
        "Error"
    }
}
```

A bare `{}` block with no header is the anonymous scope: it introduces a lexical lifetime for borrows, shadowing, `Drop`, and `defer` without implying control flow. In expression position, `Path {` assembles data while a bare `{` opens a code block; headers place their block directly after the header with no `:`. A dangling `else` binds to the nearest unmatched `if`.

This choice has no backend or binary-performance implication: the parser produces the same AST any other block spelling would. Frontend work concentrates in delimiter matching, brace recovery, and formatter/LSP support. The grammar and later compiler phases remain ordinary.

The formatter is authoritative: four spaces per level, same-line openers (`) {`, `} else {`), no options. Checked-in code is always formatter-clean, so columns and braces never disagree for long — but only braces change what the program means.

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
- `()` — unit type (the empty tuple). Functions with no return value return `()`. `-> ()` may be omitted.
- `Never` — the bottom type, for computations that do not return (see [The `Never` type](#the-never-type)).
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
enum Expr {
    Int(value: I64)
    Add(left: Box[Expr], right: Box[Expr])
    Name(text: Str)
}

# Inside match, use unqualified names
match expr {
    Int(_) => "integer"
    Add(_, _) => "addition"
    Name(_) => "name"
}

# Outside match, use qualified names
let x = Expr.Int(42)
let is_int = match expr {
    Expr.Int(_) => true
    _ => false
}
```

## Expression orientation

Kero is **fully expression-oriented**. Every construct evaluates to a value:

- `if` / `else`, `match`, and blocks are expressions.
- **A function body is an expression. Its final expression is the return value.** No trailing `return` is required or expected.
- `return` exists only as an **early-exit** control-flow operator. It is not the normal way a function yields its result.

Why fully expression-oriented? Kero has no semicolon-as-statement-marker footgun (unlike Rust's `x` vs `x;`). Indentation never defines blocks; braces do. Forcing `return` on every function while `if`/`match` already evaluate to values was an asymmetry with no benefit. Unifying blocks, functions, closures, and match arms under one rule — *a block evaluates to its last expression* — removes the "is this an expression or a statement?" question entirely.

```text
# Body is an expression; trailing value is the result; `return` = early exit only
fn dot(a: List[F32], b: List[F32]) -> F32 {
    assert a.len == b.len
    var sum = 0.0
    for i in 0..a.len {
        sum += a[i] * b[i]
    }
    sum                       # trailing value = return
}

fn classify(code: I32) -> Str {
    if code == 200 {
        "OK"
    } else {
        "Error"
    }
}

fn find(items: List[I32], target: I32) -> I32? {
    for i in 0..items.len {
        if items[i] == target {
            return Some(items[i])   # early exit still allowed
        }
    }
    None                             # trailing value
}

# Unit-returning functions: the trailing expression is a side-effecting call (no value)
fn log(logger: Logger, msg: Str) {
    logger.write(msg)
}
```

The same rule governs blocks, closures, and match arms. A statement whose
value is unused (for example, a function call returning `()`) is fine. Bare
discard of `Result[T, E]`, `Optional[T]`, or a type marked with the fixed
`@must_use` attribute is a compile error; these values carry control or
authority information that must not disappear silently. Other unused non-`() `
values remain warning-level. `let _ = expression` is the explicit general
discard form and acknowledges the intentional drop. `consume` of a must-use
value is still value-producing and must be bound or wrapped in `let _ =`.

An empty block `{}` has type `()`. Bindings, assignment statements, `defer`, and loops that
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
once before testing, and assignment evaluates the destination place before the right-hand value. Const
defaults require no runtime evaluation. Backends may reorder only when the
allocation, failure, unsafe, and alias analyses prove the change unobservable
under these semantics.

## The `Never` type

`Never` is the bottom type. Expressions that do not return
normally have type `Never`: `return`, `break`, `continue`, `abort()`, and
infinite loops. Later provider profiles may add explicitly non-returning adapter
calls without changing this rule.

`Never` coerces to any type, so diverging branches never break expression typing:

```text
fn parse_or_die(s: Str) -> I32 {
    match s.parse[I32]() {
        Ok(n) => n
        Err(_) => abort("not a number")   # Never coerces to I32
    }
}

let x: I32 = if cond {
    compute()
} else {
    exit(1)                                # Never coerces to I32
}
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
let status: Str = if code == 200 {
    "OK"
} else {
    "Error"
}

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
```

A `static` initializer must be a const expression and its value must have
compiler-proven trivial drop; static destructors never run. There is no
`static mut`. Fallible or runtime initialization belongs in `main` or an
explicit standard-library one-time cell, never in hidden module initialization.
Shared mutable globals, atomics, and synchronization belong to the later
concurrency profile.

## Layout rule (multi-line expressions)

Kero is brace-delimited. At delimiter depth zero, a newline normally ends the
current logical statement. A statement continues only when one of these
syntactic conditions holds:

- `(`, `[`, or `{` remains open;
- the previous line ends in an operator, comma, or another token that requires
a following operand; or
- the next line begins with the postfix continuation token `.` or `?.`, as in
a fluent chain.

Mere indentation never joins two otherwise complete expressions and never
changes grouping. A leading-dot
continuation must be adjacent to its base expression. Binary operators are written at the end of the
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

Trailing closures and match arms use the same rule: the opening `{` is the
block boundary, while ordinary commas and operators may still
continue an expression inside delimiters.

A physical line never contains more than one statement, though one logical
statement may span several lines under the continuation rules above. Semicolons
are not part of Kero. This keeps formatting, source maps, and generated edits
structurally simple.

### Grammar disambiguation commitments

The lexer emits ordinary punctuation; it does not guess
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
  errors. `Box[T]` is the only compiler-known owning indirection type in v0;
  its element is reached through the named accessor `.value`, which produces a
  borrow-tied view: shared in a read context and exclusive only when a mutable
  `Box` place is used as a mutable place. It never moves the element; use
  `consume(box).into_inner()` for that transfer. There is no empty-postfix
  dereference form: postfix `[]` is always indexing, and `Shared`, `Weak`,
  `RawPtr`, and `dyn` values expose their access through explicit APIs or
  unsafe pointer operations. Formatting and recovery operate on the neutral
  node and never need a symbol table. Array literals begin a primary
  expression and cannot occupy postfix position without a separator.
- `not`, `and`, and `or` are strict-`Bool` logical operators. `!` is only the
  infix `Result` constructor between complete type expressions. `T!E` is not a
  special lexer token. `Never` is the named bottom type.
- `r"…"`, `'…'`, `b'…'`, and `f"…"` are distinct literal prefixes recognized
  before identifier tokenization; whitespace separates an identifier from a
  following literal.
- Prototype-superset `using`, `region`, async, `blocking`, and `nosuspend`
  productions are rejected by the general-program-v0 profile before semantic
  analysis; they do not participate in portable disambiguation.
- `@name` immediately before `for` or `while` is a loop label; an `@name`
  attached to a declaration is an attribute. No other label or attribute
  position is accepted.
- A trailing closure begins only with `fn` immediately after a completed call
  expression whose selected signature has a final callable parameter. Before
  type checking it parses as a trailing-closure candidate; resolution either
  confirms that shape or reports one local diagnostic.
- A bare `{` in expression position opens a code block; `Path {` assembles a
  struct value. Headers (`fn`, `if`, `for`, `while`, `match`, `unsafe`,
  `test`, declarations) always take a code block, so no symbol table is
  needed to tell the two apart.

The normative grammar must encode these distinctions directly and the
formatter must round-trip each form without symbol-table feedback.

## Functions

Functions use `fn` with explicitly typed boundaries. Parameters are **borrowed by default** — no annotation needed. Use `mut` for exclusive mutation and `owned` for ownership transfer.

Ordinary recursion is allowed, but v0 does not promise tail-call elimination or
constant stack use. `Drop`, `defer`, error paths, and foreign boundaries can
make a tail call observably non-tail; an optimizer may eliminate a call only
when the cleanup and ownership semantics remain unchanged. Programs that need
bounded stack use write an iterative loop or an explicit work stack.

The body is an expression (see [Expression orientation](#expression-orientation)).
The general-program-v0 header is:

`fn name(params) [-> RetType] [where constraints] {` + block body.

If a function has no return value, the `-> ()` may be omitted. `fn foo() {` is equivalent to `fn foo() -> () {`.

```text
fn dot(a: List[F32], b: List[F32]) -> F32 {
    assert a.len == b.len
    var sum = 0.0
    for i in 0..a.len {
        sum += a[i] * b[i]
    }
    sum
}

fn log(console: Console, msg: Str) { # -> () omitted
    console.write(msg)
}

fn write(fs: FileSystem, path: Str, data: Span[Byte]) -> ()!IoError {
    fs.write(path, data)?
    Ok(())
}
```

### Closures

Closures use `fn`. Bodies use `=>` (single expression) or a brace block (multi-line), exactly like function definitions. In expression position `Path {` assembles data while a bare `{` opens a code block, so the two never collide.

```text
# Single-expression closure
let doubled = numbers.map(fn(x) => x * 2)

# Multi-line closure — brace block
let mapped = numbers.map(fn(x) {
    let temp = x * 2
    temp + 1
})

```

Async closures and `await` belong to the later concurrency profile. Ordinary
closures use the same synchronous evaluation, ownership, and failure rules as
named general-program-v0 functions.

### Capture lists

Closures that capture state from the enclosing scope declare how each capture is accessed. Because a bare `{` opens a code block in expression position, the capture list uses **brackets** placed immediately after `fn`:

```text
var count = 0

# Capture 'count' by mutable reference
let increment = fn[mut count]() {
    count += 1
}

# Capture 'multiplier' by value (copy)
let scale = fn[copy multiplier](x) {
    x * multiplier
}

# Capture 'buffer' by shared borrow (read-only)
let summarize = fn[borrow buffer]() {
    buffer.len
}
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

Service handles and other dependencies are ordinary values. When a closure
captures one, the same `copy`, `borrow`, `mut`, or `owned` rules apply; there is
no ambient provider capture exception.

### Function pointers and callable values

`fn(Args) -> Output` in a type position is a thin, non-capturing function
pointer. A non-capturing closure may coerce to it. A capturing closure has an
inferred concrete type and is accepted by a generic callable parameter when it
belongs to the effect-safe `Callable*` family; it is not silently stored behind
a function pointer or heap-allocated merely because it captures.

```text
protocol CallableOnce[Input] {
    type Output
    fn call_once(owned self, input: Input) -> Output
}

protocol CallableMut[Input] extends CallableOnce[Input] {
    fn call_mut(mut self, input: Input) -> Output
}

protocol Callable[Input] extends CallableMut[Input] {
    fn call(self, input: Input) -> Output
}

fn map[T, Input, F](items: Span[T], f: F) -> List[F.Callable[Input].Output] where F: Callable[Input] {
    ...
}

type Comparator = fn(I32, I32) -> Ordering  # code pointer only
```

The general-program-v0 `CallableOnce`, `CallableMut`, and `Callable` protocols
are synchronous. Their `Output` associated type is selected by each closure's
conformance; it is not an additional overload parameter. Their bodies may
allocate or contain locally audited unsafe code; `@no_alloc` and caller-unsafe
obligations are checked independently. Dependencies captured by a callback
remain ordinary values with explicit ownership.

Ownership qualifiers in a function type are part of the pointer signature:
`fn(T)` means a shared borrow, while `fn(mut T)` and `fn(owned T)` require the
corresponding call contract. A function or non-capturing closure coerces to a
thin pointer only when parameter ownership and result types match; no ownership
or failure contract is erased.

ABI-qualified function pointers, foreign declarations, exports, host-thread
blocking effects, and async callable families belong to later provider or
concurrency profiles. Their eventual contracts must preserve this ownership
rule rather than broadening general-program-v0 function types.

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
from a closure's spelling. Later callable profiles may add suspension or other
public effects, but those effects cannot be erased into these synchronous
protocols.

Passing a closure to a generic `F: Callable...` parameter keeps its compiler-
generated environment inline and does not allocate. An API that must store a
reusable effect-safe callback accepts `F: Callable[Input]` and calls
`Closure.new(callback)` to produce the standard-library owning wrapper
`Closure[Input, F.Callable[Input].Output]`. This explicit conversion erases a `Callable` and
allocates its owned environment through the runtime allocator; there is no
implicit closure-to-`Closure` coercion. One-shot callback APIs remain generic
over `CallableOnce` in v0; an erased one-shot callback wrapper is deferred.
Concurrency-specific transfer and stored async-handler contracts are later
profiles.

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
router.get("/health") fn(req) => {
    Response.new(200, "OK")
}

# Multi-line trailing closure
server.on_connect() fn(conn) {
    log(f"New connection from {conn.addr}")
    conn.authenticate()?
    conn.serve()
}
```

### Deferred: `use` continuations

Gleam-style `use pattern <- call` continuations are deferred to v1+. Trailing closures cover v0 callback needs without adding another control-flow-looking construct.

### Named and optional arguments

Function parameters can have default values. Callers can pass arguments by name
in declaration order. Positional arguments must precede named arguments. The
formatter preserves declaration order so generated edits remain stable.

In v0, parameter and stored-field defaults are const expressions. They may
reference earlier const parameters but may not allocate, perform a provider
operation, inspect runtime state, or move a caller value. The compiler embeds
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
) -> Connection!NetError {
    ...
}

# All equivalent:
connect("localhost")
connect("localhost", port: 9090)
connect("localhost", port: 9090, retries: 1)
```

## `defer`

`defer` schedules an expression to run when the current lexical block exits, in
LIFO order, on every normal success or typed-error return. Traps may abort
without cleanup.

```text
fn update(mut index: Index, source: Str) -> ()!UpdateError {
    let transaction = index.begin_update()?
    defer transaction.rollback_unless_committed()
    transaction.read(source)?
    transaction.commit()?
    Ok(())
}
```

The action executes in the scope of the block, so every referenced binding must
still be alive and no captured owned value may already have moved. The action
must be synchronous, non-fallible, and return `()`. Allocation and unsafe
operations remain subject to the enclosing `@no_alloc` and `unsafe` rules.
Cleanup that can fail or perform externally visible work is ordinary control
flow before scope exit.

General-program v0 has no `errdefer`. Error-only rollback is represented by an
owning guard whose `Drop` observes whether it was committed, or by an explicit
`match`/early-return path. This keeps one cleanup schedule and one KIR lowering
rule.

## Calls and method lookup

A member call resolves only to a method declared for the receiver's static type.
A free function remains a free call: `process(data, scratch)` cannot be rewritten
as `data.process(scratch)`. This preserves a stable distinction between imported
names and type-owned methods and prevents a later import from making a member
call ambiguous.

UFCS and the pipe operator are deferred. Fluent APIs use actual methods; data
that should remain independent of a type uses explicit free functions.

## Data types and instantiation

Kero strictly separates data layout (`struct`) from function execution.

- **Definition:** brace-delimited using `struct`.
- **Instantiation:** uses **curly braces `{}`** to denote data assembly. Because Kero uses indentation for control flow, braces are exclusively reserved for data — a high-signal visual marker.
- **Visibility:** fields are private by default. Use `pub` for an exported
  stored field.
- **Default values:** fields may have defaults; omitted fields use them at construction.

Every stored type must have a finite statically known layout. Direct recursive
struct or enum fields are rejected. `Box[T]`, `List[T]`, or another explicit
indirection breaks recursion; the compiler never inserts hidden boxing or
allocation. User-defined stored fields are owning by default and reject every
ownership qualifier, including redundant `owned`; `borrow` and `mut` are also
invalid at a stored-field position. The standard-library `Str` and `Span[T]`
view types are compiler-known exceptions with fixed hidden borrow relationships;
user-defined borrowed-field types remain deferred. Dynamic protocol values and
shared ownership are later domains.

```text
struct Buffer {
    pub data: RawPtr[Byte]
    pub len: Int
    pub cap: Int
    internal_state: I32
}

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
struct Config {
    host: Str
    port: I32 = 8080
    timeout: I32 = 30
    retries: I32 = 3
}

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
struct Point {
    x: F64
    y: F64
}

@derive[Eq, Debug]
enum Color {
    Red
    Green
    Blue
    Custom(r: U8, g: U8, b: U8)
}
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

Tuples follow the same move/copy semantics as structs. A tuple is `Copy` if all its element types are `Copy`. The empty tuple `()` is the unit type.

## Destructuring

Destructuring binds tuple or struct fields to individual names. It works in `let` bindings and function parameters.

### Tuple destructuring

```text
let (a, b) = (1, 2)         # a = 1, b = 2
let (x, _, z) = (1, 2, 3)   # skip middle element with _
```

### Struct destructuring

```text
struct Point {
    x: F64
    y: F64
}

let Point { x, y } = Point { x: 1.0, y: 2.0 }
let Point { x: my_x, y: my_y } = p
let Point { x, .. } = p     # discard y
```

### Function parameters

```text
fn distance(Point { x, y }: Point) -> F64 {
    (x * x + y * y).sqrt()
}
```

Destructuring is irrefutable — the pattern must match. For refutable patterns, use `match`.
Binding an owned value to the wildcard with `let _ = expression` explicitly
discards it and runs its destructor at that statement boundary; this is the
canonical way to acknowledge an intentionally unused non-`()` result.

### Refutable bindings with `let-else`

`let-else` is the compact form for a refutable binding whose failure path must
leave the current scope. The scrutinee is evaluated once, successful bindings
remain visible after the statement, and the `else` block must have type
`Never`—for example, it may `return`, `break`, `continue`, propagate with `?`,
or call a diverging function.

```text
let Some(config) = load_optional_config() else {
    return Err(ConfigError.Missing)
}

let Ok(header) = parse_header(bytes) else {
    return Err(ParseError.InvalidHeader)
}
use_header(header)
```

`consume` is a primary **expression form**, not a standard-library function:
it is searchable as a keyword, takes exactly one place operand, and composes
with ordinary postfix chains (`consume(node).into_inner()`). Named places are
inspected through shared borrows. A destructive form must say
`consume(place)`; a failed destructive match drops the consumed value and the
original binding is not available in the `else` block. The construct elaborates
to a single `match` with a diverging failure arm; it does not introduce a
second guard or continuation system.

## ADTs and pattern matching

Algebraic Data Types use the `enum` keyword. Exhaustive `match` is the primary way to model domain logic. `match` is an expression.

```text
enum Expr {
    Int(value: I64)
    Add(left: Box[Expr], right: Box[Expr])
    Name(text: Str)
}

let result = match expr {
    Int(v) => v
    Add(a, b) => eval(a.value) + eval(b.value)
    Name(n) => lookup(n)
}
```

### Pattern ownership and exhaustiveness

Patterns have one ownership rule. Matching a named place (`match value` or
`if let Pattern = value`) borrows that place for the duration of the match and
binds non-`Copy` payloads as shared borrows. Matching an owned temporary—or an
explicit `consume(value)`—moves payloads into the pattern. This makes inspection
the default and makes a destructive match visible.

```text
match message { # borrows message; text is borrow Str
    Text(text) => print(text)
    Quit => ()
}

match consume(message) { # consumes message; text is owned String
    Text(text) => save(text)
    Quit => ()
}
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

Enums define inherent methods inside an `extend Enum { ... }` container, identical to structs.

```text
enum Color {
    Red
    Green
    Blue
    Custom(r: U8, g: U8, b: U8)
}

extend Color {
    fn is_primary(self) -> Bool {
        match self {
            Red | Green | Blue => true
            Custom(_, _, _) => false
        }
    }
}
```

### Pattern features

```text
# Guards
match n {
    Int(v) if v > 0 => "positive"
    Int(v) if v < 0 => "negative"
    Int(_) => "zero"
}

# Or-patterns
match token {
    Plus | Minus => "additive"
    Star | Slash => "multiplicative"
}

# Nested destructuring
match response {
    Response.Ok(Data(items)) => {
        process(items)
    }
    Response.Err(error) => {
        handle_error(error)
    }
}

# Variable binding with as
match expr {
    Int(value) as whole => {
        inspect_integer(whole, value)
    }
    _ => ()
}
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

The same family exists for `sub`, `mul`, `neg`, `shl`, `shr`. Explicit casts that can lose data use `.cast[T]()` (trap) or `.try_cast[T]()` (`Optional`); the target is never inferred from the surrounding type.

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

Float-to-integer `.cast[T]()` traps, and `.try_cast[T]()` returns `None`, for `NaN`,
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

fn greet(name: Str) { # clearly text
    print(f"Hello, {name}")
}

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

Every array literal has a fixed inline type `[T; N]`. `[1, 2, 3]` has type
`[Int; 3]` and performs no owning allocation. Expected type information may
select `T`, but it never changes the representation to `List[T]`.

Growable storage is explicit: `List.from(array)` allocates and moves or copies
the array elements according to their ownership. `List[T].new()` is the
canonical empty-list constructor. An empty array literal is valid only when an
expected fixed-array type supplies its element type, such as
`let empty: [Byte; 0] = []`.

```text
let numbers = [1, 2, 3]                   # [Int; 3], no owning allocation
let names = List.from(["a", "b", "c"])  # List[Str], allocates
let values = List[I32].new()              # empty growable list
let magic: [Byte; 4] = [0x7F, 0x45, 0x4C, 0x46]
```

Fixed-size arrays use `[T; N]` syntax. They are inline values with a
compile-time-known length and implement `Copy` when `T` is `Copy`. The language
does not promise stack placement: a backend may use registers, stack storage,
embedded storage, static data, or eliminate the value while preserving its
semantics.

```text
let buffer: [Byte; 256] = [0; 256]
let header: [Byte; 4] = [0x7F, 0x45, 0x4C, 0x46]   # ELF magic

struct Packet {
    header: [Byte; 4]
    payload: [Byte; 1024]
}
```

`[T; N]` has a `.len` field (always `N`, compile-time constant) and supports indexing. It does not support push/pop (fixed size).

The length `N` is a **const expression**: integer literals, named `const`
declarations, and arithmetic/logic over those values, evaluated during type
checking before any runtime lowering. A length expression that reads a `var`,
calls a runtime function, or depends on a runtime value is rejected with a
diagnostic naming the offending operand; there is no implicit runtime-to-const
promotion.

The repeat form `[value; N]` evaluates `value` once. It is valid only when
`value` is `Copy` (or `N` is zero or one); affine initialization with repeated
construction uses an explicit `from_fn` helper so each element's ownership is
visible.

## Type aliases

```text
type i32 = I32                       # lowercase alias
type UserId = U64                    # alias; not a distinct type
type Callback = fn(I32) -> ()        # shorten complex types
```

## Range operators

Two range operators. `..` is exclusive (the common case), `..=` is inclusive.

| Operator | Meaning | Example |
|----------|---------|---------|
| `..` | exclusive (`start <= x < end`) | `0..len` |
| `..=` | inclusive (`start <= x <= end`) | `0..=9` |

```text
for i in 0..len {
    print(items[i])
}

match n {
    0..=9 => "single digit"
    10..=99 => "double digit"
    _ => "large"
}

for i in (0..len).step(2) {
    print(items[i])
}
```

Why exclusive `..` as default? Python, Mojo, and Rust all use exclusive ranges. The common loop case is `0..len`.

## Iteration

`for pattern in iterable { ... }` evaluates `iterable` once. A named collection is
iterated through its shared `iter()` view by default; payloads are therefore
borrowed for the iteration. `for pattern in consume(collection)` visibly uses
the owned `into_iter()` path and may move elements. Ranges, `Span`, fixed
arrays, and `List` provide both appropriate paths.

Each iteration creates fresh pattern bindings. A closure that captures an
iteration binding captures that iteration's place, never one loop slot whose
value changes on the next iteration. The binding and any borrow it contains
remain subject to the ordinary closure escape rules. A later concurrency
profile must preserve the same rule for child tasks.

Compiler-known standard-library cursors provide borrowed iteration for `Span`,
fixed arrays, and collections, while `for pattern in consume(collection)` uses
an owned cursor. This distinction is part of the built-in elaboration rather
than a hidden collection copy.

User-defined iteration is narrower in v0. A user-defined owned source may
provide an `into_iter()` cursor implementing `Iterator[T]` with a mutable
`next() -> T?`. The item is always a value-level result; it cannot be a cursor-
tied borrow. The shared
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

## Deferred allocation and concurrency blocks

General-program v0 has no source `region`, `with`, `nosuspend`, or async block.
Borrow scopes remain compiler-internal. User-selectable allocators, bulk
allocation regions, suspension assertions, and structured concurrency require
later workload and KIR contracts before gaining source syntax.

## Loop control flow

A loop has no `nobreak` clause. Code that needs a not-found path returns early
from a helper, records an explicit result, or tests a flag after the loop. This
keeps ordinary loop exit visible and avoids a second loop-tail rule.

### Labeled break and continue

Labels use `@name` before the loop.

```text
@outer for i in 0..10 {
    @inner for j in 0..10 {
        if i + j > 15 {
            break @outer
        }
        if j == 5 {
            continue @inner
        }
    }
}

@retry while attempts < 3 {
    let result = try_connect()
    if result.is_ok() {
        break @retry
    }
    attempts += 1
}
```

Note: `@` is used both for loop labels (before a loop) and for attributes (on declarations). The position disambiguates: a label immediately precedes `for`/`while`; an attribute precedes/attaches to a declaration. The grammar is unambiguous.

## Generics

Generics use `[]` (compile-time parameters), distinct from `()` runtime arguments. This matches Mojo's convention and avoids `<>` parsing ambiguity in editors and LLMs.

```text
# Type parameters
fn map[T, U, F](items: Span[T], f: F) -> List[U] where F: Callable[T, U] {
    ...
}

# Trait bounds (inline)
fn sort[T: Ord](mut items: Span[T]) {
    ...
}

# Complex bounds (where clause)
fn zip_merge[T, U, V](a: List[T], b: List[U], f: fn(T, U) -> V) -> List[V] where T: Copy, U: Copy {
    ...
}

# Value parameters (compile-time)
fn process[const N: Int](buffer: [Byte; N]) {
    ...
}
```

Static generic and protocol calls are monomorphized (or equivalent inlined
specializations) and introduce no hidden allocation, boxing, runtime type
dictionary, or vtable lookup. Identical generated bodies may be deduplicated
as an optimization. General-program v0 has no runtime protocol dispatch. A later dynamic-dispatch
profile must make erasure and call cost explicit rather than changing generic
call behavior.

### Associated types

General-program v0 supports one minimal associated-type model. Parameters on a
protocol describe conformance inputs and may vary between conformances;
associated types are selected by each conformance:

```text
protocol Iterator {
    type Item: Copy
    fn next(self) -> Item
}

implement Iterator for Counter {
    type Item = I32
    fn next(self) -> Item {
        self.value
    }
}
```

A projection names its protocol explicitly, so a type participating in several
conformances cannot make a bare `T.Item` ambiguous:

```text
fn first[I: Iterator](iterator: I) -> I.Iterator.Item {
    iterator.next()
}
```

Associated requirements may have a protocol bound. Every concrete conformance
must bind each required associated type exactly once; missing or duplicate
bindings are errors. The checker normalizes a projection through the selected
conformance before KIR emission. Equality constraints in `where` clauses may
constrain a projection when needed, but v0 defers GATs, associated constants,
lifetime/origin parameters, and cursor-tied borrowed associated results.

`protocol From[Source]` uses `Source` as a conformance input rather than an
associated type: multiple exact `From[Source]` conformances may be valid for
different destination types. No dynamic erasure may leave an associated type
unresolved.

### Higher-kinded types

Higher-kinded types (`Functor`, `Monad`) are deferred to v1+. Associated types and built-in `map`/`flat_map` cover the common cases.

### Methods on generic types

```text
struct List[T] {
    data: RawPtr[T]
    len: Int
    cap: Int
}

extend List[T] {
    fn new() -> List[T] {
        ...
    }

    fn push(mut self, owned value: T) {
        ...
    }

    fn get(self, index: Int) -> borrow T? {
        ...
    }
}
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
protocol Clone { # explicit deep copy for any type
    fn clone(self) -> Self
}
protocol Drop { # custom destructor for resource-owning types
    fn drop(self: mut)
}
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
fn process[T: Copy](items: List[T]) {
    let first = items[0]   # copied, not moved
    ...
}
```

## Ownership conventions

- `let` / `var` describe the local binding.
- Parameters are **borrowed by default**. `mut` grants exclusive in-place mutation; `owned` transfers ownership.
- At the **call site**, no marker is needed for a borrowed or `mut` parameter;
  the compiler checks that a `mut` argument is a mutable place. Passing a named
  non-`Copy` place to an `owned` parameter or owned receiver requires
  `consume(place)`. Fresh temporaries move directly.
- Method receivers use the same parameter spelling inside `extend Type { ... }`: `self` (borrowed), `mut self`, or `owned self`.
- `consume(x)` forces a move and ends `x`'s lifetime explicitly. It is valid
  only for an affine place; using it on a `Copy` place is a redundant-use error.
- An owned use of a `Copy` value copies and leaves the source usable. `?` and
  ordinary owned arguments follow this rule; only affine values are consumed.
- Lifetimes are not user-visible in v0: the compiler infers them or emits an
  error. There is no `'a` syntax in the initial language; a later explicit
  lifetime feature requires an evidence-gated design revision.

```text
extend Buffer {
    fn push(mut self, b: Byte) {
        if self.len == self.cap {
            self.grow()
        }
        self.data[self.len] = b
        self.len += 1
    }
}

var buf = Buffer.with_capacity(10)
buf.push(5)                  # no call-site annotation needed

fn consume_value(owned v: Buffer) { # takes ownership
    ...
}

consume_value(consume(buf))            # buf moved here

# The containing extension supplies the receiver type.
extend Buffer {
    fn clear(mut self) {
        ...
    }
}
```

See [memory.md](memory.md) for the full ownership and borrow rules.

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
fn first(items: Span[T]) -> (borrow T)? {
    items.get(0)
}
```

## Type casting

- `as` — one of the closed, compile-time safe widenings below.
- `.cast[T]()` — potentially-lossy; traps if the value does not fit.
- `.try_cast[T]()` — fallible; returns `Optional[T]`.
- No implicit casts. `I32 + I64` is a compile error.

The v0 safe-cast relation is deliberately small and target-independent:

| Source family | Safe `as` targets |
|---|---|
| `I8`, `I16`, `I32`, `I64`, `I128` | a strictly wider signed integer in the same family |
| `U8`, `U16`, `U32`, `U64`, `U128` | a strictly wider unsigned integer in the same family |
| `F32` | `F64` |
| any type | itself (an explicit no-op cast) |

`Int` and `UInt` are target-width types and have no portable cross-type safe
casts; use `.cast[T]()` or `.try_cast[T]()` when converting them.
Signed/unsigned integer changes, integer/float changes, narrowing conversions,
and all user-defined or protocol conversions are not `as` casts in v0. They
require a named conversion or the checked `.cast[T]()`/`.try_cast[T]()`
operations. A cast
target consumes its complete type, including ownership and optional/result
suffixes, so `(value as T)?` is the propagation form while `value as T?` casts
to an optional target.

```text
let x: I32 = 42
let y: I64 = x as I64          # safe widening

let big: I64 = 999_999_999_999
let small: I32 = big.cast()    # TRAP: overflows I32
match big.try_cast() {
    Some(n: I32) => f"fits: {n}"
    None => "too large for I32"
}
```

## Later provider-profile foreign declarations

This section is a later-profile design catalog. General-program-v0 source has
no foreign declaration or export syntax; provider shims translate host status,
exceptions, ownership, and initialization before a portable Kero call enters
KIR.

In a future public-FFI profile, `extern "C"` and `extern "mojo"` declarations
are unsafe boundaries; a safe Kero wrapper owns validation, error translation,
allocation, and thread-safety contracts.

```text
extern "C" fn read(fd: I32, mut buffer: Span[Byte]) -> I64

@assume_no_alloc
extern "mojo" fn fast_dot(a: Span[F32], b: Span[F32]) -> F32
```

Calling an extern declaration requires `unsafe` unless a checked Kero wrapper
has restored the contract. Only ABI-stable types may appear in `extern "C"`
signatures. `String`, `List`, regions, captured closures, protocols, and
`Shared`/`Weak`, tasks, and platform-width integers are not C ABI types. See
[Backend](../backend.md#later-profile-c-abi-boundary).

A shared `Span[T]` import is read-only and non-capturing; a `mut Span[T]`
import may mutate elements but remains non-capturing. Those declarations are
unsafe promises about the foreign implementation. Retaining or ownership-taking
C APIs use raw pointers and an explicit wrapper protocol instead of pretending
to accept an ordinary borrowed view.

Kero exports a C entry point explicitly:

```text
export "C" fn kero_version() -> I32 {
    1
}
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
if let Some(x) = opt {
    process(x)                # x bound, narrowed
}

if let Ok(cfg) = parse(data) {
    run(cfg)
} else {
    fallback()
}
```

## The `is` operator

At runtime, `is` tests whether an enum value has a named variant, returns
`Bool`, and enables flow-sensitive variant narrowing in the matching branch. It
does not bind variables—use `match` or `if let` for binding. General runtime
type tests and downcasts are absent in v0 because they require a separate type-
identity and failure contract. Const-generic protocol requirements use ordinary
static bounds; there is no source `comptime if` form.

```text
fn handle(value: Expr) {
    if value is Expr.Int {
        # value narrowed to Expr.Int here
        print(f"Integer: {value.value}")
    } else {
        process(value)
    }
}
```

## Operator precedence

Tightest to loosest. Within a row, equal precedence is left-associative unless
noted. Comparisons and ranges are deliberately non-associative: at most one
operator may appear without parentheses.

| Precedence | Operator | Associativity |
|-----------|----------|--------------|
| 1 (tightest) | `.` `[]` `()` `?.` | left |
| 2 | `+` `-` `~` (unary) | right |
| 3 | `as` cast; `?` propagation | cast left; postfix on completed operand |
| 4 | `*` `/` `%` | left |
| 5 | `+` `-` | left |
| 6 | `<<` `>>` | left |
| 7 | `..` `..=` | — |
| 8 | `==` `!=` `<` `>` `<=` `>=` `is` | non-associative |
| 9 | `&` | left |
| 10 | `^` | left |
| 11 | `\|` | left |
| 12 | `and` | left |
| 13 | `or` | left |
| 14 | `??` | right |

`and` and `or` short-circuit and are not overloadable; they always operate on
`Bool`. `not` is also strict-`Bool` and is not overloadable. The bitwise and
shift operators operate on integer types and dispatch only to their fixed
protocol vocabulary. Assignment is statement-only and therefore has no
expression precedence. A
compound assignment evaluates its destination place once, evaluates the right
side once, applies the corresponding operator, and writes the result back; it
does not require a separate `AddAssign`-style protocol in v0.
`consume(place)` is a primary expression rather than a general unary operator,
so member and call suffixes may follow it. A later concurrency profile must
specify where `await` enters this table without changing the precedence of any
portable operator.

## Operator overloading

Operators are syntactic sugar for protocol methods. No new operators can be defined — only existing ones overloaded.

| Operator | Protocol | Method |
|----------|----------|--------|
| `+` | `Add[Rhs]` | `fn add(self, other: Rhs) -> Output` |
| `-` | `Sub[Rhs]` | `fn sub(self, other: Rhs) -> Output` |
| `*` | `Mul[Rhs]` | `fn mul(self, other: Rhs) -> Output` |
| `/` | `Div[Rhs]` | `fn div(self, other: Rhs) -> Output` |
| `%` | `Rem[Rhs]` | `fn rem(self, other: Rhs) -> Output` |
| `-` (unary) | `Neg` | `fn neg(self) -> Output` |
| `~` | `BitNot` | `fn bit_not(self) -> Output` |
| `&` | `BitAnd[Rhs]` | `fn bit_and(self, other: Rhs) -> Output` |
| `|` | `BitOr[Rhs]` | `fn bit_or(self, other: Rhs) -> Output` |
| `^` | `BitXor[Rhs]` | `fn bit_xor(self, other: Rhs) -> Output` |
| `<<`, `>>` | `Shl[Rhs]`, `Shr[Rhs]` | `fn shift(self, other: Rhs) -> Output` |
| `==` | `PartialEq[Rhs]` | `fn eq(self, other: Rhs) -> Bool` |
| `<`, `>`, `<=`, `>=` | `PartialOrd[Rhs]` | `fn partial_cmp(self, other: Rhs) -> Ordering?` |
| `[]` | `Index[I]` | `fn index(self, at: I) -> borrow Item` |
| `[]=` | `IndexMut[I]` | `fn index_set(self: mut, at: I, owned value: Item)` |

Arithmetic and bitwise binary operator protocols declare an associated
`Output` type. `Index` and `IndexMut` declare an associated `Item` type. `Eq`
and `Ord` refine exact self-relations; heterogeneous equality and ordering
require the exact `PartialEq[Rhs]` or `PartialOrd[Rhs]` conformance.

Not overloadable: `not`, `and`, `or`, `.`, assignment operators, `?`, `??`, `?.`, `as`.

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

Abstraction uses `protocol`. Inheritance uses the explicit `extends` keyword;
colon only introduces the protocol body. Types conform with a separate
`implement Protocol for Type` declaration. `extend Type { ... }` adds inherent methods
only, and is valid only when the current package owns the nominal type. An
`unsafe implement` declaration records an explicit promise for a conformance
that cannot be structurally derived; compiler-derived conformances remain safe
and implicit. The modifier is an implementation promise, not a way to disable
ordinary ownership or type checking.

In protocol methods, `self` follows the same rules as function parameters:
borrowed by default, `mut` for mutation, and `owned` for consumption.

```text
protocol Hash {
    fn hash(self, mut state: Hasher)
}

protocol PartialEq[Rhs] {
    fn eq(self, other: Rhs) -> Bool
}

protocol Eq extends PartialEq[Self]                 # equality is reflexive

protocol PartialOrd[Rhs] {
    fn partial_cmp(self, other: Rhs) -> Ordering?
}

protocol Ord extends Eq, PartialOrd[Self] {
    fn cmp(self, other: Self) -> Ordering
}

# HashMapKey requires both a stable equivalence relation and Hash.
protocol HashMapKey extends Hash, Eq

implement Hash for Expr {
    fn hash(self, mut state: Hasher) {
        match self {
            Int(v) => {
                state.write_u8(0)
                v.hash(state)
            }
            Add(a, b) => {
                state.write_u8(1)
                a.hash(state)
                b.hash(state)
            }
            Name(n) => {
                state.write_u8(2)
                n.hash(state)
            }
        }
    }
}

# Adding methods without conforming to a protocol
extend Buffer {
    fn is_empty(self) -> Bool {
        self.len == 0
    }
}
```

Non-derivable unsafe protocol conformances are explicit at the declaration
site. The compiler still checks layout, ownership, and method signatures; only
the named protocol invariant that cannot be derived structurally is delegated
to the author, and tooling reports that promise in the API fingerprint.
`Send`/`Sync` and their cross-thread conformance rules belong to the later
concurrency profile.

### Conditional conformance

```text
# List[T] is only Eq when T is Eq
implement Eq for List[T] where T: Eq {
    fn eq(self, other: Self) -> Bool {
        if self.len != other.len {
            return false
        }
        for i in 0..self.len {
            if self[i] != other[i] {
                return false
            }
        }
        true
    }
}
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

### Later-profile dynamic protocol values

Protocols are statically dispatched through generic bounds in general-program
v0. A later dynamic-dispatch profile may use an explicit `dyn` type to make
vtable dispatch and erased concrete layout visible in source.

```text
protocol Logger {
    fn write(self, message: Str)
}

fn emit(logger: borrow dyn Logger, message: Str) {
    logger.write(message)             # virtual call
}

let logger: Box[dyn Logger] = Box[dyn Logger].new(FileLogger.open("app.log")?)
emit(logger.value, "started")
```

`dyn Logger` is dynamically sized and may appear only behind `borrow`, `Box`,
or `Shared`; `Box[dyn Logger]` makes both allocation and dynamic dispatch
visible. A `dyn` protocol must have all protocol parameters specified, no associated
types in the initial dynamic-dispatch profile, no static or generic methods, no
`async` methods, and
no method that takes or returns concrete `Self`. The compiler diagnoses the
first non-dynamic-compatible member at the protocol declaration and suggests a
generic bound or a separate object-safe protocol. Dynamic protocol values are
not C ABI types and never acquire a stable vtable ABI by accident.

Dynamic protocol values are non-null. `borrow dyn Logger`, `Box[dyn Logger]`,
and `Shared[dyn Logger]` always contain a concrete value; absence is written as
an explicit optional such as `(borrow dyn Logger)?`. Kero has no interface state
whose erased type is present while its concrete pointer is silently null.

## Compile-time evaluation

General-program v0 has no `comptime` statement or source reflection. The
compiler evaluates expressions where the grammar requires a const value:
`const` and immutable `static` initializers, const generic arguments, array
lengths, defaults, fixed derives, and layout queries. Evaluation is
deterministic, target-aware, resource-bounded, and cannot perform I/O, unsafe or
foreign operations, or inspect host state.

`size_of[T]` is the allocation stride of `T`, including tail padding required
for adjacent array elements; `align_of[T]` is the required alignment. Both use
the declared target's Kero layout rather than the compiler host. General
compile-time branching, loops, reflection, and declaration generation remain a
later domain.

The portable general-program-v0 attribute set is fixed:
`@derive`, `@no_alloc`, `@must_use`, `@non_exhaustive`, and `@default`.
Provider/ABI attributes such as `@c_layout`, `@align[N]`, and foreign assumption
annotations belong to a later provider profile. `@inline` is not portable Kero
syntax; optimization controls belong to the selected compiler/backend.
`@must_use` applies only to a
`struct` or `enum`; applying it to a type alias is rejected because an alias
cannot change the identity of its target. Aliases inherit the target's
obligation. The attribute makes bare expression-statement discard of that type
a compile error; `let _ = expression` remains the explicit general escape
hatch. A function's
result is must-use only when its static result type is marked (including the
built-in `Result` and `Optional` types; a later task type may adopt the same
rule). This type-level rule survives
calls through generic and function-pointer values; `@must_use` on a callable,
parameter, field, or expression is rejected. Nested payloads do not mark an
unmarked outer type. User-defined attribute macros are deferred to later
comptime metaprogramming.

Provider profiles may later define audited layout and foreign-assumption
annotations. They cannot change ordinary Kero value, ownership, failure, or
cleanup semantics. Register passing, inlining, and other optimization choices
are never portable source contracts.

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
fn get(self, index: Int) -> borrow T? {
    ...
}
```

## Error handling

Kero uses typed errors via `Result[T, E]`. `T!E` is the preferred surface sugar for `Result[T, E]`; the canonical generic form remains valid where it is clearer. The `?` operator unwraps success or early-returns the error; it also propagates `None` from `Optional` (early-returns `None`).

```text
fn parse_config(fs: FileSystem, path: Str) -> Config!IoError {
    let data = fs.read(path)?
    let config = json.parse(data)?
    Ok(config)
}
```

See [errors-and-effects.md](errors-and-effects.md) for the full failure,
cleanup, allocation-effect, dependency, and provider-boundary model.

## Testing

The `test` keyword embeds discoverable tests directly in source. A
general-program-v0 header is:

`test "name" [-> ()!E] {``

A bare test returns `()` and therefore cannot use `?`. A fallible test declares
its error type and returns `Ok(())` on success. Tests do not receive an inferred
error union or hidden dynamic-error conversion. A test that needs a replaceable
service constructs or receives it through the same ordinary helper-function
parameters used by production code.

The frontend lowers each test body to an ordinary zero-argument callable KIR
function with the declared result type. Test names and source locations remain
separate discovery metadata; filtering, scheduling, and reporting stay in the
test tool. The runner never reparses or rewrites a test body to define its
execution semantics.

```text
test "buffer resizing" {
    var buf = Buffer.with_capacity(1)
    buf.push(10)
    buf.push(20)
    assert buf.len == 2
}

test "loads config" -> ()!ConfigError {
    let fs = MemoryFileSystem.from_fixture("testdata")
    let config = load_config(fs, "app.toml")?
    assert config.port == 8080
    Ok(())
}
```

## Formatting

The formatter is canonical and option-free:

1. Four spaces per level; tabs are rewritten, never semantic.
2. Opening braces share the header line (`) {`, `} else {`); other closing braces stand alone.
3. Checked-in code is always formatter-clean.
