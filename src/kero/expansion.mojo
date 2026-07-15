from kero.formatter import (
    canonical_indent,
    format_line,
    format_source,
    line_tokens,
    split_lines,
)
from kero.parser import parse_source
from kero.source import SourceFile, SourceId, SourceSpan
from kero.syntax import SyntaxToken


struct OriginId(Copyable, Equatable):
    var raw: Int

    def __init__(out self, raw: Int):
        self.raw = raw


struct ExpansionOrigin(Movable):
    var id: OriginId
    var generated_start: Int
    var generated_end: Int
    var source: SourceSpan
    var generated: Bool
    var kind: String

    def __init__(
        out self,
        var id: OriginId,
        generated_start: Int,
        generated_end: Int,
        var source: SourceSpan,
        generated: Bool,
        var kind: String,
    ):
        self.id = id.copy()
        self.generated_start = generated_start
        self.generated_end = generated_end
        self.source = source^
        self.generated = generated
        self.kind = kind^


struct ExpansionView(Movable):
    var text: String
    var origins: List[ExpansionOrigin]

    def __init__(
        out self,
        var text: String,
        var origins: List[ExpansionOrigin],
    ):
        self.text = text^
        self.origins = origins^

    def origin_count(self) -> Int:
        return len(self.origins)


def append_origin(
    mut output: String,
    mut origins: List[ExpansionOrigin],
    var text: String,
    var source: SourceSpan,
    generated: Bool,
    var kind: String,
):
    if text == "":
        return
    var start = output.byte_length()
    output += text
    origins.append(
        ExpansionOrigin(
            OriginId(len(origins)),
            start,
            output.byte_length(),
            source.copy(),
            generated,
            kind^,
        )
    )


def append_line(
    mut output: String,
    mut origins: List[ExpansionOrigin],
    var text: String,
    var source: SourceSpan,
    var kind: String,
    newline: Bool,
):
    var generated = kind == "query_match" or kind == "index_expansion"
    append_origin(
        output,
        origins,
        text.copy(),
        source.copy(),
        generated,
        kind.copy(),
    )
    if newline:
        append_origin(
            output,
            origins,
            String("\n"),
            source.copy(),
            False,
            String("line_break"),
        )


def copy_range(tokens: List[SyntaxToken], start: Int, end: Int) -> List[SyntaxToken]:
    var result: List[SyntaxToken] = []
    var first = start
    if first < 0:
        first = 0
    var last = end
    if last > len(tokens):
        last = len(tokens)
    for index in range(first, last):
        result.append(
            SyntaxToken(
                tokens[index].kind.copy(),
                tokens[index].text.copy(),
                tokens[index].span.copy(),
            )
        )
    return result^


def format_range(tokens: List[SyntaxToken], start: Int, end: Int) -> String:
    return format_line(copy_range(tokens, start, end))


def is_digit(text: String) -> Bool:
    return (
        text == "0"
        or text == "1"
        or text == "2"
        or text == "3"
        or text == "4"
        or text == "5"
        or text == "6"
        or text == "7"
        or text == "8"
        or text == "9"
    )


def is_integer_literal(text: String) -> Bool:
    if text == "":
        return False
    var found = False
    for codepoint in text.codepoint_slices():
        if not is_digit(String(codepoint)):
            return False
        found = True
    return found


def find_text(tokens: List[SyntaxToken], text: String) -> Int:
    for index in range(len(tokens)):
        if tokens[index].text == text:
            return index
    return -1


def has_adjacent_text(
    tokens: List[SyntaxToken],
    first: String,
    second: String,
) -> Bool:
    for index in range(len(tokens) - 1):
        if tokens[index].text == first and tokens[index + 1].text == second:
            return True
    return False


def find_close_bracket(tokens: List[SyntaxToken], open_index: Int) -> Int:
    var depth = 0
    for index in range(open_index, len(tokens)):
        if tokens[index].text == "[":
            depth += 1
        elif tokens[index].text == "]":
            depth -= 1
            if depth == 0:
                return index
    return -1


def expanded_index_body(tokens: List[SyntaxToken]) -> String:
    var equals = find_text(tokens, "=")
    if equals < 0:
        return String("")

    for open_index in range(equals + 1, len(tokens)):
        if tokens[open_index].text != "[" or open_index == equals + 1:
            continue
        var close_index = find_close_bracket(tokens, open_index)
        if close_index < 0 or close_index != len(tokens) - 1:
            continue
        if close_index <= open_index + 1:
            continue
        if not is_integer_literal(tokens[open_index + 1].text):
            continue

        var base_start = open_index - 1
        var prefix = format_range(tokens, 0, base_start)
        var base = format_range(tokens, base_start, open_index)
        var index = format_range(tokens, open_index + 1, close_index)
        return prefix + " index(" + base + ", " + index + ")"
    return String("")


def query_index(tokens: List[SyntaxToken]) -> Int:
    for index in range(len(tokens)):
        if tokens[index].text != "?":
            continue
        if index + 1 < len(tokens) and tokens[index + 1].text == ".":
            continue
        if index != len(tokens) - 1:
            continue
        if (
            find_text(tokens, "=") >= 0
            and tokens[0].text != "type"
            and tokens[0].text != "const"
            and tokens[0].text != "static"
        ) or (
            len(tokens) > 0
            and (tokens[0].text == "return" or tokens[0].text == "throw")
        ):
            return index
    return -1


def expanded_query_lines(
    tokens: List[SyntaxToken],
    indent: String,
) -> List[String]:
    var result: List[String] = []
    var query = query_index(tokens)
    if query < 0:
        return result^

    var equals = find_text(tokens, "=")
    if equals >= 0 and equals < query:
        var binding = format_range(tokens, 0, equals)
        var expression = format_range(tokens, equals + 1, query)
        if binding != "" and expression != "":
            result.append(indent + binding + " = match " + expression + ":")
            result.append(indent + "    Ok(inner) => inner")
            result.append(indent + "    Err(error) => return Err(error)")
            return result^

    if len(tokens) > 1 and tokens[0].text == "return":
        var expression = format_range(tokens, 1, query)
        if expression != "":
            result.append(indent + "match " + expression + ":")
            result.append(indent + "    Ok(inner) => inner")
            result.append(indent + "    Err(error) => return Err(error)")
    return result^


def line_kind(tokens: List[SyntaxToken]) -> String:
    if query_index(tokens) >= 0:
        return String("query_match")
    if expanded_index_body(tokens) != "":
        return String("index_expansion")
    if has_adjacent_text(tokens, "?", "."):
        return String("optional_chain_candidate")
    if has_adjacent_text(tokens, "?", "?"):
        return String("coalesce_candidate")
    if has_adjacent_text(tokens, ".", "."):
        return String("struct_update_candidate")
    if find_text(tokens, "test") >= 0:
        return String("test_header")
    var close_paren = find_text(tokens, ")")
    var closure = find_text(tokens, "fn")
    if closure > close_paren and close_paren >= 0:
        return String("trailing_closure_candidate")
    if find_text(tokens, "fn") >= 0 and find_text(tokens, "=") >= 0:
        return String("default_candidate")
    if find_text(tokens, ".") >= 0:
        return String("ufcs_candidate")
    if find_text(tokens, "?") >= 0:
        return String("optional_type_candidate")
    return String("source")


def source_line_span(source: SourceFile, lines: List[String], line: Int) -> SourceSpan:
    if line < len(source.line_starts) and line < len(lines):
        var start = source.line_starts[line]
        return SourceSpan(source.id.copy(), start, start + lines[line].byte_length())
    return SourceSpan(source.id.copy(), source.byte_length(), source.byte_length())


def expand_source(source: SourceFile) -> ExpansionView:
    var formatted = format_source(source)
    var formatted_source = SourceFile(SourceId(source.id.raw), formatted.copy())
    var tree = parse_source(formatted_source)
    var formatted_lines = split_lines(formatted_source)
    var original_lines = split_lines(source)
    var output = String("")
    var origins: List[ExpansionOrigin] = []

    for line in range(len(formatted_lines)):
        var source_span = source_line_span(source, original_lines, line)
        var newline = line < len(formatted_lines) - 1
        if line == len(formatted_lines) - 1 and formatted_lines[line] != "":
            newline = True
        var tokens = line_tokens(tree, formatted_source, line)
        if len(tokens) == 0:
            append_line(
                output,
                origins,
                formatted_lines[line].copy(),
                source_span.copy(),
                String("source"),
                newline,
            )
            continue

        var indent = canonical_indent(formatted_lines[line])
        var query_lines = expanded_query_lines(tokens, indent)
        if len(query_lines) > 0:
            for index in range(len(query_lines)):
                append_line(
                    output,
                    origins,
                    query_lines[index].copy(),
                    tokens[len(tokens) - 1].span.copy(),
                    String("query_match"),
                    True,
                )
            continue

        var index_body = expanded_index_body(tokens)
        if index_body != "":
            append_line(
                output,
                origins,
                indent + index_body,
                tokens[len(tokens) - 1].span.copy(),
                String("index_expansion"),
                newline,
            )
            continue

        append_line(
            output,
            origins,
            formatted_lines[line].copy(),
            source_span.copy(),
            line_kind(tokens),
            newline,
        )

    return ExpansionView(output^, origins^)
