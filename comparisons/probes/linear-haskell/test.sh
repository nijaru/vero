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
for opt in 0 2; do
    ghc -XLinearTypes -O"$opt" "$src/kernel.hs" -o "$out/kernel-O$opt" \
        -outputdir "$out/ghc-O$opt"
    "$out/kernel-O$opt" > "$out/out-O$opt"
    printf '%s\n' 'Tally 2 30 2 4' 'Tally 1 20 1 2' '107' > "$out/expected"
    cmp "$out/expected" "$out/out-O$opt"
done
if ghc -XLinearTypes -fno-code "$src/controls/reuse_slot.hs" \
    -outputdir "$out/ghc-control" > "$out/control.log" 2>&1; then
    echo 'reuse control unexpectedly compiled' >&2
    exit 1
fi
grep -q "Many" "$out/control.log"
grep -q "One" "$out/control.log"
echo 'linear kernel and reuse control passed'
