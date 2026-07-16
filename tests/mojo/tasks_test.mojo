from kero.parser import parse_source
from kero.source import SourceFile, SourceId
from kero.tasks import TaskReport, analyze_tasks
from std.testing import assert_equal, assert_true


def has_code(report: TaskReport, code: String) -> Bool:
    for index in range(len(report.diagnostics.records)):
        if report.diagnostics.records[index].code == code:
            return True
    return False


def has_task(report: TaskReport, kind: String, binding: String) -> Bool:
    for index in range(len(report.tasks)):
        if (
            report.tasks[index].kind == kind
            and report.tasks[index].binding == binding
        ):
            return True
    return False


def has_capture(report: TaskReport, mode: String, domain: String, valid: Bool) -> Bool:
    for index in range(len(report.captures)):
        if (
            report.captures[index].mode == mode
            and report.captures[index].domain == domain
            and report.captures[index].valid == valid
        ):
            return True
    return False


def main() raises:
    var source = SourceFile(
        SourceId(1800),
        String(
            "fn fetch() async -> I32:\n"
            "    1\n"
            "fn local() async -> I32:\n"
            "    async let value = fetch()\n"
            "    let result = await value\n"
            "    result\n"
            "fn cold() async -> I32:\n"
            "    let task = fetch()\n"
            "    let result = await task\n"
            "    result\n"
            "fn local_capture(item: mut Span[Byte]) async -> I32:\n"
            "    async let child = fn[mut item]() async -> I32:\n"
            "        1\n"
            "    let result = await child\n"
            "    result\n"
            "fn missing() async -> I32:\n"
            "    let task = fetch()\n"
            "    0\n"
            "fn parallel(item: Span[Byte]) async -> ()!Error:\n"
            "    async with TaskGroup[Error]() as group:\n"
            "        group.spawn(fn[borrow item]() async -> ()!Error:\n"
            "            let value = await fetch()\n"
            "            Ok(())\n"
            "        )\n"
            "        await group.join()?\n"
            "fn bad(item: Span[Byte]) async -> ()!Error:\n"
            "    async with TaskGroup[Error]() as group:\n"
            "        group.spawn(fn[mut item]() async -> ()!Error:\n"
            "            Ok(())\n"
            "        )\n"
        ),
    )
    var report = analyze_tasks(parse_source(source))
    assert_true(has_task(report, String("async_let"), String("value")))
    assert_true(has_task(report, String("await"), String("value")))
    assert_true(has_task(report, String("cold"), String("task")))
    assert_true(has_task(report, String("spawn"), String("group#1")))
    assert_true(has_task(report, String("join"), String("group")))
    assert_true(has_capture(report, String("borrow"), String("transfer"), True))
    assert_true(has_capture(report, String("mut"), String("local"), True))
    assert_true(has_capture(report, String("mut"), String("transfer"), False))
    assert_true(has_code(report, String("T3002")))
    assert_true(has_code(report, String("T3001")))
    assert_equal(len(report.captures), 3)
    assert_true(report.tasks[0].span.source.raw == 1800)
    print("task tests passed")
