# Higher-Kinded Types

Status: research complete

## What Are HKTs?

Higher-kinded types (HKTs) let you abstract over type constructors — types that take type parameters. For example, `List` is a type constructor (takes `T` and produces `List[T]`). HKTs let you write code that works for any `F[_]` where `F` is a type constructor.

## When Are They Needed?

### Functor/Monad abstractions
```haskell
-- Haskell: map works for any Functor
map :: Functor f => (a -> b) -> f a -> f b
```

This lets you write one `map` implementation that works for `List`, `Option`, `Result`, `Future`, etc.

### Domain modeling (Higher-Kinded Data)
```typescript
// Same data structure, different containers
type Order<F> = {
  id: F<number>
  items: F<List<Item>>
  total: F<number>
}
// F = Identity → stored record
// F = Option → partial UI update
// F = Validation → form input
```

### Effect composition
HKTs enable monad transformers to compose multiple effects:
```haskell
type App = ReaderT Config (StateT AppState IO)
```

### Dataframe abstraction
Unify record types with different containers (values vs columns/vectors).

## When Are They NOT Needed?

- **Simple generic containers** — `List[T]`, `Map[K, V]` work fine with basic generics
- **Protocol-based polymorphism** — Swift's associated types cover most cases
- **Systems programming** — Rust, Zig, Go all lack HKTs and work fine
- **Most production code** — the vast majority of code doesn't need Functor/Monad abstractions

## Tradeoffs of Deferring

### What you lose

1. **Cannot write truly generic container operations** — `map`, `flat_map`, `fold` must be implemented per container type
2. **Cannot abstract over effect composition** — no monad transformers, no generic effect stacking
3. **Cannot express higher-kinded data patterns** — the Order[F] pattern above
4. **Cannot build optics/lens libraries** — these require HKTs

### What you gain (by deferring)

1. **Simpler type system** — HKTs add significant complexity to type inference
2. **Faster compiler** — HKT inference is expensive
3. **Easier to learn** — no `Functor`, `Monad`, `Applicative` concepts
4. **Simpler error messages** — HKT-related errors are notoriously confusing

### Mitigation

Kero can provide most of the value through:
1. **Associated types in protocols** — `type Element` in `Container`
2. **Built-in `map`/`flat_map`** on standard types
3. **Conditional conformance** — `List[T] as Eq where T: Eq`

The only thing you truly can't do without HKTs is write a function generic over "any container that supports map." But in practice, this is rare in systems programming.

## Recommendation

**Defer to v1+. Provide associated types in protocols for v0.**

```kero
# v0: Associated types cover the common case
protocol Container:
    type Element
    fn len(self) -> Int
    fn get(self, index: Int) -> Element

# v1+: Full HKT if needed
# protocol Functor[F[_]]:
#     fn map[A, B](self: F[A], f: fn(A) -> B) -> F[B]
```

## Sources

- HKT practical uses: https://stackoverflow.com/questions/79691336/are-there-practical-applications-of-haskells-higher-kinded-types
- HKT in TypeScript: https://dev.to/gabrielanhaia/higher-kinded-types-in-typescript-4-workarounds
- Higher-Kinded Data: https://ybogomolov.me/higher-kinded-data
- Meta Haxl: https://engineering.fb.com/2014/06/10/web/open-sourcing-haxl-a-library-for-haskell/
- Rust scoped generics: http://ais523.me.uk/blog/scoped-generics.html
