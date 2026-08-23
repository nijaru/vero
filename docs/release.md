# Developer preview release

Kero is currently an unstable `0.0.1` developer preview. This is a
reproducible development snapshot, not a compatibility-bearing release.
Language, compiler, runtime, package, and backend contracts may change without
a migration path. The preview validates a prototype superset; it does not yet
implement the narrower general-program-v0 profile or its single canonical KIR
execution contract.

## Verification gate

Run the complete local gate from the repository root:

```text
pixi run release-check
```

This builds the source-only compiler through the `check` dependency, verifies
that `kero.toml`, `mojoproject.toml`, and the executable all identify the same
version, then prints `release-check=pass`. The `check` dependency exercises:

- the Mojo-hosted parser, semantic, runtime, self-host, and MLIR tests;
- the supported seed/runtime/generated parity subset, including the
  seed-to-native preview workflow;
- native and generated-stage2 direct MLIR CPU workloads;
- the 120-case conformance manifest (every case declares its profile; every
  workload case names its product gate per `docs/gates.md`) and all 145
  prototype-catalog grammar productions;
- the canonical KIR artifact path for every executable scalar workload,
  including digest verification, plus the Str/String naming probe report.

The release check additionally builds a supported seed artifact and verifies
its `package.version=0.0.1` identity.

Useful manual smoke commands are:

```text
.kero-build/kero --version
.kero-build/kero check examples/scalar_precedence.kero
.kero-build/kero run examples/scalar_precedence.kero
.kero-build/kero run examples/scalar_unary.kero
.kero-build/kero run examples/scalar_division.kero
.kero-build/kero run examples/scalar_mutation.kero
.kero-build/kero run examples/scalar_return.kero
.kero-build/kero run examples/scalar_branch.kero
.kero-build/kero run examples/scalar_branch_false.kero
.kero-build/kero run examples/scalar_branch_binding.kero
.kero-build/kero run examples/scalar_nested_branch.kero
.kero-build/kero run examples/scalar_owned_collection.kero
.kero-build/kero run examples/scalar_owned_collection_mutation.kero
.kero-build/kero run examples/scalar_result.kero
.kero-build/kero run examples/scalar_result_error.kero
.kero-build/kero run examples/scalar_result_call.kero
.kero-build/kero run examples/scalar_result_call_error.kero
.kero-build/kero run examples/scalar_computed_binding.kero
.kero-build/kero run examples/scalar_zero_division.kero  # expected diagnostic
.kero-build/kero build --backend=mlir --out=.kero-build/scalar.mlir examples/scalar_precedence.kero
.kero-build/kero fmt --out=.kero-build/scalar-formatted.kero examples/scalar_bindings.kero
.kero-build/kero test examples/scalar_test.kero
pixi run direct-mlir-suite
pixi run preview-suite
```

For one source file, `tools/preview.sh verify SOURCE [OUTPUT]` runs the seed
runtime first, uses its integer result as the expected native exit status, and
then runs the audited direct-MLIR pipeline. This is the shortest end-to-end
parity check for the supported scalar and first-control-flow subset. The
command rejects values that
cannot be represented by a native process exit status and does not widen the
language or backend contract.

Product gate definitions and the acceptance matrix live in
[`docs/gates.md`](gates.md).

The runnable fixture inventory is in [`examples/README.md`](../examples/README.md).
Only the scalar and first-control-flow examples are execution promises in this preview; the larger
router, JSON, and matrix examples document intended language shape and remain
outside the supported runtime/backend subset.

## Explicit limits

The preview does not promise:

- source compatibility or stable package, runtime, or backend contracts;
- full Kero language coverage, ownership/effects completeness, or general
  expression lowering;
- complete module-graph import semantics, visibility, duplicate checking, or
  imported-definition lookup; the preview only materializes simple module-root
  bindings and `from … import … [as …]` alias facts;
- complete parameter and pattern semantics; the preview only exposes bounded
  source-located parameter candidates, source-marker metadata, and parameter
  reference joins;
- native execution for every source file; `kero run` uses the seed runtime
  subset, while the pinned direct-MLIR path currently covers integer scalar
  expressions with simple literal bindings, one literal assignment to a prior
  `var`, explicit `return`, unary integer negation, and integer
  division/remainder, bounded `Result[I32,I32]` `?` propagation with
  explicit `Ok`/`Err` paths, including one typed direct call, and one bounded
  owned collection whose KIR cleanup drops on both normal and error paths,
  plus one bounded `defer` action schedule lowered through path-local KIR
  cleanup operations, including the unconditional `defer rollback()` call on
  both exits.
  Statically known
  zero divisors are rejected;
  zero-divisor expressions outside the narrow constant analysis are not
  supported. The first control-flow slice accepts only a zero-argument
  `if integer > integer` with direct integer returns in both suites and one
  direct literal binding used as a condition operand; general branches,
  computed conditions, and local values are not supported. The direct call
  slice accepts one `I32` parameter, one direct integer argument, and one
  `I32` result; general calls, overloads, and closures are not supported. The
  loop slice accepts one positive-step `while` over non-negative integer
  literals with one or two loop-carried mutable bindings; the two-binding form
  returns its accumulator. The owned-collection slice accepts one bounded
  fixed-array literal typed `[I32; N]`, indexed reads, explicit KIR stores/drop, and
  a two-read integer sum and one explicit indexed mutation. Growable storage
  requires `List.from([…])` or `List[T].new()`; array literals never type as
  `List[T]`. General collections,
  broader mutation, implicit cleanup,
  nested loops, computed conditions, and general `Result`/`Optional`
  composition are not supported. Cleanup actions are limited to one
  top-level `defer collection.drop()` plus one unconditional
  `defer rollback()` action. Arbitrary cleanup calls, nested
  scopes, and general CFG cleanup are not supported;
- full compiler-source seed/runtime parity: the large `compiler/syntax.kero`
  attempt is opt-in with `KERO_FULL_SOURCE_PARITY=1` and can hit runtime
  diagnostic `B8114` call-depth exhaustion;
- stage-2/stage-3 self-hosting or a Mojo-independent general compiler;
- async, fallible, prototype capability-bearing, and other test headers outside
  the bare `test "name":` preview subset; those return `T7002` while the current
  runtime test subset executes through a source-rewriting seed path rather than
  an ordinary KIR function;
- `kero test --backend=mlir`; test execution is seed-runtime-only and returns
  `C5006`, while direct MLIR remains the separate `tools/direct_mlir.sh` path;
- package creation, documentation generation, or other planned CLI commands;
  these currently return an explicit `C5007` planned-command diagnostic rather
  than pretending to execute. Formatting is implemented only for one source
  file at a time and does not provide package-wide or semantic formatting;
- Linux, cross-target, installer, package-registry, language-server, or
  debugger readiness. macOS arm64 is the verified development target.

These are release gates for later milestones, not hidden requirements of the
current `0.0.1` snapshot.

The eventual stable release is intentionally scoped rather than defined as the
whole language vision. It may remain Mojo-hosted and use Mojo-backed standard-
library providers, provided Kero users can build ordinary projects through the
Kero toolchain and the Kero-facing language, API, diagnostic, ownership,
failure, provider, and compatibility contracts are stable. The product path is
closer to an independent language participating in the Mojo ecosystem than to a
Mojo syntax wrapper: Kero owns source meaning while providers supply
implementation. Self-hosting and Mojo-independent compilation are later
implementation-independence goals, not stable-core prerequisites.
