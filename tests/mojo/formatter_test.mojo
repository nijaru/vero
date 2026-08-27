from kero.formatter import format_source
from kero.parser import parse_source
from kero.source import SourceFile, SourceId
from std.testing import assert_equal


def main() raises:
    var source = SourceFile(
        SourceId(200),
        String(
            "fn format_demo(value:Int):\n"
            "    let items=[value,value+1,]\n"
            "    # comments keep their relative position\n"
            "    items\n"
        ),
    )
    var expected = open(
        "tests/conformance/syntax/format/spacing.fmt.kero",
        "r",
    ).read()
    var formatted = format_source(source)
    assert_equal(formatted, expected)
    assert_equal(format_source(SourceFile(SourceId(201), formatted)), formatted)
    var tree = parse_source(SourceFile(SourceId(202), formatted))
    assert_equal(len(tree.lexed.layout.diagnostics.records), 0)

    var operators = SourceFile(
        SourceId(205),
        String(
            "fn operators(a: Bool, b: Bool, value: Int):\n"
            "    let logical=not a and b or a\n"
            "    let bits=~value&value|value^value<<1>>1\n"
            "    logical\n"
        ),
    )
    var operators_expected = String(
        "fn operators(a: Bool, b: Bool, value: Int):\n"
        "    let logical = not a and b or a\n"
        "    let bits = ~value & value | value ^ value << 1 >> 1\n"
        "    logical\n"
    )
    assert_equal(format_source(operators), operators_expected)
    assert_equal(format_source(SourceFile(SourceId(206), operators_expected)), operators_expected)

    var exponent = SourceFile(
        SourceId(203),
        String("const value: F64 = 1_000.25e-2\n"),
    )
    assert_equal(format_source(exponent), exponent.text)
    var never = SourceFile(
        SourceId(204),
        String("fn never():\n    let error: Never = error_value\n"),
    )
    assert_equal(format_source(never), never.text)
    print("formatter tests passed")
