#!/usr/bin/env bash
set -euo pipefail

if [[ $# -lt 1 || $# -gt 2 ]]; then
  echo "usage: $0 SOURCE [OUTPUT]" >&2
  exit 2
fi

root_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source_path="$1"
output_path="${2:-$root_dir/.kero-build/kero-direct}"
output_dir="$(dirname "$output_path")"
mkdir -p "$output_dir"

kero_bin="${KERO_BIN:-$root_dir/.kero-build/kero}"
mlir_opt="${MLIR_OPT:-$(command -v mlir-opt || true)}"
mlir_translate="${MLIR_TRANSLATE:-$(command -v mlir-translate || true)}"
clang_bin="${CLANG:-$(command -v clang || true)}"

for tool in "$kero_bin" "$mlir_opt" "$mlir_translate" "$clang_bin"; do
  if [[ ! -x "$tool" ]]; then
    echo "direct MLIR tool is missing or not executable: $tool" >&2
    exit 2
  fi
done

for tool in "$mlir_opt" "$mlir_translate" "$clang_bin"; do
  case "$tool" in
    *[Mm][Oo][Jj][Oo]*)
      echo "direct MLIR backend refuses Mojo tool: $tool" >&2
      exit 2
      ;;
  esac
done

# The target is a declared build input (docs/backend.md, "Build target
# contract"): read from kero.toml, overridable with KERO_TARGET. Never the
# ambient host machine.
declared_target="$(sed -n 's/^target = "\(.*\)"$/\1/p' kero.toml | head -1)"
target="${KERO_TARGET:-$declared_target}"
if [[ -z "$target" ]]; then
  echo "direct MLIR target must be declared in kero.toml [build] or with KERO_TARGET" >&2
  exit 2
fi
expected_status="${KERO_EXPECTED_EXIT:-42}"

mlir_path="${output_path}.mlir"
facts_path="${mlir_path}.seed.json"
lowered_path="${output_path}.lowered.mlir"
llvm_path="${output_path}.ll"
run_log="${output_path}.commands"

{
  printf 'kero=%q\n' "$kero_bin"
  printf 'mlir-opt=%q\n' "$mlir_opt"
  printf 'mlir-translate=%q\n' "$mlir_translate"
  printf 'clang=%q\n' "$clang_bin"
  printf 'target=%q\n' "$target"
  printf 'source=%q\n' "$source_path"
  printf 'frontend=build --backend=mlir --target=%q --out=%q %q\n' "$target" "$mlir_path" "$source_path"
  printf 'opt=--lower-affine --finalize-memref-to-llvm --convert-arith-to-llvm --convert-index-to-llvm --convert-cf-to-llvm --convert-func-to-llvm --reconcile-unrealized-casts\n'
  printf 'translate=--mlir-to-llvmir\n'
  printf 'link=-o %q\n' "$output_path"
  printf 'expected-exit=%q\n' "$expected_status"
} > "$run_log"

"$kero_bin" build --backend=mlir --target="$target" --out="$mlir_path" "$source_path"
if ! grep -q '"valid": true' "$facts_path"; then
  echo "direct MLIR frontend did not produce valid seed facts: $facts_path" >&2
  exit 1
fi
if ! grep -q 'loc("kero:' "$mlir_path"; then
  echo "direct MLIR module is missing Kero source locations: $mlir_path" >&2
  exit 1
fi
"$mlir_opt" "$mlir_path" \
  --lower-affine \
  --finalize-memref-to-llvm \
  --convert-arith-to-llvm \
  --convert-index-to-llvm \
  --convert-cf-to-llvm \
  --convert-func-to-llvm \
  --reconcile-unrealized-casts \
  -o "$lowered_path"
"$mlir_translate" --mlir-to-llvmir "$lowered_path" -o "$llvm_path"
"$clang_bin" --target="$target" "$llvm_path" -o "$output_path"

set +e
"$output_path"
status=$?
set -e
if [[ "$status" -ne "$expected_status" ]]; then
  printf 'result=%s expected=%s\n' "$status" "$expected_status" >&2
  exit 1
fi
printf 'result=%s\n' "$status"
