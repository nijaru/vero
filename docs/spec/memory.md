# Memory

## Core philosophy

Kero uses a hybrid memory model for high-performance systems and research. It combines affine ownership (like Rust) with first-class regions (arenas) and deterministic destruction (RAII).

**The goal:** eliminate tracing garbage collection (GC) and avoid the mental overhead of pervasive lifetime annotations by relying on structured regions, strong local inference, and **allocation as a tracked capability**.

## 0. Lifetimes are never user-visible

Lifetimes are an *internal* compiler concept. **There is no `'a` syntax in Kero, and there never will be.** The compiler either infers a borrow's lifetime from the program structure, or it emits an actionable error. Users reason about ownership and regions; they never annotate lifetimes.

This is a hard design bet, justified by two things: (1) agent-assisted development absorbs the borrow-checker tax, and (2) modern inference (the Morphic-style borrow/lifetime inference tracked in `ai/research/ownership.md` and `ai/research/regions-deep-dive.md`) eliminates the vast majority of annotations. The goal is Rust-style safety without user-facing lifetime syntax.

## 1. Allocation is a capability

Allocation requires an **allocator capability** in scope. This turns memory behavior from a linter *hint* into a compile-time *guarantee*.

- A **default heap allocator** is always present in ambient context.
- A `region` block **shadows** the ambient allocator for its scope (see [§4](#4-regions-arenas)).
- An explicit `using arena: Arena` threads a custom allocator down a call stack.
- A `@no_alloc` annotation on a function **removes** the allocator from scope — any allocation (direct or transitive) is a **compile error**.

```text
# Default heap allocator is ambient — ordinary allocation is invisible
let s = String.new("hello")

# A region overrides the ambient allocator for its block
using region scratch:
    let s = String.new("hello")          # allocates into scratch

# A custom allocator threaded explicitly
fn build(using arena: Arena) -> Node:
    Node.new(in arena)                    # explicit target still allowed

# @no_alloc makes allocation a compile error in this function (and its callees)
@no_alloc
fn hot_loop(state: borrow State) -> F32:
    # String.new("x") here would be a compile error — no allocator in scope
    compute(state)
```

This composes with the capability model in [errors-and-effects.md](errors-and-effects.md): allocation visibility is just one capability among many, made enforceable rather than advisory. The linter's `alloc` category now reports *guaranteed-absent* allocations for `@no_alloc` scopes, not just stylistic warnings.

## 2. Move vs. copy semantics

By default, types are **move-only**. Assigning or passing a value transfers ownership and invalidates the original binding.

```text
let a = File.open("data.txt")
let b = a                 # ownership moves to b
# a.read()                # ERROR: a has been moved
```

**Trivial types (`Copy`):** small, flat data (`I32`, `F64`, `Bool`, raw pointers) implicitly implement `Copy` and are duplicated instead of moved.

```text
let x: I32 = 10
let y = x                 # x is copied
print(x)                  # OK
```

**`consume(x)`** forces a move and ends `x`'s lifetime explicitly — useful for non-`Copy` values where inference would otherwise copy, or to make a transfer visible at the call site.

```text
let last = consume(items).pop()
```

## 3. Safety defaults

### Non-null pointers

Pointers are non-null by default. Nullability is expressed with `Optional`:

```text
let ptr: RawPtr[Byte] = ...                  # always valid
let maybe: RawPtr[Byte]? = None              # explicitly nullable
```

`Optional` shares the layout of its inner type (niche optimization), so nullable pointers remain zero-overhead and FFI-safe.

### Bounds checking

Collection accesses are bounds-checked by default on CPU; out-of-bounds access reports the caller's source location and **traps**.

Bounds checking is off by default on GPU for performance. Enable with `kero build -D ASSERT=all`.

### No negative indexing

Negative indexing is a compile error. Use explicit length arithmetic:

```text
let last = items[items.len - 1]
# let last = items[-1]      # compile error
```

## 4. Borrowing rules

To use a value without moving it, you borrow it. Kero enforces the classic rule: **multiple readers XOR one writer.**

### Borrowed by default

Function parameters are **borrowed by default** — no annotation needed. This is the most common convention and eliminates boilerplate. The compiler inserts the borrow implicitly; no call-site sigil is required.

```text
fn read_data(data: Buffer):
    print(data.len)

let buf = Buffer.with_capacity(10)
read_data(buf)              # borrowed, not moved
read_data(buf)              # OK — still accessible
```

Borrowed values grant read-only access; infinitely many may coexist.

**Note:** borrow-by-default applies to **function parameters only**. Return types and struct fields still require explicit `borrow` when they reference data they don't own:

```text
fn User.get_view(self) -> borrow Str:
    self.name               # trailing value = return

struct View:
    data: borrow [Byte]
```

### Mutable borrows (`mut`)

- Grants exclusive, in-place mutation rights.
- If a `mut` borrow is active, **no other borrow** (shared or mutable) can exist.
- The original binding must be declared `var`.
- `mut` is explicit at the **declaration** because it signals side effects. At the **call site**, no annotation is needed — the compiler checks the argument is a mutable place.
- Method receivers may use shorthand (`self`, `self: mut`, `self: owned`) because the receiver type is already named by `fn Type.method`.

```text
fn scramble(data: mut Buffer):
    data.clear()

var buf = Buffer.with_capacity(10)
scramble(buf)               # call site needs no annotation
buf.push(5)                 # method calls likewise need no annotation
```

### Owned parameters (`owned`)

When a function consumes a value, use `owned`:

```text
fn consume(data: owned Buffer):
    process(data)
```

`owned` is the rarest convention.

## 5. Regions (arenas)

Regions are Kero's signature memory-management feature: bump-allocate in bulk, drop it all instantly, with no GC or reference counting. A region is bound to a lexical block and **set as the ambient allocator** for that block, so allocations within default into it.

```text
using region scratch:
    let buf = Buffer.new()       # allocates into scratch
    buf.push(10)
    let ast = parse(source)      # allocates into scratch

# scratch ends here — buf and ast destroyed instantly, no individual drops
```

### Allocation visibility

Standard allocation is **invisible** (uses the ambient allocator). Region and custom-allocator allocation are **explicit** when you want to target something other than the ambient one:

```text
# Ambient allocator (invisible)
let x = String.new("hello")

# Explicit region target
using region scratch:
    let x = String.new("hello", in scratch)

# Custom allocator capability
fn build(using arena: Arena) -> Node:
    Node.new(in arena)
```

### The non-escaping rule

To guarantee soundness without lifetime annotations, regions are strictly non-escaping. The compiler enforces:

1. A value allocated in a region cannot be returned out of its parent block.
2. A borrowed reference to a region-allocated value cannot escape.
3. A region-allocated value or borrow cannot cross a task/channel boundary (`spawn`).

```text
fn get_view() -> borrow Str:
    using region temp:
        let s = String.new("hello", in temp)
        return s              # ERROR: s does not live long enough
```

To cross a concurrency boundary, region data must be explicitly cloned/promoted to an independently owned type:

```text
using region scratch:
    let temp = build_message(in scratch)
    let owned_msg = temp.clone()      # promotes to heap

    spawn fn():
        process(owned_msg)            # OK: not tied to scratch
```

**Roadmap (v1):** Swift 6's region-based isolation / `sending` shows a production path beyond strict non-escaping: a value can cross an isolation boundary once the compiler proves nothing else references it ("disconnection"). Combined with the Spegion and reachability-type research, this is the target for relaxing v0's rule without exposing lifetime syntax. See [concurrency.md](concurrency.md) and `ai/research/regions-deep-dive.md`.

## 6. Protocol bounds and destructibility

`protocol` declarations do not automatically assume `Copy` or implicit destructibility, so generic library code works with linear (move-only, explicitly destroyed) types by default. A protocol that requires copyability or destructibility must declare it:

```text
protocol Clone:
    fn clone(self) -> Self

protocol Pooled: Drop:
    fn release(self: mut Self)
```

Struct declarations continue to default to implicitly destructible (RAII).

## 7. Unsafe & manual memory

For allocators, drivers, or FFI wrappers, an `unsafe` block disables the borrow checker for the **entire** block (matches Rust/Mojo; simpler than per-statement checking).

```text
var x: I32 = 10
unsafe:
    let ptr = RawPtr[I32].from_var(mut x)
    ptr[] = 42
# borrow checker re-enables here
print(x)
```

## 8. Box and Span

`Box[T]` is a heap-allocated, single-owner container. `Span[T]` is a borrowed fat pointer (`RawPtr[T]` + `Int` length).

```text
let x: Box[I32] = Box.new(42)
let val: I32 = x[]                  # dereference

let items = List[I32].new()
let view: Span[I32] = items.as_span()

fn process() -> Config!Box[Error]:
    ...

unsafe:
    let span = Span[Byte].from_raw_parts(ptr, len)
```

## 9. Trap vs. propagation semantics

Two distinct failure paths, with different cleanup behavior:

- **Traps** (bounds-check failure, `assert` failure, integer overflow in debug, `.cast()` overflow, use-after-move caught at runtime) **abort**. `defer`/`errdefer`/`drop` are **not** guaranteed to run. Traps signal invariant violations (bugs); cleanup is best-effort.
- **Propagated errors** (`?` on `Result`/`Optional`, explicit `return Err(...)`) are **normal returns**. `defer`, `errdefer`, and `drop` **all run** as the stack unwinds normally.

This makes `errdefer` sound: it fires exactly on the error-return path, never on success, never on trap.

## 10. String model

All strings are UTF-8. Three concepts:

| Type | Description | Ownership |
|------|-------------|----------|
| `String` | Owned, growable, heap-allocated | Yes |
| `Str` | Borrowed, validated UTF-8 view | No |
| `[Byte]` | Raw byte buffer | depends |

```text
let name = String.new("Alice")        # owned

fn greet(name: Str):                  # borrowed view
    print(f"Hello, {name}")

greet(name)                           # String auto-borrows to Str
greet("literal")                      # literal is Str
```

String literals are compile-time constants typed `Str`. `String` is **not** FFI-safe — use `Str` or `[Byte]` for C interop. See [syntax.md](syntax.md#strings).
