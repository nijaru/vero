#!/bin/sh
set -eu
case ${1-} in /*) ;; *) echo 'usage: build.sh /absolute/executable' >&2; exit 1;; esac
AUSTRAL=${AUSTRAL:-austral}
command -v "$AUSTRAL" >/dev/null 2>&1 || { echo "missing Austral compiler: $AUSTRAL" >&2; exit 1; }
: "${AUSTRAL_STDLIB:?set AUSTRAL_STDLIB to the matching checkout standard/src}"
source_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/vero-austral-kernel.XXXXXXXX")
trap 'rm -rf "$work"' EXIT HUP INT TERM
cd "$work"
"$AUSTRAL" compile "$AUSTRAL_STDLIB/Buffer.aui,$AUSTRAL_STDLIB/Buffer.aum" \
    "$source_dir/Bytes.aui,$source_dir/Bytes.aum" \
    "$source_dir/Records.aui,$source_dir/Records.aum" \
    "$source_dir/Resource.aui,$source_dir/Resource.aum" \
    "$source_dir/Store.aui,$source_dir/Store.aum" \
    "$source_dir/Writer.aui,$source_dir/Writer.aum" \
    "$source_dir/Main.aum" --entrypoint=Main:main --target-type=c --output="$work/program.c"
case ${AUSTRAL_OPT:-2} in 0|2) ;; *) echo 'AUSTRAL_OPT must be 0 or 2' >&2; exit 1;; esac
cc -std=c11 "-O${AUSTRAL_OPT:-2}" "$work/program.c" -lm -o "$1"
