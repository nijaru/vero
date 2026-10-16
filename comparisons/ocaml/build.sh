#!/bin/sh
set -eu

if [ "$#" -lt 1 ] || [ "$#" -gt 2 ]; then
    echo "usage: build.sh /absolute/executable [tests]" >&2
    exit 2
fi
case "$1" in
    /*) ;;
    *) echo "executable path must be absolute" >&2; exit 2 ;;
esac
entry=main
if [ "$#" -eq 2 ]; then
    if [ "$2" != tests ]; then
        echo "second argument must be tests" >&2
        exit 2
    fi
    entry=tests
fi
source_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd -P)
mkdir -p -- "$(dirname -- "$1")"
destination=$(CDPATH= cd -- "$(dirname -- "$1")" && pwd -P)
case "$destination/" in
    "$source_dir/"*) echo "build destination must be outside source tree" >&2; exit 2 ;;
esac
executable="$destination/$(basename -- "$1")"
compiler=${OCAMLOPT:-ocamlopt}

# Explicit -o paths keep .cmi/.cmx/.o and the executable together, even when
# invoked from the source directory. No opam, dune, or non-stdlib libraries.
compile() {
    "$compiler" -w +a-4-40-42-70 -warn-error +a-4-40-42-70 -strict-sequence \
        -I "$destination" -c -o "$destination/$1.$2" "$source_dir/$1.$3"
}
objects=
for unit in slice json pool records source store writer pipeline drivers "$entry"; do
    if [ -f "$source_dir/$unit.mli" ]; then
        compile "$unit" cmi mli
    fi
    compile "$unit" cmx ml
    objects="$objects $unit.cmx"
done
# The unit names above are fixed (not paths); quote the directory separately.
(cd "$destination" && "$compiler" -o "$executable" $objects)
