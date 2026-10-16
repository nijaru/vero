#!/bin/sh
set -eu
[ "$#" -ge 1 ] && [ "$#" -le 2 ] || { echo 'usage: build.sh /absolute/executable [tests]' >&2; exit 1; }
case "$1" in /*) ;; *) echo 'destination must be absolute' >&2; exit 1;; esac
src=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P)
root=$(CDPATH= cd -- "$src/../.." && pwd -P)
mkdir -p "$(dirname -- "$1")"
out=$(CDPATH= cd -- "$(dirname -- "$1")" && pwd -P)
case "$out/" in "$root/"*) echo 'build outside the source tree' >&2; exit 1;; esac
entry=main
if [ "$#" -eq 2 ]; then
  [ "$2" = tests ] || { echo 'second argument must be tests' >&2; exit 1; }
  entry=tests
fi
exec "${KOKA:-koka}" -O2 -i"$src" --builddir="$out/koka-cache" \
  -o "$out/$(basename -- "$1")" "$src/$entry.kk"
