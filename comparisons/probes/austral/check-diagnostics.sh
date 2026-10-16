#!/bin/sh
set -eu
AUSTRAL=${AUSTRAL:-austral}
command -v "$AUSTRAL" >/dev/null 2>&1 || { echo "missing Austral compiler: $AUSTRAL" >&2; exit 1; }
: "${AUSTRAL_STDLIB:?set AUSTRAL_STDLIB to the matching checkout standard/src}"
source_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/vero-austral-diagnostics.XXXXXXXX")
trap 'rm -rf "$work"' EXIT HUP INT TERM
cd "$work"
reject() {
    module=$1
    expected=$2
    if "$AUSTRAL" compile "$AUSTRAL_STDLIB/Buffer.aui,$AUSTRAL_STDLIB/Buffer.aum" \
        "$source_dir/diagnostics/$module.aum" --entrypoint="$module:main" \
        --target-type=c --output="$work/$module.c" > "$work/$module.log" 2>&1; then
        echo "unexpectedly compiled: $module; reassess the recorded limitation" >&2
        exit 1
    fi
    grep -F "$expected" "$work/$module.log" >/dev/null || {
        echo "unexpected failure for $module" >&2
        head -80 "$work/$module.log" >&2
        exit 1
    }
    printf '%s: confirmed %s\n' "$module" "$expected"
}
reject GenericResource "type_universe of a MonoTy"
reject RegionRecursion "No binding for this parameter: R"
