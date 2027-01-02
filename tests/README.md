# Tests

The Rust frontend uses Rust's test harness. Language programs belong in readable
`.vro` fixtures when they need a substantial body or multiple modules; small
accept/reject tables and generated boundary cases can remain beside their assertions.
Use [examples](../examples/README.md) to teach an idiom or a useful program.
Give readers a command, expected output and an edit they can try. The
[specimens](specimens/README.md) explain contracts that span several
features. Keep the smallest reproducer for a bug in the suite that owns the
behavior, even when a larger program exposed it.

## Verify a checkout

Run `--quick` locally before pushing. [GitHub Actions](../.github/workflows/ci.yml)
runs the same check on pull requests and manual dispatch, not on direct pushes.
A newer run cancels the previous one for the same pull request or ref.

The [frontend gate](frontend.rs) truncates small programs and deletes one
Unicode scalar at every boundary. It compares strict parsing with editor
recovery, checks diagnostic spans and formatting stability, and never
runs the mutations. For a local coverage-guided run, the [libFuzzer target](../fuzz/fuzz_targets/frontend.rs)
uses the same [agreement checks](support/frontend.rs) on UTF-8 input.
With `cargo-fuzz` installed, run from the repository root:

```sh
mkdir -p fuzz/corpus/frontend
cp examples/{views,readings}.vro fuzz/corpus/frontend/
cp examples/interpreter/src/parser/lib.vro fuzz/corpus/frontend/parser.vro
cargo +nightly fuzz run --target "$(rustc +nightly -vV | awk '/^host:/ {print $2}')" \
  --dev --sanitizer none frontend -- -runs=20000 -max_len=1024 -seed=42
```

The explicit host target keeps an x86-64 build of cargo-fuzz from selecting
the wrong architecture on Apple Silicon. The corpus evolves between runs.
Replay a saved input by passing its
path after `frontend` instead of the run options. Minimize disagreements
and add them to the owning regression suite. The quick gate needs neither
cargo-fuzz nor a corpus. This command does not test native code or run
a sanitizer.

Run affected suites locally from the repository root. Add checks by change:

| Change | Additional checks |
| --- | --- |
| Cross-cutting or release candidate | Full macOS arm64 and Linux x86-64 runs (`python3 scripts/verify.py` and `--linux`). |
| Ownership, runtime or FFI | [Host and Linux sanitizers](#native-correctness-checks). Only Linux checks leaks. Neither instruments the Rust runtime archive. |
| Lowering or formatting | Run `--suite differential_prop` once. It [checks both versions](#native-correctness-checks). |
| GPU runtime | [Both GPU suites on the target backend](#gpu-qualification). |
| Editor integration | `--editors` to require Tree-sitter, VS Code grammar and Zed checks. |
| Documentation | [Executable examples](#executable-documentation) in addition to the link check in `--quick`. |

```sh
python3 scripts/verify.py --quick                 # No LLVM or native Vero tests
python3 scripts/verify.py                         # Host, including macOS arm64
python3 scripts/verify.py --linux --arch amd64    # Linux x86-64 (default)
python3 scripts/verify.py --linux --suite net_io  # Just the Linux socket tests
python3 scripts/verify.py --sanitizers           # Native executables under ASan and UBSan
python3 scripts/verify.py --linux --sanitizers   # Also check for leaks on Linux
python3 scripts/verify.py --suite differential_prop
python3 scripts/verify.py --installed            # Source install, first run and new package
python3 scripts/verify.py --doctests             # Complete Markdown examples
```

`--quick` runs Rust formatting and Clippy, the link checker, Python tests, the
`frontend` suite and `vero fmt --check` on examples, the standard library,
specimens and test fixtures. A full run replaces the frontend-only test command with
`cargo test --locked`. Use `--suite NAME` on either host or Linux to run
just `tests/NAME.rs`. Use [`--installed`](#compatibility-check) to exercise
the installed CLI outside the checkout.

**Host (macOS or Linux).** Prefer the host for repeated runs: Cargo can
reuse the checkout's build artifacts, and hardware tests exercise the
actual device. See [prerequisites](../CONTRIBUTING.md#prerequisites) for
Rust, LLVM discovery and preparing a sysroot for direct Cargo runs.
The verifier prepares and reuses a matching sysroot automatically.

On macOS, run `brew install llvm@23`. To avoid installing LLVM when its
Homebrew dependencies are already installed, cache the bottle with
`brew fetch llvm@23`, then run `python3 scripts/verify.py --extract-homebrew-llvm`.
The script removes the temporary extraction after the run. Full macOS arm64
tests require Metal. On Macs without a Metal device, use `--cpu-only`
to omit `gpu_gate4` and `gpu_compute`.

**Linux container.** Use `python3 scripts/verify.py --linux --doctests`
for a second platform check or when the host lacks the native tools.
Prefer an x86-64 Linux machine for repeated amd64 runs. Only Python 3 and a running Docker or Podman are needed
on the host. The script builds [the test image](linux/Dockerfile) using cached
layers, mounts the checkout read-only and keeps Cargo output in the disposable
container. It retains `vero-linux-test:amd64` for reuse. On Apple Silicon,
use an engine with x86-64 emulation or select `--arch arm64` for a native
Linux arm64 run; the latter does not verify x86-64. The image selects Mesa
Lavapipe and enables `VERO_TEST_VULKAN` and `VERO_TEST_VULKAN_F64`. These
exercise software Vulkan, not a hardware GPU.

### GPU qualification

Run `--suite gpu_gate4` and `--suite gpu_compute` separately **without
`--linux`** on the target host. Both require Metal by default on macOS
arm64. Set `VERO_TEST_CUDA=1` on Linux to require CUDA or
`VERO_TEST_VULKAN=1` to require Vulkan, never both. Without a required
backend, passing checker tests do not establish device execution.
Unset both variables for container GPU runs. Setting either to `0` still
requests that backend. `--sanitizers` does not run these GPU suites.

To require Vulkan through MoltenVK on Apple silicon, point the loader at
its ICD and set the library path **in the test process**. Cargo can replace
an inherited `DYLD_LIBRARY_PATH`. With Homebrew's `vulkan-loader` and
`molten-vk` installed:

```sh
(
  export VERO_TEST_VULKAN=1
  export VK_DRIVER_FILES="$(brew --prefix molten-vk)/etc/vulkan/icd.d/MoltenVK_icd.json"
  export CARGO_TARGET_AARCH64_APPLE_DARWIN_RUNNER="/usr/bin/env DYLD_LIBRARY_PATH=$(brew --prefix)/lib"
  python3 scripts/verify.py --suite gpu_gate4 &&
    python3 scripts/verify.py --suite gpu_compute
)
```

`cargo test --locked --manifest-path runtime/Cargo.toml -p vero-gpu`
checks partial acquisition, retirement and failed readbacks with an injected
Vulkan driver. It requires no GPU and does not qualify a physical device.

### Editors

Full runs check the [grammar and queries](../editors/README.md)
when Node and Tree-sitter CLI 0.27.3 are available, run the VS Code grammar
test after `npm ci` in `editors/vscode-vero`, and build the Zed adapter
when the Rust `wasm32-wasip2` target is installed. For editor changes, run
`python3 scripts/verify.py --editors` to require all three checks.

## Compatibility check

`--installed` installs a release build and sysroot into a temporary directory
and removes Rust tools from the test `PATH`. It runs the [single-file examples](../examples/README.md#single-file-programs)
and creates a package outside the checkout. It moves the generated greeting
into a submodule, checks both diagnostic locations after a breaking edit,
then restores the signature and runs the tests. Your installed CLI is untouched.

On the host, `--installed` also builds and tests Frequency, Interpreter,
Ledger and Logscope, compares output and checks the ownership information
in Ledger's public API. To investigate older callers, pass a trusted directory:
`python3 scripts/verify.py --installed /path/to/checkout/examples`.
This compatibility mode checks only Ledger and Logscope from that directory.
`--linux --installed` mounts the examples separately and uses the same
compatibility mode, even for the current checkout.

## Native correctness checks

[The differential suite](differential_prop.rs) generates one package with
36 seeded modules. Each case runs in a fresh process at `--opt 0`, `--opt 2`
and again at `--opt 2` after formatting. A Rust oracle checks the computed
sum and complete output trace, including cleanup order. Each run must exit
successfully with empty stderr. The suite also checks formatter idempotence
and diagnostic classes, codes and spans for malformed input. A separate
traversal oracle checks all four optimization levels: a fallible callback
selects each exit at each position, and the trace distinguishes visited,
unvisited and returned owners.

`--sanitizers` runs the ownership, collection, concurrency, network, FFI and
standard library suites listed in [verify.py](../scripts/verify.py). It sets
`VERO_SANITIZE=address,undefined` for native executables and test harnesses.
ASan checks generated memory accesses; Clang instruments C adapters for both
ASan and UBSan. The separately compiled Rust archive and libraries linked by
external hosts are not instrumented. Linux also enables leak detection. The
allocator may return null so tests can exercise allocation refusal.

To isolate a case with an installed LLVM toolchain, run
`python3 scripts/build_sysroot.py --out target/vero-sysroot --sanitize address`
then `VERO_SANITIZE=address cargo test --locked --test drop recursive_scan`.
Sanitized builds use separate sysroot manifests and native artifact cache keys.

### Freestanding AArch64

The [FFI suite](ffi.rs) builds a restricted library without a runtime
sysroot. It checks export selection, changes to imported helpers, implicit
cleanup and rejected services at levels 0 and 2. This runs in the normal
native gate. Sanitizers do not instrument the freestanding archive.

To exercise the [linked image](check_freestanding.py), use LLVM 23, the
active Rust toolchain's `rust-lld` and uv:

```sh
cargo build --locked
uv run --python 3.12 tests/check_freestanding.py --vero target/debug/vero
```

The [platform](freestanding/platform.c) provides startup, stack and the
fault handler. The runner checks ELF imports, entry and sections, runs
the [window](freestanding/src/window/lib.vro) through full, retry,
acknowledgment and recovery in Unicorn, and distinguishes arithmetic
overflow from a normal return. A second link adds a constructor that
the image check must reject. This tests the AArch64 instructions and ABI,
not board initialization, interrupt handling or stack and timing budgets.

## Executable documentation

`python3 scripts/verify.py --doctests` discovers LLVM 23 and runs
`tests/check_doctests.py`. The latter checks complete `vero` fences in the main and examples READMEs, guide, spec,
standard library reference and specimen READMEs. Each program gets a temporary
directory. README programs also run, without arguments or input. Guide programs
must pass `vero fmt --check`. Each `text` fence in the guide gives the expected
stdout of the preceding program. Use
`text,stdin` for input. For a package, start each Vero block with a file
comment like `# src/main.vro`; the runner also runs its tests. Untagged
fragments without `fn main` and examples with ellipsis placeholders are skipped.
Variadic packs such as `...T` are not placeholders.

Use `vero,check` for a check-only example, `vero,run` to require execution,
`vero,reject` to require an `invalid_source` diagnostic without running the
program, and `vero,ignore` for illustrations requiring external context.

## Suites

Use `--suite frontend` for damaged edits and syntax boundaries, `--suite each`
for direct storage traversal and cursor steps, and `--suite adoption` for
range arguments, lending guarantees, public inspection and readback exits.
A syntax tree alone does not establish a provider's lending guarantee.

For the complete list of suites, run `ls tests/*.rs` from the repository root. Each top-level `tests/NAME.rs` is a Cargo test
target (`--suite NAME`). Keep internal backend probes beside the implementation
when a source program cannot expose the invariant.

Suites share `support/` for temporary projects, real compiler builds, output
checks and independently located trap expectations. Individual test names remain
available to Rust's ordinary filtering:

```sh
cargo test --locked --test checker
cargo test --locked --test drop recursive_scan
cargo test --locked --test incremental_lsp
```

See the [tooling specification](../docs/spec/09-representation-and-tooling.md#project-and-target-selection)
for CLI entry points. [Benchmarks](bench.py) measure release binaries.

## Source and expectations

`fixtures/<topic>/` contains source copied into each test's temporary project. The
Rust test supplies required imported modules, inputs and independently specified
expected diagnostics, stdout/stderr and exit status. A module fixture need not have
`main`, and an individual file may depend on siblings installed by its test; do not
assume every fixture is a standalone CLI example.

Keep algorithm/property checks at the cheapest layer exposing the risk. Use native
execution for cleanup order, runtime effects, arithmetic, I/O and other lowering
risks, and dedicated CLI tests for rendered diagnostics and command behavior.
Rejections with multiple possible failures should identify the intended operation,
not merely accept any error with the same broad code. Reuse helpers for mechanics,
not to derive expected behavior from current output or hide unexpected diagnostics.

A fixture move must preserve its program bytes and named regression protection.
Do not replace distinct retention, recovery or ownership cases with one broad
smoke test, or turn unsupported design source into a claimed executable test.
