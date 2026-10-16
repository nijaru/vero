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
mkdir -p -- "$out"
rustc --edition=2024 -C opt-level=2 -D warnings --crate-name rust_comparison \
    --crate-type=rlib "$src/src/lib.rs" -o "$out/librust_comparison.rlib"
rustc --edition=2024 -C opt-level=2 -D warnings "$src/src/main.rs" \
    --extern "rust_comparison=$out/librust_comparison.rlib" -o "$dest"
