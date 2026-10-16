#!/bin/sh
set -eu

case "${1-}" in
/*) ;;
*)
	echo 'usage: build.sh /absolute/executable' >&2
	exit 1
	;;
esac

source_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P)
output_dir=$(CDPATH= cd -- "$(dirname -- "$1")" && pwd -P)
output="$output_dir/$(basename -- "$1")"
case "$output" in
"$source_dir"/*)
	echo 'output must be outside sources' >&2
	exit 1
	;;
esac

compiler=${ODIN:-odin}
command -v "$compiler" >/dev/null 2>&1 || {
	echo 'Odin unavailable (set ODIN)' >&2
	exit 1
}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT HUP INT TERM
cd "$work"
"$compiler" build "$source_dir" -out:"$output" -o:speed -strict-style -vet
