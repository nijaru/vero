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
            "fn caller():\n"
            "    allocate()\n"
            "fn reserve_more(items: Span[Int]):\n"
            "    items.reserve(4)\n"
            "@no_alloc\n"
            "fn no_alloc_fn():\n"
            "    allocate()\n"
            "@no_alloc\n"
            "fn unknown_no_alloc():\n"
            "    foreign_call()\n"
            "@no_alloc\n"
            "fn direct_alloc():\n"
            "    Box.new(value)\n"
            "@assume_no_alloc\n"
            "fn raw():\n"
            "    unsafe:\n"
            "        ()\n"
            "fn assumed_call():\n"
            "    raw()\n"
        ),
    )
    var report = analyze_effects(parse_source(source))
    assert_true(has_code(report, String("E1101")))
    assert_true(has_code(report, String("E1105")))
    assert_true(has_code(report, String("E1106")))
    var allocate = summary_index(report, String("allocate"))
    var try_allocate = summary_index(report, String("try_allocate"))
    var caller = summary_index(report, String("caller"))
    var assumed_call = summary_index(report, String("assumed_call"))
    assert_true(allocate >= 0 and report.summaries[allocate].may_allocate)
    assert_equal(report.summaries[try_allocate].fallible_allocations, 1)
    assert_true(caller >= 0 and report.summaries[caller].may_allocate)
    assert_true(assumed_call >= 0 and not report.summaries[assumed_call].unsafe)
    assert_equal(len(report.allocations) >= 3, True)
    print("effects tests passed")
