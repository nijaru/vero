from kero.lowering import LoweringReport, LoweringTarget, analyze_lowering
from kero.parser import parse_source
from kero.source import SourceFile, SourceId
from std.testing import assert_true


def has_code(report: LoweringReport, code: String) -> Bool:
    for index in range(len(report.diagnostics.records)):
        if report.diagnostics.records[index].code == code:
            return True
    return False


def main() raises:
    var source = SourceFile(
        SourceId(2100),
        String(
            "extern \"C\" fn read(value: Span[Byte]) -> I32\n"
            "fn compute(value: mut Span[Byte]) async -> I32:\n"
            "    let number = value.cast()\n"
            "    unsafe:\n"
            "        read(value)\n"
            "    async let child = work()\n"
            "    await child\n"
            "    number\n"
        ),
    )
    var target = LoweringTarget(
        String("test"),
        True,
        True,
        True,
        True,
        True,
        True,
        True,
    )
    var report = analyze_lowering(parse_source(source), target)
    assert_true(report.is_valid())
    assert_true(report.explain().find("origin.anchor=preserved") >= 0)
    assert_true(report.explain().find("foreign.call=preserved") >= 0)
    assert_true(report.explain().find("numeric.strict=preserved") >= 0)

    var rejected_target = LoweringTarget(
        String("no-c-layout"),
        True,
        True,
        True,
        True,
        True,
        True,
        False,
    )
    var rejected = analyze_lowering(parse_source(source), rejected_target)
    assert_true(has_code(rejected, String("B4001")))
    assert_true(rejected.explain().find("c.layout=rejected") >= 0)
    assert_true(rejected.requirements[0].span.source.raw == 2100)

    var scalar = SourceFile(
        SourceId(2101),
        String("fn main() -> I32:\n    40 + 2\n"),
    )
    var direct_scalar = analyze_lowering(
        parse_source(scalar),
        LoweringTarget(
            String("direct-mlir-v0"),
            True,
            False,
            False,
            False,
            False,
            True,
            False,
        ),
    )
    assert_true(direct_scalar.is_valid())
    print("lowering tests passed")
