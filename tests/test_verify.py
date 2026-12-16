import io
import os
import sys
import unittest
from unittest.mock import patch

from scripts import verify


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
