import io
import os
import sys
import unittest
from pathlib import Path
from unittest.mock import patch

from scripts import verify


class NativeToolchain(unittest.TestCase):
    def test_incomplete_gentoo_install_reports_missing_tool(self):
        with (
            patch.dict(os.environ, {}, clear=True),
            patch.object(sys, "platform", "linux"),
            patch.object(sys, "argv", ["verify.py", "--doctests"]),
            patch.object(verify, "output", side_effect=FileNotFoundError("missing")),
            self.assertRaisesRegex(SystemExit, "/usr/lib/llvm/23/bin: mlir-translate"),
        ):
            verify.main()

    def test_explicit_wrong_version_never_falls_back(self):
        with (
            patch.dict(os.environ, {"LLVM_BIN_DIR": "/wrong"}, clear=True),
            patch.object(sys, "argv", ["verify.py", "--doctests"]),
            patch.object(verify, "output", return_value="LLVM version 22.1") as probe,
            self.assertRaisesRegex(SystemExit, "expected LLVM 23, got LLVM version 22"),
        ):
            verify.main()
        probe.assert_called_once_with(Path("/wrong/mlir-translate"), "--version")


class LinuxBackendSelection(unittest.TestCase):
    def invoke(self, *args, **env):
        with (
            patch.dict(os.environ, env, clear=True),
            patch.object(sys, "argv", ["verify.py", "--linux", *args]),
            patch.object(verify, "linux") as launch,
        ):
            verify.main()
            launch.assert_called_once()

    def test_container_cannot_satisfy_a_host_backend_request(self):
        for backend in ("VERO_TEST_CUDA", "VERO_TEST_VULKAN"):
            for args in ((), ("--suite", "gpu_compute"), ("--suite", "gpu_gate4")):
                with (
                    self.subTest(backend=backend, args=args),
                    patch("sys.stderr", new_callable=io.StringIO) as error,
                ):
                    with self.assertRaises(SystemExit) as exit_status:
                        self.invoke(*args, **{backend: "1"})
                    self.assertEqual(exit_status.exception.code, 2)
                    self.assertIn("Lavapipe", error.getvalue())

    def test_software_and_unrelated_checks_still_run(self):
        self.invoke()
        self.invoke("--suite", "gpu_compute")
        self.invoke("--suite", "net_io", VERO_TEST_CUDA="1")
        self.invoke("--quick", VERO_TEST_VULKAN="1")
