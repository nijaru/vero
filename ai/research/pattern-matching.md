# Pattern Matching

Status: absorbed into [spec/syntax.md §ADTs and pattern matching](../../docs/spec/syntax.md#adts-and-pattern-matching)

## Features to Support

### Exhaustive matching (required)
`match` must be exhaustive — the compiler verifies all cases are covered.

```kero
enum Color:
    Red
    Green
    Blue

let name = match color:
    Red => "red"
    Green => "green"
    Blue => "blue"
# compiler error if a case is missing
```

### Guard clauses (required)
`if` conditions on match arms.

```kero
match value:
    Int(n) if n > 0 => "positive"
    Int(n) if n < 0 => "negative"
    Int(_) => "zero"
```

### Binding patterns (required)
Destructure and bind values.

```kero
match point:
    Point(0, 0) => "origin"
    Point(x, 0) => t"on x-axis at {x}"
    Point(0, y) => t"on y-axis at {y}"
    Point(x, y) => t"at ({x}, {y})"
```

### Nested destructuring (required)
Match inside nested structures.

```kero
match response:
    Response.Ok(Data(items=[first, ..rest])) =>
        process(first, rest)
    Response.Err(error) =>
        handle_error(error)
```

### Or-patterns (recommended)
Multiple patterns in one arm.

```kero
match token:
    Plus | Minus => "operator"
    Star | Slash => "high-precedence operator"
    _ => "other"
```

### Wildcard (required)
`_` matches anything without binding.

```kero
match expr:
    Int(v) => v
    _ => 0  # ignore everything else
```

### Variable binding with `as` (recommended)
Bind the matched value while also matching a pattern.

```kero
match list:
    [first, ..rest] as whole =>
        t"first={first}, total={whole.len}"
    [] => "empty"
```

## Rust's Refutability Model

Rust distinguishes irrefutable patterns (always match) from refutable patterns (might not match):

- `let` requires irrefutable patterns
- `if let` / `while let` accept refutable patterns

This is useful but adds complexity. For v0, Kero can require exhaustive match and let the compiler catch missing cases.

## Recommendation

**Exhaustive match + guards + binding + or-patterns + wildcard.**

```kero
# Full example
enum Shape:
    Circle(radius: F64)
    Rectangle(width: F64, height: F64)
    Triangle(base: F64, height: F64)

fn area(shape: Shape) -> F64:
    match shape:
        Circle(r) => 3.14159 * r * r
        Rectangle(w, h) => w * h
        Triangle(b, h) => 0.5 * b * h

# With guards
fn classify(n: I64) -> String:
    match n:
        0 => "zero"
        n if n > 0 => "positive"
        _ => "negative"

# With or-patterns
fn is_operator(token: Token) -> Bool:
    match token:
        Plus | Minus | Star | Slash => true
        _ => false
```

## Sources

- Swift patterns: https://docs.swift.org/swift-book/documentation/the-swift-programming-language/patterns/
- Rust patterns: https://doc.rust-lang.org/stable/book/ch19-02-refutability.html
- Rust match ergonomics: https://github.com/rust-lang/rfcs/blob/master/text/2005-match-ergonomics.md
- Haskell or-patterns: https://downloads.haskell.org/~ghc/9.12.20241014/docs/users_guide/exts/or_patterns.html
