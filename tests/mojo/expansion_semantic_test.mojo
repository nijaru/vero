from kero.expansion import (
    DefaultExpansion,
    ExpansionFacts,
    ExpansionView,
    SemanticExpansion,
    resolve_source,
)
from kero.parser import parse_source
from kero.source import SourceFile, SourceId
from std.testing import assert_equal, assert_true


def has_kind(view: ExpansionView, kind: String) -> Bool:
    for index in range(len(view.origins)):
        if view.origins[index].kind == kind:
            return True
    return False


def has_code(expanded: SemanticExpansion, code: String) -> Bool:
    for index in range(len(expanded.diagnostics.records)):
        if expanded.diagnostics.records[index].code == code:
            return True
    return False


def main() raises:
    var source = SourceFile(
        SourceId(600),
        String(
            "fn sample():\n"
            "    let optional: Int? = 1\n"
            "    let length = optional?.bit_length\n"
            "    let chosen = optional ?? 0\n"
            "    let result = value.trim()\n"
            "    let call = with_default(1)\n"
            "    router.get() fn(req) => req\n"
            "test \"smoke\":\n"
            "    assert true\n"
            "    let config = Config{..base, port: 1}\n"
        ),
    )
    var facts = ExpansionFacts()
    facts.add_optional("optional")
    facts.add_ufcs("trim")
    facts.add_trailing("get")
    facts.add_default(
        DefaultExpansion(
            String("with_default"),
            2,
            [String("7")],
        )
    )
    var expanded = resolve_source(source, facts^)
    assert_true(len(expanded.diagnostics.records) == 0)
    assert_equal(len(expanded.unresolved), 1)
    assert_equal(expanded.unresolved[0].kind, String("struct_update_candidate"))
    assert_true(has_kind(expanded.view, String("optional_chain_resolved")))
    assert_true(has_kind(expanded.view, String("coalesce_resolved")))
    assert_true(has_kind(expanded.view, String("ufcs_resolved")))
    assert_true(has_kind(expanded.view, String("default_resolved")))
    assert_true(has_kind(expanded.view, String("trailing_closure_resolved")))
    assert_true(has_kind(expanded.view, String("test_header_resolved")))
    assert_true(expanded.view.text.find("trim(value)") >= 0)
    assert_true(expanded.view.text.find("with_default(1, 7)") >= 0)
    var generated = False
    for index in range(len(expanded.view.origins)):
        if (
            expanded.view.origins[index].kind == "optional_chain_resolved"
            and expanded.view.origins[index].generated
        ):
            generated = True
    assert_true(generated)
    var reparsed = parse_source(SourceFile(SourceId(601), expanded.view.text))
    assert_equal(len(reparsed.lexed.layout.diagnostics.records), 0)

    var empty_facts = ExpansionFacts()
    var unresolved = resolve_source(source, empty_facts^)
    assert_true(not unresolved.is_complete())
    assert_true(has_code(unresolved, String("X2001")))

    var ambiguous_facts = ExpansionFacts()
    ambiguous_facts.add_optional("optional")
    ambiguous_facts.add_optional("optional")
    var ambiguous = resolve_source(source, ambiguous_facts^)
    assert_true(has_code(ambiguous, String("X2002")))
    print("semantic expansion tests passed")
