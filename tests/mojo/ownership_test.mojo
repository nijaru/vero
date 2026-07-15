from kero.ownership import OwnershipReport, analyze_ownership
from kero.parser import parse_source
from kero.source import SourceFile, SourceId
from std.testing import assert_equal, assert_true


def has_code(report: OwnershipReport, code: String) -> Bool:
    for index in range(len(report.diagnostics.records)):
        if report.diagnostics.records[index].code == code:
            return True
    return False


def main() raises:
    var source = SourceFile(
        SourceId(1200),
        String(
            "@derive[Copy]\n"
            "struct Bad:\n"
            "    value: Int\n"
            "    fn drop(self: mut Self):\n"
            "        ()\n"
            "struct Resource:\n"
            "    first: Buffer\n"
            "    second: Buffer\n"
            "fn moves():\n"
            "    let resource: Resource = make()\n"
            "    consume(resource)\n"
            "    let again = resource\n"
            "fn copies():\n"
            "    let first: Int = 1\n"
            "    let second = first\n"
            "    let third = first\n"
            "fn uninitialized():\n"
            "    let slot: MaybeUninit[Resource] = make()\n"
            "    let value = slot\n"
            "fn maybe_init():\n"
            "    let slot: MaybeUninit[Resource] = make()\n"
            "    slot.write(make())\n"
            "    let value = slot.assume_init()\n"
            "fn double_init():\n"
            "    let slot: MaybeUninit[Resource] = make()\n"
            "    slot.write(make())\n"
            "    slot.write(make())\n"
            "fn update():\n"
            "    let base: Resource = make()\n"
            "    let result = Resource { ..base }\n"
            "    let again = base\n"
            "fn fallible():\n"
            "    let value: Resource = make()\n"
            "    let result = Box.try_new(value)?\n"
        ),
    )
    var report = analyze_ownership(parse_source(source))
    assert_true(has_code(report, String("O4001")))
    assert_true(has_code(report, String("O4003")))
    assert_true(has_code(report, String("O4004")))
    assert_true(has_code(report, String("O4005")))
    assert_true(has_code(report, String("O4006")))
    assert_equal(len(report.failures), 1)
    assert_equal(report.failures[0].call, String("try_new"))
    assert_equal(report.failures[0].on_error, String("drop_on_error"))
    assert_equal(len(report.structs), 2)
    assert_equal(report.structs[1].reverse_fields[0], String("second"))
    assert_equal(report.structs[1].reverse_fields[1], String("first"))
    assert_true(len(report.events) >= 4)
    print("ownership tests passed")
