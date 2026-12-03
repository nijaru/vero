# Query a shortest route

Find a shortest directed path between two stops in a small network:

```sh
cargo run --locked -- run examples/route-query/app -- examples/route-query/connections.txt A E
```

The sample prints `A B D E`. The route through `C` is equally short; the
search visits neighbors in alphabetical order, regardless of file order.

Use one uppercase ASCII letter per stop. Each line is `A B` for a directed
connection from `A` to `B`, or `A` to declare a stop with no connections yet.
Use LF separators; the last line need not end with one. Repeated declarations
and edges are harmless. The CLI accepts graph files up to 4 KiB. It exits 2
for invalid input or an unknown stop, 3 when both stops exist but no route
connects them, and 1 for an I/O error. These cases print no path.

The [parser](network/lib.vro) borrows the file bytes and builds an owned
network. The [search](network/search.vro) borrows that network and returns an
owned `Path`. The result stores node IDs, not references into the file, graph,
or search queue. In the [project test](tests/routes/main.vro), the caller keeps
its first route across a second query and a replacement of the entire network.

IDs also let the parser assemble cycles and shared destinations without
publishing references into records still being built. The search uses one
fixed queue and remembers each node's first parent. A node is marked when
queued, so even a shared destination occupies only one queue slot. This
example does not provide a mutable graph API or safe links between graph nodes.

```sh
cargo run --locked -- test --project examples/route-query/vero.toml
```
