# Compilation Scaling

Status: research complete

## Why It Matters

Kero's compiler must scale to large codebases. Research from TypeScript, F#, and Rust shows how to parallelize and incrementally compile.

## SOTA Approaches

### TypeScript 7 (tsgo) — Parallel type checking

- Compiler rewritten in Go
- Shared-memory parallelism via goroutines
- `--checkers` flag for worker count
- `--builders` for concurrent project-reference builds
- 10x faster than TypeScript 5

### F# Graph-Based Type Checking

- `--test:GraphBasedChecking` flag
- AST-based dependency graph
- Independent files checked in parallel
- Server GC prevents thread-contention bottlenecks

### Mypy — Two-phase parallel approach

- Split into interface and implementation workers
- Interface workers unblock dependency processing 25% faster

### Rust — Incremental compilation

- `rustc` uses query-based incremental compilation
- Per-query caching with dependency tracking
- Refactoring region inference for modularity

### Incremental Bidirectional Typing (PLDI 2025)

- Order maintenance data structures
- Efficient incremental type checking for live editing
- Relevant to language server performance

## Recommendation for Kero

### Phase 1: Single-threaded compiler

Start simple. Get correctness right.

### Phase 2: Incremental compilation

- Query-based architecture (like rustc)
- Cache type-checking results per file
- Invalidate only on dependency change

### Phase 3: Parallel type checking

- Dependency graph from imports
- Independent files checked in parallel
- Interface/implementation split (like mypy)

### Phase 4: Language server integration

- Incremental bidirectional typing for live editing
- Partial type checking (show types even with errors)
- Background compilation

## Sources

- TypeScript 7: https://nerdleveltech.com/typescript-7-native-compiler-tsgo
- F# graph checking: https://devblogs.microsoft.com/dotnet/a-new-fsharp-compiler-feature-graphbased-typechecking/
- Mypy parallel: https://github.com/python/mypy/pull/21119
- Rust incremental: https://rust-lang.github.io/rust-project-goals/2026/incremental-system-rethought.html
- Incremental bidirectional typing: https://par.nsf.gov/servlets/purl/10661567
