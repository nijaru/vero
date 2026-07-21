from kero.ffi import FfiReport, analyze_ffi
from kero.ownership import OwnershipReport, analyze_ownership
from kero.parser import parse_source
from kero.source import SourceFile, SourceId
from std.testing import assert_equal, assert_true


def has_code(report: FfiReport, code: String) -> Bool:
    for index in range(len(report.diagnostics.records)):
        if report.diagnostics.records[index].code == code:
            return True
    return False


def count_code(report: FfiReport, code: String) -> Int:
    var count = 0
    for index in range(len(report.diagnostics.records)):
        if report.diagnostics.records[index].code == code:
            count += 1
    return count


def has_fact(report: FfiReport, operation: String, unsafe_context: Bool) -> Bool:
    for index in range(len(report.facts)):
        if (
            report.facts[index].operation == operation
            and report.facts[index].unsafe_context == unsafe_context
        ):
            return True
    return False


def has_ownership_code(report: OwnershipReport, code: String) -> Bool:
    for index in range(len(report.diagnostics.records)):
        if report.diagnostics.records[index].code == code:
            return True
    return False


def main() raises:
    var source = SourceFile(
        SourceId(1700),
        String(
            "extern \"C\" fn c_read(fd: I32, buffer: mut Span[Byte]) -> I64\n"
            "extern \"C\" fn bad(value: Int) -> String\n"
            "extern \"C\" fn bad128(value: I128) -> I128\n"
            "fn safe(data: mut Span[Byte]):\n"
            "    unsafe:\n"
            "        c_read(1, data)\n"
            "fn missing(data: mut Span[Byte]):\n"
            "    c_read(1, data)\n"
            "fn raw():\n"
            "    ptr.read_volatile()\n"
            "export \"C\" fn bad_export() -> Span[Byte]:\n"
            "    Buffer.new()\n"
            "export \"C\" fn async_export() async -> I32:\n"
            "    1\n"
        ),
    )
    var report = analyze_ffi(parse_source(source))
    assert_true(has_code(report, String("F1001")))
    assert_true(has_code(report, String("F1002")))
    assert_true(has_code(report, String("F1003")))
    assert_true(has_code(report, String("F1005")))
    assert_true(count_code(report, String("F1005")) >= 2)
    assert_true(has_fact(report, String("c_read"), True))
    assert_true(has_fact(report, String("c_read"), False))
    assert_true(has_fact(report, String("read_volatile"), False))
    assert_equal(len(report.declarations), 3)
    assert_true(report.declarations[0].c_abi_valid)
    assert_true(report.declarations[0].access == "write")
    assert_true(report.declarations[0].no_capture)
    assert_true(not report.declarations[1].c_abi_valid)
    assert_true(not report.declarations[2].c_abi_valid)
    assert_equal(report.declarations[0].span.source.raw, 1700)
    assert_true(report.facts[0].span.start >= 0)

    var initialized = SourceFile(
        SourceId(1702),
        String(
            "fn initialized():\n"
            "    let slot: MaybeUninit[Buffer] = make()\n"
            "    unsafe:\n"
            "        slot.write(make())\n"
            "        let value = slot.assume_init()\n"
        ),
    )
    var ownership = analyze_ownership(parse_source(initialized))
    assert_true(not has_ownership_code(ownership, String("O4001")))
    print("ffi tests passed")
