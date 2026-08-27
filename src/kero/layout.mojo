from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.source import SourceFile, SourceId, SourceSpan


struct LayoutToken(Movable):
    var kind: String
    var span: SourceSpan

    def __init__(out self, var kind: String, var span: SourceSpan):
        self.kind = kind^
        self.span = span^


struct LayoutResult(Movable):
    var tokens: List[LayoutToken]
    var diagnostics: DiagnosticBag

    def __init__(
        out self,
        var tokens: List[LayoutToken],
        var diagnostics: DiagnosticBag,
    ):
        self.tokens = tokens^
        self.diagnostics = diagnostics^


def append_token(
    mut tokens: List[LayoutToken],
    var kind: String,
    source: SourceId,
    start: Int,
    end: Int,
):
    tokens.append(LayoutToken(kind^, SourceSpan(source.copy(), start, end)))


def append_error(
    mut diagnostics: DiagnosticBag,
    var code: String,
    source: SourceId,
    start: Int,
    end: Int,
    var message: String,
):
    diagnostics.add(
        Diagnostic(
            code^,
            SourceSpan(source.copy(), start, end),
            message^,
        )
    )


def count_triple_quotes(line: String, quote: String) -> Int:
    var count = 0
    var run = 0
    for codepoint in line.codepoint_slices():
        if String(codepoint) == quote:
            run += 1
            if run == 3:
                count += 1
                run = 0
        else:
            run = 0
    return count


def is_layout_word_boundary(codepoint: String) -> Bool:
    return (
        codepoint == " "
        or codepoint == "\t"
        or codepoint == "\r"
        or codepoint == "\n"
        or codepoint == "("
        or codepoint == ")"
        or codepoint == "["
        or codepoint == "]"
        or codepoint == "{"
        or codepoint == "}"
        or codepoint == ":"
        or codepoint == ","
        or codepoint == "."
        or codepoint == "@"
        or codepoint == "?"
        or codepoint == "!"
        or codepoint == "="
        or codepoint == "+"
        or codepoint == "-"
        or codepoint == "*"
        or codepoint == "/"
        or codepoint == "%"
        or codepoint == "<"
        or codepoint == ">"
        or codepoint == "|"
        or codepoint == "&"
        or codepoint == "~"
        or codepoint == "^"
        or codepoint == ";"
        or codepoint == "\""
        or codepoint == "'"
    )


def lex_layout(source: SourceFile) -> LayoutResult:
    var tokens: List[LayoutToken] = []
    var diagnostics = DiagnosticBag()
    var indent_stack: List[Int] = [0]
    var delimiter_depth = 0
    var pending_newline = False
    var pending_start = 0
    var previous_indent = 0
    var previous_requires_continuation = False
    var previous_is_comma = False
    var previous_suite_colon = False
    var previous_suite_delimiter_depth = 0
    var suite_indents: List[Int] = []
    var suite_delimiter_depths: List[Int] = []
    var triple_string = False
    var saw_mixed_indent = False
    var line_start = 0
    var saw_significant_line = False

    for line_slice in source.text.split("\n"):
        var line = String(line_slice)
        var line_length = line.byte_length()
        var indent_columns = 0
        var indent_bytes = 0
        var saw_space = False
        var saw_tab = False
        var has_code = False
        var first = String("")
        var last = String("")
        var trailing_word = String("")
        var current_word = String("")
        var in_string = False
        var quote = String("")
        var escaped = False
        var local_depth = delimiter_depth
        var triple_count = count_triple_quotes(line, "\"") + count_triple_quotes(line, "'")

        if triple_string:
            if triple_count % 2 == 1:
                triple_string = False
                previous_requires_continuation = False
                previous_is_comma = False
            line_start += line_length + 1
            continue

        for codepoint in line.codepoint_slices():
            if not has_code:
                if codepoint == " ":
                    indent_columns += 1
                    indent_bytes += 1
                    saw_space = True
                    continue
                if codepoint == "\t":
                    indent_columns = ((indent_columns / 8) + 1) * 8
                    indent_bytes += 1
                    saw_tab = True
                    continue
                if codepoint == "\r":
                    continue
                if codepoint == "#":
                    break
                has_code = True
                first = String(codepoint)

            if in_string:
                if escaped:
                    escaped = False
                elif codepoint == "\\":
                    escaped = True
                elif codepoint == quote:
                    in_string = False
                last = String(codepoint)
                continue

            if is_layout_word_boundary(String(codepoint)):
                if current_word != "":
                    trailing_word = current_word.copy()
                    current_word = String("")
            else:
                current_word += String(codepoint)

            if codepoint == "\"" or codepoint == "'":
                if current_word != "":
                    trailing_word = current_word.copy()
                    current_word = String("")
                in_string = True
                quote = String(codepoint)
            elif codepoint == "(":
                local_depth += 1
            elif codepoint == "[":
                local_depth += 1
            elif codepoint == "{":
                local_depth += 1
            elif codepoint == ")" or codepoint == "]" or codepoint == "}":
                if local_depth == 0:
                    append_error(
                        diagnostics,
                        "L1002",
                        source.id,
                        line_start + indent_bytes,
                        line_start + line_length,
                        "closing delimiter has no matching opener",
                    )
                else:
                    local_depth -= 1
            last = String(codepoint)

        if current_word != "":
            trailing_word = current_word.copy()

        if not has_code:
            line_start += line_length + 1
            continue

        if saw_space and saw_tab:
            saw_mixed_indent = True
            append_error(
                diagnostics,
                "L1001",
                source.id,
                line_start,
                line_start + indent_bytes,
                "indentation prefix mixes tabs and spaces",
            )

        var postfix_continuation = first == "." or first == "?"
        var suite_dedent = False
        while (
            len(suite_indents) > 0
            and indent_columns < suite_indents[len(suite_indents) - 1]
        ):
            _ = suite_indents.pop()
            _ = suite_delimiter_depths.pop()
            suite_dedent = True
        var continuation = False
        if pending_newline:
            if previous_suite_colon or suite_dedent:
                continuation = False
            elif (
                len(suite_indents) > 0
                and delimiter_depth
                    == suite_delimiter_depths[len(suite_delimiter_depths) - 1]
                and indent_columns >= suite_indents[len(suite_indents) - 1]
            ):
                continuation = False
            else:
                continuation = (
                    delimiter_depth > 0
                    or (
                        previous_requires_continuation
                        and (not previous_is_comma or indent_columns > previous_indent)
                    )
                    or (postfix_continuation and indent_columns > previous_indent)
                )
            if not continuation:
                append_token(
                    tokens,
                    "NEWLINE",
                    source.id,
                    pending_start,
                    pending_start,
                )
        elif saw_significant_line and indent_columns != 0:
            append_error(
                diagnostics,
                "L1002",
                source.id,
                line_start,
                line_start + indent_bytes,
                "top-level line is unexpectedly indented",
            )

        if not continuation:
            var current_indent = indent_stack[len(indent_stack) - 1]
            if indent_columns > current_indent:
                indent_stack.append(indent_columns)
                append_token(
                    tokens,
                    "INDENT",
                    source.id,
                    line_start,
                    line_start + indent_bytes,
                )
            elif indent_columns < current_indent:
                while len(indent_stack) > 1 and indent_columns < indent_stack[len(indent_stack) - 1]:
                    _ = indent_stack.pop()
                    append_token(
                        tokens,
                        "DEDENT",
                        source.id,
                        line_start,
                        line_start + indent_bytes,
                    )
                if (
                    indent_columns != indent_stack[len(indent_stack) - 1]
                    and not saw_mixed_indent
                ):
                    append_error(
                        diagnostics,
                        "L1002",
                        source.id,
                        line_start,
                        line_start + indent_bytes,
                        "dedent does not match a previous indentation column",
                    )

        pending_newline = True
        pending_start = line_start + line_length
        previous_indent = indent_columns
        previous_requires_continuation = (
            last == "="
            or last == ","
            or last == "+"
            or last == "-"
            or last == "*"
            or last == "/"
            or last == "%"
            or last == "<"
            or last == ">"
            or last == "|"
            or last == "&"
            or last == "^"
            or last == "~"
            or trailing_word == "and"
            or trailing_word == "or"
            or trailing_word == "not"
        )
        previous_is_comma = last == ","
        if (
            previous_suite_colon
            and indent_columns > previous_indent
            and delimiter_depth > 0
        ):
            suite_indents.append(indent_columns)
            suite_delimiter_depths.append(previous_suite_delimiter_depth)
        previous_suite_colon = last == ":"
        if previous_suite_colon:
            previous_suite_delimiter_depth = local_depth
        if triple_count % 2 == 1:
            triple_string = True
            previous_requires_continuation = True
            previous_is_comma = False
        delimiter_depth = local_depth
        saw_significant_line = True
        line_start += line_length + 1

    if pending_newline:
        append_token(tokens, "NEWLINE", source.id, pending_start, pending_start)
    if delimiter_depth > 0:
        append_error(
            diagnostics,
            "L1002",
            source.id,
            source.byte_length(),
            source.byte_length(),
            "opening delimiter is not closed before end of file",
        )
    if triple_string:
        append_error(
            diagnostics,
            "L1002",
            source.id,
            source.byte_length(),
            source.byte_length(),
            "triple-quoted string is not closed before end of file",
        )
    while len(indent_stack) > 1:
        _ = indent_stack.pop()
        append_token(tokens, "DEDENT", source.id, source.byte_length(), source.byte_length())
    append_token(tokens, "EOF", source.id, source.byte_length(), source.byte_length())
    return LayoutResult(tokens^, diagnostics^)
