#!/bin/sh
set -eu
[ "$#" = 1 ] && case "$1" in /*) true;; *) false;; esac || { echo 'usage: build.sh /absolute/executable' >&2; exit 1; }
root=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P)
mkdir -p -- "$(dirname -- "$1")"
out=$(CDPATH= cd -- "$(dirname -- "$1")" && pwd -P)
case "$out/" in "$root/"*) echo 'build outside the source tree' >&2; exit 1;; esac
[ ! -L "$1" ] || { echo 'output must not be a symlink' >&2; exit 1; }
output="$out/$(basename -- "$1")"
compiler=${VALEN:-valec}
compiler=$(command -v "$compiler") || { echo 'missing Valen standalone compiler' >&2; exit 1; }
source_root=${VALEN_SOURCE:-$(CDPATH= cd -- "$(dirname -- "$compiler")/../.." && pwd)}
resources=${VALEN_BUILTINS:-$source_root/src/builtins/resources}
runtime=$source_root/Backend/builtins
[ -f "$resources/arrays.vale" ] && [ -f "$runtime/math.c" ] || {
  echo 'missing Valen builtin resources or C runtime sources; set VALEN_SOURCE' >&2; exit 1;
}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT HUP INT TERM
mkdir "$work/builtins"
# The source-tree resources directory lacks the C runtime that the standalone
# linker expects beside the .vale files. Stage both compiler dependencies only.
cp "$resources"/*.vale "$work/builtins/"
cp "$runtime"/*.[ch] "$work/builtins/"
"$compiler" build --no-std --borrow-check --builtins-dir-override "$work/builtins" \
  --output-dir "$work/build" main="$root/src"
cp "$work/build/main" "$output"
