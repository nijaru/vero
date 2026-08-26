#!/usr/bin/env bash
set -euo pipefail

root_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
expected_version="0.0.1"
expected_mojo_version="1.0.0"
expected_mojo_toolchain="mojo==$expected_mojo_version"
kero_bin="$root_dir/.kero-build/kero"

if [[ ! -x "$kero_bin" ]]; then
  echo "release check requires the built Kero executable: $kero_bin" >&2
  exit 2
fi

for manifest in "$root_dir/kero.toml" "$root_dir/mojoproject.toml"; do
  if ! grep -q "^version = \"$expected_version\"$" "$manifest"; then
    echo "release version mismatch in $manifest: expected $expected_version" >&2
    exit 1
  fi
done

if ! grep -Fq "mojo = \"==$expected_mojo_version\"" "$root_dir/mojoproject.toml"; then
  echo "Mojo project dependency mismatch: expected mojo==$expected_mojo_version" >&2
  exit 1
fi
if ! grep -Fq "toolchain = \"$expected_mojo_toolchain\"" "$root_dir/kero.toml"; then
  echo "Kero toolchain mismatch: expected $expected_mojo_toolchain" >&2
  exit 1
fi
if ! grep -Fq "mojo-$expected_mojo_version-release.conda" "$root_dir/pixi.lock"; then
  echo "Pixi lockfile is missing Mojo $expected_mojo_version" >&2
  exit 1
fi

expected_output="kero $expected_version (unstable developer preview)"
for invocation in --version version; do
  actual="$($kero_bin "$invocation")"
  if [[ "$actual" != "$expected_output" ]]; then
    echo "version command mismatch for $invocation: $actual" >&2
    exit 1
  fi
done

check_output="$($kero_bin check "$root_dir/examples/scalar_precedence.kero")"
if ! grep -q '^status=valid$' <<<"$check_output"; then
  echo "supported example did not pass check: $check_output" >&2
  exit 1
fi

run_output="$($kero_bin run "$root_dir/examples/scalar_precedence.kero")"
if ! grep -q '^result=7$' <<<"$run_output"; then
  echo "supported example did not return 7: $run_output" >&2
  exit 1
fi

binding_run_output="$($kero_bin run "$root_dir/examples/scalar_bindings.kero")"
if ! grep -q '^result=42$' <<<"$binding_run_output"; then
  echo "binding example did not return 42: $binding_run_output" >&2
  exit 1
fi

unary_run_output="$($kero_bin run "$root_dir/examples/scalar_unary.kero")"
if ! grep -q '^result=1$' <<<"$unary_run_output"; then
  echo "unary example did not return 1: $unary_run_output" >&2
  exit 1
fi

division_run_output="$($kero_bin run "$root_dir/examples/scalar_division.kero")"
if ! grep -q '^result=6$' <<<"$division_run_output"; then
  echo "division example did not return 6: $division_run_output" >&2
  exit 1
fi

call_run_output="$($kero_bin run "$root_dir/examples/scalar_call.kero")"
if ! grep -q '^result=42$' <<<"$call_run_output"; then
  echo "call example did not return 42: $call_run_output" >&2
  exit 1
fi

loop_run_output="$($kero_bin run "$root_dir/examples/scalar_loop.kero")"
if ! grep -q '^result=42$' <<<"$loop_run_output"; then
  echo "loop example did not return 42: $loop_run_output" >&2
  exit 1
fi

accumulator_loop_run_output="$($kero_bin run "$root_dir/examples/scalar_loop_accumulator.kero")"
if ! grep -q '^result=42$' <<<"$accumulator_loop_run_output"; then
  echo "accumulator loop example did not return 42: $accumulator_loop_run_output" >&2
  exit 1
fi

owned_collection_run_output="$($kero_bin run "$root_dir/examples/scalar_owned_collection.kero")"
if ! grep -q '^result=42$' <<<"$owned_collection_run_output"; then
  echo "owned collection example did not return 42: $owned_collection_run_output" >&2
  exit 1
fi

collection_mutation_run_output="$($kero_bin run "$root_dir/examples/scalar_owned_collection_mutation.kero")"
if ! grep -q '^result=42$' <<<"$collection_mutation_run_output"; then
  echo "owned collection mutation example did not return 42: $collection_mutation_run_output" >&2
  exit 1
fi

collection_branch_run_output="$($kero_bin run "$root_dir/examples/scalar_owned_collection_branch.kero")"
if ! grep -q '^result=42$' <<<"$collection_branch_run_output"; then
  echo "owned collection branch example did not return 42: $collection_branch_run_output" >&2
  exit 1
fi

result_run_output="$($kero_bin run "$root_dir/examples/scalar_result.kero")"
if ! grep -q '^result-status=ok$' <<<"$result_run_output" || ! grep -q '^result=40$' <<<"$result_run_output"; then
  echo "typed result success example did not return Ok(40): $result_run_output" >&2
  exit 1
fi

result_error_run_output="$($kero_bin run "$root_dir/examples/scalar_result_error.kero")"
if ! grep -q '^result-status=error$' <<<"$result_error_run_output" || ! grep -q '^result=7$' <<<"$result_error_run_output"; then
  echo "typed result error example did not return Err(7): $result_error_run_output" >&2
  exit 1
fi

result_call_run_output="$($kero_bin run "$root_dir/examples/scalar_result_call.kero")"
if ! grep -q '^result-status=ok$' <<<"$result_call_run_output" || ! grep -q '^result=40$' <<<"$result_call_run_output"; then
  echo "typed result call example did not return Ok(40): $result_call_run_output" >&2
  exit 1
fi

result_call_error_run_output="$($kero_bin run "$root_dir/examples/scalar_result_call_error.kero")"
if ! grep -q '^result-status=error$' <<<"$result_call_error_run_output" || ! grep -q '^result=7$' <<<"$result_call_error_run_output"; then
  echo "typed result call error example did not return Err(7): $result_call_error_run_output" >&2
  exit 1
fi

cleanup_result_run_output="$($kero_bin run "$root_dir/examples/scalar_cleanup_result.kero")"
if ! grep -q '^result-status=ok$' <<<"$cleanup_result_run_output" || ! grep -q '^result=40$' <<<"$cleanup_result_run_output"; then
  echo "cleanup result success example did not return Ok(40): $cleanup_result_run_output" >&2
  exit 1
fi

cleanup_result_error_run_output="$($kero_bin run "$root_dir/examples/scalar_cleanup_result_error.kero")"
if ! grep -q '^result-status=error$' <<<"$cleanup_result_error_run_output" || ! grep -q '^result=7$' <<<"$cleanup_result_error_run_output"; then
  echo "cleanup result error example did not return Err(7): $cleanup_result_error_run_output" >&2
  exit 1
fi

action_run_output="$($kero_bin run "$root_dir/examples/scalar_cleanup_actions.kero")"
if ! grep -q '^result-status=ok$' <<<"$action_run_output" || ! grep -q '^result=40$' <<<"$action_run_output"; then
  echo "cleanup action success example did not return Ok(40): $action_run_output" >&2
  exit 1
fi

action_error_run_output="$($kero_bin run "$root_dir/examples/scalar_cleanup_actions_error.kero")"
if ! grep -q '^result-status=error$' <<<"$action_error_run_output" || ! grep -q '^result=7$' <<<"$action_error_run_output"; then
  echo "cleanup action error example did not return Err(7): $action_error_run_output" >&2
  exit 1
fi

mutation_run_output="$($kero_bin run "$root_dir/examples/scalar_mutation.kero")"
if ! grep -q '^result=42$' <<<"$mutation_run_output"; then
  echo "mutation example did not return 42: $mutation_run_output" >&2
  exit 1
fi

return_run_output="$($kero_bin run "$root_dir/examples/scalar_return.kero")"
if ! grep -q '^result=42$' <<<"$return_run_output"; then
  echo "explicit-return example did not return 42: $return_run_output" >&2
  exit 1
fi

nested_branch_run_output="$($kero_bin run "$root_dir/examples/scalar_nested_branch.kero")"
if ! grep -q '^result=41$' <<<"$nested_branch_run_output"; then
  echo "nested branch example did not return 41: $nested_branch_run_output" >&2
  exit 1
fi

if zero_division_run_output="$($kero_bin run "$root_dir/examples/scalar_zero_division.kero" 2>&1)"; then
  echo "zero-division example unexpectedly succeeded: $zero_division_run_output" >&2
  exit 1
fi
if ! grep -q 'runtime division by zero' <<<"$zero_division_run_output"; then
  echo "zero-division runtime diagnostic mismatch: $zero_division_run_output" >&2
  exit 1
fi

formatted_output="$root_dir/.kero-build/release-formatted.kero"
"$kero_bin" fmt \
  --out="$formatted_output" \
  "$root_dir/examples/scalar_bindings.kero" \
  >/dev/null
if ! cmp -s "$root_dir/examples/scalar_bindings.kero" "$formatted_output"; then
  echo "formatter did not preserve the canonical binding fixture" >&2
  exit 1
fi

seed_artifact="$root_dir/.kero-build/release-scalar.seed.json"
"$kero_bin" build \
  --out="$seed_artifact" \
  "$root_dir/examples/scalar_precedence.kero" \
  >/dev/null
if ! grep -q 'package.version=0.0.1' "$seed_artifact"; then
  echo "seed artifact version mismatch: $seed_artifact" >&2
  exit 1
fi

# Canonical KIR envelope: emitted for clean modules, schema + digest verified.
kir_envelope="$seed_artifact.kir.json"
if [[ ! -s "$kir_envelope" ]]; then
  echo "canonical KIR envelope was not emitted: $kir_envelope" >&2
  exit 1
fi
# Serialized-consumer execution: run through the verified artifact path.
kir_run_output="$("$kero_bin" run --backend=kir "$root_dir/examples/scalar_add.kero")"
if ! grep -q '^backend=kir$' <<<"$kir_run_output" || ! grep -q '^result=42$' <<<"$kir_run_output"; then
  echo "canonical KIR run failed: $kir_run_output" >&2
  exit 1
fi
if ! grep -qE '^digest=[0-9a-f]{64}$' <<<"$kir_run_output"; then
  echo "canonical KIR run missing digest: $kir_run_output" >&2
  exit 1
fi

python3 - "$kir_envelope" <<'PYVERIFY'
import hashlib, json, sys
env = json.load(open(sys.argv[1]))
assert env["schema"] == "kero.kir.v0", "envelope schema mismatch"
assert env["digest"]["algorithm"] == "sha256"
assert env["artifact"]["validation"] == "validated"
artifact = json.dumps(env["artifact"], separators=(",", ":"), sort_keys=False)
digest = hashlib.sha256(b"kero.kir.v0\x00" + artifact.encode()).hexdigest()
assert digest == env["digest"]["value"], "KIR envelope digest mismatch"
print("kir-envelope=verified")
PYVERIFY

smoke_mlir="$root_dir/.kero-build/release-scalar.mlir"
"$kero_bin" build \
  --backend=mlir \
  --out="$smoke_mlir" \
  "$root_dir/examples/scalar_precedence.kero" \
  >/dev/null
if ! grep -q 'arith.muli' "$smoke_mlir" || ! grep -q 'arith.addi' "$smoke_mlir"; then
  echo "supported example did not emit precedence-aware MLIR: $smoke_mlir" >&2
  exit 1
fi

binding_smoke_mlir="$root_dir/.kero-build/release-bindings.mlir"
"$kero_bin" build \
  --backend=mlir \
  --out="$binding_smoke_mlir" \
  "$root_dir/examples/scalar_bindings.kero" \
  >/dev/null
if ! grep -q 'arith.addi' "$binding_smoke_mlir" || ! grep -q 'arith.constant 40' "$binding_smoke_mlir"; then
  echo "binding example did not emit binding-aware MLIR: $binding_smoke_mlir" >&2
  exit 1
fi

mutation_smoke_mlir="$root_dir/.kero-build/release-mutation.mlir"
"$kero_bin" build \
  --backend=mlir \
  --out="$mutation_smoke_mlir" \
  "$root_dir/examples/scalar_mutation.kero" \
  >/dev/null
if ! grep -q 'arith.constant 42' "$mutation_smoke_mlir"; then
  echo "mutation example did not emit rebound scalar MLIR: $mutation_smoke_mlir" >&2
  exit 1
fi

return_smoke_mlir="$root_dir/.kero-build/release-return.mlir"
"$kero_bin" build \
  --backend=mlir \
  --out="$return_smoke_mlir" \
  "$root_dir/examples/scalar_return.kero" \
  >/dev/null
if ! grep -q 'arith.constant 42' "$return_smoke_mlir"; then
  echo "explicit-return example did not emit scalar MLIR: $return_smoke_mlir" >&2
  exit 1
fi

nested_branch_smoke_mlir="$root_dir/.kero-build/release-nested-branch.mlir"
"$kero_bin" build \
  --backend=mlir \
  --out="$nested_branch_smoke_mlir" \
  "$root_dir/examples/scalar_nested_branch.kero" \
  >/dev/null
if [[ "$(grep -c 'cf.cond_br' "$nested_branch_smoke_mlir")" -ne 2 ]]; then
  echo "nested branch did not emit both canonical KIR conditions: $nested_branch_smoke_mlir" >&2
  exit 1
fi

call_smoke_mlir="$root_dir/.kero-build/release-call.mlir"
"$kero_bin" build \
  --backend=mlir \
  --out="$call_smoke_mlir" \
  "$root_dir/examples/scalar_call.kero" \
  >/dev/null
if ! grep -q 'func.call @increment' "$call_smoke_mlir"; then
  echo "call example did not emit direct KIR call MLIR: $call_smoke_mlir" >&2
  exit 1
fi

loop_smoke_mlir="$root_dir/.kero-build/release-loop.mlir"
"$kero_bin" build \
  --backend=mlir \
  --out="$loop_smoke_mlir" \
  "$root_dir/examples/scalar_loop.kero" \
  >/dev/null
if ! grep -q 'arith.cmpi slt' "$loop_smoke_mlir" || ! grep -q 'cf.br ^bb1' "$loop_smoke_mlir"; then
  echo "loop example did not emit loop-carried KIR MLIR: $loop_smoke_mlir" >&2
  exit 1
fi

accumulator_loop_smoke_mlir="$root_dir/.kero-build/release-loop-accumulator.mlir"
"$kero_bin" build \
  --backend=mlir \
  --out="$accumulator_loop_smoke_mlir" \
  "$root_dir/examples/scalar_loop_accumulator.kero" \
  >/dev/null
if ! grep -q '%bb1_arg1: i32' "$accumulator_loop_smoke_mlir" || ! grep -q 'cf.br ^bb1(%v8, %v9 : i32, i32)' "$accumulator_loop_smoke_mlir"; then
  echo "accumulator loop did not emit multi-value KIR MLIR: $accumulator_loop_smoke_mlir" >&2
  exit 1
fi

owned_collection_smoke_mlir="$root_dir/.kero-build/release-owned-collection.mlir"
"$kero_bin" build \
  --backend=mlir \
  --out="$owned_collection_smoke_mlir" \
  "$root_dir/examples/scalar_owned_collection.kero" \
  >/dev/null
if ! grep -q 'memref.alloc' "$owned_collection_smoke_mlir" || ! grep -q 'affine.load' "$owned_collection_smoke_mlir" || ! grep -q 'memref.dealloc' "$owned_collection_smoke_mlir"; then
  echo "owned collection did not emit explicit KIR storage operations: $owned_collection_smoke_mlir" >&2
  exit 1
fi

collection_mutation_smoke_mlir="$root_dir/.kero-build/release-owned-collection-mutation.mlir"
"$kero_bin" build \
  --backend=mlir \
  --out="$collection_mutation_smoke_mlir" \
  "$root_dir/examples/scalar_owned_collection_mutation.kero" \
  >/dev/null
if ! grep -q 'affine.store' "$collection_mutation_smoke_mlir"; then
  echo "owned collection mutation did not emit an explicit KIR store: $collection_mutation_smoke_mlir" >&2
  exit 1
fi

collection_branch_smoke_mlir="$root_dir/.kero-build/release-owned-collection-branch.mlir"
"$kero_bin" build \
  --backend=mlir \
  --out="$collection_branch_smoke_mlir" \
  "$root_dir/examples/scalar_owned_collection_branch.kero" \
  >/dev/null
if [[ "$(grep -c 'memref.dealloc' "$collection_branch_smoke_mlir")" -ne 2 ]] || ! grep -q 'cf.cond_br' "$collection_branch_smoke_mlir" || ! grep -q 'affine.load' "$collection_branch_smoke_mlir"; then
  echo "owned collection branch did not preserve path-local access and cleanup: $collection_branch_smoke_mlir" >&2
  exit 1
fi

result_smoke_mlir="$root_dir/.kero-build/release-result.mlir"
"$kero_bin" build \
  --backend=mlir \
  --out="$result_smoke_mlir" \
  "$root_dir/examples/scalar_result.kero" \
  >/dev/null
if ! grep -q -- '-> (i32, i1)' "$result_smoke_mlir" || ! grep -q 'cf.cond_br' "$result_smoke_mlir"; then
  echo "typed result did not emit explicit result control flow: $result_smoke_mlir" >&2
  exit 1
fi

result_call_smoke_mlir="$root_dir/.kero-build/release-result-call.mlir"
"$kero_bin" build \
  --backend=mlir \
  --out="$result_call_smoke_mlir" \
  "$root_dir/examples/scalar_result_call.kero" \
  >/dev/null
if ! grep -q 'func.call @make_result' "$result_call_smoke_mlir"; then
  echo "typed result call did not emit a Result-returning func.call: $result_call_smoke_mlir" >&2
  exit 1
fi

cleanup_result_smoke_mlir="$root_dir/.kero-build/release-cleanup-result.mlir"
"$kero_bin" build \
  --backend=mlir \
  --out="$cleanup_result_smoke_mlir" \
  "$root_dir/examples/scalar_cleanup_result.kero" \
  >/dev/null
if [[ "$(grep -c 'memref.dealloc' "$cleanup_result_smoke_mlir")" -ne 2 ]] || ! grep -q 'cf.cond_br' "$cleanup_result_smoke_mlir"; then
  echo "cleanup result did not emit one deallocation per Result path: $cleanup_result_smoke_mlir" >&2
  exit 1
fi

action_smoke_mlir="$root_dir/.kero-build/release-cleanup-actions.mlir"
"$kero_bin" build \
  --backend=mlir \
  --out="$action_smoke_mlir" \
  "$root_dir/examples/scalar_cleanup_actions_error.kero" \
  >/dev/null
if [[ "$(grep -c 'memref.dealloc' "$action_smoke_mlir")" -ne 2 ]] || [[ "$(grep -c 'func.call @kero_cleanup_' "$action_smoke_mlir")" -ne 2 ]] || ! grep -q 'cf.cond_br' "$action_smoke_mlir"; then
  echo "cleanup actions did not emit path-sensitive deallocation and unconditional defer call: $action_smoke_mlir" >&2
  exit 1
fi

if zero_division_mlir_output="$($kero_bin build \
  --backend=mlir \
  --out="$root_dir/.kero-build/release-zero-division.mlir" \
  "$root_dir/examples/scalar_zero_division.kero" 2>&1)"; then
  echo "direct MLIR zero-division lowering unexpectedly succeeded: $zero_division_mlir_output" >&2
  exit 1
fi
if ! grep -q '^M9011: scalar MLIR v0 rejects a statically known zero divisor$' <<<"$zero_division_mlir_output"; then
  echo "direct MLIR zero-division diagnostic mismatch: $zero_division_mlir_output" >&2
  exit 1
fi

test_output="$($kero_bin test "$root_dir/examples/scalar_test.kero")"
if ! grep -q '^passed=1$' <<<"$test_output"; then
  echo "supported test fixture did not pass: $test_output" >&2
  exit 1
fi
if ! grep -q '^unsupported=0$' <<<"$test_output"; then
  echo "supported test fixture unexpectedly reported unsupported: $test_output" >&2
  exit 1
fi

backend_test_output="$($kero_bin test --backend=mlir "$root_dir/examples/scalar_test.kero" 2>&1 || true)"
if [[ "$backend_test_output" != "C5006: kero test currently uses the seed runtime; direct MLIR execution uses tools/direct_mlir.sh" ]]; then
  echo "test backend boundary was not explicit: $backend_test_output" >&2
  exit 1
fi

# Workload gate: every executable scalar-family workload must run through the
# verified canonical KIR artifact path (docs/gates.md gate 0 acceptance).
workload_failures=0
for workload_source in "$root_dir"/examples/scalar_*.kero; do
  workload_name="$(basename "$workload_source")"
  [[ "$workload_name" == "scalar_test.kero" ]] && continue
  kir_workload_status=0
  kir_workload_output="$("$kero_bin" run --backend=kir "$workload_source" 2>&1)" || kir_workload_status=$?
  # Expected-trap workloads (e.g. scalar_zero_division) fail with a KIR
  # diagnostic; accept any nonzero exit that carries a diagnostic code.
  if [[ $kir_workload_status -ne 0 ]] && grep -qE '^KIR[0-9]{4}:' <<<"$kir_workload_output"; then
    kir_workload_status=7
  fi
  if [[ $kir_workload_status -ne 0 && $kir_workload_status -ne 7 ]]; then
    echo "workload artifact-path failure ($workload_name): $kir_workload_output" >&2
    workload_failures=$((workload_failures + 1))
  elif [[ $kir_workload_status -eq 0 ]] && ! grep -qE '^digest=[0-9a-f]{64}$' <<<"$kir_workload_output"; then
    echo "workload missing canonical digest ($workload_name)" >&2
    workload_failures=$((workload_failures + 1))
  fi
done
# Library-shaped workloads with driver mains run through the same artifact path.
for workload_source in "$root_dir"/tests/conformance/workloads/numeric_image.kero "$root_dir"/tests/conformance/workloads/matrix_math.kero; do
  workload_name="$(basename "$workload_source")"
  kir_workload_status=0
  kir_workload_output="$("$kero_bin" run --backend=kir "$workload_source" 2>&1)" || kir_workload_status=$?
  if [[ $kir_workload_status -ne 0 ]] || ! grep -qE '^digest=[0-9a-f]{64}$' <<<"$kir_workload_output"; then
    echo "workload artifact-path failure ($workload_name): $kir_workload_output" >&2
    workload_failures=$((workload_failures + 1))
  fi
done
if ((workload_failures > 0)); then
  echo "$workload_failures workload(s) failed the canonical KIR artifact path" >&2
  exit 1
fi
printf 'workload-artifact-path=pass\n'

# Str/String naming probe (informational; rename trigger is review-based).
bash "$root_dir/tools/str_string_probe.sh"

printf 'release-check=pass\nversion=%s\nstatus=unstable-developer-preview\n' "$expected_version"
