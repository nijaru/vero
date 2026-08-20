# Error Type Composition

Status: superseded by the July 2026 semantic-core revision. The current
normative rule uses `From[T]`; this file records the earlier comparison.

## The Problem

When a function calls multiple functions that return different error types, how do you compose them?

```kero
fn process(path: String) -> Result[Config, ???:  # what goes here?
    let data = fs.read(path)?       # returns IoError
    let config = json.parse(data)?  # returns JsonError
    return Ok(config)
```

## Models Compared

### Rust: `From` trait + `thiserror` / `anyhow`

**Libraries (thiserror):** Define a concrete error enum with `#[from]` attribute:
```rust
#[derive(thiserror::Error, Debug)]
pub enum MyError {
    #[error("IO failure")]
    Io(#[from] std::io::Error),
    #[error("JSON failure")]
    Json(#[from] serde_json::Error),
}
```

The `?` operator auto-converts via `From` trait. Clean but requires boilerplate.

**Applications (anyhow):** Use `anyhow::Error` as a trait object:
```rust
fn process(path: &str) -> anyhow::Result<Config> {
    let data = fs::read(path)?;  // any error works
    let config = serde_json::from_str(&data)?;
    Ok(config)
}
```

Convenient but loses type information — callers can't match on specific error variants.

### Go: Error wrapping

```go
data, err := os.ReadFile(path)
if err != nil {
    return fmt.Errorf("reading config: %w", err)
}
```

Simple but no type safety. Errors are strings.

### OCaml: Result type with polymorphic variants

```ocaml
let process path =
  let* data = read_file path in       (* [`Io_error | ...] *)
  let* config = parse_json data in    (* [`Json_error | ...] *)
  Ok config
```

Type system automatically unions error variants. Very clean but requires row polymorphism.

## Recommendation

**`Result[T, E]` with auto-conversion via protocol.**

```kero
# Define a typed error
enum ConfigError:
    Io(IoError)
    Json(JsonError)

# Auto-conversion protocol
protocol ErrorConvertible:
    fn into_error(self) -> E

# The ? operator auto-converts
fn process(path: String) -> Result[Config, ConfigError]:
    let data = fs.read(path)?       # IoError auto-wraps to ConfigError.Io
    let config = json.parse(data)?  # JsonError auto-wraps to ConfigError.Json
    return Ok(config)
```

### For applications (convenience)

```kero
# Boxed error type for applications (like anyhow)
fn process(path: String) -> Result[Config, Box[Error]]:
    let data = fs.read(path)?       # any error works
    let config = json.parse(data)?  # any error works
    return Ok(config)
```

### Key decisions

1. **Libraries must define concrete error types** — type information preserved
2. **Applications can use `Box[Error]`** — convenience over specificity
3. **`?` auto-converts via `ErrorConvertible` protocol** — no manual wrapping
4. **No union types for errors** — too complex for v0
5. **Error messages are stringly typed** — `Display` protocol for human-readable messages

## Sources

- Rust thiserror: https://github.com/dolnay/thiserror
- Rust anyhow: https://docs.rs/crate/anyhow/1.0.42
- Rust error handling: https://doc.rust-lang.org/rust-by-example/error/multiple_error_types.html
- Go error wrapping: https://go.dev/blog/error-handling-and-go
- OCaml result: https://ocaml.org/api/Result.html
