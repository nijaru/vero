# /// script
# requires-python = ">=3.12"
# dependencies = []
# ///
"""Build comparison programs and check independent workload observations."""

from __future__ import annotations

import argparse
import json
import socket
import subprocess
import tempfile
from contextlib import ExitStack
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent
LANGUAGES = (
    "rust",
    "ocaml",
    "go",
    "zig",
    "cpp",
    "swift",
    "mojo",
    "haskell",
    "odin",
    "gleam",
    "elixir",
    "koka",
    "pony",
    "roc",
    "ats",
)


@dataclass(frozen=True)
class Case:
    name: str
    arguments: list[str]
    data: bytes
    status: int
    stderr: bytes
    stdout: bytes | None
    json_output: object | None
    closed_stdout: bool = False


def load_cases() -> list[Case]:
    cases = []
    names: set[str] = set()
    for entry in json.loads((ROOT / "cases.json").read_text())["cases"]:
        name = entry["id"]
        if name in names:
            raise ValueError(f"duplicate case: {name}")
        names.add(name)

        source = entry["input"]
        if "text" in source:
            data = source["text"].encode()
        elif "hex" in source:
            data = bytes.fromhex(source["hex"])
        else:
            data = (
                source.get("prefix", "")
                + source["repeat"] * source["count"]
                + source.get("suffix", "")
            ).encode()

        if ("stdout" in entry) == ("json" in entry):
            raise ValueError(f"case must specify text or JSON stdout: {name}")
        cases.append(
            Case(
                name,
                entry["args"],
                data,
                entry["exit"],
                entry["stderr"].encode(),
                entry["stdout"].encode() if "stdout" in entry else None,
                entry.get("json"),
                entry.get("closed_stdout", False),
            )
        )
    return cases


def generated_cases() -> list[Case]:
    """Vary data independently of the fixed driver examples and their traces."""
    cases = []
    inputs = [
        [],
        [(0, 255), (1, 9)],
        [(1, 10), (1, 11), (1, 12), (1, 13)],
        [(1, 255), (0, 20), (1, 20), (1, 19)],
    ]
    for minimum, scenario in [(10, "success"), (20, "threshold")]:
        for number, messages in enumerate(inputs):
            selected = [
                (kind, value)
                for kind, value in messages
                if kind == 1 and value >= minimum
            ]
            expected = {
                "accepted": len(selected),
                "sum": sum(value for _, value in selected),
                "checksum": sum(kind + value for kind, value in selected),
                "audit_calls": 2 * len(selected),
                "frames": len(messages),
                "rows": [
                    {"value": value, "payload": [kind, value]}
                    for kind, value in selected
                ],
                "output": [value for _, value in selected],
                "flushes": 1,
                "reused": True,
                "backing": 99,
                "checkouts": len(messages) + 2,
                "returns": len(messages) + 2,
            }
            data = bytes(byte for kind, value in messages for byte in (2, kind, value))
            cases.append(
                Case(
                    f"generated-{scenario}-{number}",
                    ["pipeline", scenario],
                    data,
                    0,
                    b"",
                    None,
                    expected,
                )
            )
    return cases


def canonical_json(value: object) -> str:
    return json.dumps(value, sort_keys=True, ensure_ascii=True, allow_nan=False)


def check(binary: Path, cases: list[Case], directory: Path) -> int:
    failures = 0
    for case in cases:
        source = directory / "input.bin"
        source.write_bytes(case.data)
        substitutions = {"input": str(source), "missing": str(directory / "missing")}
        arguments = [argument.format_map(substitutions) for argument in case.arguments]
        try:
            with ExitStack() as resources:
                output = subprocess.PIPE
                if case.closed_stdout:
                    reader, writer = socket.socketpair()
                    reader.close()
                    output = resources.enter_context(writer).fileno()
                result = subprocess.run(
                    [str(binary), *arguments],
                    input=case.data,
                    stdout=output,
                    stderr=subprocess.PIPE,
                    timeout=30,
                    check=False,
                )
            stdout = result.stdout or b""
            errors = []
            if result.returncode != case.status:
                errors.append(f"exit {result.returncode}, expected {case.status}")
            if result.stderr != case.stderr:
                errors.append(
                    f"stderr {result.stderr[:500]!r}, expected {case.stderr!r}"
                )
            if case.stdout is not None:
                if stdout != case.stdout:
                    errors.append(
                        f"stdout {stdout[:500]!r}, expected {case.stdout[:500]!r}"
                    )
            else:
                try:
                    actual = json.loads(stdout)
                    if canonical_json(actual) != canonical_json(case.json_output):
                        errors.append(f"JSON {actual!r}, expected {case.json_output!r}")
                except (ValueError, UnicodeError) as error:
                    errors.append(f"invalid JSON: {error}")
        except (OSError, subprocess.TimeoutExpired) as error:
            errors = [str(error)]

        if errors:
            failures += 1
            print(f"  FAIL {case.name}: {'; '.join(errors)}")
    return failures


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--language", action="append", choices=LANGUAGES)
    parser.add_argument("--binary", type=Path, help="check an already-built program")
    parser.add_argument("--case", action="append", help="run only this case ID")
    parser.add_argument(
        "--list", action="store_true", help="list case IDs without building"
    )
    parser.add_argument(
        "--generated", action="store_true", help="also vary framed input data"
    )
    options = parser.parse_args()
    if options.binary and options.language:
        parser.error("--binary and --language are mutually exclusive")

    cases = load_cases()
    if options.generated:
        cases.extend(generated_cases())
    if options.case:
        requested = set(options.case)
        unknown = requested - {case.name for case in cases}
        if unknown:
            parser.error(f"unknown cases: {', '.join(sorted(unknown))}")
        cases = [case for case in cases if case.name in requested]
    if options.list:
        for case in cases:
            print(case.name)
        return 0

    failures = 0
    with tempfile.TemporaryDirectory(prefix="vero-comparisons-") as temporary:
        directory = Path(temporary)
        if options.binary:
            binaries = [(str(options.binary), options.binary.resolve())]
        else:
            binaries = []
            for language in options.language or LANGUAGES:
                build = directory / language
                build.mkdir()
                binary = build / "program"
                project = ROOT / language
                try:
                    subprocess.run(
                        ["sh", str(project / "build.sh"), str(binary)],
                        cwd=project,
                        check=True,
                        timeout=180,
                    )
                    binaries.append((language, binary))
                except (OSError, subprocess.SubprocessError) as error:
                    print(f"{language}: BUILD FAILED: {error}")
                    failures += 1

        for language, binary in binaries:
            failed = check(binary, cases, directory)
            print(f"{language}: {len(cases) - failed}/{len(cases)} cases passed")
            failures += failed
    return int(failures != 0)


if __name__ == "__main__":
    raise SystemExit(main())
