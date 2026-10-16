#!/bin/sh
set -eu
compiler=${CXX:-/usr/bin/clang++}
command -v "$compiler" >/dev/null 2>&1 || { echo "$compiler required" >&2; exit 1; }
root=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
work=$(mktemp -d "${TMPDIR:-/tmp}/vero-cpp-tests.XXXXXX")
trap 'rm -rf "$work"' EXIT HUP INT TERM
set --
for file in "$root"/src/*.cpp; do
    case "$file" in */main.cpp) ;; *) set -- "$@" "$file" ;; esac
done
for optimization in -O0 -O2; do
    "$compiler" -std=c++23 -Wall -Wextra -Wpedantic -Werror "$optimization" -g \
        "$@" "$root/tests.cpp" -o "$work/tests"
    "$work/tests"
done
"$compiler" -std=c++23 -Wall -Wextra -Wpedantic -Werror -O0 -g \
    "$root"/src/*.cpp -o "$work/debug-program"
python3 "$root/../run.py" --binary "$work/debug-program" --generated
"$compiler" -std=c++23 -Wall -Wextra -Wpedantic -Werror -O1 -g \
    -fsanitize=address,undefined -fno-omit-frame-pointer \
    "$@" "$root/tests.cpp" -o "$work/sanitized-tests"
"$work/sanitized-tests"
"$compiler" -std=c++23 -Wall -Wextra -Wpedantic -Werror -O1 -g \
    -fsanitize=address,undefined -fno-omit-frame-pointer \
    "$root"/src/*.cpp -o "$work/sanitized-program"
python3 "$root/../run.py" --binary "$work/sanitized-program" --generated
"$root/build.sh" "$work/program"
python3 "$root/../run.py" --binary "$work/program" --generated
