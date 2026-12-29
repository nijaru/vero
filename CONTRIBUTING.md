# Contributing to Vero

Vero is experimental (`0.0.1`) and unreleased. Syntax, standard library APIs,
and compiler internals evolve freely without backward-compatibility shims.

## Prerequisites

- **Rust 1.99+** (with `rustfmt` and `clippy`) to build and test the compiler
  and runtime. Use Python 3.11+ for the verification and sysroot scripts.
- **LLVM 23** (`llvm-link`, `opt`, `clang`,
  `llvm-ar`) for native compilation, running Vero programs, and native tests:
  - **macOS (Homebrew):** `brew install llvm@23`
  - **Linux:** install the LLVM 23 tools and matching Clang. The verifier
    checks `/usr/lib/llvm/23/bin` and `/usr/lib/llvm-23/bin` after `PATH`.

If the LLVM 23 tools are not on `PATH` or in a standard system location, point
`LLVM_BIN_DIR` at the LLVM 23 `bin` directory. The runtime producer also
uses `llvm-nm`, `llvm-objcopy` and `llc`. The full compiler tests also
exercise `llvm-dis` and `llvm-lto2`.

The verifier builds the development sysroot before native tests. To use
`cargo run` for native builds directly, first run
`python3 scripts/build_sysroot.py --out target/vero-sysroot`. Repeat after
changing the runtime. Before running `cargo test --lib` directly, repeat
that command with `--qualification` for the separate test runtime.
For an installed compiler, follow the
[quick start](README.md#quick-start).

## Verification

Start with the quick gate (no LLVM required):

```sh
python3 scripts/verify.py --quick
```

Run broader suites as needed:

```sh
python3 scripts/verify.py                         # Full host suite (macOS arm64 / Linux x86-64)
python3 scripts/verify.py --installed             # Exercise a temporary source install outside the checkout
python3 scripts/verify.py --doctests              # Compile and run Markdown documentation examples
python3 scripts/verify.py --sanitizers            # Native suites under ASan and UBSan
python3 scripts/verify.py --linux --arch amd64    # Linux x86-64 + software Vulkan (Lavapipe)
python3 scripts/verify.py --editors               # Tree-sitter grammar, VS Code, and Zed checks
```

See [tests/README.md](tests/README.md) for suite selection, differential tests,
and GPU qualification details.

## Repository layout

- `src/` — compiler frontend, checker, CLI and LSP, with a shared compiler database in `src/db.rs`
- `src/mir/` — [checked program representation](docs/spec/09-representation-and-tooling.md#one-authoritative-checked-program), lowering and verification
- `src/lower/` and `src/backend/` — specialization, LLVM emission and GPU backends
- `runtime/` — independent native runtime workspace
- `stdlib/` — Vero standard library sources
- `docs/` — public [guide](docs/guide/README.md), [specification](docs/spec/README.md), and [standard library reference](docs/stdlib/README.md)
- `examples/` — public teaching examples
- `tests/` — compiler integration suites, fixtures, and [specimens](tests/specimens/README.md)
- `editors/` — Tree-sitter grammar, Zed extension, and VS Code extension

## Documentation checks

Keep declarations, call sites and editor fixtures in sync. For example,
a generic declaration uses `fn load[T]`, but a call uses `load.[u8](bytes)`.
Check complete programs, not just isolated signatures.

After editing documentation or examples, verify both links and executable code
blocks:

```sh
python3 tests/check_docs.py
python3 scripts/verify.py --doctests
```
