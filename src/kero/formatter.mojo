from kero.parser import parse_source
from kero.source import SourceFile
from kero.syntax import SyntaxToken, SyntaxTree


def split_lines(source: SourceFile) -> List[String]:
    var lines: List[String] = [String("")]
    for codepoint in source.text.codepoint_slices():
        var value = String(codepoint)
        if value == "\n":
            lines.append(String(""))
        else:
            lines[len(lines) - 1] += value
    return lines^


def line_for_offset(source: SourceFile, offset: Int) -> Int:
    var line = 0
    for index in range(len(source.line_starts)):
        if source.line_starts[index] <= offset:
            line = index
    return line


def is_format_token(token: SyntaxToken) -> Bool:
    return (
        token.kind != "WHITESPACE"
        and token.kind != "NEWLINE"
        and token.kind != "INDENT"
        and token.kind != "DEDENT"
        and token.kind != "EOF"
    )


def canonical_indent(line: String) -> String:
    var columns = 0
    var leading = True
    for codepoint in line.codepoint_slices():
        var value = String(codepoint)
        if not leading:
            break
        if value == " ":
            columns += 1
        elif value == "\t":
            columns = ((columns / 4) + 1) * 4
        elif value == "\r":
            pass
        else:
            leading = False

    var levels = 0
    if columns > 0:
        levels = (columns + 3) / 4
    var result = String("")
    for _ in range(levels):
        result += "    "
    return result


def is_binary_operator(text: String) -> Bool:
    return (
        text == "="
        or text == "+"
        or text == "-"
        or text == "*"
        or text == "/"
        or text == "%"
        or text == "=="
        or text == "!="
        or text == "<"
        or text == ">"
        or text == "<="
        or text == ">="
        or text == "+="
        or text == "-="
        or text == "*="
        or text == "/="
        or text == "%="
        or text == "=>"
        or text == "->"
        or text == "|"
        or text == "&"
        or text == "^"
        or text == "<<"
        or text == ">>"
    )


def ends_with_exponent_marker(text: String) -> Bool:
    var before_last = String("")
    var last = String("")
    for codepoint in text.codepoint_slices():
        before_last = last.copy()
        last = String(codepoint)
    return (
        (last == "e" or last == "E")
        and (
            before_last == "0"
            or before_last == "1"
            or before_last == "2"
            or before_last == "3"
            or before_last == "4"
            or before_last == "5"
            or before_last == "6"
            or before_last == "7"
            or before_last == "8"
            or before_last == "9"
        )
    )


def is_unary_context(previous: String) -> Bool:
    return (
        previous == ""
        or previous == "("
        or previous == "["
        or previous == "{"
        or previous == ","
        or previous == ":"
        or previous == "="
        or previous == "=>"
        or previous == "->"
        or previous == "|"
        or previous == "&"
        or previous == "^"
        or previous == "<<"
        or previous == ">>"
        or ends_with_exponent_marker(previous)
        or is_binary_operator(previous)
    )


def needs_space(
    previous: String,
    current: String,
    previous_unary: Bool,
) -> Bool:
    if previous == "":
        return False

    if current == "," or current == ")" or current == "]" or current == ".":
        return False
    if current == ":" or current == "?":
        return False
    if current == "!":
        return previous == ":" or is_binary_operator(previous)
    if current == "}":
        return previous != "{"

    if previous == "(" or previous == "[" or previous == "." or previous == "@":
        return False
    if previous == "{":
        return current != "}"

    if current == "(" or current == "[":
        return is_binary_operator(previous) or previous == ":"
    if current == "@":
        return True

    if current == ".." or current == "..=":
        return False
    if previous == ".." or previous == "..=":
        return False

    if current == "-" or current == "+" or current == "~":
        if is_unary_context(previous):
            return (
                previous != "("
                and previous != "["
                and previous != "{"
                and not ends_with_exponent_marker(previous)
            )
        return True
    if current == "!":
        return False
    if previous_unary and not is_binary_operator(current):
        return False

    if is_binary_operator(current) or is_binary_operator(previous):
        return True

    return True


def line_tokens(tree: SyntaxTree, source: SourceFile, line: Int) -> List[SyntaxToken]:
    var result: List[SyntaxToken] = []
    var start = source.line_starts[line]
    var end: Int
    if line < len(source.line_starts) - 1:
        end = source.line_starts[line + 1] - 1
    else:
        end = source.byte_length()

    for index in range(len(tree.lexed.tokens)):
        if (
            is_format_token(tree.lexed.tokens[index])
            and tree.lexed.tokens[index].span.start >= start
            and tree.lexed.tokens[index].span.start < end
        ):
            result.append(
                SyntaxToken(
                    tree.lexed.tokens[index].kind.copy(),
                    tree.lexed.tokens[index].text.copy(),
                    tree.lexed.tokens[index].span.copy(),
                )
            )
    return result^


def format_line(tokens: List[SyntaxToken]) -> String:
    var result = String("")
    var previous = String("")
    var previous_unary = False
    var index = 0

    while index < len(tokens):
        var current = tokens[index].text.copy()
        var consumed = 1

        if tokens[index].kind == "PUNCT" and index + 1 < len(tokens):
            var pair = current + tokens[index + 1].text
            if (
                pair == "->"
                or pair == "=>"
                or pair == "=="
                or (
                    pair == "!="
                    and not (index > 0 and tokens[index - 1].text == ":")
                )
                or pair == "<="
                or pair == ">="
                or pair == "+="
                or pair == "-="
                or pair == "*="
                or pair == "/="
                or pair == "%="
                or pair == "&="
                or pair == "|="
                or pair == "^="
                or pair == "<<"
                or pair == ">>"
                or pair == "&&"
                or pair == "||"
                or pair == "?."
                or pair == ".."
                or pair == "??"
            ):
                current = pair
                consumed = 2
            elif (
                pair == ".."
                and index + 2 < len(tokens)
                and tokens[index + 2].text == "="
            ):
                current = "..="
                consumed = 3

        if tokens[index].kind == "COMMENT":
            if previous != "":
                result += " "
            result += current
            break

        if needs_space(previous, current, previous_unary):
            result += " "
        result += current

        previous_unary = (
            (current == "-" or current == "+" or current == "~")
            and is_unary_context(previous)
        ) or current == "!"
        previous = current.copy()
        index += consumed

    return result^


def format_tree(tree: SyntaxTree, source: SourceFile) -> String:
    var lines = split_lines(source)
    var raw_lines: List[Bool] = []
    for _ in range(len(lines)):
        raw_lines.append(False)

    for index in range(len(tree.lexed.tokens)):
        if (
            tree.lexed.tokens[index].kind == "STRING"
            and tree.lexed.tokens[index].span.end > tree.lexed.tokens[index].span.start
        ):
            var first = line_for_offset(source, tree.lexed.tokens[index].span.start)
            var last = line_for_offset(source, tree.lexed.tokens[index].span.end - 1)
            if last > first:
                for line in range(first, last + 1):
                    raw_lines[line] = True

    var result = String("")
    for line in range(len(lines)):
        var formatted = lines[line].copy()
        if not raw_lines[line]:
            var tokens = line_tokens(tree, source, line)
            formatted = format_line(tokens)
            if len(tokens) > 0:
                formatted = canonical_indent(lines[line]) + formatted
        if line < len(lines) - 1:
            result += formatted + "\n"
        elif formatted != "":
            result += formatted + "\n"
    return result^


def format_source(source: SourceFile) -> String:
    var tree = parse_source(source)
    return format_tree(tree, source)
