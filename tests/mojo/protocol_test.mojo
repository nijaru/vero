from kero.protocols import ProtocolChecker, operator_protocol
from kero.arena import ModuleId
from kero.resolver import ModuleSource, resolve_modules
from kero.source import SourceFile, SourceId
from kero.parser import parse_source
from std.testing import assert_equal, assert_true


def has_code(checker: ProtocolChecker, code: String) -> Bool:
    for index in range(len(checker.diagnostics.records)):
        if checker.diagnostics.records[index].code == code:
            return True
    return False


def main() raises:
    var text = open("tests/conformance/syntax/pass/protocols.kero", "r").read()
    var source = ModuleSource(String("protocols.kero"), SourceId(950), text.copy())
    var sources: List[ModuleSource] = []
    sources.append(source^)
    var resolution = resolve_modules(sources)
    var checker = ProtocolChecker()
    checker.check_module(
        parse_source(
            # The source is reparsed from the same bytes because resolution owns
            # only semantic records, not backend or parser state.
            SourceFile(SourceId(950), text^)
        ),
        ModuleId(0),
        resolution,
    )
    assert_true(not has_code(checker, String("N3003")))
    var candidates = checker.candidates_for(String("render"))
    assert_true(len(candidates) >= 1)
    assert_equal(operator_protocol(String("==")), String("PartialEq"))
    assert_equal(operator_protocol(String("[]")), String("Index"))

    var orphan_sources: List[ModuleSource] = []
    orphan_sources.append(
        ModuleSource(
            String("orphan.kero"),
            SourceId(951),
            String("extend Foreign: Other:\n    fn call(self):\n        ()\n"),
        )
    )
    var orphan_resolution = resolve_modules(orphan_sources)
    var orphan_checker = ProtocolChecker()
    orphan_checker.check_module(
        parse_source(
            SourceFile(
                SourceId(951),
                String("extend Foreign: Other:\n    fn call(self):\n        ()\n"),
            )
        ),
        ModuleId(0),
        orphan_resolution,
    )
    assert_true(has_code(orphan_checker, String("N3001")))
    print("protocol tests passed")
