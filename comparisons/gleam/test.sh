#!/bin/sh
set -eu
command -v gleam >/dev/null
command -v erl >/dev/null
command -v erlc >/dev/null
root=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' 0
trap 'exit 1' HUP INT TERM
cp "$root/gleam.toml" "$root/manifest.toml" "$work/"
cp -R "$root/src" "$root/test" "$work/"
erlc -Werror -o "$work" "$root/src/beam_host.erl"
(cd "$work" && gleam build --warnings-as-errors && gleam test)
