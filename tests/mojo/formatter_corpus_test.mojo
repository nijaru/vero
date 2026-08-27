from kero.formatter import format_source
from kero.parser import parse_source
from kero.source import SourceFile, SourceId
from std.testing import assert_equal


def assert_format_path(path: String, id: Int) raises:
    var source = SourceFile(SourceId(id), open(path, "r").read())
    var formatted = format_source(source)
    var reparsed = parse_source(SourceFile(SourceId(id + 1000), formatted))
    assert_equal(len(reparsed.lexed.layout.diagnostics.records), 0)
    assert_equal(
        format_source(SourceFile(SourceId(id + 2000), formatted)),
        formatted,
    )


def main() raises:
    assert_format_path("tests/conformance/syntax/pass/arrays.kero", 329)
    assert_format_path("tests/conformance/syntax/pass/attributes.kero", 300)
    assert_format_path("tests/conformance/syntax/pass/bindings.kero", 301)
    assert_format_path("tests/conformance/syntax/pass/branches.kero", 302)
    assert_format_path("tests/conformance/syntax/pass/closures.kero", 303)
    assert_format_path("tests/conformance/syntax/pass/comments.kero", 304)
    assert_format_path("tests/conformance/syntax/pass/empty.kero", 305)
    assert_format_path("tests/conformance/syntax/pass/enums.kero", 306)
    assert_format_path("tests/conformance/syntax/pass/expressions-arithmetic.kero", 307)
    assert_format_path("tests/conformance/syntax/pass/expressions-logical.kero", 308)
    assert_format_path("tests/conformance/syntax/pass/functions.kero", 310)
    assert_format_path("tests/conformance/syntax/pass/generics.kero", 311)
    assert_format_path("tests/conformance/syntax/pass/imports.kero", 312)
    assert_format_path("tests/conformance/syntax/pass/layout.kero", 313)
    assert_format_path("tests/conformance/syntax/pass/literals.kero", 314)
    assert_format_path("tests/conformance/syntax/pass/loops.kero", 315)
    assert_format_path("tests/conformance/syntax/pass/patterns-basic.kero", 316)
    assert_format_path("tests/conformance/syntax/pass/patterns-composite.kero", 317)
    assert_format_path("tests/conformance/syntax/pass/postfix.kero", 318)
    assert_format_path("tests/conformance/syntax/pass/primary.kero", 319)
    assert_format_path("tests/conformance/syntax/pass/protocols.kero", 320)
    assert_format_path("tests/conformance/syntax/pass/protocol-associated.kero", 321)
    assert_format_path("tests/conformance/syntax/pass/recovery.kero", 322)
    assert_format_path("tests/conformance/syntax/pass/source-normalization.kero", 322)
    assert_format_path("tests/conformance/syntax/pass/source.kero", 323)
    assert_format_path("tests/conformance/syntax/pass/statements.kero", 324)
    assert_format_path("tests/conformance/syntax/pass/structs.kero", 325)
    assert_format_path("tests/conformance/syntax/pass/tests.kero", 326)
    assert_format_path("tests/conformance/syntax/pass/types-composite.kero", 327)
    assert_format_path("tests/conformance/syntax/pass/types-ownership.kero", 328)
    assert_format_path("examples/http_router.kero", 329)
    assert_format_path("examples/json_parser.kero", 330)
    assert_format_path("examples/matrix_math.kero", 331)
    print("formatter corpus tests passed")
