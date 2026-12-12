# Tests

The Rust frontend uses Rust's test harness. Language programs belong in readable
`.vro` fixtures when they need a substantial body or multiple modules; small
accept/reject tables and generated boundary cases can remain beside their assertions.
The [specimens](../docs/specimens/README.md) describe whole programs. Tests verify specific behavior.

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
