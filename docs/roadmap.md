# Vero roadmap

Vero is experimental and unreleased (`0.0.x`). See
[qualification](qualification.md#tested-targets) for verified host and device
support and [release criteria](#what-would-make-v001-ready) for `v0.0.1`.

## Current priorities

Prioritize soundness bugs, wrong results, and lost cleanup first. Next,
prioritize changes that simplify the language, remove duplicated APIs, or
unlock complete applications. Feature counts and microbenchmarks are not
completion criteria.

### Engineering roadmap · months

| Milestone | Completion criteria |
| --- | --- |
| **Core language & checked program** | One authoritative checked program drives checking, MLIR/LLVM native lowering, GPU backends, `vero lsp`, and `vero inspect --api`. |
| **Compact, orthogonal stdlib** | Remove duplicated method families and compiler exceptions; validate contracts on real multi-module applications (search, codecs, JSON, services). |
| **Native preview (`v0.0.1`)** | Meet all [v0.0.1 release checks](#what-would-make-v001-ready) on macOS arm64 and Linux x86-64 with LLVM 23. |
| **Self-hosting (deferred)** | Long-term target after native preview stabilizes: migrate stdlib, compiler, and runtime boundaries one at a time with differential checks. |

## Active sprint · days

### Recently landed

- **Unified numeric conversions & twin cleanup:** Replaced 6 numeric conversion
  methods (`from`, `try_from`, `from_trunc`, `try_from_trunc`, `round_from`,
  old `widen`) and `popcount` with 3 shape-preserving scalar/SIMD methods
  (`widen[D]()`, `exact[D]()`, `round_to[D]()`), lifted `trunc`/`floor`/`ceil`/
  `round` to float SIMD with MLIR fusion, fixed host `usize::BITS` coupling via
  portable 32/64-bit `widen`, added compiler-builtin `.or_trap()` (exact caller
  trap span on `Result`/`Option`), collapsed 12 `Span[u8]` endian reads into
  generic `read_le[T]`/`read_be[T]` (ints + floats), and unified
  `Index[N].from`/`try_from` into `Index[N].new(i)` + `Index[N].widen[int]()`.
- **Single-place mutable view `Mut[T]` & borrowing `json.Writer[S]`:** Added
  `Mut[T]` (affine, non-`Storable`, `from`, LLVM `noalias`) and refactored
  `std.json.Writer[S]` into a borrowing `view struct`—eliminating `into_inner()`,
  sink loss on `?`, and value-threading across recursive JSONL serializers.
- **Portable SIMD & native codegen:** `Simd[T, 1] == T`, `Mask[1] == bool`,
  lane comparisons, same-lane scalar broadcast, `load_partial`, combined vector
  overflow checks for 128/256-bit lane additions, per-module MLIR CGU `.o`
  caching (`.vero-cache/v1/cgu/`), and cached direct linker invocation.
- **Stdlib surface consolidation:** Collapsed Rust-style flag-method families
  (`find`/`rfind`, `split_once`/`rsplit_once`, `trim_*`, `*_atomic`,
  `create_dir_all`, `Duration.as_*`) using Vero's named default arguments.

### Next up

| Stage | Goal |
| --- | --- |
| **P1 · Profile & optimize hot paths** | Profile JSON parsing, traversal, and dense JSONL output separately; fix measured bottlenecks in lowering without weakening safety or cleanup. |
| **P2 · Remaining SIMD & API open items** | Drive proven-length `chunks`/`chunks_mut`, `preferred_width`, and sequence destination transforms ([design/simd.md](design/simd.md), [design/api-audit.md](design/api-audit.md)) from real callers. |
| **P3 · First-use guide & edit loop** | Walk [Learn Vero](guide/README.md) from source install through cross-module edits, rejected-edit diagnostics, and LSP workflows. |
| **P4 · `v0.0.1` qualification** | Complete all [release checks](#what-would-make-v001-ready) on clean macOS arm64 and Linux x86-64 hosts. |

Defer self-hosting, package registry, broader regex/compression crates, and new
GPU backends until after the native preview.

## Language design review

Four cross-module gates verify that public signatures supply everything needed
to check callers without inspecting private bodies:

| Gate | Must work | Must be rejected |
| --- | --- | --- |
| [Refillable traversal](design-witnesses.md#gate-1-refillable-each-visits) | Return an owned projection and resume right after the match. | Retain a view into a buffer the next visit can reuse. |
| [Yielded mutation](design-witnesses.md#gate-2-early-exit-through-a-yielded-map-entry) | Keep completed writes on `?` and run caller cleanup before accessor cleanup, once. | Reuse the parent while its yielded place is exclusively borrowed. |
| [Regional tasks](design-witnesses.md#gate-3-regional-access-through-task-drain) | Access disjoint regions concurrently and drain admitted work on refusal. | Write a region still read by a task, including through a forwarded callback. |
| [Device completion](design-witnesses.md#gate-4-gpu-access-through-quiescence) | Use disjoint lanes and keep device storage live until quiescence. | Hide a conflicting access in a helper or recycle storage when a handle drops. |

## What would make v0.0.1 ready?

Before tagging a candidate on macOS arm64 and Linux x86-64 (LLVM 23):

- Verify source install outside the checkout: check, format, run a single file,
  and create/test a multi-module package using the stdlib.
- Walk the [guide](guide/README.md) end to end, including extracting a helper,
  triggering a rejected edit, repairing it, and matching fresh vs. cached builds.
- Pass all host, sanitizer (`VERO_SANITIZE=address,undefined`), doctest, link,
  and LSP suites with zero known safe-code soundness bugs or lost cleanups.
- Record reproducible measurements (build time, runtime, peak memory, stripped
  binary size) for search and JSON workloads with safety settings and host
  details stated explicitly.

## Compatibility

There is no backward-compatibility commitment before `v0.0.1`. Update callers,
tests, and docs together and delete obsolete APIs rather than keeping aliases.
Once `v0.0.1` ships, subsequent `0.0.x` updates will document breaking changes
and migrations while prioritizing soundness fixes.
