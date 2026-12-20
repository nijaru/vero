# Map updates

[Standard library](../stdlib.md)

## `std.map`

```vero
fn set[K: Key, V: Copy](mut self: Map[K, V] <= value item, query: K.Query, item: V) -> ! AllocationError
```

Use [`insert`](collections.md#map-entries) when you own the key and value.
Call `orders.set(id, value)?` on a writable map. The prelude supplies
`Map`, so no import is needed. An explicit `import std.map.set` also
allows `set(mut orders, id, value)?`. These are [two calls to the same
declaration](../spec/01-syntax-and-modules.md#bindings-and-declarations).

The map determines the query type. For every built-in integer key,
`K.Query` is that same integer type. For `Text`, it is `Str`. The
`Key` trait is sealed; custom hashable types still use the ordinary
[map operations](collections.md#map-entries).

```vero
fn main() {
    var orders = Map[u64, int].new()
    orders.set(42, 3)?
    orders.set(42, 5)?
    assert(orders.get(42) == Some(5))
}
```

A hit changes the value without allocating or changing the key's
position. A text hit keeps the original key. A text miss copies the
query into independent text before insertion. Neither key allocation
nor table growth changes the map on refusal. The caller can reuse
the input buffer after the call.

A generic helper can read and update with the same query. The map
determines `K` before the query is checked, so an integer literal in
the second call below is checked as a `u64`.

```vero
import std.map.Key
import std.mem.AllocationError

fn replace[K: Key](mut rows: Map[K, int], id: K.Query, value: int) -> int? ! AllocationError {
    let previous = rows.get(id)
    rows.set(id, value)?
    previous
}

fn main() {
    var names = Map[Text, int].new()
    var orders = Map[u64, int].new()
    assert(replace(mut names, "Lima", 4)? == None)
    assert(replace(mut orders, 42, 3)? == None)
    assert(replace(mut orders, 42, 5)? == Some(3))
}
```

The [word counter](../../examples/frequency/src/lib.vro) borrows an existing
count with [`entry(word)`](collections.md#map-entries) and checks for overflow before
assigning. On a miss it calls `insert(text(word)?, 1)?`.
`set` would check for an existing key again before copying the word.
