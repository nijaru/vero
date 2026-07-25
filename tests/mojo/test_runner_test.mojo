from kero.resolver import ModuleSource
from kero.source import SourceId
from kero.test_runner import execute_test_sources
from std.testing import assert_equal, assert_true


def main() raises:
    var sources: List[ModuleSource] = []
    sources.append(
        ModuleSource(
            String("tests.kero"),
            SourceId(2400),
            String(
                "fn helper() -> Int:\n"
                "    1 + 2 * 3\n"
                "\n"
                "test \"math\":\n"
                "    assert helper() == 7\n"
            ),
        )
    )
    var report = execute_test_sources(sources)
    assert_true(report.is_valid())
    assert_equal(report.passed, 1)
    assert_equal(report.failed, 0)
    assert_equal(report.unsupported, 0)
    assert_equal(report.records[0].status, String("passed"))

    var failing_sources: List[ModuleSource] = []
    failing_sources.append(
        ModuleSource(
            String("failing-tests.kero"),
            SourceId(2401),
            String(
                "test \"failure\":\n"
                "    assert false\n"
            ),
        )
    )
    var failing = execute_test_sources(failing_sources^)
    assert_true(not failing.is_valid())
    assert_equal(failing.failed, 1)
    assert_equal(failing.diagnostics.records[0].code, String("B8120"))
    print("test runner tests passed")
