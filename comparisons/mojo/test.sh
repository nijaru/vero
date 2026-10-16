#!/bin/sh
set -eu

source_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P)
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

work=$(mktemp -d "${TMPDIR:-/tmp}/vero-mojo-tests.XXXXXXXX")
trap 'rm -rf "$work"' EXIT HUP INT TERM

for level in 0 3; do
    "$compiler" build -O"$level" "$source_dir/tests.mojo" -o "$work/tests-O$level"
    "$work/tests-O$level"
done

check_rejection() {
    control=$1
    reason=$2
    if "$compiler" build -I "$source_dir" \
        "$source_dir/controls/$control.mojo" -o "$work/$control" \
        >"$work/rejection.log" 2>&1; then
        echo "$control unexpectedly compiled" >&2
        exit 1
    fi
    if ! grep -q "$reason" "$work/rejection.log"; then
        echo "$control failed for an unexpected reason" >&2
        grep . "$work/rejection.log" >&2
        exit 1
    fi
    printf '%s\n' "$control rejected for the intended reason"
}

check_rejection recover_live_view "use of uninitialized value 'index'"
check_rejection field_capture "aliasing values passed mutably"
