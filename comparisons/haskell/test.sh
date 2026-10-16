#!/bin/sh
set -eu

source_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P)
compiler=${GHC:-ghc}
command -v "$compiler" >/dev/null 2>&1 || {
	echo 'GHC unavailable (set GHC)' >&2
	exit 1
}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT HUP INT TERM
"$compiler" -O2 -Wall -i"$source_dir" -outputdir "$work" -main-is Tests "$source_dir/Tests.hs" -o "$work/tests"
"$work/tests"
