from kero.resolver import ModuleSource
from kero.semantic import StaticSemanticReport, check_sources
from kero.source import SourceId
from std.testing import assert_equal, assert_true


def has_code(report: StaticSemanticReport, code: String) -> Bool:
    for index in range(len(report.diagnostics.records)):
        if report.diagnostics.records[index].code == code:
            return True
    return False


def main() raises:
    var sources: List[ModuleSource] = []
    sources.append(
        ModuleSource(
            String("zeta.kero"),
            SourceId(1101),
            String("fn zeta():\n    ()\n"),
        )
    )
    sources.append(
        ModuleSource(
            String("semantic.kero"),
            SourceId(1100),
            String(
                "pub fn exposed(value: Int = 1) -> Int:\n"
                "    value\n"
                "protocol Renderable:\n"
                "    fn render(self):\n"
                "    type Item\n"
                "\n"
                "test \"smoke\":\n"
                "    assert true\n"
            ),
        )
    )
    var report = check_sources(sources)
    assert_true(not report.is_valid())
    assert_true(has_code(report, String("N3003")))
    assert_equal(len(report.modules), 2)
    assert_equal(report.modules[0].path, String("semantic"))
    assert_equal(report.modules[0].functions, 1)
    assert_equal(report.modules[0].tests, 1)
    assert_true(report.modules[0].api_summary.find("kero.api.v0") >= 0)
    assert_true(report.modules[0].api_fingerprint.find("exposed") >= 0)
    assert_equal(report.modules[1].path, String("zeta"))
    print("semantic tests passed")
