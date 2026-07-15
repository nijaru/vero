from kero.workflow import run_workflow
from std.testing import assert_true


def main() raises:
    var report = run_workflow(
        String(
            "fn main():\n"
            "    let value = 1\n"
            "test \"workflow\":\n"
            "    1\n"
        )
    )
    assert_true(report.is_valid())
    assert_true(report.explain().find("new=ok") >= 0)
    assert_true(report.explain().find("check=ok") >= 0)
    assert_true(report.explain().find("test=ok") >= 0)
    assert_true(report.explain().find("build=ok") >= 0)
    assert_true(report.explain().find("parity=True") >= 0)
    print("workflow tests passed")
