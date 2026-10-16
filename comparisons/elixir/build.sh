#!/bin/sh
set -eu
if [ "$#" -ne 1 ]; then
  echo 'usage: build.sh /absolute/executable' >&2
  exit 1
fi
case "$1" in /*) ;; *) echo 'destination must be absolute' >&2; exit 1 ;; esac
command -v elixir >/dev/null
command -v elixirc >/dev/null
root=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
out=$1
mkdir -p "$(dirname -- "$out")"
work=$(mktemp -d)
trap 'rm -rf "$work"' 0
trap 'exit 1' HUP INT TERM
mkdir "$work/beam"
elixirc --warnings-as-errors -o "$work/beam" "$root"/lib/*.ex
cat > "$work/launcher" <<'LAUNCHER'
#!/bin/sh
set -eu
command -v elixir >/dev/null
exec elixir --erl '+S 2:2' -pa "$0.beam" -e 'Comparison.CLI.main(System.argv())' -- "$@"
LAUNCHER
chmod +x "$work/launcher"
rm -rf "$out.beam"
mv "$work/beam" "$out.beam"
mv "$work/launcher" "$out"
