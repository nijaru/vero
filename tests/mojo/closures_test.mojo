from kero.closures import ClosureReport, analyze_closures
from kero.parser import parse_source
from kero.source import SourceFile, SourceId
from std.testing import assert_equal, assert_true


def has_code(report: ClosureReport, code: String) -> Bool:
    for index in range(len(report.diagnostics.records)):
        if report.diagnostics.records[index].code == code:
            return True
    return False


def closure_index(report: ClosureReport, binding: String) -> Int:
    for index in range(len(report.closures)):
        if report.closures[index].binding == binding:
            return index
    return -1


def has_implicit_copy(report: ClosureReport, binding: String) -> Bool:
    for index in range(len(report.captures)):
        if (
            report.captures[index].binding == binding
            and report.captures[index].implicit
            and report.captures[index].mode == "copy"
        ):
            return True
    return False


def main() raises:
    var source = SourceFile(
        SourceId(1500),
        String(
            "fn valid():\n"
            "    var count: Int = 0\n"
            "    let increment = fn[mut count]():\n"
            "        count += 1\n"
            "    increment()\n"
            "fn copy_capture():\n"
            "    let multiplier: Int = 2\n"
            "    let scale = fn[copy multiplier](value: Int) => value * multiplier\n"
            "    scale(3)\n"
            "fn bad_capture():\n"
            "    let value: Buffer = make()\n"
            "    let copy = fn[copy value]() => value\n"
            "    let shared = fn[mut value]() => value\n"
            "fn stored():\n"
            "    let callback = fn[borrow value]() => value\n"
            "    let erased = Closure.new(callback)\n"
            "fn async_stored():\n"
            "    let callback = fn() async -> Task[Int]:\n"
            "        await work()\n"
            "    let erased = Closure.new(callback)\n"
            "fn escape():\n"
            "    let value: Buffer = make()\n"
            "    return fn[borrow value]() => value\n"
            "fn arity():\n"
            "    let add = fn(left: Int, right: Int) => left + right\n"
            "    add(1)\n"
            "fn implicit():\n"
            "    let multiplier: Int = 2\n"
            "    let plus = fn(value: Int) => value + multiplier\n"
            "    plus(1)\n"
            "fn implicit_bad():\n"
            "    let resource: Buffer = make()\n"
            "    let view = fn() => resource\n"
        ),
    )
    var report = analyze_closures(parse_source(source))
    assert_true(has_code(report, String("C1001")))
    assert_true(has_code(report, String("C1003")))
    assert_true(has_code(report, String("C1004")))
    assert_true(has_code(report, String("C1005")))
    assert_true(has_code(report, String("C1006")))
    assert_true(has_implicit_copy(report, String("multiplier")))
    var increment = closure_index(report, String("increment"))
    var scale = closure_index(report, String("scale"))
    var erased = closure_index(report, String("callback"))
    assert_equal(report.closures[increment].mode, String("mutable"))
    assert_equal(report.closures[scale].arity, 1)
    assert_true(report.closures[erased].stored)
    assert_true(len(report.captures) >= 7)
    print("closure tests passed")
