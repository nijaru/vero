#!/bin/sh
set -eu
source_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/vero-austral-check.XXXXXXXX")
trap 'rm -rf "$work"' EXIT HUP INT TERM
"$source_dir/build.sh" "$work/program"
"$work/program" > "$work/output"
printf '%s\n' \
    '{"accepted":2,"sum":30,"checksum":32,"audit":4}' \
    '{"accepted":1,"sum":20,"checksum":21,"audit":2}' > "$work/expected"
cmp "$work/expected" "$work/output"
"$source_dir/check-diagnostics.sh"
printf '%s\n' 'Austral kernel and recorded diagnostics passed'
