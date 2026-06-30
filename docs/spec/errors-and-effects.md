# Errors and Effects

## Error model

Kero uses typed error handling for all recoverable failures.

- `Result[T, E]` is the standard container for success or failure.
- `T!E` is preferred surface sugar for `Result[T, E]`; the canonical generic spelling remains valid.
- `?` is the postfix operator that unwraps success or early-returns the error. It also propagates `None` from `Optional` (early-returns `None`).
- Panics/traps are reserved for unrecoverable invariant violations (index out of bounds, overflow in debug, failed `assert`).

### Core types

```text
# Result — success or failure
enum Result[T, E]:
    Ok(value: T)
    Err(error: E)

# Optional — value or nothing. T? is sugar for Optional[T].
enum Optional[T]:
    Some(value: T)
    None

# () — unit type (alias Void). Functions with no return value return ().
# Never (!) — bottom type, for diverging computations.

# Ordering — returned by Ord.cmp
enum Ordering:
    Less
    Equal
    Greater

# Box — heap-allocated, single-owner
struct Box[T]:
    ptr: RawPtr[T]

# Span — borrowed fat pointer
struct Span[T]:
    ptr: RawPtr[T]
    len: Int
```

Example:

```text
fn parse_config(path: Str) -> Config!Error using fs: FileSystem:
    let data = fs.read(path)?
    let config = json.parse(data)?
    config
```

### `?` on both `Result` and `Optional`

`?` unwraps a successful `Result` (early-returning the error) **and** unwraps a `Some` (early-returning `None`). The target type of the enclosing function determines which.

```text
fn find(items: List[I32], target: I32) -> I32?:
    for i in 0..items.len:
        if items[i] == target:
            return Some(items[i])
    None

fn first_match(items: List[I32]) -> I32?:
    find(items, 42)?            # if find returns None, first_match returns None
    Some(0)
```

### Error type composition

When a function calls functions with different error types, use a concrete error enum with auto-conversion:

```text
enum ConfigError:
    Io(IoError)
    Json(JsonError)

protocol ErrorConvertible:
    fn into_error(self) -> E

# ? auto-converts via ErrorConvertible
fn process(path: Str) -> Config!ConfigError using fs: FileSystem:
    let data = fs.read(path)?            # IoError auto-wraps to ConfigError.Io
    let config = json.parse(data)?       # JsonError auto-wraps to ConfigError.Json
    config
```

For applications where convenience matters more than type specificity:

```text
fn process(path: Str) -> Config!Box[Error] using fs: FileSystem:
    let data = fs.read(path)?
    let config = json.parse(data)?
    config
```

### Matching on Result/Optional

```text
match result:
    Ok(value) => process(value)
    Err(error) => handle_error(error)

if let Ok(cfg) = parse(data):
    run(cfg)
```

`?` is sugar for:

```text
match result:
    Ok(value) => value
    Err(error) => return Err(error)      # (or `return None` for Optional)
```

## Effects: explicit markers + capability passing

Kero avoids a generalized algebraic effect system to minimize cognitive load and "function coloring" boilerplate.

### Explicit markers

Only markers that fundamentally alter control flow or memory invariants appear:

- **`async`** — a yielding function that must be `await`ed. Placed after the parameter list, before the return arrow: `fn serve() async -> T`.
- **`unsafe`** — demarcates code that may bypass Kero's safety guarantees (FFI, pointer arithmetic).
- **`extern "C"`** — marks FFI functions (implicitly unsafe).

### Capability passing via `using`

Other "effects" — IO, allocation, logging, randomness, network — are handled via **implicit context parameters** declared in a trailing `using` clause. This is kero's spelling of the pattern proven by Odin's `context`, Scala 3's `given`/`using`, and Kotlin's context parameters: capabilities are **visible in the signature** and **threaded automatically down the call stack**, without being repeated at every call site and without a runtime effect system.

```text
# A function declares which capabilities it needs
fn write(path: Str, data: [Byte]) -> ()!IoError
    using fs: FileSystem:
    fs.write(path, data)?
    Ok(())

# It uses others transitively — they flow down from enclosing scope
fn sync() -> ()!IoError using fs: FileSystem, log: Logger:
    write("/tmp/a", data)?        # fs injected automatically
    log.write("done")             # log injected automatically
    Ok(())

# At the top of a stack, provide them explicitly once
fn main() async -> ()!Error:
    using fs = fs.system(), log = Logger.stdout():
        await sync()

# Explicit override at a specific call site when needed
sync(using other_fs, using other_log)
```

This keeps side effects visible in the function signature (kero's goal) while removing the per-call boilerplate that pure positional capability parameters would impose. Allocation is the canonical capability — see [memory.md](memory.md#1-allocation-is-a-capability): a function with no allocator in scope literally cannot allocate, and `@no_alloc` turns that into a compile-time guarantee.

### Why not effect handlers?

Effect handlers (Koka, OCaml 5) are more powerful than capability passing: no function coloring, composable effects, typed effect signatures, structured concurrency built in. But they require runtime support (continuations, fiber management) and impose a learning curve incompatible with a v0 systems language. Capability passing provides ~80% of the benefit at ~20% of the complexity.

**Plan:** Effect handlers are deferred to v1+ as a library feature, backward-compatible with explicit `await` and `using`-based capability passing. See `ai/research/effect-handlers-deep-dive.md`.

## Trap vs. propagation (recap)

- **Traps** (`assert`, bounds, overflow in debug, `.cast()` overflow) **abort**. Cleanup (`defer`/`errdefer`/`drop`) is not guaranteed. These signal bugs.
- **Propagated errors** (`?`, explicit `return Err(...)`) are normal returns; `defer`/`errdefer`/`drop` run. See [memory.md](memory.md#9-trap-vs-propagation-semantics).

## Mojo interop: `try/catch`

Kero uses `Result` + `?` for its own code. Mojo uses exceptions. When calling Mojo libraries that may raise, use `try/catch` to bridge the boundary.

```text
try:
    let result = mojo_library.parse(data)
    process(result)
catch err:
    return Err(err.to_string())
```

Mojo interop is a foreign boundary. Imported Mojo code may not have Kero's typed-error, allocation, region, or capability guarantees unless those contracts are explicitly declared for the import. That is acceptable: Kero should preserve practical access to Mojo libraries while making the boundary visible in docs, tooling, and optional stricter lint modes. Later tooling may use Mojo metadata or compiler support to verify declared contracts, but ordinary Mojo imports should remain usable even when Kero cannot prove stronger facts about them.

`try/catch` is not a general Kero error-handling mechanism. Do not use it for kero-to-kero calls.
