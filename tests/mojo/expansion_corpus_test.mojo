from kero.expansion import expand_source
from kero.parser import parse_source
from kero.source import SourceFile, SourceId
from std.testing import assert_equal


def assert_expands(path: String, id: Int) raises:
    var view = expand_source(SourceFile(SourceId(id), open(path, "r").read()))
    var reparsed = parse_source(SourceFile(SourceId(id + 1000), view.text))
    assert_equal(len(reparsed.lexed.layout.diagnostics.records), 0)


def main() raises:
    assert_expands("tests/conformance/syntax/pass/arrays.kero", 629)
    assert_expands("tests/conformance/syntax/pass/attributes.kero", 600)
    assert_expands("tests/conformance/syntax/pass/bindings.kero", 601)
    assert_expands("tests/conformance/syntax/pass/branches.kero", 602)
    assert_expands("tests/conformance/syntax/pass/closures.kero", 603)
    assert_expands("tests/conformance/syntax/pass/comments.kero", 604)
    assert_expands("tests/conformance/syntax/pass/empty.kero", 605)
    assert_expands("tests/conformance/syntax/pass/enums.kero", 606)
    assert_expands("tests/conformance/syntax/pass/expressions-arithmetic.kero", 607)
    assert_expands("tests/conformance/syntax/pass/expressions-logical.kero", 608)
    assert_expands("tests/conformance/syntax/pass/functions.kero", 610)
    assert_expands("tests/conformance/syntax/pass/generics.kero", 611)
    assert_expands("tests/conformance/syntax/pass/imports.kero", 612)
    assert_expands("tests/conformance/syntax/pass/layout.kero", 613)
    assert_expands("tests/conformance/syntax/pass/literals.kero", 614)
    assert_expands("tests/conformance/syntax/pass/loops.kero", 615)
    assert_expands("tests/conformance/syntax/pass/patterns-basic.kero", 616)
    assert_expands("tests/conformance/syntax/pass/patterns-composite.kero", 617)
    assert_expands("tests/conformance/syntax/pass/postfix.kero", 618)
    assert_expands("tests/conformance/syntax/pass/primary.kero", 619)
    assert_expands("tests/conformance/syntax/pass/protocols.kero", 620)
    assert_expands("tests/conformance/syntax/pass/protocol-associated.kero", 621)
    assert_expands("tests/conformance/syntax/pass/recovery.kero", 622)
    assert_expands("tests/conformance/syntax/pass/source-normalization.kero", 622)
    assert_expands("tests/conformance/syntax/pass/source.kero", 623)
    assert_expands("tests/conformance/syntax/pass/statements.kero", 624)
    assert_expands("tests/conformance/syntax/pass/structs.kero", 625)
    assert_expands("tests/conformance/syntax/pass/tests.kero", 626)
    assert_expands("tests/conformance/syntax/pass/types-composite.kero", 627)
    assert_expands("tests/conformance/syntax/pass/types-ownership.kero", 628)
    assert_expands("examples/http_router.kero", 629)
    assert_expands("examples/json_parser.kero", 630)
    assert_expands("examples/matrix_math.kero", 631)
    print("expansion corpus tests passed")
