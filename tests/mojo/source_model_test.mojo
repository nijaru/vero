from kero.arena import Arena
from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.source import NameInterner, SourceFile, SourceId, SourceSpan
from std.testing import assert_equal, assert_true


def test_source_spans_and_line_mapping() raises:
    var source = SourceFile(SourceId(3), String("a\nβ\n"))
    assert_equal(source.byte_length(), 5)
    var location = source.line_column(3)
    assert_equal(location.line, 2)
    assert_equal(location.column, 2)
    assert_true(SourceSpan(source.id.copy(), 0, 3).is_valid(source.byte_length()))
    assert_true(not SourceSpan(source.id.copy(), 4, 2).is_valid(source.byte_length()))


def test_typed_arena_ids_and_name_interning() raises:
    var arena = Arena()
    var syntax = arena.syntax()
    var definition = arena.definition()
    var type = arena.type()
    var place = arena.place()
    assert_equal(syntax.raw, 0)
    assert_equal(definition.raw, 1)
    assert_equal(type.raw, 2)
    assert_equal(place.raw, 3)

    var names = NameInterner()
    var first = names.intern("value")
    var second = names.intern("value")
    var third = names.intern("other")
    assert_equal(first, second)
    assert_equal(third, 1)
    assert_equal(names.get(first), String("value"))


def test_diagnostic_records() raises:
    var bag = DiagnosticBag()
    bag.add(
        Diagnostic(
            "L1000",
            SourceSpan(SourceId(0), 0, 1),
            "invalid source",
        )
    )
    assert_equal(bag.count(), 1)


def main() raises:
    test_source_spans_and_line_mapping()
    test_typed_arena_ids_and_name_interning()
    test_diagnostic_records()
    print("source model tests passed")
