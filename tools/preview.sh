#!/usr/bin/env bash
set -euo pipefail

if [[ $# -lt 1 || $# -gt 3 ]]; then
  echo "usage: $0 verify SOURCE [OUTPUT] | $0 suite" >&2
  exit 2
fi

root_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
kero_bin="${KERO_BIN:-$root_dir/.kero-build/kero}"
pinned_bin="$root_dir/.pixi/envs/default/bin"

if [[ -z "${MLIR_OPT:-}" && -x "$pinned_bin/mlir-opt" ]]; then
  export MLIR_OPT="$pinned_bin/mlir-opt"
fi
if [[ -z "${MLIR_TRANSLATE:-}" && -x "$pinned_bin/mlir-translate" ]]; then
  export MLIR_TRANSLATE="$pinned_bin/mlir-translate"
fi
if [[ -z "${CLANG:-}" && -x "$pinned_bin/clang" ]]; then
  export CLANG="$pinned_bin/clang"
fi

if [[ ! -x "$kero_bin" ]]; then
  echo "preview workflow requires the built Kero executable: $kero_bin" >&2
  exit 2
fi

absolute_source() {
  local source_path="$1"
  if [[ "$source_path" == /* ]]; then
    printf '%s\n' "$source_path"
  else
    printf '%s\n' "$root_dir/$source_path"
  fi
}

verify_source() {
  local source_path="$1"
  local output_path="$2"
  local seed_output
  local seed_result
  local native_output
  local native_result

  source_path="$(absolute_source "$source_path")"
  if [[ ! -f "$source_path" ]]; then
    echo "preview source does not exist: $source_path" >&2
    return 2
  fi

  if ! seed_output="$($kero_bin run "$source_path" 2>&1)"; then
    printf '%s\n' "$seed_output" >&2
    echo "preview seed execution failed: $source_path" >&2
    return 1
  fi
  seed_result="$(printf '%s\n' "$seed_output" | sed -n 's/^result=//p')"
  if [[ -z "$seed_result" || "$seed_result" == *$'\n'* ]]; then
    echo "preview seed execution did not return one result: $source_path" >&2
    return 1
  fi
  case "$seed_result" in
    ''|*[!0-9]*)
      echo "preview native exit status is not a non-negative integer: $seed_result" >&2
      return 1
      ;;
  esac
  if (( seed_result > 255 )); then
    echo "preview native exit status is outside 0..255: $seed_result" >&2
    return 1
  fi

  if ! native_output="$(
    KERO_EXPECTED_EXIT="$seed_result" \
      "$root_dir/tools/direct_mlir.sh" "$source_path" "$output_path" 2>&1
  )"; then
    printf '%s\n' "$native_output" >&2
    echo "preview native execution failed: $source_path" >&2
    return 1
  fi
  native_result="$(printf '%s\n' "$native_output" | sed -n 's/^result=//p')"
  if [[ "$native_result" != "$seed_result" ]]; then
    printf '%s\n' "$native_output" >&2
    echo "preview seed/native result mismatch: seed=$seed_result native=$native_result" >&2
    return 1
  fi

  printf 'preview=pass\nsource=%s\nseed-result=%s\nnative-exit=%s\nartifact=%s\n' \
    "$source_path" "$seed_result" "$native_result" "$output_path"
}

if [[ "$1" == "verify" ]]; then
  if [[ $# -lt 2 || $# -gt 3 ]]; then
    echo "usage: $0 verify SOURCE [OUTPUT]" >&2
    exit 2
  fi
  source_base="$(basename "$2" .kero)"
  output_path="${3:-$root_dir/.kero-build/preview-$source_base}"
  verify_source "$2" "$output_path"
  exit 0
fi

if [[ "$1" != "suite" || $# -ne 1 ]]; then
  echo "usage: $0 verify SOURCE [OUTPUT] | $0 suite" >&2
  exit 2
fi

sources=(
  examples/scalar_add.kero
  examples/scalar_sub.kero
  examples/scalar_mul.kero
  examples/scalar_precedence.kero
  examples/scalar_bindings.kero
  examples/scalar_unary.kero
  examples/scalar_division.kero
  examples/scalar_mutation.kero
  examples/scalar_return.kero
  examples/scalar_branch.kero
  examples/scalar_branch_false.kero
  examples/scalar_branch_binding.kero
  examples/scalar_nested_branch.kero
  examples/scalar_computed_binding.kero
  examples/scalar_call.kero
  examples/scalar_loop.kero
  examples/scalar_loop_accumulator.kero
  examples/scalar_owned_collection.kero
  examples/scalar_owned_collection_mutation.kero
  examples/scalar_owned_collection_branch.kero
  examples/scalar_result.kero
  examples/scalar_result_error.kero
  examples/scalar_result_call.kero
  examples/scalar_result_call_error.kero
  examples/scalar_cleanup_result.kero
  examples/scalar_cleanup_result_error.kero
  examples/scalar_cleanup_actions.kero
  examples/scalar_cleanup_actions_error.kero
)

for source_path in "${sources[@]}"; do
  source_base="$(basename "$source_path" .kero)"
  verify_source "$source_path" "$root_dir/.kero-build/preview-$source_base"
done

printf 'preview-suite=pass\nworkloads=%s\n' "${#sources[@]}"
