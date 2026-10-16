#!/bin/sh
set -eu
[ "$#" = 1 ] && case "$1" in /*) true;; *) false;; esac || { echo 'usage: build.sh /absolute/executable' >&2; exit 1; }
root=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P)
mkdir -p -- "$(dirname -- "$1")"
out=$(CDPATH= cd -- "$(dirname -- "$1")" && pwd -P)
case "$out/" in "$root/"*) echo 'build outside the source tree' >&2; exit 1;; esac
[ ! -L "$1" ] || { echo 'output must not be a symlink' >&2; exit 1; }
output="$out/$(basename -- "$1")"
compiler=${ATS:-patscc}
command -v "$compiler" >/dev/null 2>&1 || { echo "missing ATS compiler: $compiler" >&2; exit 1; }
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT HUP INT TERM
cd "$work"
"$compiler" -DATS_MEMALLOC_LIBC -O2 -IATS "$root" -include "$root/host.h" \
  -o "$output" "$root/main.dats" "$root/records.dats" "$root/pipeline.dats" "$root/host.c"
