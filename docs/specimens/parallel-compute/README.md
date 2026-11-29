# Parallel and Heterogeneous Compute Specimen

**Design-only specimen** exercising [Chapter 8: Concurrency and Unified CPU/GPU/TPU Compute](../../spec/08-concurrency-and-compute.md). Not yet supported by the current compiler.

## Covered contracts

1. **Structured CPU concurrency (`scope` / `spawn`):** `bump_halves` splits a mutable slice into disjoint halves and spawns two `Send` closures borrowing caller stack storage directly. Both tasks are guaranteed to drain before `scope` exits, including when the second spawn returns an error.
2. **Disjoint `region` concurrency:** `Counters` declares pairwise-disjoint `pub region`s so two tasks in a `scope` can mutate `left` and `right` concurrently without a lock or wrapper split.
3. **Portable bulk compute (`portable fn` + `compute.map_reduce`):** `square_scaled` and `energy` run the exact same checked Vero code on `.Cpu` or `.Gpu(g)` with deterministic wrapping arithmetic and explicit scalar capture.
4. **Explicit GPU tile kernel (`kernel[gpu.workgroup]`):** `transpose_tile` stages into padded workgroup scratch, enforces initialization/visibility through a linear `PendingTile` → `b.barrier(pending)` transition, and submits asynchronously with quiescence-tracked ownership (`submit_tiles_async` consumes `src`/`dst`, so dropping `job` cannot reclaim in-flight memory).
