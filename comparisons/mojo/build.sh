#!/bin/sh
set -eu

if [ "$#" -ne 1 ] || [ "${1#/}" = "$1" ]; then
    echo "usage: $0 /absolute/executable" >&2
    exit 1
fi

source_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P)
checkout_dir=$(CDPATH= cd -- "$source_dir/../.." && pwd -P)
output_dir=$(CDPATH= cd -- "$(dirname -- "$1")" && pwd -P)
case "$output_dir/" in
    "$checkout_dir/"*) echo "build output must be outside the checkout" >&2; exit 1 ;;
esac
if [ -L "$1" ]; then
    echo "build output must not be a symlink" >&2
    exit 1
fi

if [ -n "${MOJO:-}" ]; then
    compiler=$MOJO
elif command -v mojo >/dev/null 2>&1; then
    compiler=$(command -v mojo)
else
    compiler=$HOME/.pixi/bin/mojo
fi
if [ ! -x "$compiler" ]; then
    echo "Mojo compiler unavailable: $compiler (set MOJO)" >&2
    exit 1
fi

exec "$compiler" build -O3 "$source_dir/main.mojo" -o "$1"
