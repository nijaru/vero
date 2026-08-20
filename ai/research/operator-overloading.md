# Operator Overloading

Status: absorbed into [spec/syntax.md §Operator overloading](../../docs/spec/syntax.md#operator-overloading)

The absorbed v0 contract keeps arithmetic protocols borrowed by default. Large
affine values may use explicit library-level consuming or in-place operations;
method names remain open until numeric/container workload tests choose a stable
API. Ownership-overloaded operator lookup is rejected.

## Design

Operators are syntactic sugar for protocol methods. No new operators can be defined — only existing ones can be implemented for custom types.

### Arithmetic operators

| Operator | Protocol | Method |
|----------|----------|--------|
| `+` | `Add` | `fn add(self, other: Self) -> Self` |
| `-` | `Sub` | `fn sub(self, other: Self) -> Self` |
| `*` | `Mul` | `fn mul(self, other: Self) -> Self` |
| `/` | `Div` | `fn div(self, other: Self) -> Self` |
| `%` | `Rem` | `fn rem(self, other: Self) -> Self` |
| `-` (unary) | `Neg` | `fn neg(self) -> Self` |

### Comparison operators

| Operator | Protocol | Method |
|----------|----------|--------|
| `==` | `Eq` | `fn eq(self, other: Self) -> Bool` |
| `!=` | `Eq` | derived from `eq` |
| `<` | `Ord` | `fn cmp(self, other: Self) -> Ordering` |
| `>` | `Ord` | derived from `cmp` |
| `<=` | `Ord` | derived from `cmp` |
| `>=` | `Ord` | derived from `cmp` |

### Indexing

| Operator | Protocol | Method |
|----------|----------|--------|
| `[]` | `Index` | `fn get(self, index: I) -> T` |
| `[]= ` | `IndexMut` | `fn set(mut self, index: I, value: T)` |

### Not overloaded

- `&&`, `||` — short-circuit logic, not overloadable
- `.` — field access, not overloadable
- `=` — assignment, not overloadable
- `?` — error propagation, not overloadable

## Example

```kero
struct Vec2:
    x: F64
    y: F64

extend Vec2: Add:
    fn add(self, other: Self) -> Self:
        Vec2 { x: self.x + other.x, y: self.y + other.y }

extend Vec2: Mul:
    fn mul(self, scalar: F64) -> Self:
        Vec2 { x: self.x * scalar, y: self.y * scalar }

extend Vec2: Eq:
    fn eq(self, other: Self) -> Bool:
        self.x == other.x and self.y == other.y

# Usage
let a = Vec2 { x: 1.0, y: 2.0 }
let b = Vec2 { x: 3.0, y: 4.0 }
let c = a + b       # Vec2 { x: 4.0, y: 6.0 }
let d = c * 2.0     # Vec2 { x: 8.0, y: 12.0 }
let same = a == b   # false
```

## Key decisions

1. **Operators are protocol methods** — implement `Add`, `Sub`, `Mul`, etc.
2. **No new operators** — only existing symbols can be overloaded
3. **No custom precedence** — operator precedence is fixed by the language
4. **No implicit conversions** — `a + b` requires `a` and `b` to have compatible types
5. **Comparison via `Ord` protocol** — single `cmp` method derives `<`, `>`, `<=`, `>=`
6. **Equality via `Eq` protocol** — `!=` derived from `eq`

## Sources

- Rust ops: https://doc.rust-lang.org/core/ops/
- Carbon operator overloading: http://docs.carbon-lang.dev/proposals/p001144-generic-details-11-operator-overloading.html
- C3 operator overloading: https://c3.handmade.network/blog/p/9019-c3_goes_game_and_maths_friendly_with_operator_overloading
- TC39 operator overloading: https://github.com/littledan/proposal-operator-overloading/blob/master/LANGCOMP.md
