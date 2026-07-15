from kero.flow import FlowChecker
from kero.parser import parse_source
from kero.source import SourceFile, SourceId
from std.testing import assert_true


def has_code(checker: FlowChecker, code: String) -> Bool:
    for index in range(len(checker.types.diagnostics.records)):
        if checker.types.diagnostics.records[index].code == code:
            return True
    return False


def main() raises:
    var source = SourceFile(
        SourceId(900),
        open("tests/conformance/syntax/pass/branches.kero", "r").read(),
    )
    var checker = FlowChecker()
    checker.check_tree(parse_source(source))
    assert_true(len(checker.facts) > 0)
    assert_true(not has_code(checker, String("T2001")))
    for index in range(len(checker.facts)):
        assert_true(checker.facts[index].order == index)

    var never_source = SourceFile(
        SourceId(901),
        String(
            "fn branch():\n"
            "    let value = if true:\n"
            "        return\n"
            "    else:\n"
            "        1\n"
            "    value\n"
        ),
    )
    var never_checker = FlowChecker()
    never_checker.check_tree(parse_source(never_source))
    assert_true(not has_code(never_checker, String("T2001")))
    print("flow tests passed")
