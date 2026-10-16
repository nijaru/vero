#!/bin/sh
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
compiler=${ATS:-patscc}
command -v "$compiler" >/dev/null 2>&1 || { echo "missing ATS compiler: $compiler" >&2; exit 1; }
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT HUP INT TERM
"$root/build.sh" "$work/program"
python3 "$root/../run.py" --binary "$work/program" --generated
cd "$work"
"$compiler" -DATS_MEMALLOC_LIBC -O2 -IATS "$root" -include "$root/host.h" \
  -o "$work/tests" "$root/tests.dats" "$root/host.c"
"$work/tests"
if "$compiler" -tcats -IATS "$root" "$root/negative/duplicate.dats" > "$work/negative.log" 2>&1; then
  echo 'double free unexpectedly typechecked' >&2; exit 1
fi
grep -q 'no longer available' "$work/negative.log" || { cat "$work/negative.log" >&2; exit 1; }
echo 'ATS focused resource/progress controls passed'
