# Workload scoreboard

These are small whole-program targets for language decisions. They are not
benchmarks yet; each records the semantic boundary and deterministic result
that a future compiler runner must preserve. Performance measurements attach
to the named operation only after the source parses and checks.

Gates are defined in [`docs/gates.md`](../../docs/gates.md). A workload may
only claim a gate at or above general-v0 when its profile is general-v0.

| Case | Gate | Family | Pressure tested | Measurement boundary |
| :-- | :-- | :-- | :-- | :-- |
| `W-CLI-001` | general-v0 | cli | defaults, named updates, typed configuration errors | parse/check time and config-load allocation count |
| `W-COMPILER-001` | general-v0 | compiler | ADTs, borrowed byte spans, early exits | parser throughput and source-origin fidelity |
| `W-SERVICE-001` | hosted-preview | service | owned requests, callbacks, task joins, cancellation | task-frame allocation and request cleanup order |
| `W-NUMERIC-001` | general-v0 | data | fixed arrays, disjoint mutable spans, vector-friendly loops | scalar result parity and generated loop cost |
| `W-FFI-001` | hosted-preview | ffi | unsafe C boundary, read/write spans, no-capture contract | ABI report and foreign-call preservation |
| `W-GENERATED-001` | general-v0 | generated | formatter, expansion, trailing closures, agent-edited source | format idempotence, origin chains, diagnostic stability |

Whole-program shape contracts in `examples/`:

| Case | Gate | Family | Confirms |
| :-- | :-- | :-- | :-- |
| `G-WHOLE-001-json` | general-v0 | parser | error composition under single-`E` + `From[T]` |
| `G-WHOLE-001-http` | general-v0 | service | owned request records matched by value |
| `G-WHOLE-001-matrix` | general-v0 | data | owned matrices with consuming arithmetic |

The `W-MLIR-*` and `W-KIR-*` rows cover the executable scalar family;
each must pass the canonical KIR artifact path (digest reported) per the
release gate.

Each `.run.txt` file is deliberately compact and deterministic. It is a
contract for the future runner, not an assertion that the source is executable
before the corresponding semantic/runtime pass exists.
