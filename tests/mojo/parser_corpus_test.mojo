from kero.parser import parse_source
from kero.source import SourceFile, SourceId
from kero.syntax import SyntaxTree
from std.testing import assert_equal, assert_true


def parse_path(path: String) raises -> SyntaxTree:
    var text = open(path, "r").read()
    return parse_source(SourceFile(SourceId(100), text))


def assert_pass(path: String) raises:
    var tree = parse_path(path)
    assert_equal(len(tree.lexed.layout.diagnostics.records), 0)


def assert_code(path: String, code: String) raises:
    var tree = parse_path(path)
    var found = False
    for index in range(len(tree.lexed.layout.diagnostics.records)):
        if tree.lexed.layout.diagnostics.records[index].code == code:
            found = True
    assert_true(found)


def main() raises:
    assert_pass("tests/conformance/syntax/pass/arrays.kero")
    assert_pass("tests/conformance/syntax/pass/attributes.kero")
    assert_pass("tests/conformance/syntax/pass/bindings.kero")
    assert_pass("tests/conformance/syntax/pass/branches.kero")
    assert_pass("tests/conformance/syntax/pass/closures.kero")
    assert_pass("tests/conformance/syntax/pass/comments.kero")
    assert_pass("tests/conformance/syntax/pass/empty.kero")
    assert_pass("tests/conformance/syntax/pass/enums.kero")
    assert_pass("tests/conformance/syntax/pass/functions.kero")
    assert_code("tests/conformance/syntax/fail/foreign-catalog.kero", "P1012")
    assert_pass("tests/conformance/syntax/pass/expressions-arithmetic.kero")
    assert_pass("tests/conformance/syntax/pass/expressions-logical.kero")
    assert_pass("tests/conformance/syntax/pass/enums.kero")
    assert_pass("tests/conformance/syntax/pass/generics.kero")
    assert_pass("tests/conformance/syntax/pass/imports.kero")
    assert_pass("tests/conformance/syntax/pass/layout.kero")
    assert_pass("tests/conformance/syntax/pass/literals.kero")
    assert_pass("tests/conformance/syntax/pass/loops.kero")
    assert_pass("tests/conformance/syntax/pass/patterns-basic.kero")
    assert_pass("tests/conformance/syntax/pass/patterns-composite.kero")
    assert_pass("tests/conformance/syntax/pass/postfix.kero")
    assert_pass("tests/conformance/syntax/pass/primary.kero")
    assert_pass("tests/conformance/syntax/pass/protocols.kero")
    assert_pass("tests/conformance/syntax/pass/protocol-associated.kero")
    assert_pass("tests/conformance/syntax/pass/recovery.kero")
    assert_pass("tests/conformance/syntax/pass/source-normalization.kero")
    assert_pass("tests/conformance/syntax/pass/source.kero")
    assert_pass("tests/conformance/syntax/pass/statements.kero")
    assert_pass("tests/conformance/syntax/pass/structs.kero")
    assert_pass("tests/conformance/syntax/pass/tests.kero")
    assert_pass("tests/conformance/syntax/pass/types-composite.kero")
    assert_pass("tests/conformance/syntax/pass/types-ownership.kero")
    assert_pass("examples/http_router.kero")
    assert_pass("examples/json_parser.kero")
    assert_pass("examples/matrix_math.kero")

    assert_code("tests/conformance/syntax/fail/attributes.kero", "P1002")
    assert_code("tests/conformance/syntax/fail/bindings.kero", "P1002")
    assert_code("tests/conformance/syntax/fail/frozen-v0.kero", "P1012")
    assert_code("tests/conformance/syntax/fail/branches.kero", "P1003")
    assert_code("tests/conformance/syntax/fail/closures.kero", "P1002")
    assert_code("tests/conformance/syntax/fail/comments.kero", "P1009")
    assert_code("tests/conformance/syntax/fail/enums.kero", "P1002")
    assert_code("tests/conformance/syntax/fail/expressions-arithmetic.kero", "P1006")
    assert_code("tests/conformance/syntax/fail/expressions-logical.kero", "P1005")
    assert_code("tests/conformance/syntax/fail/expressions-legacy-logical.kero", "P1015")
    assert_code("tests/conformance/syntax/fail/foreign.kero", "P1002")
    assert_code("tests/conformance/syntax/fail/functions.kero", "P1012")
    assert_code("tests/conformance/syntax/fail/fields.kero", "P1013")
    assert_code("tests/conformance/syntax/fail/parameter-markers.kero", "P1014")
    assert_code("tests/conformance/syntax/fail/generics.kero", "P1007")
    assert_code("tests/conformance/syntax/fail/imports.kero", "P1008")
    assert_code("tests/conformance/syntax/fail/layout.kero", "L1001")
    assert_code("tests/conformance/syntax/fail/literals.kero", "L1003")
    assert_code("tests/conformance/syntax/fail/loops.kero", "P1012")
    assert_code("tests/conformance/syntax/fail/patterns-basic.kero", "P1007")
    assert_code("tests/conformance/syntax/fail/patterns-composite.kero", "P1002")
    assert_code("tests/conformance/syntax/fail/postfix.kero", "P1004")
    assert_code("tests/conformance/syntax/fail/primary.kero", "P1004")
    assert_code("tests/conformance/syntax/fail/protocols.kero", "P1002")
    assert_code("tests/conformance/syntax/fail/recovery.kero", "P1001")
    assert_code("tests/conformance/syntax/fail/source.kero", "P1010")
    assert_code("tests/conformance/syntax/fail/statements.kero", "P1002")
    assert_code("tests/conformance/syntax/fail/structs.kero", "P1003")
    assert_code("tests/conformance/syntax/fail/tests.kero", "P1012")
    assert_code("tests/conformance/syntax/fail/types-composite.kero", "P1002")
    assert_code("tests/conformance/syntax/fail/types-ownership.kero", "P1002")
    assert_code("tests/conformance/syntax/fail/whole.kero", "P1001")
    print("parser corpus tests passed")
