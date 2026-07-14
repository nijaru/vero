from kero.arena import Arena
from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.layout import lex_layout
from kero.parser import parse_source
from kero.source import NameInterner, SourceFile, SourceId, SourceSpan


def main() raises:
    var source = SourceFile(
        SourceId(0),
        String("# source model\nstruct Alpha:\n    βeta: Str\n"),
    )
    var names = NameInterner()
    var first = names.intern("main")
    var second = names.intern("main")
    var location = source.line_column(6)

    var arena = Arena()
    var syntax = arena.syntax()
    var definition = arena.definition()
    var type = arena.type()

    var diagnostics = DiagnosticBag()
    diagnostics.add(
        Diagnostic(
            "P0000",
            SourceSpan(source.id.copy(), 0, source.byte_length()),
            "source model initialized",
        )
    )

    print(
        "bytes=",
        source.byte_length(),
        " line=",
        location.line,
        " column=",
        location.column,
        " interned=",
        first,
        "/",
        second,
        " ids=",
        syntax.raw,
        "/",
        definition.raw,
        "/",
        type.raw,
        " diagnostics=",
        diagnostics.count(),
    )

    var layout = lex_layout(source)
    print(" layout_tokens=", len(layout.tokens), " layout_diagnostics=", len(layout.diagnostics.records))

    var parsed = parse_source(source)
    print(
        " syntax_tokens=",
        len(parsed.lexed.tokens),
        " syntax_nodes=",
        len(parsed.nodes),
        " parse_diagnostics=",
        len(parsed.lexed.layout.diagnostics.records),
    )
