#!/bin/sh
set -eu
if [ "$#" -ne 1 ]; then
    echo 'usage: build.sh /absolute/destination/executable' >&2
    exit 1
fi
case "$1" in
    /*) ;;
    *) echo 'destination must be absolute' >&2; exit 1 ;;
esac
src=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
dest=$1
out=$(dirname -- "$dest")
mkdir -p "$out"
exec zig build-exe "$src/main.zig" -O ReleaseSafe -lc \
    --cache-dir "$out/zig-cache" --global-cache-dir "$out/zig-global-cache" \
    -femit-bin="$dest"
