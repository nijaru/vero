#!/usr/bin/env bash
set -euo pipefail

if [[ $# -lt 1 || $# -gt 2 ]]; then
  echo "usage: $0 SOURCE [OUTPUT]" >&2
  exit 2
fi

root_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
source_path="$1"
output_path="${2:-$root_dir/.kero-build/kero-stage2-direct}"
output_dir="$(dirname "$output_path")"
mkdir -p "$output_dir"

stage2_bin="${KERO_STAGE2_BIN:-$root_dir/.kero-build/kero-stage2}"
stage2_source="${KERO_STAGE2_SOURCE:-$root_dir/.kero-build/kero-stage2.mojo}"
mlir_opt="${MLIR_OPT:-$(command -v mlir-opt || true)}"
mlir_translate="${MLIR_TRANSLATE:-$(command -v mlir-translate || true)}"
clang_bin="${CLANG:-$(command -v clang || true)}"

if [[ ! -x "$stage2_bin" ]]; then
  "$root_dir/tools/stage2_probe.sh" >/dev/null
fi

for tool in "$stage2_bin" "$mlir_opt" "$mlir_translate" "$clang_bin"; do
  if [[ ! -x "$tool" ]]; then
    echo "stage-2 direct MLIR tool is missing or not executable: $tool" >&2
    exit 2
  fi
done

for tool in "$mlir_opt" "$mlir_translate" "$clang_bin"; do
  case "$tool" in
    *[Mm][Oo][Jj][Oo]*)
      echo "stage-2 direct MLIR backend refuses Mojo tool: $tool" >&2
      exit 2
      ;;
  esac
done

target="${KERO_TARGET:-$($clang_bin -dumpmachine 2>/dev/null || true)}"
if [[ -z "$target" ]]; then
  echo "stage-2 direct MLIR target must be declared with KERO_TARGET" >&2
  exit 2
fi
expected_exit="${KERO_EXPECTED_EXIT:-42}"

mlir_path="${output_path}.mlir"
facts_path="${mlir_path}.stage2.txt"
lowered_path="${output_path}.lowered.mlir"
llvm_path="${output_path}.ll"
run_log="${output_path}.commands"

{
  printf 'frontend=seed-built-stage2-compile_source\n'
  printf 'stage2.source=%q\n' "$stage2_source"
  printf 'stage2.binary=%q\n' "$stage2_bin"
  printf 'mlir-opt=%q\n' "$mlir_opt"
  printf 'mlir-translate=%q\n' "$mlir_translate"
  printf 'clang=%q\n' "$clang_bin"
  printf 'target=%q\n' "$target"
  printf 'source=%q\n' "$source_path"
  printf 'frontend=compile_source --emit-mlir --target=%q %q\n' "$target" "$source_path"
  printf 'opt=--lower-affine --finalize-memref-to-llvm --convert-arith-to-llvm --convert-index-to-llvm --convert-cf-to-llvm --convert-func-to-llvm --reconcile-unrealized-casts\n'
  printf 'translate=--mlir-to-llvmir\n'
  printf 'link=-o %q\n' "$output_path"
  printf 'expected-exit=%q\n' "$expected_exit"
} > "$run_log"

"$stage2_bin" "$source_path" --emit-mlir "$target" > "$mlir_path"
"$stage2_bin" "$source_path" > "$facts_path"
if ! grep -q '^module attributes' "$mlir_path"; then
  echo "Kero stage-2 MLIR output is missing a module: $mlir_path" >&2
  exit 1
fi
if ! grep -q 'func.func @main' "$mlir_path"; then
  echo "Kero stage-2 MLIR output is missing main: $mlir_path" >&2
  exit 1
fi
if ! grep -q 'loc("kero:' "$mlir_path"; then
  echo "Kero stage-2 MLIR output is missing Kero source locations: $mlir_path" >&2
  exit 1
fi
if ! grep -q '^schema=kero.scalar.mlir.v0$' "$facts_path"; then
  echo "Kero stage-2 scalar facts are missing: $facts_path" >&2
  exit 1
fi
if ! grep -q '^valid=true$' "$facts_path"; then
  echo "Kero stage-2 scalar facts are invalid: $facts_path" >&2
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
actual_exit=$?
set -e
if [[ "$actual_exit" -ne "$expected_exit" ]]; then
  printf 'result=%s expected=%s\n' "$actual_exit" "$expected_exit" >&2
  exit 1
fi
printf 'result=%s\n' "$actual_exit"
