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

## Move a bike between stops

The [trip example](trips/main.vro) keeps bikes in a separate fleet indexed by
stop. It finds a path first, then lends the two docks to a helper:

```vero
let (departure, arrival) = fleet.stops.view_mut().get_pair_mut(start, goal).unwrap()
move_bike(departure, arrival)?
```

The controller has already checked that the stops differ, and stop IDs are
bounded by the fleet's 26 slots. `get_pair_mut` checks both indices and
returns the two references in requested order, including on a trip from C
to A. `move_bike` works with two docks, not the fleet or its index scheme.
It moves the bike and its owned service tag only after checking the
arrival dock; it doesn't replace a bike parked there.

The scenario checks same-stop, unreachable, occupied-dock and no-bike
refusals. It keeps the first route across a second trip with the same bike.
Trips update the fleet, not the topology. The [Rust control](../../comparisons/rust/controls/stop_pair.rs)
exercises the dock update through `get_disjoint_mut`, which also supports
larger sets and ranges. Sequential updates are fine when the caller keeps the
transfer logic inline. Extracting this helper needs both borrows at once; a
`start != goal` guard doesn't prove ordinary indexed borrows disjoint in Vero
or Rust.

```sh
cargo run --locked -- test --project examples/route-query/vero.toml
```

Both declared tests exit zero without report output.
