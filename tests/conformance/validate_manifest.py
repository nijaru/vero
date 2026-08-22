#!/usr/bin/env python3
"""Validate the source-first conformance manifest without a compiler."""

from __future__ import annotations

import argparse
import re
import sys
import tomllib
from pathlib import Path


ARTIFACTS = {"tokens", "tree", "format", "expand", "diag", "facts", "lower", "run"}

# Productions marked unavailable for general-program-v0 by the table in
# docs/grammar-catalog.md. They may appear only in prototype-superset cases.
UNAVAILABLE_RULES = {
    "async_let_stmt",
    "await_expression",
    "async_with_stmt",
    "nosuspend_stmt",
    "capability_clause",
    "with_stmt",
    "region_stmt",
    "comptime_stmt",
    "dyn_type",
    "foreign_decl",
    "export_decl",
    "try_expression",
}
PROFILES = {"general-v0", "prototype-superset"}

# Product gates from docs/gates.md. A case may only claim a gate at or above
# general-v0 when its profile is general-v0; prototype-superset cases cap at
# hosted-preview.
GATES = {"hosted-preview", "general-v0", "provider-beta", "stable-core"}
V0_OR_ABOVE = GATES - {"hosted-preview"}
FAMILIES = {
    "cli",
    "compiler",
    "parser",
    "data",
    "service",
    "numeric",
    "ffi",
    "generated",
    "scalar",
}
CONFIRMS = {"error-composition-single-e-from"}


def grammar_productions(grammar: Path) -> set[str]:
    lines = grammar.read_text(encoding="utf-8").splitlines()
    productions: set[str] = set()
    in_ebnf = False
    for index, line in enumerate(lines):
        if line.strip() == "```ebnf":
            in_ebnf = True
            continue
        if in_ebnf and line.strip() == "```":
            in_ebnf = False
            continue
        if not in_ebnf:
            continue
        direct = re.match(r"^\s*([a-z][a-z_0-9]*)\s*=", line)
        if direct:
            productions.add(direct.group(1))
            continue
        continuation = re.match(r"^\s*([a-z][a-z_0-9]*)\s*$", line)
        if continuation and index + 1 < len(lines) and lines[index + 1].lstrip().startswith("="):
            productions.add(continuation.group(1))
    return productions


def fail(message: str, errors: list[str]) -> None:
    errors.append(message)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--root", type=Path, default=Path(__file__).parent)
    parser.add_argument("--grammar", type=Path, default=Path("docs/grammar.md"))
    parser.add_argument(
        "--catalog", type=Path, default=Path("docs/grammar-catalog.md")
    )
    args = parser.parse_args()

    root = args.root.resolve()
    manifest_path = root / "manifest.toml"
    grammar = args.grammar.resolve()
    catalog = args.catalog.resolve()
    errors: list[str] = []
    try:
        manifest = tomllib.loads(manifest_path.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError) as error:
        print(f"manifest error: {error}", file=sys.stderr)
        return 1

    cases = manifest.get("case")
    if not isinstance(cases, list):
        print("manifest error: expected [[case]] records", file=sys.stderr)
        return 1

    known_rules = grammar_productions(grammar)
    catalog_rules = grammar_productions(catalog)
    ids: set[str] = set()
    covered_rules: set[str] = set()
    covered_by_profile: dict[str, set[str]] = {"general-v0": set(), "prototype-superset": set()}
    cases_by_profile: dict[str, int] = {"general-v0": 0, "prototype-superset": 0}
    pending_value = manifest.get("pending_rules", [])
    if not isinstance(pending_value, list) or not all(
        isinstance(rule, str) for rule in pending_value
    ):
        fail("pending_rules must be a list of strings", errors)
        pending_rules: set[str] = set()
    else:
        pending_rules = set(pending_value)
        unknown_pending = pending_rules - known_rules - catalog_rules
        if unknown_pending:
            fail(f"pending_rules: unknown grammar rules {sorted(unknown_pending)}", errors)
    referenced: set[Path] = set()
    required = {"id", "source", "phase", "expect", "artifacts", "rules"}

    for index, case in enumerate(cases, start=1):
        prefix = f"case {index}"
        missing = required - case.keys()
        if missing:
            fail(f"{prefix}: missing fields {sorted(missing)}", errors)
        case_id = case.get("id")
        if not isinstance(case_id, str) or not case_id:
            fail(f"{prefix}: id must be a non-empty string", errors)
        elif case_id in ids:
            fail(f"{prefix}: duplicate id {case_id}", errors)
        else:
            ids.add(case_id)

        source_value = case.get("source")
        if not isinstance(source_value, str):
            fail(f"{prefix}: source must be a string", errors)
            continue
        source = (root / source_value).resolve()
        try:
            source.relative_to(root.parent.parent)
        except ValueError:
            fail(f"{prefix}: source escapes the workspace: {source_value}", errors)
        if not source.is_file():
            fail(f"{prefix}: missing source {source_value}", errors)
        referenced.add(source)

        if case.get("expect") not in {"pass", "fail"}:
            fail(f"{prefix}: expect must be pass or fail", errors)
        artifacts = case.get("artifacts")
        if not isinstance(artifacts, list) or not artifacts:
            fail(f"{prefix}: artifacts must be a non-empty list", errors)
        else:
            unknown_artifacts = set(artifacts) - ARTIFACTS
            if unknown_artifacts:
                fail(f"{prefix}: unknown artifacts {sorted(unknown_artifacts)}", errors)
        rules = case.get("rules")
        if not isinstance(rules, list) or not rules:
            fail(f"{prefix}: rules must be a non-empty list", errors)
        else:
            unknown_rules = set(rules) - known_rules - catalog_rules
            if unknown_rules:
                fail(f"{prefix}: unknown grammar rules {sorted(unknown_rules)}", errors)
            catalog_used = set(rules) & catalog_rules
            if catalog_used and case.get("profile") != "prototype-superset":
                fail(
                    f"{prefix}: catalog productions require the "
                    f"prototype-superset profile: {sorted(catalog_used)}",
                    errors,
                )
            covered_rules.update(rules)

        profile = case.get("profile")
        if profile not in PROFILES:
            fail(
                f"{prefix}: profile must be declared as one of {sorted(PROFILES)},"
                f" got {profile!r}",
                errors,
            )
            profile = "prototype-superset"
        gate = case.get("gate")
        if case_id.startswith(("W-", "G-WHOLE-")) or gate is not None:
            if gate not in GATES:
                fail(
                    f"{prefix}: workload gate must be one of {sorted(GATES)},"
                    f" got {gate!r}",
                    errors,
                )
            elif gate in V0_OR_ABOVE and profile != "general-v0":
                fail(
                    f"{prefix}: gate {gate!r} requires profile general-v0,"
                    f" got {profile!r}",
                    errors,
                )
            family = case.get("family")
            if family is not None and family not in FAMILIES:
                fail(
                    f"{prefix}: unknown workload family {family!r} (expected one of"
                    f" {sorted(FAMILIES)})",
                    errors,
                )
            for confirms in case.get("confirms", []):
                if confirms not in CONFIRMS:
                    fail(
                        f"{prefix}: unknown confirmation {confirms!r} (expected one of"
                        f" {sorted(CONFIRMS)})",
                        errors,
                    )
        cases_by_profile[profile] += 1
        if profile == "general-v0" and isinstance(rules, list):
            unavailable_used = set(rules) & UNAVAILABLE_RULES
            if unavailable_used:
                fail(
                    f"{prefix}: general-v0 case uses unavailable productions "
                    f"{sorted(unavailable_used)}",
                    errors,
                )
        if isinstance(rules, list):
            covered_by_profile[profile].update(rules)

        if case.get("expect") == "fail" and source.is_file():
            diagnostic = source.with_suffix(".diag.json")
            if not diagnostic.is_file():
                fail(f"{prefix}: missing diagnostic artifact {diagnostic}", errors)
        if "diag" in case.get("artifacts", []) and source.is_file():
            diagnostic = source.with_suffix(".diag.json")
            if not diagnostic.is_file():
                fail(f"{prefix}: missing diagnostic artifact {diagnostic}", errors)
        if "format" in case.get("artifacts", []) and source.is_file():
            if not source.with_suffix(".fmt.kero").is_file():
                fail(f"{prefix}: missing formatter artifact for {source}", errors)
        if "expand" in case.get("artifacts", []) and source.is_file():
            if not source.with_suffix(".expand.kero").is_file():
                fail(f"{prefix}: missing expansion artifact for {source}", errors)
        if "run" in case.get("artifacts", []) and source.is_file():
            if not source.with_suffix(".run.txt").is_file():
                fail(f"{prefix}: missing run artifact for {source}", errors)

    fixture_dirs = [root / "syntax" / name for name in ("pass", "fail", "format", "expand")]
    fixture_dirs.append(root / "workloads")
    for directory in fixture_dirs:
        for source in (*directory.glob("*.kero"), *directory.glob("*.hex")):
            if source.name.endswith((".fmt.kero", ".expand.kero")):
                continue
            if source.resolve() not in referenced:
                fail(f"orphan fixture {source}", errors)

    missing_rules = known_rules - covered_rules - pending_rules
    overlap = covered_rules & pending_rules
    if missing_rules:
        fail(f"unlisted grammar rules: {sorted(missing_rules)}", errors)
    if overlap:
        fail(f"rules both covered and pending: {sorted(overlap)}", errors)

    portable_rules = known_rules - UNAVAILABLE_RULES
    missing_general = portable_rules - covered_by_profile["general-v0"] - pending_rules
    if missing_general:
        fail(
            f"general-v0 productions without a general-v0 case: {sorted(missing_general)}",
            errors,
        )
    missing_catalog = UNAVAILABLE_RULES - covered_by_profile["prototype-superset"] - pending_rules
    if missing_catalog:
        fail(
            f"unavailable productions without a prototype-superset case: "
            f"{sorted(missing_catalog)}",
            errors,
        )

    if errors:
        for error in errors:
            print(f"manifest error: {error}", file=sys.stderr)
        return 1
    print(
        f"validated {len(cases)} conformance cases; "
        f"{cases_by_profile['general-v0']} general-v0, "
        f"{cases_by_profile['prototype-superset']} prototype-superset; "
        f"{len(covered_by_profile['general-v0'] & portable_rules)}/{len(portable_rules)} "
        f"general-v0 productions covered, "
        f"{len(covered_by_profile['prototype-superset'] & UNAVAILABLE_RULES)}/{len(UNAVAILABLE_RULES)} "
        f"catalog productions covered, "
        f"{len(pending_rules)} pending migration"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
