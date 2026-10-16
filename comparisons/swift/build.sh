#!/bin/sh
set -eu
case "${1-}" in /*) ;; *) echo 'usage: build.sh /absolute/executable' >&2; exit 1 ;; esac
command -v swiftc >/dev/null 2>&1 || { echo 'swiftc required' >&2; exit 1; }
root=$(CDPATH= cd -P -- "$(dirname -- "$0")" && pwd)
outdir=$(CDPATH= cd -P -- "$(dirname -- "$1")" && pwd)
output="$outdir/$(basename -- "$1")"
case "$output" in "$root"|"$root"/*) echo 'artifacts must be outside sources' >&2; exit 1 ;; esac
[ ! -L "$output" ] || { echo 'output must not be a symlink' >&2; exit 1; }
exec swiftc -swift-version 6 -O -warnings-as-errors "$root"/Sources/*.swift -o "$output"
