#!/bin/sh
set -eu
if [ "$#" -ne 1 ]; then
    printf 'usage: %s /absolute/destination\n' "$0" >&2
    exit 1
fi
case "$1" in
    /*) ;;
    *) printf 'destination must be absolute\n' >&2; exit 1 ;;
esac
dest=$1
mkdir -p "$(dirname "$dest")"
destdir=$(CDPATH= cd -- "$(dirname "$dest")" && pwd)
work=$(mktemp -d "$destdir/.go-build.XXXXXX")
trap 'rm -rf "$work"' 0
trap 'exit 1' HUP INT TERM
mkdir -p "$work/cache" "$work/tmp"
cd -- "$(dirname "$0")"
# Default Go compiler optimization, bounds checks and GC; no unsafe, PGO or
# external dependencies. Keep the work tree, cache and binary beside destination.
GOCACHE="$work/cache" GOTMPDIR="$work/tmp" CGO_ENABLED=0
GOTOOLCHAIN=local GOPROXY=off
export GOCACHE GOTMPDIR CGO_ENABLED GOTOOLCHAIN GOPROXY
go build -mod=readonly -pgo=off -trimpath -o "$dest" .
