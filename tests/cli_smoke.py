"""Real-entry-point coverage retained from the removed preview release gate."""

from __future__ import annotations

import json
import os
import re
import subprocess
import tempfile
from pathlib import Path


def main() -> None:
    root = Path(__file__).resolve().parent.parent
    binary = Path(os.environ.get("KERO_BIN", root / ".kero-build/kero")).resolve()
    source = root / "examples/scalar_precedence.kero"
    with tempfile.TemporaryDirectory(prefix="kero-cli-") as directory:
        work = Path(directory)

        def invoke(*arguments: str | Path, status: int = 0) -> str:
            result = subprocess.run(
                [str(binary), *map(str, arguments)],
                cwd=work,
                capture_output=True,
                text=True,
                check=False,
            )
            if result.returncode != status:
                raise AssertionError(
                    f"{arguments}: expected exit {status}, got {result.returncode}\n"
                    f"{result.stdout}{result.stderr}"
                )
            return result.stdout

        report = json.loads(invoke("check", "--message-format=json", source))
        assert report["valid"] is True

        # The default output path and sidecar must be real parseable files,
        # not merely names reported by the dispatcher.
        invoke("build", "--package=smoke", source)
        artifact = work / ".kero-build/smoke.seed.json"
        seed = json.loads(artifact.read_text())
        assert seed["valid"] is True
        assert seed["schema"] == "kero.seed.v0"
        envelope = json.loads(Path(f"{artifact}.kir.json").read_text())
        assert envelope["schema"] == "kero.kir.v0"

        execution = invoke("run", "--backend=kir", source)
        assert re.search(r"^result=7$", execution, re.MULTILINE)
        assert re.search(r"^digest=[0-9a-f]{64}$", execution, re.MULTILINE)

        formatted = work / "formatted.kero"
        invoke("fmt", f"--out={formatted}", source)
        canonical = formatted.read_text()
        assert canonical.strip()
        repeated = work / "repeated.kero"
        invoke("fmt", f"--out={repeated}", formatted)
        assert repeated.read_text() == canonical

        tests = root / "examples/scalar_test.kero"
        execution = invoke("test", tests)
        assert re.search(r"^passed=1$", execution, re.MULTILINE)
        assert re.search(r"^failed=0$", execution, re.MULTILINE)
        assert re.search(r"^unsupported=0$", execution, re.MULTILINE)
        rejected = invoke("test", "--backend=mlir", tests, status=2)
        assert rejected.startswith("C5006:")

    print("CLI smoke tests passed")


if __name__ == "__main__":
    main()
