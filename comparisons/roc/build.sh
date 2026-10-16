#!/bin/sh
set -eu
[ "$#" -eq 1 ] || { echo 'usage: build.sh /absolute/executable' >&2; exit 1; }
case $1 in /*) ;; *) echo 'destination must be absolute' >&2; exit 1;; esac
source_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P)
mkdir -p -- "$(dirname -- "$1")"
out=$(CDPATH= cd -- "$(dirname -- "$1")" && pwd -P)
case "$out/" in "$source_dir/"*) echo 'build outside the source tree' >&2; exit 1;; esac
[ ! -L "$1" ] || { echo 'output must not be a symlink' >&2; exit 1; }
output="$out/$(basename -- "$1")"
ROC=${ROC:-roc}
command -v "$ROC" >/dev/null 2>&1 || { echo "missing Roc compiler: $ROC" >&2; exit 1; }
work=$(mktemp -d "${TMPDIR:-/tmp}/vero-roc.XXXXXXXX")
trap 'rm -rf "$work"' EXIT HUP INT TERM
cp "$source_dir"/*.roc "$work/"
cp -R "$source_dir/platform" "$work/platform"
case $(uname -s) in Darwin) ;; *) echo 'this host adapter is qualified only for macOS' >&2; exit 1;; esac
case $(uname -m) in arm64) target=arm64mac;; x86_64) target=x64mac;; *) echo 'unqualified host architecture' >&2; exit 1;; esac
mkdir -p "$work/platform/targets/$target"
cc -std=c11 -Wall -Wextra -Werror -O2 -c "$source_dir/host.c" -o "$work/host.o"
ar rcs "$work/platform/targets/$target/libhost.a" "$work/host.o"
"$ROC" check "$work/Main.roc"
"$ROC" build --opt="${ROC_OPT:-speed}" --output="$output" "$work/Main.roc"
