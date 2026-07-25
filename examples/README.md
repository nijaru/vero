# Examples

The scalar examples are the runnable developer-preview fixtures. They exercise
the currently supported zero-argument `main` subset and have adjacent
`.run.txt` result contracts:

| Source | Seed result | Direct MLIR result |
| --- | ---: | ---: |
| `scalar_add.kero` | 42 | 42 |
| `scalar_sub.kero` | 38 | 38 |
| `scalar_mul.kero` | 42 | 42 |
| `scalar_precedence.kero` | 7 | 7 |

From the repository root:

```text
pixi run build
.kero-build/kero check examples/scalar_precedence.kero
.kero-build/kero run examples/scalar_precedence.kero
.kero-build/kero build --backend=mlir --out=.kero-build/scalar.mlir examples/scalar_precedence.kero
.kero-build/kero test examples/scalar_test.kero
pixi run direct-mlir-suite
```

The test command executes the bare `test "name":` form through the same seed
runtime used by `kero run`. Its preview subset supports `assert` and the
runtime's current scalar, control-flow, list, string, and helper-call forms.
Async, fallible, capability-bearing, and other effectful test headers remain
unsupported and are reported as such.

The direct-MLIR path currently accepts integer literals and expressions using
`+`, `-`, `*`, and parentheses. It rejects variables, unary operators,
non-integer values, and broader language semantics. `http_router.kero`,
`json_parser.kero`, and `matrix_math.kero` are design and conformance examples,
not promises that those programs execute in the current preview.
