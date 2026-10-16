#!/bin/sh
set -eu
if [ "$#" -lt 1 ] || [ "$#" -gt 2 ]; then
    echo 'usage: test.sh /absolute/output-directory [--polonius]' >&2
    exit 1
fi
case "$1" in
    /*) out=$1 ;;
    *) echo 'output directory must be absolute' >&2; exit 1 ;;
esac
experimental=false
if [ "$#" -eq 2 ]; then
    case "$2" in
        --polonius) experimental=true ;;
        *) echo 'only --polonius is supported' >&2; exit 1 ;;
    esac
fi
src=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
runner="$src/../run.py"
"$src/build.sh" "$out/records"
rustfmt --edition 2024 --check "$src"/src/*.rs "$src"/controls/*.rs
# Both default/debug and optimized tests; standalone rustc avoids workspace policy.
rustc --edition=2024 -D warnings --test --crate-name rust_comparison \
    "$src/src/lib.rs" -o "$out/tests-debug"
"$out/tests-debug"
rustc --edition=2024 -C opt-level=2 -D warnings --test --crate-name rust_comparison \
    "$src/src/lib.rs" -o "$out/tests-opt"
"$out/tests-opt"
clippy-driver --edition=2024 -C opt-level=2 -D warnings --crate-name rust_comparison \
    --crate-type=rlib "$src/src/lib.rs" -o "$out/libclippy.rlib"
clippy-driver --edition=2024 -C opt-level=2 -D warnings --test --crate-name rust_comparison \
    "$src/src/lib.rs" -o "$out/clippy-tests"
clippy-driver --edition=2024 -C opt-level=2 -D warnings "$src/src/main.rs" \
    --extern "rust_comparison=$out/librust_comparison.rlib" -o "$out/clippy-main"
python3 "$runner" --binary "$out/records" --generated
# The independent cases also exercise a nonoptimized application build.
rustc --edition=2024 -D warnings --crate-name rust_comparison --crate-type=rlib \
    "$src/src/lib.rs" -o "$out/librust_comparison_debug.rlib"
rustc --edition=2024 -D warnings "$src/src/main.rs" \
    --extern "rust_comparison=$out/librust_comparison_debug.rlib" -o "$out/records-debug"
python3 "$runner" --binary "$out/records-debug" --generated

if rustc --edition=2024 -C opt-level=2 -D warnings "$src/controls/returning_filter.rs" \
    --extern "rust_comparison=$out/librust_comparison.rlib" \
    -o "$out/returning-filter" >"$out/returning-filter.log" 2>&1; then
    echo 'stable returning filter now compiles; reassess the documented control' >&2
    exit 1
fi
grep -q 'error\[E0499\]' "$out/returning-filter.log"
grep -q 'previous iteration of the loop' "$out/returning-filter.log"
grep -q 'returning this value requires' "$out/returning-filter.log"
if rustc --edition=2024 -C opt-level=2 -D warnings "$src/controls/live_frame.rs" \
    --extern "rust_comparison=$out/librust_comparison.rlib" \
    -o "$out/live-frame" >"$out/live-frame.log" 2>&1; then
    echo 'live-frame/second-next control unexpectedly compiled' >&2
    exit 1
fi
grep -q 'error\[E0499\]' "$out/live-frame.log"
grep -q 'first borrow later used here' "$out/live-frame.log"
echo 'stable controls: expected E0499 in returning filter and live-frame reuse'

if "$experimental"; then
    # Deliberate, command-local opt-in; never a fallback for the main application.
    RUSTC_BOOTSTRAP=1 rustc -Zpolonius --edition=2024 -C opt-level=2 -D warnings \
        "$src/controls/returning_filter.rs" --extern "rust_comparison=$out/librust_comparison.rlib" \
        -o "$out/returning-filter-polonius"
    "$out/returning-filter-polonius"
    if RUSTC_BOOTSTRAP=1 rustc -Zpolonius --edition=2024 -D warnings \
        "$src/controls/live_frame.rs" --extern "rust_comparison=$out/librust_comparison.rlib" \
        -o "$out/live-frame-polonius" >"$out/live-frame-polonius.log" 2>&1; then
        echo 'experimental checker unexpectedly accepted live-frame reuse' >&2
        exit 1
    fi
    grep -q 'error\[E0499\]' "$out/live-frame-polonius.log"
    echo 'Polonius live-frame control: expected E0499'
fi
