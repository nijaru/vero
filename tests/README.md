# Tests

> The paused V1 test sources are preserved in Git history at `3eebd3b`.

The Rust frontend uses Rust's test harness. Language programs belong in readable
`.vro` fixtures when they need a substantial body or multiple modules; small
accept/reject tables and generated boundary cases can remain beside their assertions.
Design-only programs belong in `docs/specimens/`, not this executable corpus.

## Suites

- `semantics.rs` loads topic modules from `semantics/`: source acceptance/rejection,
  ownership and cleanup, and native behavior required by those contracts.
- `native.rs` covers end-to-end compiler/CLI and lowering, toolchain independence,
  failed-build artifact preservation, output/source protection, and the current
  ownership walkthrough compiled directly from its Markdown source.
- `runtime.rs` compiles and exercises the standalone Rust allocator/I/O boundary.
- `core_model.rs` and `core_model/` provide an independent bounded transition model,
  not another source checker or evidence that a Vero program executes.
- `check_docs.py` checks maintained Markdown links and anchors offline;
  `test_check_docs.py` protects code-span handling, URI decoding and anchor collisions.
  These are documentation checks, not Vero acceptance or execution evidence.
- Internal algorithm and representation tests stay beside their Rust implementation
  under `src/` when source-level tests cannot directly expose the invariant.

The topic modules share `support/` for temporary projects, real compiler builds,
output checks and independently located trap expectations. They are modules of one
semantic test executable, not separately linked Cargo targets. Individual test names
remain available to Rust's ordinary filtering:

```sh
cargo test --locked --test semantics borrowed_lease_lending::
cargo test --locked --test native value_arguments_snapshot
cargo test --locked --test core_model
```

[Conformance](../docs/conformance.md#required-commands) owns the full required gates,
LLVM setup and platform evidence.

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
