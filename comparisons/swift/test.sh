#!/bin/sh
set -eu
command -v swiftc >/dev/null 2>&1 || { echo 'swiftc required' >&2; exit 1; }
root=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/vero-swift-tests.XXXXXX")
trap 'rm -rf "$work"' EXIT HUP INT TERM
set --
for file in "$root"/Sources/*.swift; do
    case "$file" in */CLI.swift) ;; *) set -- "$@" "$file" ;; esac
done
for optimization in -Onone -O; do
    swiftc -swift-version 6 -warnings-as-errors "$optimization" "$@" "$root/Tests.swift" -o "$work/tests"
    "$work/tests"
    if swiftc -swift-version 6 -warnings-as-errors "$optimization" -emit-library \
        "$@" "$root/controls/UnprovedFanout.swift" -o "$work/unproved.dylib" \
        >"$work/unproved.log" 2>&1; then
        echo 'unproved generic fanout unexpectedly compiled' >&2
        exit 1
    fi
    grep -q "'copy' cannot be applied to noncopyable types" "$work/unproved.log"
done
echo 'Swift generic copy control: expected rejection without Copyable proof'
swiftc -swift-version 6 -warnings-as-errors -Onone "$root"/Sources/*.swift -o "$work/debug-program"
python3 "$root/../run.py" --binary "$work/debug-program" --generated
"$root/build.sh" "$work/program"
python3 "$root/../run.py" --binary "$work/program" --generated
