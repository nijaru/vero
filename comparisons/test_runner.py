"""Protect the observation boundary against false-positive comparison results."""

import io
import tempfile
import unittest
from contextlib import redirect_stdout
from dataclasses import replace
from pathlib import Path

from comparisons.run import Case, check


class ObservationTests(unittest.TestCase):
    def test_exit_streams_and_json_types_are_checked_independently(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            directory = Path(temporary)
            binary = directory / "observer"
            binary.write_text(
                "#!/usr/bin/env python3\n"
                "import sys\n"
                "sys.stdout.write('{\"value\": true}\\n')\n"
                "sys.stderr.write('diagnostic\\n')\n"
            )
            binary.chmod(0o755)
            correct = Case(
                "correct", [], b"", 0, b"diagnostic\n", None, {"value": True}
            )
            for case, expected in [
                (correct, 0),
                (replace(correct, status=1), 1),
                (replace(correct, stderr=b""), 1),
                (replace(correct, json_output={"value": 1}), 1),
                (replace(correct, json_output={}), 1),
                (replace(correct, stdout=b"different", json_output=None), 1),
            ]:
                with self.subTest(case=case), redirect_stdout(io.StringIO()):
                    self.assertEqual(check(binary, [case], directory), expected)


if __name__ == "__main__":
    unittest.main()
