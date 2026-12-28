# Vero specimens

Seven complete programs exercise the language and library together. Most
are executable contract witnesses driven by assertions rather than
interactive applications; the KV specimen is an in-process channel worker
without a network listener. Each
directory contains a program and its supporting modules or packages.
The [specification](../../docs/spec/README.md) defines the required behavior.
See the [test guide](../README.md) for executable checks and
[platform support](../../README.md#platform-support) for target status.

After [installing Vero](../../README.md#quick-start), change into a
specimen’s directory. For fixed page, request arena and physics table,
use `vero check main.vro` and `vero run main.vro` in
[standalone mode](../../docs/spec/09-representation-and-tooling.md#project-and-target-selection).
For the other programs use `vero check` and `vero run` in the directory
containing `vero.toml` (`server` for KV). The log and streaming programs
need the input files shown in their guides. GPU transpose needs a device
backend; the KV server links against zlib.

| Program | What it does |
| --- | --- |
| [Fixed page](fixed-page/README.md) | Decode a bounded binary page into a view of caller storage. |
| [Log aggregator](log-aggregator/README.md) | Tally two files concurrently and report failed map growth. |
| [Request arena](request-arena/README.md) | Reclaim a request tree in bulk and walk a cyclic graph by ID. |
| [Streaming processor](streaming-processor/README.md) | Scan refillable input, charge separately, and resume interrupted output. |
| [Physics table](physics-table/README.md) | Advance columnar rows and compute velocity statistics across targets. |
| [GPU transpose](gpu-transpose/README.md) | Tile a rectangular matrix and wait for asynchronous readback. |
| [KV server](kv-server/README.md) | Check writes with zlib and look up borrowed keys across a package boundary. |

## Cross-module soundness gates

1. [Resumable cursor search](streaming-processor/README.md#gate-1-resumable-cursor-search)
   advances a `Cursor[Result[Str, IoError]]`. Finish using each line before the next read or retain
   an independent projection.
2. [Projected updates](log-aggregator/README.md#gate-2-projected-updates)
   release the map entry exactly once when `?` leaves its body.
3. [Regional captures](streaming-processor/README.md#gate-3-regional-captures)
   use public method footprints to prove concurrent writes to private fields
   are disjoint.
4. [Device completion](gpu-transpose/README.md#gate-4-device-completion)
   protects a borrowed host buffer until readback reaches quiescence.
