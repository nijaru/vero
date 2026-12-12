# Vero specimens

Seven complete programs exercise the language and library together. Each
directory contains a program and its supporting modules or packages.
The [specification](../spec/README.md) defines the required behavior.
See the [test guide](../../tests/README.md) for executable checks and the
[roadmap](../roadmap.md) for platform coverage.

Fixed page, request arena, and physics table use
[standalone single-file mode](../spec/09-representation-and-tooling.md#project-and-target-selection)
with an explicit `main.vro` target. Log aggregator, streaming processor,
and GPU transpose use one manifest each for their local modules. KV
server exercises a build graph with multiple `vero.toml` manifests.

| Program | What it does |
| --- | --- |
| [Fixed page](fixed-page/README.md) | Decode a bounded binary page into a view of caller storage. |
| [Log aggregator](log-aggregator/README.md) | Tally two files concurrently and recover from refused batch growth. |
| [Request arena](request-arena/README.md) | Reclaim a request tree in bulk and walk a cyclic graph by ID. |
| [Streaming processor](streaming-processor/README.md) | Scan refillable input, charge separately, and resume interrupted output. |
| [Physics table](physics-table/README.md) | Advance columnar rows and compute velocity statistics across targets. |
| [GPU transpose](gpu-transpose/README.md) | Tile a rectangular matrix and wait for asynchronous readback. |
| [KV server](kv-server/README.md) | Serve checksummed requests across package, worker, and C ABI boundaries. |

## Cross-module soundness gates

1. [Scoped visits](streaming-processor/README.md#gate-1-scoped-visits) let a
   continuation read a line and retain an owned projection. A visit's view
   cannot survive the producer's next step.
2. [Projected updates](log-aggregator/README.md#gate-2-projected-updates)
   release the map entry exactly once when `?` leaves its body.
3. [Regional captures](streaming-processor/README.md#gate-3-regional-captures)
   use public method footprints to prove concurrent writes to private fields
   are disjoint.
4. [Device completion](gpu-transpose/README.md#gate-4-device-completion)
   protects a borrowed host buffer until readback reaches quiescence.
