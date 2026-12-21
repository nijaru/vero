# Semantic Audit and Friction Ledger

This document organizes cross-language comparisons by **axis** rather than
by one-off workload chronicles. Historical measurements and pre-Design-11
experiments remain in [comparisons](../comparisons.md). Use the
[constitution](../constitution.md) to judge every delta, and the
[roadmap](../roadmap.md#active-sprint--days) for active implementation
order.

## Rosetta Corpus

Evaluate semantic changes and library simplifications on four existing
programs plus realistic edits, rather than inventing isolated snippets:

| Program | Role | Deciding edits | Sharpest peers |
| --- | --- | --- | --- |
| [Logscope](../../examples/logscope/README.md) / [views](../../examples/views.vro) | CLI text & file pipeline | Swap input source, extract filter, reuse line buffer | Blood (Anomaly), Rust, Go, Zig |
| [Inventory](../../tests/fixtures/inventory/README.md) | Structured data, wire & JSON codec | Change domain error, retry decode without re-reading, bound allocation | Blood (Anomaly), Zig, Rust, Gleam |
| [Readings](next.md#retain-the-scoring-rule) | Stored callback & module boundary | Add audit sink, change setup vs. call error, transfer to worker | Blood (Anomaly), Koka/Effekt, Rust |
| [Spooler](spool.md) / [netkv](../../tests/fixtures/e2e_apps/netkv.vro) | Concurrent & stateful protocol | Cancel queued work, handle lost ack, enforce no-replay invariant | Bend 2, Go, Austral, Rust |

## Semantic Audit by Axis

### 1. Effects, capabilities, and error boundaries

**Peers:** Blood (Anomaly) (`needs`/`fails` typed effects and explicit
services `Fs`/`Net`/`Tasks`/`Arena`), Koka/Effekt (algebraic effect rows
and handlers), Zig (error unions), Go (explicit error values).

- **Where Vero holds up:** Separating fallible declaration headers
  (`-> T ! E`) from `Result[T, E]` in callback types makes setup failure vs.
  invocation failure legible at the boundary without runtime handler
  dispatch. Explicit `pure` / `via` keeps call cost predictable.
- **Where Blood challenges Vero:** Blood makes external capabilities
  (`Fs`, `Net`, `Arena`) first-class in signatures via `needs`, so testing
  or sandboxing a library does not require manually plumbing custom traits
  through every intermediate function. Vero's `pure` rejects I/O, which is
  binary (all or nothing), rather than distinguishing "needs clock" from
  "needs filesystem".
- **Verdict (`keep-binary-pure`):** Do **not** adopt general algebraic
  effect handlers or a `needs Fs`/`Net`/`Clock` effect-row system. On
  `logscope` and `readings`, `pure` + `via` already prevents ambient I/O
  in pure cores and constrains wrappers to caller-supplied callbacks, while
  ordinary I/O boundaries (`Pull`, `Write`, `Sender`, `Box[pure own ...]`)
  are already parameterized without duplicating the type system with effect
  polymorphism. Reopen only if a multi-package service shows material
  plumbing friction across >3 intermediate layers that `pure` + `via`
  cannot absorb.

### 2. Ownership, views, and bounds

**Peers:** Blood (Anomaly) (zero `unsafe`, lexical ownership, value
semantics, refinement types), Hylo (projections/subscripts), Mojo
(origins), Goose (data stacks), Rust (borrowing/lifetimes).

- **Where Vero holds up:** Explicit `from` return dependencies and `with`
  projected bindings avoid Rust's lifetime parameter syntax while still
  rejecting dangling views and double-borrows across modules. Unlike Goose's
  data-stack model (which broke generic `swap` on two resizable buffers),
  Vero puts constant-cost ownership transfer directly on `Text`/`List`.
- **Where Blood challenges Vero:** Blood uses refinement types to prove
  slice and index bounds statically and eliminate runtime checks, whereas
  Vero duplicates trapping and fallible APIs (`slice`/`try_slice`,
  `read_u16_le`/`try_read_u16_le`, `read_u32_le`/`try_read_u32_le`,
  `read_u64_le`/`try_read_u64_le`). Vero already has bounded `Index[N]` in
  [`std.compute`](../stdlib/compute.md).
- **Verdict:** Keep lexical ownership + `from` + `with`. Track whether
  lightweight bounded indices (generalizing `Index[N]` or range proofs) can
  eventually replace `try_*` indexing pairs without imposing theorem-proving
  friction on ordinary code.

### 3. Invariants, proof-carrying contracts, and verified lowering

**Peers:** **Rattle** (`anthropics/rattle` — Rust-like syntax with
`requires`/`ensures` contracts, dependent bounds, Polonius-style borrow
checking, and AnTT backend refinement down to an x86-64/Linux model; see
[correctness.md](correctness.md#what-rattle-changes-about-the-comparison)
and [foundations.md](foundations.md)), **Bend 2** (`law` / `proof` /
`--verdict` with Lean-checked BendTT kernel), Austral (linear resources).

- **Where Vero holds up:** Exhaustive matching, single ownership, and
  explicit `with`/defer cleanup cover memory safety and resource release
  without dependent-type proof obligations in everyday code.
- **Where Rattle and Bend 2 challenge Vero:**
  - **Bend 2** showed on the [spooler model](../comparisons.md#which-mistakes-did-bend-2-catch)
    that ownership and exhaustive `match` cannot prevent logical protocol
    bugs (such as replaying a job after an ambiguous acknowledgement).
  - **Rattle** pushes further: `requires`/`ensures` + AnTT eliminates
    runtime bounds checks (`Vec::at`), puts the borrow checker and proof
    generator *outside* the trusted base, and proves MIR-to-x86-64
    refinement. Its real lesson for Vero (detailed in
    [correctness.md](correctness.md#where-a-vero-guarantee-could-be-lost))
    is **where meaning lives**: source-to-MIR elaboration and contract
    interpretation still matter, and an unproved build provides no safety
    guarantee.
- **Verdict:** Keep dependent types and proof terms out of core Vero syntax
  (too heavy for proportional complexity in ordinary code). Instead:
  1. Keep [one authoritative checked program](../spec/09-representation-and-tooling.md#one-authoritative-checked-program)
     so future translation validation or proof certificates can target a
     single resolved semantics rather than a second checker.
  2. Keep `pure` protocol cores cleanly extractable so logical invariants
     can be checked externally.

### 4. Standard library surface area

**Peers:** Go (`strings.Cut`, compact stdlib), Python (`split(maxsplit=...)`,
`partition`), Zig (iterator `.rest()`), Rust (large method catalog).

Vero has **named arguments with defaults** (`lines(crlf: true)`,
`load(order: .Relaxed)`, `read(max_bytes: ...)`), yet parts of the standard
library copied Rust's method-per-flag catalog verbatim:

| Family | Current Vero surface | True contract split vs. duplicate | Proposed consolidation |
| --- | --- | --- | --- |
| Text search | `find(needle)`, `rfind(needle)` | Same return type (`int?`); differs only in direction | `find(needle, reverse: bool = false)` |
| Text single split | `split_once(sep)`, `rsplit_once(sep)` | Distinct from `split` (returns `(Str, Str)?` vs. lazy `Each[Str]` cursor), but `split_once`/`rsplit_once` differ only in direction | `split_once(sep, reverse: bool = false)` (or `cut(sep, reverse: bool = false)`) |
| Text trimming | `trim`, `trim_start`, `trim_end`, `trim_ascii` | Same return type (`Str from self`); differs only in side and charset | `trim(start: bool = true, end: bool = true, ascii: bool = false)` or `trim(side: TrimSide = .Both, ascii: bool = false)` |
| File writes | `write`, `write_bytes`, `write_atomic`, `write_bytes_atomic` | `Str` vs. `Span[u8]` is a type split; atomic vs. direct is a flag | `write(path, text, atomic: bool = false)` and `write_bytes(path, data, atomic: bool = false)` |
| Directory creation | `create_dir`, `create_dir_all` | Same signature (`void ! IoError`); differs only in creating parents | `create_dir(path, parents: bool = false)` |
| Duration accessors | `as_ns -> u64`, `as_ms -> u64`, `as_us -> int`, `as_secs -> int` | Inconsistent return types across the same family | Unify return type across all `Duration.as_*` |

*Note on `split` vs. `split_once`:* In a statically typed language without
dependent return types, `split(sep)` (lazy `Each[Str]` cursor, zero
allocation) and `split_once(sep)` / `cut(sep)` (`(Str, Str)?` pair) are
genuinely different contracts — the same reason Go 1.18 added `strings.Cut`
alongside `strings.SplitN`, and Rust added `split_once` alongside `splitn`.
The slop is duplicating `split_once` + `rsplit_once`, `find` + `rfind`, and
four `trim*` methods when Vero already supports named default arguments.

### 5. Compilation and incremental feedback

**Peers:** Blood (Anomaly) (SQLite content-addressed definitions, ms
incremental rechecks), Go, Zig, Rust (`rust-analyzer`).

- **Where Vero holds up:** One authoritative checked program with <16 ms
  p90 target on three-package incremental edits.
- **Where Blood challenges Vero:** Definition-level content addressing
  avoids file-level recompilation cascades when a sibling function changes.
  Keep this as a benchmark for Vero's local cache milestone, not a syntax
  change.

## Active Friction Ledger

Actionable deltas driving upcoming work. Close and archive rows once landed.

| # | Friction / rule challenged | Surfaced by | Corpus / files | Verdict | Status |
| --- | --- | --- | --- | --- | --- |
| 1 | Rust-cloned method proliferation (`rfind`, `rsplit_once`, `trim_*`, `*_atomic`, `create_dir_all`, `Duration.as_*` type mismatch) | Go, Python, stdlib audit | `std.text`, `std.fs`, `std.time`, [views.vro](../../examples/views.vro) | `adopt` | landed |
| 2 | Fallible closure ergonomics, `pure own`, and `Box[(...) + Send + Share]` after `9cb47f8` | Blood (`fails`), Koka, Readings | [readings](next.md#retain-the-scoring-rule), `tests/closures.rs`, `tests/erasure.rs` | `adopt` | landed |
| 3 | Coarse binary `pure` vs. explicit fine-grained capabilities (`Fs`/`Net`/`Clock`) | Blood (`needs`), Roc | [logscope](../../examples/logscope/README.md), [readings](next.md#retain-the-scoring-rule) | `keep-binary-pure` | settled |
| 4 | `slice`/`try_slice` & `read_*`/`try_read_*` duplication vs. static bounds | Blood refinements, Rattle `requires`, Vero `Index[N]` | [inventory wire](../../tests/fixtures/inventory/src/wire/lib.vro) | `defer` | open |
| 5 | Protocol invariants & verified lowering beyond ownership/match | Rattle (AnTT/MIR refinement), Bend 2 (`law`/`--verdict`) | [spooler](spool.md), [correctness.md](correctness.md#what-rattle-changes-about-the-comparison) | `keep-external` | settled |
