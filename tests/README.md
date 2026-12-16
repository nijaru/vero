# Tests

The Rust frontend uses Rust's test harness. Language programs belong in readable
`.vro` fixtures when they need a substantial body or multiple modules; small
accept/reject tables and generated boundary cases can remain beside their assertions.
Use [examples](../examples/README.md) to teach an idiom or a useful program.
Give readers a command, expected output and an edit they can try. The
[specimens](../docs/specimens/README.md) explain contracts that span several
features. Keep the smallest reproducer for a bug in the suite that owns the
behavior, even when a larger program exposed it.

## Verify a checkout

Run `--quick` locally before pushing. [GitHub Actions](../.github/workflows/ci.yml)
runs the same check on pull requests and manual dispatch, not on direct pushes.
A newer run cancels the previous one for the same pull request or ref.

Run the affected suites locally. Use the full macOS and Linux checks for
cross-cutting changes and before release. Run `--sanitizers` for ownership,
runtime or FFI changes and `--suite differential_prop` for lowering or
formatting changes. Run these commands from the repository root:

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

`--quick` runs Rust formatting and Clippy, the link checker and its tests, the
`frontend` suite and `vero fmt --check` on examples, the standard library
and specimens. A full run replaces the frontend-only test command with
`cargo test --locked`. Use `--suite NAME` on either host or Linux to run
just `tests/NAME.rs`. On either host, `--installed` installs a
release build into a temporary directory, runs the README example and
tests a new package outside the checkout. It leaves your installed CLI alone.

**Host.** Use stable Rust with rustfmt and Clippy and the [native build tools](../README.md).
Set `LLVM_BIN_DIR` to the LLVM 23 `bin` directory or put its tools on `PATH`.
Native builds use `mlir-translate` and `clang`, plus `llvm-link`
above `--opt 0`, `opt` to prepare an uncached optimized runtime and `llvm-ar`
for libraries. The full verification toolchain includes all five.
The script also checks `/opt/homebrew/opt/{llvm@23,llvm}/bin`,
`/usr/lib/llvm/23/bin` and `/usr/lib/llvm-23/bin`.

On macOS, run `brew install llvm@23`. To avoid installing LLVM when its
Homebrew dependencies are already installed, cache the bottle with
`brew fetch llvm@23`, then run `python3 scripts/verify.py --extract-homebrew-llvm`.
The script removes the temporary extraction after the run. Full macOS arm64
tests require Metal. On Macs without a Metal device, use `--cpu-only`
to omit `gpu_gate4` and `gpu_compute`.

**Linux container.** Only Python 3 and a running Docker or Podman are needed
on the host. The script builds [the test image](linux/Dockerfile) using cached
layers, mounts the checkout read-only and keeps Cargo output in the disposable
container. It retains `vero-linux-test:amd64` for reuse. On Apple Silicon,
use an engine with x86-64 emulation or select `--arch arm64` for a native
Linux arm64 run; the latter does not verify x86-64. The image selects Mesa
Lavapipe and enables `VERO_TEST_VULKAN` and `VERO_TEST_VULKAN_F64`. These
exercise software Vulkan, not a hardware GPU.

**GPU qualification.** Run `--suite gpu_gate4` and `--suite gpu_compute`
separately on the target host. Both require Metal by default on macOS
arm64. Set `VERO_TEST_CUDA=1` on Linux to require CUDA or
`VERO_TEST_VULKAN=1` to require Vulkan, never both. Without a required
backend, passing checker tests do not establish device execution.
`--sanitizers` does not run these GPU suites.

**Editors.** Full runs check the [grammar and queries](../editors/README.md)
when Node and Tree-sitter CLI 0.27.2 are available and build the Zed adapter
when the Rust `wasm32-wasip2` target is installed. For editor changes, run
`python3 scripts/verify.py --editors` to require both checks.

## Compatibility check

`--installed` builds Ledger and Logscope from the current checkout with
the installed compiler. It runs their tests, compares output and checks
the ownership information in Ledger's public API. Update these checks
alongside intentional changes.

To investigate an older caller, pass a trusted examples directory:
`python3 scripts/verify.py --installed /path/to/checkout/examples`.
This is optional until the first release. Then use the published examples
as the [baseline](../docs/roadmap.md#compatibility).

## Native correctness checks

[The differential suite](differential_prop.rs) generates one package with
36 seeded modules. Each case runs in a fresh process at `--opt 0`, `--opt 2`
and again at `--opt 2` after formatting. A Rust oracle checks the computed
sum and complete output trace, including cleanup order. Each run must exit
successfully with empty stderr. The suite also checks formatter idempotence
and diagnostic classes, codes and spans for malformed input.

`--sanitizers` runs the ownership, collection, concurrency, network, FFI and
standard library suites listed in [verify.py](../scripts/verify.py). It sets
`VERO_SANITIZE=address,undefined` for native executables and test harnesses.
ASan checks generated memory accesses; Clang instruments C adapters for both
ASan and UBSan. The separately compiled Rust archive and libraries linked by
external hosts are not instrumented. Linux also enables leak detection. The
allocator may return null so tests can exercise allocation refusal.

To isolate a case with an installed LLVM toolchain, run
`VERO_SANITIZE=address cargo test --locked --test drop recursive_scan`.
Sanitized builds use separate runtime and native artifact cache keys.

## Executable documentation

`python3 tests/check_doctests.py` (or `python3 scripts/verify.py --doctests`)
checks complete `vero` fences in the main and examples READMEs, guide, spec,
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

Each top-level Rust file is a Cargo test target. The main suites are:

- Checker, ownership, and views: `checker.rs`, `generics.rs`, `drop.rs`,
  `span_reborrow.rs`, `regions.rs`, `accessors.rs`, `nested_accessors.rs`,
  `closures.rs`, `callback_methods.rs`, `opaque.rs`, `erasure.rs`.
- Collections and data: `arena_list.rs`, `deque.rs`, `table.rs`, `pool.rs`,
  `map_gate2.rs`, `each.rs`, `stress_fixes.rs`, `ergonomics.rs`.
- Hosted standard library and concurrency: `stdlib_modules.rs`, `io.rs`,
  `fs_atomic.rs`, `append_journal.rs`, `dir_entries.rs`, `process_stream.rs`,
  `sync_time.rs`, `scope_gate3.rs`, `mutex_channel.rs`, `net_io.rs`,
  `text_set_env.rs`, `json.rs`, `json_codec.rs`, `json_fields.rs`,
  `json_patch.rs`, `inventory.rs`.
- Compute and GPU: `compute_foundation.rs`, `compute.rs`, `gpu_gate4.rs`,
  `gpu_compute.rs`.
- Tooling, native lowering, and FFI: `native.rs`, `frontend.rs`, `fmt.rs`,
  `incremental_lsp.rs`, `ffi.rs`, `kv_server.rs`, `e2e_apps.rs`.
- Benchmarks and documentation checks: `bench.py` runs release-binary medians;
  `check_docs.py` checks maintained Markdown links and anchors offline and
  `test_check_docs.py` protects its code-span handling, URI decoding and anchor
  collisions. These are documentation checks, not Vero acceptance or execution
  evidence.
- Internal backend probes stay beside their Rust implementation under
  `src/backend/` (for example `map_tests.rs`, `table_tests.rs`) when
  source-level tests cannot directly expose the invariant.

Suites share `support/` for temporary projects, real compiler builds, output
checks and independently located trap expectations. Individual test names remain
available to Rust's ordinary filtering:

```sh
cargo test --locked --test checker
cargo test --locked --test drop recursive_scan
cargo test --locked --test incremental_lsp
```

See the [roadmap](../docs/roadmap.md#implementation-and-qualification) for
coverage and limitations, and the [tooling specification](../docs/spec/09-representation-and-tooling.md#project-and-target-selection)
for the commands that exercise each route.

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
