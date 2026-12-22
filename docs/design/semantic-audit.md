# Semantic Audit and Friction Ledger

Tracks cross-language friction by axis. Use the [constitution](../constitution.md)
to judge every delta, [comparisons](../comparisons.md) for peer tradeoffs, and
the [roadmap](../roadmap.md#active-sprint--days) for active work.

## Rosetta Corpus

| Program | Role | Deciding edits | Sharpest peers |
| --- | --- | --- | --- |
| [Logscope](../../examples/logscope/README.md) / [views](../../examples/views.vro) | CLI text & file pipeline | Swap input source, extract filter, reuse line buffer | Blood, Rust, Go, Zig |
| [Inventory](../../tests/fixtures/inventory/README.md) | Structured data, wire & JSON codec | Change domain error, retry decode without re-reading, bound allocation | Blood, Zig, Rust, Gleam |
| [Readings](../../examples/readings.vro) | Stored callback & module boundary | Add audit sink, change setup vs. call error, transfer to worker | Blood, Koka/Effekt, Rust |
| [netkv](../../tests/fixtures/e2e_apps/netkv.vro) | Concurrent & stateful protocol | Cancel queued work, handle lost ack, enforce no-replay invariant | Bend 2, Go, Austral, Rust |

## Settled Axes

1. **Effects & capabilities (`keep-binary-pure`):** Keep binary `pure` + scoped
   `via` instead of algebraic effect rows. Reopen only if multi-layer services
   show material plumbing friction.
2. **Ownership & views (`Mut[T]` landed):** Keep lexical ownership + `from` +
   `with`, extended with `Mut[T]` (1-element sibling of `MutSpan[T]`) so
   streaming adapters (`std.json.Writer[S]`) borrow sinks cleanly instead of
   owning them and losing them on `?`.
3. **Invariants & verification (`keep-external`):** Keep dependent proof terms
   out of core Vero syntax; keep one authoritative checked program so external
   verifiers can target resolved semantics.
4. **Compact stdlib & orthogonal conversions (`landed`):**
   - Collapsed flag-method families (`find`/`rfind`, `split_once`/`rsplit_once`,
     `trim_*`, `*_atomic`, `create_dir_all`, `Duration.as_*`).
   - Replaced 6 numeric conversions + `popcount` with 3 shape-preserving
     scalar/SIMD methods (`widen[D]()`, `exact[D]()`, `round_to[D]()`),
     compiler-builtin `.or_trap()`, generic `Span[u8].read_le[T]`/`read_be[T]`,
     and single-constructor `Index[N].new(i)`.
   - Kept `slice`/`try_slice` (55 internal-bounds callers vs. 1 untrusted wire
     caller) alongside `xs[i]`/`get(i)` and `+`/`try_add`.

## Friction Ledger

| # | Friction / rule challenged | Surfaced by | Corpus / files | Verdict | Status |
| --- | --- | --- | --- | --- | --- |
| 1 | Rust-cloned flag-method proliferation (`rfind`, `trim_*`, `*_atomic`, `create_dir_all`, `Duration.as_*`) | Go, Python, stdlib audit | `std.text`, `std.fs`, `std.time`, [views.vro](../../examples/views.vro) | `adopt` | landed |
| 2 | Fallible closure ergonomics, `pure own`, and `Box[(...) + Send + Share]` | Blood (`fails`), Koka | [readings.vro](../../examples/readings.vro), `tests/closures.rs`, `tests/erasure.rs` | `adopt` | landed |
| 3 | Coarse binary `pure` vs. explicit fine-grained capabilities (`Fs`/`Net`/`Clock`) | Blood (`needs`), Roc | [logscope](../../examples/logscope/README.md) | `keep-binary-pure` | settled |
| 4 | Numeric conversion twins (`from`/`try_from`/`from_trunc`/`round_from`), `popcount`, 12 `Span[u8].read_*` methods, `Index.from`/`try_from` | Zig, Swift, Rust, Odin | `std.core`, `std.simd`, [inventory wire](../../tests/fixtures/inventory/src/wire/lib.vro) | `adopt` (`widen`/`exact`/`round_to`, `.or_trap()`, `read_le`/`read_be`, `Index.new`) | landed |
| 5 | Owning `json.Writer[S]` losing sinks on `?` and forcing value-threading in JSONL streaming | Rust (`&mut W`), Zig | `std.json`, [logscope](../../examples/logscope/README.md) | `adopt` (`Mut[T]` + borrowing `Writer[S]`) | landed |
| 6 | Protocol invariants & verified lowering beyond ownership/match | Rattle, Bend 2 | [netkv](../../tests/fixtures/e2e_apps/netkv.vro) | `keep-external` | settled |
| 7 | `slice`/`try_slice` vs. static range proofs | Blood refinements, Rattle | [inventory wire](../../tests/fixtures/inventory/src/wire/lib.vro), `stdlib/path.vro` | `keep-pair` (55 internal-bounds callers) | settled |
