#!/bin/sh
set -eu
if [ "$#" -ne 1 ]; then
    echo 'usage: test.sh /absolute/output-directory' >&2
    exit 2
fi
case "$1" in
    /*) ;;
    *) echo 'output directory must be absolute' >&2; exit 2 ;;
esac
compiler=${HC:-hc}
command -v "$compiler" >/dev/null
src=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P)
mkdir -p -- "$1"
out=$(CDPATH= cd -- "$1" && pwd -P)
case "$out/" in
    "$src/"*) echo 'output directory must be outside sources' >&2; exit 2 ;;
esac
for profile in debug optimized; do
    if [ "$profile" = optimized ]; then set -- -O; else set --; fi
    "$compiler" "$@" --no-caching --module-name Kernel \
        "$src/model.hylo" "$src/pipeline.hylo" "$src/main.hylo" \
        -o "$out/kernel-$profile"
    "$out/kernel-$profile"
done

if "$compiler" --no-caching --module-name Overlap \
    "$src/model.hylo" "$src/controls/overlap.hylo" \
    -o "$out/overlap" >"$out/overlap.log" 2>&1; then
    echo 'overlapping parent access unexpectedly compiled; do not execute it' >&2
    exit 1
fi
grep -Eq "illegal '(sink|set)' access" "$out/overlap.log"

# This control qualifies frontend acceptance only, not generic native lowering.
"$compiler" --no-caching --module-name Refusal --emit typed-ast \
    "$src/model.hylo" "$src/controls/refusal.hylo" \
    "$src/controls/refusal-main.hylo" -o "$out/refusal.typed-ast"
printf '%s\n' 'hylo: native kernel debug/optimized passed; overlap rejected; owned refusal typed only'
