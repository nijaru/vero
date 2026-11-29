# Jai Campfire: public-source review

Jai's closed-beta compiler prevents independent rebuilding without beta access.
It does **not** prevent reviewing public Jai application source. This note reviews
[Lucas Meijer's Campfire implementation](https://github.com/lucasmeijer/once-campfire-jai/tree/e56ba63bbcb0ae13db798ed4f68df5fdde188a1e)
at commit `e56ba63bbcb0ae13db798ed4f68df5fdde188a1e` (2026-10-18).
Source was inspected on 2026-10-20; nothing was compiled, executed or benchmarked.

This is an external application review, not a port of this repository's
records/pipeline CLI or shared selection kernel. It supplies concrete lifetime,
cleanup and authoring examples, not a complete Jai specification.

## Resource and authoring choices

All links below pin the reviewed revision.

- **Request arenas and explicit lifetime policy.**
  [The server](https://github.com/lucasmeijer/once-campfire-jai/blob/e56ba63bbcb0ae13db798ed4f68df5fdde188a1e/src/framework/kit/server.jai)
  takes a pooled arena for a request, installs its allocator while processing,
  and resets the arena on release. This bounds a useful lifetime region without
  per-value borrowing annotations. The source also uses `defer` for normal-exit
  cleanup; it is not a language without cleanup. Arena reset alone does not
  release arbitrary foreign handles or unlock mutexes.

- **Transaction cleanup has an early-return constraint.**
  [`writing` and `reading`](https://github.com/lucasmeijer/once-campfire-jai/blob/e56ba63bbcb0ae13db798ed4f68df5fdde188a1e/src/framework/db/database.jai)
  use `for_expansion` to acquire a connection, insert the caller's body, then
  finish the transaction and return the connection. Their comments expressly
  forbid `return` from the body because it would leave the writer/reader held.
  A write-body `break` or `continue` instead reaches completion and commits unless
  failure was recorded. Those are this API's control-flow contracts, not a
  conclusion about every possible Jai resource abstraction.

- **Crash recovery is separate from ordinary cleanup.**
  [`run_guarded`](https://github.com/lucasmeijer/once-campfire-jai/blob/e56ba63bbcb0ae13db798ed4f68df5fdde188a1e/src/runtime/crash/module.jai)
  uses `sigsetjmp`/`siglongjmp`, not stack unwinding. It runs a bounded,
  explicitly registered cleanup stack after a crash. The database registers
  writer rollback, reader return and held-read recovery. The crash module warns
  that unregistered held resources can remain held and heap allocations can
  leak; request-arena memory is reset separately. Source inspection does not
  qualify recovery after arbitrary C-library corruption.

- **Generic row mapping and query arguments use different mechanisms.**
  [Row readers](https://github.com/lucasmeijer/once-campfire-jai/blob/e56ba63bbcb0ae13db798ed4f68df5fdde188a1e/src/framework/db/rows.jai)
  use compile-time struct reflection and generated reader code; cached statements
  validate column names on their first read. [Query arguments](https://github.com/lucasmeijer/once-campfire-jai/blob/e56ba63bbcb0ae13db798ed4f68df5fdde188a1e/src/framework/db/connection.jai)
  instead use heterogeneous `Any` values and runtime type dispatch in
  `bind_argument`; unsupported bindings report SQLite misuse. Compile-time
  generation removes repetitive mapping code without making every SQL/type
  relationship statically checked.

- **Allocation and foreign dependencies are part of the implementation.**
  [`Default_Allocator`](https://github.com/lucasmeijer/once-campfire-jai/blob/e56ba63bbcb0ae13db798ed4f68df5fdde188a1e/src/runtime/Default_Allocator/module.jai)
  routes allocation through glibc. [Dependency building](https://github.com/lucasmeijer/once-campfire-jai/blob/e56ba63bbcb0ae13db798ed4f68df5fdde188a1e/bin/vendor)
  pins vendored C sources, patches Gumbo for arena allocation, and changes
  SQLite build flags. SQLite, Gumbo, yyjson, OpenSSL and zlib perform substantial
  work behind hand-written foreign bindings. These choices prevent attributing
  application throughput to Jai alone.

## Evidence and reproducibility

[`bin/fetch-compiler`](https://github.com/lucasmeijer/once-campfire-jai/blob/e56ba63bbcb0ae13db798ed4f68df5fdde188a1e/bin/fetch-compiler)
pins beta-2-030 and a compiler checksum, but requires a non-public download URL.
The [build script](https://github.com/lucasmeijer/once-campfire-jai/blob/e56ba63bbcb0ae13db798ed4f68df5fdde188a1e/build.jai)
selects Jai's x64 backend for debug and LLVM for release; the
[container route](https://github.com/lucasmeijer/once-campfire-jai/blob/e56ba63bbcb0ae13db798ed4f68df5fdde188a1e/Dockerfile)
is amd64-only.

[Verification PR #11](https://github.com/basecamp/once-campfire-verification/pull/11)
advertises `ghcr.io/lucasmeijer/once-campfire-jai:e56ba63`. Testing that published
image would be a prebuilt-binary route, not an independent rebuild or proof of
source/binary correspondence. The image was not pulled or run here.

The PR's personal-machine throughput figures and the
[pinned README's cloud-VM tables and build times](https://github.com/lucasmeijer/once-campfire-jai/blob/e56ba63bbcb0ae13db798ed4f68df5fdde188a1e/README.md)
are author reports under different conditions. Neither was reproduced. Caches,
SQLite configuration, allocators, threading and foreign libraries differ between
implementations; the reports establish no language-wide ranking.

## Pressure on Vero's design

Ordinary helper extraction and early returns should not require memorizing a
resource wrapper's cleanup exception. This transaction API is a concrete reason
to exercise Vero's existing normal-exit cleanup contract with complete resource
programs. It does not justify claiming Vero recovers from the same crashes:
[Vero traps do not unwind](../../docs/spec/02-ownership-and-borrowing.md#call-preparation-and-exclusive-reservations).

The reflection-driven row mapper is also a useful authoring comparison: explicit
resource contracts should not force repetitive application mapping scaffolding.
Neither observation mandates metaprogramming, signal recovery or a new compiler
feature. No Vero pipeline execution, Jai checker guarantee, soundness proof or
performance advantage follows from this review.
