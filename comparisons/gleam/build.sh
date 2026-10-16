#!/bin/sh
set -eu
if [ "$#" -ne 1 ]; then
  echo 'usage: build.sh /absolute/executable' >&2
  exit 1
fi
case "$1" in /*) ;; *) echo 'destination must be absolute' >&2; exit 1 ;; esac
command -v gleam >/dev/null
command -v erl >/dev/null
command -v erlc >/dev/null
root=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
out=$1
mkdir -p "$(dirname -- "$out")"
work=$(mktemp -d)
trap 'rm -rf "$work"' 0
trap 'exit 1' HUP INT TERM
cp "$root/gleam.toml" "$root/manifest.toml" "$work/"
cp -R "$root/src" "$work/"
(cd "$work" && gleam build --warnings-as-errors)
assets="$work/bundle"
mkdir "$assets"
for ebin in "$work"/build/dev/erlang/*/ebin; do
  name=$(basename "$(dirname "$ebin")")
  mkdir -p "$assets/$name"
  cp -R "$ebin" "$assets/$name/"
done
cat > "$work/launcher" <<'LAUNCHER'
#!/bin/sh
set -eu
command -v erl >/dev/null
exec erl +S 2:2 -noshell -pa "$0.beam"/*/ebin -s comparison main -extra "$@"
LAUNCHER
chmod +x "$work/launcher"
rm -rf "$out.beam"
mv "$assets" "$out.beam"
mv "$work/launcher" "$out"
