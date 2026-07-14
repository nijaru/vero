# Workload scoreboard

These are small whole-program targets for language decisions. They are not
benchmarks yet; each records the semantic boundary and deterministic result
that a future compiler runner must preserve. Performance measurements attach
to the named operation only after the source parses and checks.

| Case | Pressure tested | Measurement boundary |
| :-- | :-- | :-- |
| `W-CLI-001` | defaults, named updates, typed configuration errors | parse/check time and config-load allocation count |
| `W-COMPILER-001` | ADTs, borrowed byte spans, regions, early exits | parser throughput and source-origin fidelity |
| `W-SERVICE-001` | owned requests, callbacks, task joins, cancellation | task-frame allocation and request cleanup order |
| `W-NUMERIC-001` | fixed arrays, disjoint mutable spans, vector-friendly loops | scalar result parity and generated loop cost |
| `W-FFI-001` | unsafe C boundary, read/write spans, no-capture contract | ABI report and foreign-call preservation |
| `W-GENERATED-001` | formatter, expansion, trailing closures, and agent-edited source | format idempotence, origin chains, diagnostic stability |

Each `.run.txt` file is deliberately compact and deterministic. It is a
contract for the future runner, not an assertion that the source is executable
before the corresponding semantic/runtime pass exists.
