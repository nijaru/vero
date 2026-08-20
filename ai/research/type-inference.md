# Type Inference Boundaries

Status: absorbed into [spec/syntax.md §Type inference](../../docs/spec/syntax.md#type-inference)

## The Question

How much type inference should Kero have? Where should inference stop and explicit annotations be required?

## Models Compared

### Rust: Local inference, explicit at boundaries

- Function signatures must be explicitly typed
- Local variables inferred from context
- Closures can infer parameter types from context
- `impl Trait` for return type inference

```rust
fn process(x: i32) -> i32 {  // explicit
    let y = x + 1;            // inferred
    let doubled = y * 2;      // inferred
    doubled
}
```

### Go: Minimal inference

- All function signatures explicit
- `:=` for local variable inference (short declaration)
- No generic inference in v0 (generics added later)

### Mojo: Compile-time parameters explicit, locals inferred

- `[]` parameters must be explicit
- Local variables inferred
- Return types can be inferred

### Haskell/ML: Maximum inference

- Function signatures optional (inferred from body)
- Hindley-Milner type inference
- Can lead to confusing error messages

## Recommendation

**Rust model: explicit at boundaries, inferred locally.**

### Explicit (required)

1. **Function signatures** — all parameters and return types
2. **Struct fields** — all field types
3. **Protocol requirements** — all method signatures
4. **Constants** — type annotation required
5. **FFI functions** — all types explicit

```kero
fn process(x: I32, y: I32) -> I32:     # explicit
struct Config:
    host: String                         # explicit
    port: I32                            # explicit
const MAX_RETRIES: I32 = 3              # explicit
```

### Inferred (optional)

1. **Local variables** — `let x = expr` infers type from expr
2. **Closure parameters** — inferred from context
3. **Generic type parameters** — inferred from arguments
4. **Return expressions** — inferred from body (last expression)

```kero
fn process(items: List[I32]) -> I32:
    let sum = 0                          # inferred as I32
    let doubled = items.map(fn(x) => x * 2)  # x inferred as I32
    sum
```

### Why not maximum inference?

1. **Error messages** — inferred signatures produce confusing errors when inference fails
2. **Readability** — explicit signatures serve as documentation
3. **Compilation speed** — maximum inference is expensive
4. **Refactoring** — changing one function can cascade inference failures

### Why not minimal inference?

1. **Verbosity** — `let x: I32 = 5` is noise when `let x = 5` is clear
2. **Closures** — `fn(x: I32) => x * 2` is verbose when type is obvious
3. **Generic calls** — `foo[I32](x)` is noise when `foo(x)` works

## Interaction with Borrow Inference

Local borrow inference follows the same pattern:
- **Function parameters** — explicit (borrow-by-default, `mut`/`owned` explicit)
- **Local variables** — inferred by the borrow checker
- **Return types** — explicit `borrow` when returning references

```kero
fn get_view(self) -> borrow String:    # explicit
    return self.name                     # inferred borrow

fn process(data: Buffer):               # borrow by default
    let view = data.name                 # inferred borrow
    print(view)
```

## Sources

- Rust type inference: https://doc.rust-lang.org/reference/types/inference.html
- Mojo parameters: https://mojolang.org/docs/manual/parameters/
- Haskell type inference: https://www.haskell.org/tutorial/typing.html
- Incremental bidirectional typing: https://par.nsf.gov/servlets/purl/10661567
