from kero.expansion import expand_source
from kero.parser import parse_source
from kero.source import SourceFile, SourceId
from std.testing import assert_equal, assert_true


def assert_kind(path: String, id: Int, kind: String) raises:
    var view = expand_source(
        SourceFile(SourceId(id), open(path, "r").read())
    )
    var found = False
    for index in range(len(view.origins)):
        if view.origins[index].kind == kind:
            found = True
    assert_true(found)


def main() raises:
    var source = SourceFile(
        SourceId(400),
        open("tests/conformance/syntax/expand/sugar.kero", "r").read(),
    )
    var expected = open(
        "tests/conformance/syntax/expand/sugar.expand.kero",
        "r",
    ).read()
    var expanded = expand_source(source)
    assert_equal(expanded.text, expected)
    assert_true(expanded.origin_count() > 0)
    var reparsed = parse_source(SourceFile(SourceId(401), expanded.text))
    assert_equal(len(reparsed.lexed.layout.diagnostics.records), 0)
    var saw_generated = False
    for index in range(len(expanded.origins)):
        if expanded.origins[index].generated:
            saw_generated = True
    assert_true(saw_generated)

    assert_kind(
        "tests/conformance/syntax/pass/closures.kero",
        500,
        "trailing_closure_candidate",
    )
    assert_kind(
        "tests/conformance/syntax/pass/functions.kero",
        501,
        "default_candidate",
    )
    assert_kind(
        "tests/conformance/syntax/pass/layout.kero",
        502,
        "optional_chain_candidate",
    )
    assert_kind(
        "tests/conformance/syntax/pass/expressions-logical.kero",
        503,
        "coalesce_candidate",
    )
    assert_kind(
        "tests/conformance/syntax/pass/source.kero",
        504,
        "ufcs_candidate",
    )
    assert_kind(
        "tests/conformance/syntax/pass/structs.kero",
        505,
        "struct_update_candidate",
    )
    assert_kind(
        "tests/conformance/syntax/pass/tests.kero",
        506,
        "test_header",
    )
    print("expansion tests passed")
