#!/bin/sh
set -eu
if [ "$#" -ne 1 ]; then
    echo 'usage: test.sh /absolute/output-directory' >&2
    exit 1
fi
case "$1" in
    /*) out=$1 ;;
    *) echo 'output directory must be absolute' >&2; exit 1 ;;
esac
src=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
mkdir -p "$out"
lean -c "$out/Kernel.c" "$src/Kernel.lean"
printf '%s\n' '2/30/32/4' '1/20/21/2' '107' 'reuse 108' 'snapshot 10 99' > "$out/expected"
for opt in 0 2; do
    leanc -O"$opt" "$out/Kernel.c" -o "$out/kernel-O$opt"
    "$out/kernel-O$opt" > "$out/out-O$opt"
    cmp "$out/expected" "$out/out-O$opt"
done
echo 'Lean selection, refusal, reuse and snapshot checks passed'
