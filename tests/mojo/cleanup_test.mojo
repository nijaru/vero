from kero.cleanup import CleanupReport, analyze_cleanup
from kero.parser import parse_source
from kero.source import SourceFile, SourceId
from std.testing import assert_equal, assert_true


def has_code(report: CleanupReport, code: String) -> Bool:
    for index in range(len(report.diagnostics.records)):
        if report.diagnostics.records[index].code == code:
            return True
    return False


def exit_index(report: CleanupReport, function: String, path: String) -> Int:
    for index in range(len(report.exits)):
        if (
            report.exits[index].function == function
            and report.exits[index].path == path
        ):
            return index
    return -1


def has_event(report: CleanupReport, index: Int, event: String) -> Bool:
    for item in range(len(report.exits[index].events)):
        if report.exits[index].events[item] == event:
            return True
    return False


def main() raises:
    var source = SourceFile(
        SourceId(1600),
        String(
            "fn load() -> Buffer!IoError:\n"
            "    let outer: Buffer = make()\n"
            "    defer outer.close()\n"
            "    let slot: MaybeUninit[Buffer] = make()\n"
            "    errdefer reclaim(slot)\n"
            "    slot.write(make())\n"
            "    let value = slot.assume_init()\n"
            "    consume(value)\n"
            "    return Err(error)\n"
            "fn nested():\n"
            "    let outer: Buffer = make()\n"
            "    if ready:\n"
            "        let inner: Buffer = make()\n"
            "        defer inner.close()\n"
            "    defer outer.close()\n"
            "fn bad():\n"
            "    let resource: Buffer = make()\n"
            "    defer await cleanup(resource)\n"
            "    consume(resource)\n"
        ),
    )
    var report = analyze_cleanup(parse_source(source))
    assert_true(has_code(report, String("C2001")))
    assert_true(has_code(report, String("C2002")))
    var normal = exit_index(report, String("load"), String("normal"))
    var error = exit_index(report, String("load"), String("error"))
    assert_true(normal >= 0)
    assert_true(error >= 0)
    assert_true(has_event(report, normal, String("defer:outer.close()")))
    assert_true(has_event(report, error, String("errdefer:reclaim(slot)")))
    assert_true(has_event(report, error, String("drop:outer")))
    assert_true(not has_event(report, normal, String("drop:value")))
    var trap = exit_index(report, String("bad"), String("trap"))
    assert_true(trap < 0)
    assert_equal(len(report.actions), 5)
    print("cleanup tests passed")
