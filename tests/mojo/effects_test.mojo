from kero.effects import EffectReport, analyze_effects
from kero.parser import parse_source
from kero.source import SourceFile, SourceId
from std.testing import assert_equal, assert_true


def has_code(report: EffectReport, code: String) -> Bool:
    for index in range(len(report.diagnostics.records)):
        if report.diagnostics.records[index].code == code:
            return True
    return False


def summary_index(report: EffectReport, name: String) -> Int:
    for index in range(len(report.summaries)):
        if report.summaries[index].name == name:
            return index
    return -1


def main() raises:
    var source = SourceFile(
        SourceId(1400),
        String(
            "fn allocate() -> Buffer:\n"
            "    Box.new(value)\n"
            "fn try_allocate() -> Buffer!AllocError:\n"
            "    Box.try_new(value)\n"
            "fn needs_fs(data: Span[Byte]) -> () using fs: FileSystem:\n"
            "    fs.write(data)\n"
            "fn caller(data: Span[Byte]) -> () using fs: FileSystem:\n"
            "    needs_fs(data)\n"
            "fn missing_capability(data: Span[Byte]):\n"
            "    needs_fs(data)\n"
            "@no_alloc\n"
            "fn no_alloc_fn():\n"
            "    allocate()\n"
            "@no_alloc\n"
            "fn unknown_no_alloc():\n"
            "    foreign_call()\n"
            "@assume_no_alloc\n"
            "fn raw():\n"
            "    ()\n"
            "fn assumed_call():\n"
            "    raw()\n"
            "fn region_escape():\n"
            "    using region scratch:\n"
            "        let node = allocate()\n"
            "        return node\n"
        ),
    )
    var report = analyze_effects(parse_source(source))
    assert_true(has_code(report, String("E1101")))
    assert_true(has_code(report, String("E1103")))
    assert_true(has_code(report, String("E1104")))
    assert_true(has_code(report, String("E1105")))
    assert_true(has_code(report, String("E1106")))
    var allocate = summary_index(report, String("allocate"))
    var try_allocate = summary_index(report, String("try_allocate"))
    var caller = summary_index(report, String("caller"))
    assert_true(allocate >= 0 and report.summaries[allocate].may_allocate)
    assert_equal(report.summaries[try_allocate].fallible_allocations, 1)
    assert_true(report.summaries[caller].may_block == False)
    assert_equal(len(report.regions), 1)
    assert_equal(report.regions[0].region, String("scratch"))
    assert_true(report.regions[0].escaped)
    print("effects tests passed")
