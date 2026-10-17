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
granule=${GRANULE:-gr}
stdlib=${GRANULE_STDLIB:?set GRANULE_STDLIB to the Granule distribution StdLib directory}
"$granule" "$src/Kernel.gr" --include-path "$stdlib" --no-color > "$out/log" 2>&1
grep -q 'Outcome (Tally 2 30 2 4) (Tally 1 20 1 2) 107' "$out/log"
if "$granule" "$src/controls/Reuse.gr" --no-color > "$out/reuse.log" 2>&1; then
    echo 'reuse control unexpectedly type-checked' >&2
    exit 1
fi
grep -q 'used more than once' "$out/reuse.log"
echo 'granule kernel and reuse control passed'
