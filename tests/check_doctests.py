"""Check Vero fences and verify the guide's programs and printed results."""

import json
import re
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]
PATTERNS = (
    "README.md",
    "docs/guide/*.md",
    "docs/spec/*.md",
    "docs/stdlib.md",
    "docs/stdlib/*.md",
    "docs/specimens/*/README.md",
    "examples/README.md",
    "examples/*/README.md",
)
FENCE = re.compile(r" {0,3}(`{3,}|~{3,})(.*)")
MAIN = re.compile(r"^\s*(?:pub\s+)?fn\s+main\s*\(", re.MULTILINE)
# A variadic pack (...T, ...values) is real code, not an omitted body.
FRAGMENT = re.compile(
    r"\.\.\.(?!\w)|…|^\s*#\s*(?:fragment|illustrative|pseudocode)\b",
    re.IGNORECASE | re.MULTILINE,
)


def fences(path):
    closing = None
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        if closing is None:
            match = FENCE.fullmatch(line)
            if not match:
                continue
            marker, info = match.groups()
            closing = re.compile(rf" {{0,3}}{marker[0]}{{{len(marker)},}}\s*")
            language, _, tag = info.strip().partition(",")
            start, lines = number, []
        elif closing.fullmatch(line):
            if language == "vero" or (
                language == "text" and path.parent.name == "guide"
            ):
                yield (
                    start,
                    tag.strip() or ("" if language == "vero" else "output"),
                    "\n".join(lines) + "\n",
                )
            closing = None
        else:
            lines.append(line)
    if closing is not None and language == "vero":
        sys.exit(f"{path}:{start}: unclosed Vero fence")


def compiler():
    # Cargo reports the actual binary even with a custom CARGO_TARGET_DIR.
    build = subprocess.run(
        [
            "cargo",
            "build",
            "--locked",
            "--bin",
            "vero",
            "--message-format=json-render-diagnostics",
        ],
        cwd=ROOT,
        stdout=subprocess.PIPE,
        text=True,
        check=True,
    )
    for line in build.stdout.splitlines():
        event = json.loads(line)
        if event.get("executable") and event["target"]["name"] == "vero":
            return event["executable"]
    sys.exit("Cargo did not report the vero executable")


def exercise(vero, source, mode):
    with TemporaryDirectory() as temp:
        Path(temp, "main.vro").write_text(source, encoding="utf-8")
        check = subprocess.run(
            [vero, "check", "main.vro", "--message-format", "json"],
            cwd=temp,
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
        if mode == "reject":
            if (
                check.returncode == 1
                and json.loads(check.stderr).get("class") == "invalid_source"
            ):
                return
            raise ValueError(
                f"expected invalid_source, got {check.returncode}: {check.stderr}"
            )
        check.check_returncode()
        if mode == "run":
            subprocess.run(
                [vero, "run", "main.vro"],
                cwd=temp,
                stdin=subprocess.DEVNULL,
                capture_output=True,
                text=True,
                timeout=60,
                check=True,
            )


def guide_example(vero, sources, expected, stdin):
    with TemporaryDirectory() as temp:

        def invoke(*args):
            return subprocess.run(
                [vero, *args],
                cwd=temp,
                input=stdin if args[0] == "run" else "",
                capture_output=True,
                text=True,
                timeout=60,
                check=True,
            ).stdout

        if len(sources) == 1:
            Path(temp, "main.vro").write_text(sources[0], encoding="utf-8")
            invoke("fmt", "--check", "main.vro")
            actual = invoke("run", "main.vro")
        else:
            invoke("init", "meter")
            temp = Path(temp, "meter")
            for source in sources:
                header = source.splitlines()[0]
                if not re.fullmatch(r"# src/(?:\w+/)*\w+\.vro", header):
                    raise ValueError(f"expected a package file name, got {header!r}")
                path = temp / header[2:]
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(source, encoding="utf-8")
            invoke("fmt", "--check")
            invoke("check", "--all")
            invoke("test")
            actual = invoke("run")
        if actual != expected:
            raise ValueError(f"expected {expected!r}, got {actual!r}")


def main():
    vero = compiler()
    checked = ran = rejected = skipped = 0
    for pattern in PATTERNS:
        for path in sorted(ROOT.glob(pattern)):
            pending = []
            stdin = ""
            for line, tag, source in fences(path):
                location = f"{path.relative_to(ROOT)}:{line}"
                if path.parent.name == "guide" and not tag:
                    pending.append(source)
                    continue
                if tag == "stdin":
                    stdin = source
                    continue
                if tag == "output":
                    if not pending:
                        sys.exit(f"{location}: output without a guide program")
                    try:
                        guide_example(vero, pending, source, stdin)
                    except (ValueError, subprocess.SubprocessError) as error:
                        sys.exit(f"{location}: {error}\n{getattr(error, 'stderr', '')}")
                    pending.clear()
                    stdin = ""
                    checked += 1
                    ran += 1
                    continue
                if tag not in ("", "check", "run", "ignore", "reject"):
                    sys.exit(f"{location}: unknown Vero fence tag {tag!r}")
                if tag == "ignore" or (
                    not tag and (not MAIN.search(source) or FRAGMENT.search(source))
                ):
                    skipped += 1
                    continue
                mode = tag or ("run" if path.name == "README.md" else "check")
                try:
                    exercise(vero, source, mode)
                except (ValueError, subprocess.SubprocessError) as error:
                    sys.exit(
                        f"{location} ({mode}): {error}\n{getattr(error, 'stderr', '')}"
                    )
                checked += mode != "reject"
                ran += mode == "run"
                rejected += mode == "reject"
            if pending:
                sys.exit(f"{path}: missing expected output for guide program")
    if not (checked or rejected):
        sys.exit("No complete Vero documentation examples found")
    print(
        f"PASS: {checked} checked, {ran} executed, {rejected} rejected, {skipped} skipped"
    )


if __name__ == "__main__":
    main()
