#!/usr/bin/env bash
# Str/String naming probe (docs/gates.md, R4).
#
# Reports mechanical Str-vs-String usage per lane. The rename trigger is
# review-based (>1 confusion event per lane); this probe informs that review
# and never fails the gate by itself.
set -u
root_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

probe_lane() {
  local lane_name="$1"; shift
  local str_count=0 string_count=0
  for file in "$@"; do
    [[ -f "$file" ]] || continue
    str_count=$((str_count + $(grep -oE '\bStr\b' "$file" | wc -l | tr -d ' ')))
    string_count=$((string_count + $(grep -oE '\bString\b' "$file" | wc -l | tr -d ' ')))
  done
  local mixed="no"
  if ((str_count > 0 && string_count > 0)); then mixed="yes"; fi
  echo "str-string-probe=$lane_name str=$str_count string=$string_count mixed=$mixed"
}

probe_lane docs-spec "$root_dir"/docs/spec/*.md
probe_lane docs-normative "$root_dir"/docs/grammar.md "$root_dir"/docs/grammar-catalog.md
probe_lane examples "$root_dir"/examples/*.kero
probe_lane conformance "$root_dir"/tests/conformance/workloads/*.kero
exit 0
