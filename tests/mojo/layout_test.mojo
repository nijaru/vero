from kero.layout import lex_layout
from kero.source import SourceFile, SourceId
from std.testing import assert_equal, assert_true


def test_indentation_tokens() raises:
    var source = SourceFile(SourceId(0), String("fn main():\n    value\n"))
    var result = lex_layout(source)
    assert_equal(len(result.diagnostics.records), 0)
    assert_equal(len(result.tokens), 5)
    assert_equal(result.tokens[0].kind, String("NEWLINE"))
    assert_equal(result.tokens[1].kind, String("INDENT"))
    assert_equal(result.tokens[2].kind, String("NEWLINE"))
    assert_equal(result.tokens[3].kind, String("DEDENT"))
    assert_equal(result.tokens[4].kind, String("EOF"))


def test_delimiter_and_comment_continuation() raises:
    var source = SourceFile(
        SourceId(1),
        String("fn main():\n    call(\n        value, # stays open\n    )\n"),
    )
    var result = lex_layout(source)
    assert_equal(len(result.diagnostics.records), 0)
    assert_true(len(result.tokens) >= 5)


def test_suite_inside_delimiter() raises:
    var source = SourceFile(
        SourceId(7),
        String(
            "fn main():\n"
            "    let mapped = values.map(fn(item):\n"
            "        item + 1\n"
            "    )\n"
        ),
    )
    var result = lex_layout(source)
    assert_equal(len(result.diagnostics.records), 0)
    var saw_indent = False
    var saw_dedent = False
    for index in range(len(result.tokens)):
        if result.tokens[index].kind == String("INDENT"):
            saw_indent = True
        if result.tokens[index].kind == String("DEDENT"):
            saw_dedent = True
    assert_true(saw_indent)
    assert_true(saw_dedent)


def test_mixed_indent_diagnostic() raises:
    var source = SourceFile(SourceId(2), String("fn bad():\n \tvalue\n"))
    var result = lex_layout(source)
    assert_equal(len(result.diagnostics.records), 1)
    assert_equal(result.diagnostics.records[0].code, String("L1001"))


def test_bad_dedent_and_postfix_continuation() raises:
    var bad = SourceFile(SourceId(3), String("fn bad():\n    value\n  other\n"))
    var bad_result = lex_layout(bad)
    assert_equal(len(bad_result.diagnostics.records), 1)
    assert_equal(bad_result.diagnostics.records[0].code, String("L1002"))

    var chain = SourceFile(SourceId(4), String("fn chain():\n    value\n        .next()\n"))
    var chain_result = lex_layout(chain)
    assert_equal(len(chain_result.diagnostics.records), 0)

    var arrow = SourceFile(SourceId(5), String("fn arrow():\n    let f = fn() =>\n        1\n"))
    var arrow_result = lex_layout(arrow)
    assert_equal(len(arrow_result.diagnostics.records), 0)


def test_unclosed_delimiter_diagnostic() raises:
    var source = SourceFile(SourceId(6), String("fn bad():\n    call(\n"))
    var result = lex_layout(source)
    assert_equal(len(result.diagnostics.records), 1)
    assert_equal(result.diagnostics.records[0].code, String("L1002"))


def main() raises:
    test_indentation_tokens()
    test_delimiter_and_comment_continuation()
    test_suite_inside_delimiter()
    test_mixed_indent_diagnostic()
    test_bad_dedent_and_postfix_continuation()
    test_unclosed_delimiter_diagnostic()
    print("layout tests passed")
