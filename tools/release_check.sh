#!/usr/bin/env bash
set -euo pipefail

root_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
expected_version="0.0.1"
kero_bin="$root_dir/.kero-build/kero"

if [[ ! -x "$kero_bin" ]]; then
  echo "release check requires the built Kero executable: $kero_bin" >&2
  exit 2
fi

for manifest in "$root_dir/kero.toml" "$root_dir/mojoproject.toml"; do
  if ! grep -q "^version = \"$expected_version\"$" "$manifest"; then
    echo "release version mismatch in $manifest: expected $expected_version" >&2
    exit 1
  fi
done

expected_output="kero $expected_version (unstable developer preview)"
for invocation in --version version; do
  actual="$($kero_bin "$invocation")"
  if [[ "$actual" != "$expected_output" ]]; then
    echo "version command mismatch for $invocation: $actual" >&2
    exit 1
  fi
done

planned_output="$($kero_bin test 2>&1 || true)"
if [[ "$planned_output" != "C5007: test is planned but not implemented" ]]; then
  echo "planned command was not rejected explicitly: $planned_output" >&2
  exit 1
fi

printf 'release-check=pass\nversion=%s\nstatus=unstable-developer-preview\n' "$expected_version"
