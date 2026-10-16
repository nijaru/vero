#!/usr/bin/env python3
"""Native fixed-input assertions and revision-specific compiler-limit controls."""

import os
import resource
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent
DEFAULT_COMPILER = "valec"


class ValenKernel(unittest.TestCase):
    def test_native_kernel_and_narrow_failures(self):
        resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
        compiler = shutil.which(os.environ.get("VALEN", DEFAULT_COMPILER))
        self.assertIsNotNone(compiler, "missing Valen compiler (no fallback)")
        assert compiler is not None
        source = Path(
            os.environ.get("VALEN_SOURCE", str(Path(compiler).parent.parent.parent))
        )
        builtins = Path(
            os.environ.get("VALEN_BUILTINS", str(source / "src/builtins/resources"))
        )
        with tempfile.TemporaryDirectory() as work:
            binary = str(Path(work) / "kernel")
            build = subprocess.run(
                [str(ROOT / "build.sh"), binary], capture_output=True, timeout=120
            )
            self.assertEqual(build.returncode, 0, build.stdout + build.stderr)
            run = subprocess.run([binary], capture_output=True, timeout=10)
            self.assertEqual(
                run.returncode, 0, f"native source assertion failed: {run.returncode}"
            )
            self.assertEqual(run.stdout, b"")
            self.assertEqual(run.stderr, b"")
            # These are pinned implementation failures, not language impossibility
            # claims. Matching only a nonzero status could pass for a wrong reason.
            failures = {
                "owned_array": (b"peel_all_references", b"types.cpp, line 20"),
                "print_string": (b"translateType", b"rcimm.cpp, line 857"),
                "restackify": (b"groupify_function.rs:522", b"not implemented"),
                "borrowed_guard": (b"groupify_function.rs:1604", b"not implemented"),
                "use_after_move": (
                    b"function_environment_t.rs:645",
                    b"unstackified_locals",
                ),
            }
            for name, markers in failures.items():
                with self.subTest(scope=name):
                    result = subprocess.run(
                        [
                            compiler,
                            "build",
                            "--no-std",
                            "--borrow-check",
                            "--builtins-dir-override",
                            str(builtins),
                            "--output-dir",
                            str(Path(work) / name),
                            f"main={ROOT / 'failures' / name}",
                        ],
                        capture_output=True,
                        timeout=60,
                    )
                    self.assertNotEqual(
                        result.returncode, 0, "failure now compiles; reassess scope"
                    )
                    for marker in markers:
                        self.assertIn(marker, result.stdout + result.stderr)


if __name__ == "__main__":
    unittest.main()
