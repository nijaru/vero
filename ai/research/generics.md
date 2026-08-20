# Generics Design

Status: absorbed into [spec/syntax.md §Generics](../../docs/spec/syntax.md#generics)

## Models Compared

### Rust: `<>` angle brackets

```rust
fn foo<T: Clone + Debug>(x: T) -> T { ... }
fn bar<T>(x: T) -> T where T: Clone + Debug { ... }
```

- Most widely known generics syntax
- `<>` conflicts with HTML/XML in editors — causes parsing issues
- `where` clauses scale better than inline bounds
- Const generics: `fn foo<const N: usize>(...)`
- No variadic generics yet (hard problem)

### Mojo: `[]` square brackets (compile-time parameters)

```mojo
def count_above[T: Comparable & Copyable, threshold: T](values: List[T]) -> Int:
```

- Distinct from runtime `()` — clear compile-time vs runtime distinction
- Kero already uses this: `Vec[F32]`
- Supports value parameters (like const generics)
- `where` clause for complex constraints

### Swift: Associated types

```swift
protocol Collection {
    associatedtype Element
    // ...
}
// Primary associated types (SE-0358):
protocol Collection<Element> { ... }
```

- No generic protocols — uses associated types instead
- Primary associated types provide `<>` sugar
- Type erasure for existentials (`any Collection`)
- More complex mental model than simple generics

## Kero's Current State

Uses `[]` square brackets (matching Mojo). No specification for:
- Higher-kinded types
- Associated types
- Generic protocols
- Value parameters
- Variadic generics
- `where` clauses

## Recommendation

**Mojo-style `[]` with `where` clauses. Simple model first.**

```kero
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

# Value parameters (comptime)
fn process[data: Bytes, N: Int](buffer: [Byte; N]):
    ...

# Generic protocols (defer to v1)
# For v0, protocols are not parameterized.
# Use associated types where needed:
protocol Container:
    type Element
    fn len(self) -> Int
    fn get(self, index: Int) -> Element
```

### Higher-kinded types: defer to v1+

Higher-kinded types (`Functor`, `Monad`) are powerful but add significant complexity. Kero's target audience (systems programmers, researchers) doesn't need them for v0. Defer.

### Associated types: yes, minimal

Use `type Element` inside protocols. This is simpler than Swift's full associated type model and covers the common case.

### Variadic generics: defer

Hard problem. Rust has been working on it for years. Not needed for v0.

## Sources

- Rust generics: https://internals.rust-lang.org/t/cleaner-syntax-for-generics/18077
- Mojo parameters: https://mojolang.org/docs/manual/parameters/
- Mojo generics: https://mojolang.org/docs/manual/generics/
- Swift primary associated types: https://github.com/swiftlang/swift-evolution/blob/main/proposals/0358-primary-associated-types-in-stdlib.md
- Swift generics manifesto: https://github.com/swiftlang/swift/blob/main/docs/GenericsManifesto.md
