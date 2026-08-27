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
            String("implement Other for Foreign:\n    fn call(self):\n        ()\n"),
        )
    )
    var orphan_resolution = resolve_modules(orphan_sources)
    var orphan_checker = ProtocolChecker()
    orphan_checker.check_module(
        parse_source(
            SourceFile(
                SourceId(951),
                String("implement Other for Foreign:\n    fn call(self):\n        ()\n"),
            )
        ),
        ModuleId(0),
        orphan_resolution,
    )
    assert_true(has_code(orphan_checker, String("N3001")))

    var associated_text = String(
        "protocol Iterator extends Sequence, Traversable:\n"
        "    type Item: Copy\n"
        "    fn next(self) -> Item\n"
        "struct Counter:\n"
        "    value: I32\n"
        "implement Iterator for Counter:\n"
        "    type Item = I32\n"
        "    fn next(self) -> Item:\n"
        "        self.value\n"
    )
    var associated_sources: List[ModuleSource] = []
    associated_sources.append(
        ModuleSource(
            String("associated.kero"),
            SourceId(952),
            associated_text.copy(),
        )
    )
    var associated_resolution = resolve_modules(associated_sources)
    var associated_checker = ProtocolChecker()
    associated_checker.check_module(
        parse_source(SourceFile(SourceId(952), associated_text^)),
        ModuleId(0),
        associated_resolution,
    )
    var iterator_index = -1
    for index in range(len(associated_checker.protocols)):
        if associated_checker.protocols[index].name == String("Iterator"):
            iterator_index = index
    assert_true(iterator_index >= 0)
    assert_equal(len(associated_checker.protocols[iterator_index].bases), 2)
    assert_equal(associated_checker.protocols[iterator_index].bases[0], String("Sequence"))
    assert_equal(associated_checker.protocols[iterator_index].bases[1], String("Traversable"))
    assert_equal(len(associated_checker.protocols[iterator_index].associated_types), 1)
    assert_equal(
        associated_checker.protocols[iterator_index].associated_types[0].name,
        String("Item"),
    )
    assert_equal(
        associated_checker.protocols[iterator_index].associated_types[0].bound,
        String("Copy"),
    )
    assert_equal(len(associated_checker.impls), 1)
    assert_equal(len(associated_checker.impls[0].associated_bindings), 1)
    assert_equal(associated_checker.impls[0].associated_bindings[0].name, String("Item"))
    assert_equal(associated_checker.impls[0].associated_bindings[0].value, String("I32"))
    assert_equal(
        associated_checker.associated_type(String("Iterator"), String("Item")),
        String("I32"),
    )
    assert_true(has_code(associated_checker, String("N3003")))

    var missing_binding_text = String(
        "protocol Iterator:\n"
        "    type Item\n"
        "struct Counter:\n"
        "    value: I32\n"
        "implement Iterator for Counter:\n"
        "    fn next(self) -> I32:\n"
        "        self.value\n"
    )
    var missing_binding_sources: List[ModuleSource] = []
    missing_binding_sources.append(
        ModuleSource(
            String("missing-binding.kero"),
            SourceId(953),
            missing_binding_text.copy(),
        )
    )
    var missing_binding_resolution = resolve_modules(missing_binding_sources)
    var missing_binding_checker = ProtocolChecker()
    missing_binding_checker.check_module(
        parse_source(SourceFile(SourceId(953), missing_binding_text^)),
        ModuleId(0),
        missing_binding_resolution,
    )
    assert_true(has_code(missing_binding_checker, String("N3004")))
    print("protocol tests passed")
