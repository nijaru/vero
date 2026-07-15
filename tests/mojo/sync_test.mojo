from kero.parser import parse_source
from kero.source import SourceFile, SourceId
from kero.sync import SyncReport, analyze_sync
from std.testing import assert_equal, assert_true


def has_code(report: SyncReport, code: String) -> Bool:
    for index in range(len(report.diagnostics.records)):
        if report.diagnostics.records[index].code == code:
            return True
    return False


def has_atomic(report: SyncReport, operation: String, order: String, valid: Bool) -> Bool:
    for index in range(len(report.atomics)):
        if (
            report.atomics[index].operation == operation
            and report.atomics[index].order == order
            and report.atomics[index].valid == valid
        ):
            return True
    return False


def main() raises:
    var source = SourceFile(
        SourceId(1900),
        String(
            "fn memory():\n"
            "    let ready: AtomicBool = AtomicBool.new(false)\n"
            "    ready.load(order: Acquire)\n"
            "    ready.store(order: Release)\n"
            "    ready.fetch_add(1, order: AcqRel)\n"
            "    ready.load()\n"
            "    ready.store(order: Acquire)\n"
            "    ready.compare_exchange(expected: false, desired: true, success: Acquire, failure: SeqCst)\n"
            "fn locks():\n"
            "    let bad: Mutex[RawPtr[Byte]] = Mutex.new()\n"
            "    bad.with_lock(fn[mut view]() -> I32:\n"
            "        let value = await work()\n"
            "        return view\n"
            "    )\n"
        ),
    )
    var report = analyze_sync(parse_source(source))
    assert_true(has_atomic(report, String("load"), String("Acquire"), True))
    assert_true(has_atomic(report, String("store"), String("Acquire"), False))
    assert_true(has_code(report, String("A3001")))
    assert_true(has_code(report, String("A3002")))
    assert_true(has_code(report, String("A3003")))
    assert_true(has_code(report, String("S3001")))
    assert_true(has_code(report, String("S3002")))
    assert_true(has_code(report, String("S3003")))
    assert_equal(report.atomics[0].span.source.raw, 1900)
    print("sync tests passed")
