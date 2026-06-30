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
| Attributes | `@snake_case` | `@c_layout`, `@register_passable`, `@derive[...]` |

PascalCase for all types (including primitives like `I32`, `Bool`) matches the Mojo backend convention and avoids a two-tier naming system. Users can alias if they prefer lowercase: `type i32 = I32`.

Platform-native types:
- `Int` — platform-native signed integer (like Rust's `isize`, Mojo's `Int`)
- `UInt` — platform-native unsigned integer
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
    Add(left: Expr, right: Expr)
    Name(text: Str)

# Inside match, use unqualified names
match expr:
    Int(v) => v
    Add(a, b) => a + b
    Name(n) => n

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
fn log(msg: Str) using log: Logger:
    log.write(msg)
```

The same rule governs blocks, closures, and match arms. A statement whose value is unused (e.g. a function call returning `()`) is fine; the compiler flags unused non-`()` values as a warning.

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

```text
# if/else as an expression
let status: Str = if code == 200:
    "OK"
else:
    "Error"

var retry_count = 0
```

## Layout rule (multi-line expressions)

Kero is indentation-based. A logical line continues implicitly as long as there is an open bracket `(`, `[`, or `{`, or until the expression is complete. There is no line-continuation backslash.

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

`;` is an optional **same-line separator** for short statements that share a line. It is never required at the end of a line.

```text
m1.push(1.0); m1.push(2.0); m1.push(3.0)
```

## Functions

Functions use `fn` with explicitly typed boundaries. Parameters are **borrowed by default** — no annotation needed. Use `mut` for exclusive mutation and `owned` for ownership transfer.

The body is an expression (see [Expression orientation](#expression-orientation)). Markers that change control flow or capability appear in the header in this order:

`fn name(params) [async] [-> RetType] [using caps] :` + indented body.

If a function has no return value, the `-> ()` (or `-> Void`) may be omitted. `fn foo():` is equivalent to `fn foo() -> ()`.

```text
fn dot(a: List[F32], b: List[F32]) -> F32:
    assert a.len == b.len
    var sum = 0.0
    for i in 0..a.len:
        sum += a[i] * b[i]
    sum

fn log(msg: Str):                       # -> () omitted
    print(msg)

# Async marker goes AFTER the parameter list, BEFORE the arrow (Swift-style)
fn fetch(url: Str) async -> Str!NetError:
    let response = await http.get(url)?
    await response.text()

# Capability parameters go in a trailing `using` clause (see Errors & Effects)
fn write(path: Str, data: [Byte]) -> ()!IoError
    using fs: FileSystem:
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
```

### Capture lists

Closures that capture state from the enclosing scope declare how each capture is accessed. Because `{}` is data-only, the capture list uses **brackets** placed immediately after `fn`:

```text
var count = 0

# Capture 'count' by mutable reference
let increment = fn[mut count]():
    count += 1

# Capture 'multiplier' by value (copy)
let scale = fn[let multiplier](x):
    x * multiplier

# Capture 'buffer' by shared borrow (read-only)
let summarize = fn[borrow buffer]():
    buffer.len
```

Capture conventions:
- `[let x]` — capture by value (copy). The closure owns its own copy.
- `[mut x]` — capture by mutable reference. The closure can modify the original.
- `[borrow x]` — capture by shared reference (read-only).
- `[owned x]` — capture by move; the closure takes ownership.

Closures without a capture list may still capture `Copy` values implicitly, but capturing non-`Copy` or mutable state requires an explicit list. This makes aliasing intent visible. Long-term, capture inference (see `ai/research/ownership.md`) will make explicit lists rare.

### Trailing closures

When a function's last parameter is a closure, it can be written outside the parentheses. The `fn` keyword after `)` is the trailing-closure marker.

```text
# Regular closure argument (inside parens)
router.get("/health", fn(req) => Response.new(200, "OK"))

# Trailing closure — reads like control flow
router.get("/health") fn(req) =>
    Response.new(200, "OK")

# Multi-line trailing closure
server.on_connect() fn conn:
    log(f"New connection from {conn.addr}")
    conn.authenticate()?
    conn.serve()
```

### Deferred: `use` continuations

Gleam-style `use pattern <- call` continuations are deferred to v1+. Trailing closures cover v0 callback needs without adding another control-flow-looking construct.

### Named and optional arguments

Function parameters can have default values. Callers can pass arguments by name, in any order. Positional arguments must precede named arguments.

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
connect("localhost", retries: 1, port: 9090)
```

## `defer` and `errdefer`

`defer` schedules an expression to run when the current lexical block exits, in LIFO order, regardless of how the block exits.

`errdefer` schedules cleanup that runs **only on the error path** — when the block exits via `?` propagation, an early `return Err(...)`, or a panic. It does not run on the success path. This is the key tool for "own on success, clean up on failure" resource handling that plain `defer` cannot express.

```text
fn load(path: Str, into arena: Region) -> Tree!IoError:
    let raw = arena.alloc(4096)
    errdefer arena.reclaim(raw)        # only runs if we error out below

    let n = fs.read(path, raw)?        # if this errors, errdefer fires
    Ok(parse(raw, n, into arena))      # success: errdefer skipped
```

`defer` and `errdefer` are primarily for resource cleanup — closing files, releasing locks, freeing handles, undoing partial work. They execute in the scope of the block, so all bindings they reference must still be alive. They cannot capture `owned` values that have already been moved.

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
- **Visibility:** fields are public by default. Use `priv` for private fields.
- **Default values:** fields may have defaults; omitted fields use them at construction.

```text
struct Buffer:
    data: RawPtr[Byte]
    len: Int
    cap: Int
    priv internal_state: I32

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

```text
let base = Config { host: "localhost" }
let prod = Config { ..base, host: "prod.example.com", port: 443 }
# host="prod.example.com", port=443, timeout=30, retries=3 (from base)
```

### `@derive` for boilerplate elimination

Plain value types can auto-derive common protocol conformances at compile time (zero runtime cost). Derive targets: `Eq`, `Ord`, `Hash`, `Debug`, `Clone`, `Default`.

```text
@derive[Eq, Hash, Debug]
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

`@derive` is implemented via comptime reflection (see [Compile-time constructs](#compile-time-constructs)). The set of derivable protocols is fixed and compiler-recognized; user-defined derivation macros are deferred to later comptime metaprogramming.

## Tuples

Tuples are structural product types, written as parenthesized, comma-separated types.

```text
let pair: (I32, Str) = (42, "hello")
let n = pair.0     # 42
let s = pair.1     # "hello"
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

## ADTs and pattern matching

Algebraic Data Types use the `enum` keyword. Exhaustive `match` is the primary way to model domain logic. `match` is an expression.

```text
enum Expr:
    Int(value: I64)
    Add(left: Expr, right: Expr)
    Name(text: Str)

let result = match expr:
    Int(v) => v
    Add(a, b) => eval(a) + eval(b)
    Name(n) => lookup(n)
```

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
        Custom(_) => false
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
    Response.Ok(Data(items: [first, ..rest])) =>
        process(first, rest)
    Response.Err(error) =>
        handle_error(error)

# Variable binding with as
match list:
    [first, ..rest] as whole =>
        f"first={first}, total={whole.len}"
    [] => "empty"
```

## Numeric literals

Plain integer literals default to `Int` (platform-native signed). Plain float literals default to `F64`.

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

Integer arithmetic **traps on overflow in debug builds** and **wraps in release builds**. Use explicit methods when you need a defined behavior regardless of build:

- `.wrapping_add(b)` — wrap (two's complement), no check.
- `.checked_add(b)` — returns `Int?`; `None` on overflow.
- `.saturating_add(b)` — clamps to the type's min/max.

The same family exists for `sub`, `mul`, `neg`, `shl`, `shr`. Explicit casts that can lose data use `.cast()` (trap) or `.try_cast()` (`Optional`), unchanged.

## Strings

All strings are UTF-8 encoded. Three distinct concepts:

| Type | Description | Ownership |
|------|-------------|-----------|
| `String` | Owned, growable, heap-allocated | Yes |
| `Str` | Borrowed, validated UTF-8 view | No |
| `[Byte]` | Raw byte buffer (no validity guarantee) | depends |

Separating `Str` (validated text) from `[Byte]` (raw bytes) prevents accidentally handing bytes to a text API. `String` auto-borrows to `Str` at call sites.

```text
let greeting: Str = "hello"              # string literal is Str
let name = String.new("Alice")           # owned, growable

fn greet(name: Str):                     # clearly text
    print(f"Hello, {name}")

let raw: [Byte] = read_bytes()           # clearly not text
```

`String` is **not** FFI-safe — convert to `Str` or `[Byte]` for C interop.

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

### Byte literals

Single quotes produce a `Byte` value. There is no separate `Char` type — use `Byte` for ASCII values, `Str` for Unicode text.

```text
let newline = '\n'        # type: Byte
let a = 'a'               # type: Byte (97)
```

### Template strings: `f"..."` and `t"..."`

Two interpolation prefixes (mirroring Python's PEP 750 split):

- **`f"..."`** — **formatted** string. Eagerly produces a `String`. Common case.
- **`t"..."`** — **template** string. Produces a lazy `Template` value, materialized to `String` only when written to IO. Safe against injection — the *consumer* (HTML/SQL logger) decides escaping. Use for SQL, HTML, structured logging.

```text
let name = "Alice"
let age = 30
print(f"{name} is {age} years old")        # eager String

sql.exec(t"SELECT * FROM users WHERE id = {user_id}")   # lazy Template; safe by default
print(f"hex: {value:02X}")                  # format specifiers
```

Byte indexing, not character indexing:

```text
let s: Str = "café"
s[0]    # 'c' (byte 0)
# s.len is 5 (bytes), not 4 (characters)
```

## Array literals and fixed-size arrays

Array literals `[1, 2, 3]` create a `List[T]` — a heap-allocated, growable collection (allocated via the ambient allocator; see [Memory](memory.md)).

```text
let numbers = [1, 2, 3]       # type: List[I32]
let names = ["a", "b", "c"]   # type: List[Str]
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

## Type aliases

```text
type i32 = I32                       # lowercase alias
type UserId = U64                    # domain-specific name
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

## Region blocks

`region` creates a bump-allocated memory arena bound to a lexical block, and sets it as the **ambient allocator** for that block. Values allocated within default to the region and are freed in bulk at block exit.

```text
using region scratch:
    let ast = parse(source)        # allocates into scratch
    let ir = lower(ast)            # allocates into scratch
    optimize(ir)
# everything in scratch freed instantly — no individual drop calls
```

Region-allocated values cannot escape the block. Returning a reference to a region-allocated value is a compile error. See [memory.md](memory.md).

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
fn map[T, U](self, f: fn(T) -> U) -> List[U]:
    ...

# Trait bounds (inline)
fn sort[T: Comparable](self):
    ...

# Complex bounds (where clause)
fn zip_merge[T, U, V](a: List[T], b: List[U], f: fn(T, U) -> V) -> List[V]
    where T: Copy, U: Copy:
    ...

# Value parameters (compile-time)
fn process[N: Int](buffer: [Byte; N]):
    ...
```

### Associated types

Protocols can declare associated types. This covers the common container-abstraction case without higher-kinded types.

```text
protocol Container:
    type Element
    fn len(self) -> Int
    fn get(self, index: Int) -> Element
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

fn List[T].push(self: mut, value: T):
    ...

fn List[T].get(self, index: Int) -> T:
    ...
```

### Copy, Clone, Drop

`Copy` and `Drop` are built-in protocols. Types that are small, flat data (`Int`, `F32`, `Bool`, raw pointers) implicitly implement `Copy` — duplication is automatic with no `.copy()` call. All types implicitly implement `Drop` (RAII) unless they opt out. For explicit deep copy of non-`Copy` types, use `Clone`.

```text
protocol Copy                         # implicit duplication for flat data
protocol Clone:                       # explicit deep copy for any type
    fn clone(self) -> Self
protocol Drop:                        # destructor
    fn drop(self: mut Self)
```

Protocols that require copyable or destructible types must declare it:

```text
fn process[T: Copy](items: List[T]):
    let first = items[0]   # copied, not moved
    ...
```

## Ownership conventions

- `let` / `var` describe the local binding.
- Parameters are **borrowed by default**. `mut` grants exclusive in-place mutation; `owned` transfers ownership.
- At the **call site**, no convention annotation is needed — the compiler checks the argument is a mutable place for a `mut` parameter. (The *declaration* carries the intent; the call site does not repeat it.)
- Method receivers may use shorthand because the receiver type is named by `fn Type.method`: `self` (borrowed), `self: mut`, or `self: owned`.
- `consume(x)` forces a move and ends `x`'s lifetime explicitly (useful for non-`Copy` values where inference would otherwise copy).
- Lifetimes are **never user-visible**: the compiler infers them or emits an error. There is no `'a` syntax in Kero.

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

consume_value(buf)                     # buf moved here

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

## Type casting

- `as` — safe widening, verified at compile time.
- `.cast()` — potentially-lossy; traps if the value does not fit.
- `.try_cast()` — fallible; returns `Optional[T]`.
- No implicit casts. `I32 + I64` is a compile error.

```text
let x: I32 = 42
let y: I64 = x as I64          # safe widening

let big: I64 = 999_999_999_999
let small: I32 = big.cast()    # TRAP: overflows I32
match big.try_cast():
    Some(n: I32) => f"fits: {n}"
    None => "too large for I32"
```

## Optional chaining, null coalescing, and `if let`

`T?` is sugar for `Optional[T]`. `?.` safely accesses a field/method on an optional; if `None`, the whole expression is `None`. `??` provides a default.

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

`is` tests whether a value matches a type or enum variant, returns `Bool`, and enables flow-sensitive narrowing in the matching branch. It does not bind variables — use `match` or `if let` for binding.

```text
fn handle(value: Expr):
    if value is Expr.Int:
        # value narrowed to Expr.Int here
        print(f"Integer: {value.value}")
    else:
        process(value)
```

## Operator precedence

Tightest to loosest. Within a row, equal precedence, left-associative unless noted.

| Precedence | Operator | Associativity |
|-----------|----------|--------------|
| 1 (tightest) | `.` `[]` `()` `?.` | left |
| 2 | `-` (unary) `!` (logical NOT) | right |
| 3 | `*` `/` `%` | left |
| 4 | `+` `-` | left |
| 5 | `..` `..=` | — |
| 6 | `==` `!=` `<` `>` `<=` `>=` `is` | left |
| 7 | `&&` | left |
| 8 | `\|\|` | left |
| 9 | `??` | left |
| 10 | `=` `+=` `-=` `*=` `/=` `%=` | right |

`&&` and `||` short-circuit and are not overloadable; they always operate on `Bool`.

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
| `==` | `Eq` | `fn eq(self, other: Self) -> Bool` |
| `<`, `>`, `<=`, `>=` | `Ord` | `fn cmp(self, other: Self) -> Ordering` |
| `[]` | `Index` | `fn get(self, index: I) -> T` |
| `[]=` | `IndexMut` | `fn set(self: mut, index: I, value: T)` |

Not overloadable: `&&`, `||`, `.`, `=`, `?`, `??`, `?.`, `as`.

## Protocols and extensions

Abstraction uses `protocol`. Types conform using the `extend` keyword: `extend Type: Protocol` reads as "extend Type, conforming to Protocol"; `extend Type:` (no protocol) adds methods.

In protocol methods, `self` follows the same rules as function parameters: borrowed by default, `mut` for mutation, `owned` for consumption.

```text
protocol Hash:
    fn hash(self) -> U64

protocol Eq:
    fn eq(self, other: Self) -> Bool

# HashMapKey requires both Hash and Eq
protocol HashMapKey: Hash, Eq

extend Expr: Hash:
    fn hash(self) -> U64:
        match self:
            Int(v) => v.hash()
            Add(a, b) => a.hash() ^ b.hash()
            Name(n) => n.hash()

# Adding methods without conforming to a protocol
extend Buffer:
    fn is_empty(self) -> Bool:
        self.len == 0
```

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

## Compile-time constructs

`comptime` is a modifier for constructs that execute at compile time. It applies to `if`, `for`, and `assert`. `@derive` is implemented on top of comptime reflection (introspecting fields at compile time).

```text
comptime if T is Numeric:
    # only included when T is Numeric

comptime for i in 0..4:
    process_lane(i)

comptime assert size_of[Header] == 16
```

`@` attributes are a fixed, compiler-recognized set (`@derive`, `@c_layout`, `@register_passable`, `@no_alloc`, `@align`). User-defined attribute macros are deferred to later comptime metaprogramming.

## Assertions

`assert` evaluates a `Bool` expression and traps if false. An optional message may follow. Active in debug builds, elided in release.

```text
assert a.len == b.len
assert index < self.len, f"index {index} out of bounds"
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
fn get(self, index: Int) -> T?:
    ...
```

## Error handling

Kero uses typed errors via `Result[T, E]`. `T!E` is the preferred surface sugar for `Result[T, E]`; the canonical generic form remains valid where it is clearer. The `?` operator unwraps success or early-returns the error; it also propagates `None` from `Optional` (early-returns `None`).

```text
fn parse_config(path: Str) -> Config!IoError using fs: FileSystem:
    let data = fs.read(path)?
    let config = json.parse(data)?
    config
```

See [errors-and-effects.md](errors-and-effects.md) for the full model, capability passing, and trap vs. propagation semantics.

## Testing

The `test` keyword embeds tests directly in source:

```text
test "buffer resizing":
    var buf = Buffer.with_capacity(1)
    buf.push(10)
    buf.push(20)
    assert buf.len == 2
```

## Formatting and indentation

Canonical style is spaces.

1. The parser may accept tabs and spaces under strict rules.
2. The formatter rewrites to spaces by default.
3. Mixed indentation is an error or auto-fix.
4. Checked-in code follows canonical formatting.
