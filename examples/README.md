# Examples

The scalar examples are runnable **prototype-superset** developer-preview
fixtures. They preserve current implementation evidence; they are not all
valid general-program-v0 source. In particular, bare growable-list literals and
`errdefer` fixtures are awaiting migration. The examples exercise the currently
supported zero-argument `main` subset and have adjacent `.run.txt` result
contracts:

| Source | Seed result | Direct MLIR result |
| --- | ---: | ---: |
| `scalar_add.kero` | 42 | 42 |
| `scalar_sub.kero` | 38 | 38 |
| `scalar_mul.kero` | 42 | 42 |
| `scalar_precedence.kero` | 7 | 7 |
| `scalar_bindings.kero` | 42 | 42 |
| `scalar_unary.kero` | 1 | 1 |
| `scalar_division.kero` | 6 | 6 |
| `scalar_mutation.kero` | 42 | 42 |
| `scalar_return.kero` | 42 | 42 |
| `scalar_branch.kero` | 42 | 42 |
| `scalar_branch_false.kero` | 38 | 38 |
| `scalar_branch_binding.kero` | 38 | 38 |
| `scalar_nested_branch.kero` | 41 | 41 |
| `scalar_computed_binding.kero` | 42 | 42 |
| `scalar_call.kero` | 42 | 42 |
| `scalar_loop.kero` | 42 | 42 |
| `scalar_loop_accumulator.kero` | 42 | 42 |
| `scalar_owned_collection.kero` | 42 | 42 |
| `scalar_owned_collection_mutation.kero` | 42 | 42 |
| `scalar_owned_collection_branch.kero` | 42 | 42 |
| `scalar_result.kero` | 40 (`Ok`) | 40 |
| `scalar_result_error.kero` | 7 (`Err`) | 7 |
| `scalar_result_call.kero` | 40 (`Ok`) | 40 |
| `scalar_result_call_error.kero` | 7 (`Err`) | 7 |
| `scalar_cleanup_result.kero` | 40 (`Ok`) | 40 |
| `scalar_cleanup_result_error.kero` | 7 (`Err`) | 7 |
| `scalar_cleanup_actions.kero` | 40 (`Ok`) | 40 |
| `scalar_cleanup_actions_error.kero` | 7 (`Err`) | 7 |
| `scalar_f32_array.kero` | 1 | KIR only |

`scalar_zero_division.kero` is a negative boundary fixture. The seed runtime
reports a division-by-zero diagnostic, and direct MLIR rejects the expression
when the divisor is statically known to be zero; it is not a runnable example.

From the repository root:

```text
pixi run build
.kero-build/kero check examples/scalar_precedence.kero
.kero-build/kero run examples/scalar_precedence.kero
.kero-build/kero build --backend=mlir --out=.kero-build/scalar.mlir examples/scalar_precedence.kero
.kero-build/kero fmt --out=.kero-build/scalar-formatted.kero examples/scalar_bindings.kero
.kero-build/kero test examples/scalar_test.kero
pixi run direct-mlir-suite
pixi run preview-suite
```

The test command executes the bare `test "name":` form through the seed
runtime used by `kero run`. Its preview subset supports `assert` and the
runtime's current scalar, control-flow, list, string, and helper-call forms. It
currently rewrites/reparses test source; the general-v0 target lowers the body
to an ordinary zero-argument KIR function and invokes the same artifact digest
as other execution paths. Async and other later-profile test headers remain
unsupported and are reported as such.

The formatter command accepts one source file in this preview. Without
`--out`, it prints canonical Kero source; with `--out`, it writes the canonical
source to that path. Formatting is source-only and does not claim semantic
validation or package-wide formatting.

The direct-MLIR path currently accepts simple integer `let`/`var` bindings
whose values are literals or arithmetic expressions over earlier integer
bindings, one literal assignment to a prior `var`, followed by one final
expression or explicit `return` using integer names, unary `-`, binary `+`,
`-`, `*`, `/`, `%`, and parentheses. Computed bindings are lowered as real KIR
operations and are not compile-time-only substitution. Unary `+`, typed
bindings or assignments, `let` rebinding, compound assignment, non-integer
values, and broader language semantics remain unsupported. The call slice also
accepts exactly one `I32` parameter, one direct integer call, and one `I32`
returning callee; general calls, overload resolution, closures, and call
ownership remain unsupported. A statically known zero divisor
is rejected by direct lowering; zero-divisor expressions whose value cannot be
proven by this narrow constant analysis remain outside the direct contract. The
first control-flow slice also accepts a zero-argument `if integer > integer`
with direct `return` values in its `then` and `else` suites; the nested branch fixture adds one inner `if` with
its own direct return suites and lowers to five KIR blocks. The loop slice accepts one or two mutable non-negative integer bindings, one
positive-step `while` with a non-negative integer bound, and one assignment per
loop-carried binding. The two-binding form returns its accumulator. The owned
collection slice accepts one bounded legacy `var List[I32]` literal, indexed
reads, explicit stores and drop in KIR, and a two-read integer sum. This source
must migrate to `List.from([…])` before the case counts as general-v0. The collection
mutation slice adds one indexed `name[index] = integer` store before the reads.
The collection-branch slice carries one bounded list through an integer branch,
performs one mutation and two indexed reads on each path, and emits one
path-local `drop` per exit. The typed-result
slice accepts one `Result[I32,I32]` `main` with `Ok(integer)?` or `Err(integer)?`
propagation followed by `Ok(name)`, lowering the explicit tag/payload branch to
native MLIR. The typed-result call slice allows one `I32` argument to one
`I32!I32` helper and propagates its `Ok` or `Err` result. The cleanup slice combines one bounded owned `List[I32]` allocation with a typed
`Result` branch; KIR emits one explicit `drop` in each normal/error successor and
the native adapter lowers both paths to `memref.dealloc`. The cleanup-action
slice adds one top-level `defer collection.drop()` plus one fixed legacy
`errdefer rollback()` action. This is migration evidence, not general-v0
cleanup; it must become an unconditional `defer`, a Drop guard, or explicit
branching. The current KIR preserves LIFO error-path scheduling and the native
adapter emits the path-local action call marker. General cleanup calls, collections, mutation, computed conditions, nested loops,
error conversion, and implicit cleanup remain outside these slices. Explicit
F32 literals, typed calls, fixed-array loads, and comparisons are currently
covered by canonical KIR and the interpreter; direct MLIR support remains
bounded to its existing scalar subset. Collection control flow remains bounded
to this explicit branch shape; collection loops, joins, and multiple
allocations remain deferred.
`http_router.kero`,
`json_parser.kero`, and `matrix_math.kero` are design and conformance examples,
not promises that those programs execute in the current preview.
