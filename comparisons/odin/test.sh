#!/bin/sh
set -eu

source_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P)
compiler=${ODIN:-odin}
command -v "$compiler" >/dev/null 2>&1 || {
	echo 'Odin unavailable (set ODIN)' >&2
	exit 1
}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT HUP INT TERM
cd "$work"
"$compiler" test "$source_dir" -out:"$work/tests" -o:speed -strict-style -vet
