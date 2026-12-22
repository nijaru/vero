# Vero

**Proportional complexity for native systems, tools, and data-parallel compute.**

Vero is a compiled general-purpose programming language built on five ideas:

1. **Mutable value semantics and dependent views (`from`).** Functions read by
   default, mutate in place with `mut`, and transfer ownership with `take`.
   Zero-copy views (`Str`, `Span[T]`, `MutSpan[T]`, `Mut[T]`) are checked for
   storage lifetime from public signatures—without named `'a` lifetimes,
   garbage collection, or hidden clones.
2. **Explicit failure and invariants (`T ! E`, `?`, `catch`, `.or_trap()`).**
   Recoverable errors are typed values propagated with `?` or handled with
   `catch`. Broken invariants abort explicitly at the call site with
   `.or_trap()` or `trap()`, never silently hidden behind exceptions or
   ambiguous casts.
3. **Predictable cost and defined numerics.** Copies, allocations, and
   blocking are visible from the interface. Integer arithmetic is checked in
   every build mode, and all scalar and SIMD numeric conversions use three
   shape-preserving methods: `widen[D]()` (statically lossless), `exact[D]()`
   (fallible), and `round_to[D]()` (IEEE rounding).
4. **One authoritative checked program.** Generics check once against their
   declared bounds. People, the LSP, and coding agents read the exact same
   public contract—no inspecting private bodies to predict aliasing, failure,
   or retention.
5. **Unified CPU and GPU compute.** `Simd[T, 1] == T` and `Mask[1] == bool`
   let one formula run across scalars and vectors (`1..=64` lanes) through an
   MLIR/LLVM native backend and Metal, Vulkan/SPIR-V, and CUDA compute paths.

In [hello.vro](examples/hello.vro), `heading` validates UTF-8 and returns a
zero-copy `Str` view backed by `bytes`, or `None` for empty input:

```vero
fn heading(bytes: Span[u8]) -> Str? ! Utf8Error from bytes {
    let text = Str.try_from_bytes(bytes)?
    if text.is_empty() {
        return None
    }
    Some(text)
}

fn main() {
    let title = heading(b"Vero") catch _ => None
    print(title ?? "Untitled")?
}
```

Vero `0.0.1` is experimental and unreleased. Until the first release, syntax,
libraries, and tooling change freely without [backward compatibility](docs/roadmap.md#compatibility).

## Install and run

Checking, formatting, inspection, and test discovery require only Rust 1.99+
and Cargo (no LLVM):

```sh
git clone https://github.com/nijaru/vero.git
cd vero
cargo install --locked --path .
vero check examples/hello.vro
```

For native builds, runs, and tests, install **LLVM 23** with MLIR
(`mlir-translate`, `llvm-link`, `opt`, `clang`, `llvm-ar`) on `PATH` or point
`LLVM_BIN_DIR` at its `bin` directory:

- macOS (Homebrew): `brew install llvm@23`
- Gentoo: `llvm-core/mlir:23` alongside LLVM and Clang 23
- Debian (LLVM 23 apt repo): `mlir-23-tools` alongside Clang and LLVM 23

Run the example from the repository root:

```sh
vero run examples/hello.vro
```

Start with [Learn Vero](docs/guide/README.md) or browse the
[examples](examples/README.md).

## Work on a package

`vero init demo` creates an executable package with a test. To exercise a
multi-module package from the repository root:

```sh
cd examples/ledger
vero check src/store
vero check --all
vero test
vero fmt --check
vero inspect --public src
vero build --opt 0
vero run -- deposit:1250 lunch:-475
```

- `vero check src/store` checks one module and its imports; `--all` checks
  unimported modules too.
- `vero inspect --public src` prints the package's public interface;
  `--api` emits versioned JSON for tools and agents.
- `vero build --opt 0` skips native optimizations; default is `--opt 2`.
- `vero lsp` serves completion, navigation, diagnostics, and rename over
  stdio ([editor setup](editors/README.md)).

For larger programs, see [Logscope](examples/logscope/README.md) (concurrent
log aggregation with table and streaming JSON output),
[KV server](docs/specimens/kv-server/README.md) (scoped tasks, channels, C
FFI), and [Physics table](docs/specimens/physics-table/README.md) (columnar
CPU/GPU compute).

## Platform status

| Target | Status |
| --- | --- |
| Native CPU: macOS arm64, Linux x86-64 | Qualified with LLVM 23. |
| Metal (Apple Silicon) | Tested on hardware. |
| Vulkan (Linux) | Tested with Mesa Lavapipe (software). |
| CUDA and hardware Vulkan | Experimental; not hardware-qualified. |

See [qualification](docs/qualification.md#implementation-and-qualification) for
exact suites and limits.

## Documentation

- [Documentation map](docs/README.md) — thesis, spec, standard library, and
  active design proposals.
- [Language specification](docs/spec/README.md) — authoritative semantics.
- [Standard library](docs/stdlib.md) — module contracts, costs, and failure
  behavior.
- [Language constitution](docs/constitution.md) — design principles and how
  trade-offs are judged.
- [Test guide](tests/README.md) — start with `python3 scripts/verify.py --quick`
  (no LLVM required).
