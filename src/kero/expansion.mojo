from kero.formatter import (
    canonical_indent,
    format_line,
    format_source,
    line_tokens,
    split_lines,
)
from kero.diagnostics import Diagnostic, DiagnosticBag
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


struct ExpansionCandidate(Movable):
    var kind: String
    var source: SourceSpan
    var reason: String

    def __init__(
        out self,
        var kind: String,
        var source: SourceSpan,
        var reason: String,
    ):
        self.kind = kind^
        self.source = source^
        self.reason = reason^


struct DefaultExpansion(Movable):
    var name: String
    var parameters: Int
    var values: List[String]

    def __init__(
        out self,
        var name: String,
        parameters: Int,
        var values: List[String],
    ):
        self.name = name^
        self.parameters = parameters
        self.values = values^


struct ExpansionFacts(Movable):
    var optional_names: List[String]
    var ufcs_names: List[String]
    var trailing_names: List[String]
    var defaults: List[DefaultExpansion]

    def __init__(out self):
        self.optional_names = []
        self.ufcs_names = []
        self.trailing_names = []
        self.defaults = []

    def add_optional(mut self, name: String):
        self.optional_names.append(name.copy())

    def add_ufcs(mut self, name: String):
        self.ufcs_names.append(name.copy())

    def add_trailing(mut self, name: String):
        self.trailing_names.append(name.copy())

    def add_default(mut self, var expansion: DefaultExpansion):
        self.defaults.append(expansion^)


struct SemanticExpansion(Movable):
    var view: ExpansionView
    var unresolved: List[ExpansionCandidate]
    var diagnostics: DiagnosticBag

    def __init__(out self, var view: ExpansionView):
        self.view = view^
        self.unresolved = []
        self.diagnostics = DiagnosticBag()

    def is_complete(self) -> Bool:
        return len(self.unresolved) == 0 and len(self.diagnostics.records) == 0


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
    var generated = (
        kind == "query_match"
        or kind == "index_expansion"
        or kind == "optional_chain_resolved"
        or kind == "coalesce_resolved"
        or kind == "ufcs_resolved"
        or kind == "trailing_closure_resolved"
        or kind == "default_resolved"
        or kind == "test_header_resolved"
        or kind == "optional_type_resolved"
    )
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


struct ResolvedLines(Movable):
    var lines: List[String]
    var kind: String
    var resolved: Bool
    var reason: String
    var code: String

    def __init__(out self, var kind: String):
        self.lines = []
        self.kind = kind^
        self.resolved = False
        self.reason = String("")
        self.code = String("X2001")


def contains_pair(tokens: List[SyntaxToken], first: String, second: String) -> Bool:
    for index in range(len(tokens) - 1):
        if tokens[index].text == first and tokens[index + 1].text == second:
            return True
    return False


def arrow_index(tokens: List[SyntaxToken]) -> Int:
    for index in range(len(tokens) - 1):
        if tokens[index].text == "-" and tokens[index + 1].text == ">":
            return index
    return -1


def list_contains(values: List[String], value: String) -> Bool:
    for index in range(len(values)):
        if values[index] == value:
            return True
    return False


def list_count(values: List[String], value: String) -> Int:
    var count = 0
    for index in range(len(values)):
        if values[index] == value:
            count += 1
    return count


def candidate_kind(kind: String) -> Bool:
    return (
        kind == "optional_chain_candidate"
        or kind == "coalesce_candidate"
        or kind == "struct_update_candidate"
        or kind == "trailing_closure_candidate"
        or kind == "default_candidate"
        or kind == "test_header"
        or kind == "ufcs_candidate"
        or kind == "optional_type_candidate"
    )


def resolved_test_header(
    tokens: List[SyntaxToken],
    indent: String,
) -> ResolvedLines:
    var result = ResolvedLines(String("test_header_resolved"))
    if find_text(tokens, "test") < 0 or contains_pair(tokens, "-", ">"):
        return result^
    var colon = find_text(tokens, ":")
    if colon < 0:
        return result^
    var header = format_range(tokens, 0, colon)
    result.lines.append(indent + header + " -> ():")
    result.resolved = True
    return result^


def resolved_optional_type(
    tokens: List[SyntaxToken],
    indent: String,
) -> ResolvedLines:
    var result = ResolvedLines(String("optional_type_resolved"))
    var question = find_text(tokens, "?")
    if question < 0:
        return result^
    if contains_pair(tokens, "?", ".") or contains_pair(tokens, "?", "?"):
        return result^
    var type_start = find_text(tokens, ":")
    var arrow = arrow_index(tokens)
    if arrow >= 0:
        type_start = arrow
    if type_start < 0 or type_start + 1 >= question:
        return result^
    var base = format_range(tokens, type_start + 1, question)
    var prefix = format_range(tokens, 0, type_start + 1)
    var suffix = format_range(tokens, question + 1, len(tokens))
    var suffix_separator = String("")
    if suffix != "" and suffix != ":":
        suffix_separator = " "
    result.lines.append(
        indent + prefix + " Optional[" + base + "]" + suffix_separator + suffix
    )
    result.resolved = True
    return result^


def find_close_paren(tokens: List[SyntaxToken], open: Int) -> Int:
    var depth = 0
    for index in range(open, len(tokens)):
        if tokens[index].text == "(":
            depth += 1
        elif tokens[index].text == ")":
            depth -= 1
            if depth == 0:
                return index
    return -1


def resolved_optional_chain(
    tokens: List[SyntaxToken],
    indent: String,
    facts: ExpansionFacts,
) -> ResolvedLines:
    var result = ResolvedLines(String("optional_chain_resolved"))
    var question = find_text(tokens, "?")
    if (
        question < 1
        or question + 2 >= len(tokens)
        or tokens[question + 1].text != "."
        or tokens[question - 1].kind != "WORD"
        or not list_contains(facts.optional_names, tokens[question - 1].text)
    ):
        return result^
    if list_count(facts.optional_names, tokens[question - 1].text) != 1:
        result.reason = String("optional receiver has ambiguous type facts")
        result.code = String("X2002")
        return result^
    var receiver = tokens[question - 1].text.copy()
    var member = format_range(tokens, question + 2, len(tokens))
    if member == "":
        return result^
    var equals = find_text(tokens, "=")
    var head = indent + "match " + receiver + ":"
    if equals >= 0 and equals < question:
        head = indent + format_range(tokens, 0, equals + 1) + " match " + receiver + ":"
    result.lines.append(head)
    result.lines.append(indent + "    Some(inner) => Some(inner." + member + ")")
    result.lines.append(indent + "    None => None")
    result.resolved = True
    return result^


def resolved_coalesce(
    tokens: List[SyntaxToken],
    indent: String,
    facts: ExpansionFacts,
) -> ResolvedLines:
    var result = ResolvedLines(String("coalesce_resolved"))
    var question = -1
    for index in range(len(tokens) - 1):
        if tokens[index].text == "?" and tokens[index + 1].text == "?":
            question = index
            break
    if (
        question < 1
        or question + 2 >= len(tokens)
        or tokens[question - 1].kind != "WORD"
        or not list_contains(facts.optional_names, tokens[question - 1].text)
    ):
        return result^
    var receiver = tokens[question - 1].text.copy()
    var fallback = format_range(tokens, question + 2, len(tokens))
    if fallback == "":
        return result^
    var equals = find_text(tokens, "=")
    var head = indent + "match " + receiver + ":"
    if equals >= 0 and equals < question:
        head = indent + format_range(tokens, 0, equals + 1) + " match " + receiver + ":"
    result.lines.append(head)
    result.lines.append(indent + "    Some(inner) => inner")
    result.lines.append(indent + "    None => " + fallback)
    result.resolved = True
    return result^


def resolved_ufcs(
    tokens: List[SyntaxToken],
    indent: String,
    facts: ExpansionFacts,
) -> ResolvedLines:
    var result = ResolvedLines(String("ufcs_resolved"))
    var dot = find_text(tokens, ".")
    if dot < 1 or dot + 3 >= len(tokens):
        return result^
    if tokens[dot - 1].kind != "WORD" or tokens[dot + 1].kind != "WORD":
        return result^
    var method = tokens[dot + 1].text.copy()
    if not list_contains(facts.ufcs_names, method):
        return result^
    if list_count(facts.ufcs_names, method) != 1:
        result.reason = String("UFCS call has multiple viable candidates")
        result.code = String("X2002")
        return result^
    if tokens[dot + 2].text != "(":
        return result^
    var close = find_close_paren(tokens, dot + 2)
    if close < 0:
        return result^
    var receiver = tokens[dot - 1].text.copy()
    var args = format_range(tokens, dot + 3, close)
    var call = method + "(" + receiver
    if args != "":
        call += ", " + args
    call += ")"
    var prefix = format_range(tokens, 0, dot - 1)
    var suffix = format_range(tokens, close + 1, len(tokens))
    if prefix != "":
        prefix += " "
    result.lines.append(indent + prefix + call + suffix)
    result.resolved = True
    return result^


def resolved_trailing_closure(
    tokens: List[SyntaxToken],
    indent: String,
    facts: ExpansionFacts,
) -> ResolvedLines:
    var result = ResolvedLines(String("trailing_closure_resolved"))
    var close = find_text(tokens, ")")
    var closure = find_text(tokens, "fn")
    if close < 0 or closure <= close or closure + 2 >= len(tokens):
        return result^
    if not contains_pair(tokens, "=", ">"):
        return result^
    var open = find_text(tokens, "(")
    var callee = String("")
    if open > 0 and tokens[open - 1].kind == "WORD":
        callee = tokens[open - 1].text.copy()
    if callee == "" or not list_contains(facts.trailing_names, callee):
        return result^
    if list_count(facts.trailing_names, callee) != 1:
        result.reason = String("trailing closure target has multiple signatures")
        result.code = String("X2002")
        return result^
    var call = format_range(tokens, 0, close)
    var closure_text = format_range(tokens, closure, len(tokens))
    if open < 0:
        return result^
    if open + 1 == close:
        call += closure_text + ")"
    else:
        call += ", " + closure_text + ")"
    result.lines.append(indent + call)
    result.resolved = True
    return result^


def argument_count(tokens: List[SyntaxToken], start: Int, end: Int) -> Int:
    if start > end:
        return 0
    var depth = 0
    var count = 1
    for index in range(start, end + 1):
        if (
            tokens[index].text == "("
            or tokens[index].text == "["
            or tokens[index].text == "{"
        ):
            depth += 1
        elif (
            tokens[index].text == ")"
            or tokens[index].text == "]"
            or tokens[index].text == "}"
        ):
            depth -= 1
        elif tokens[index].text == "," and depth == 0:
            count += 1
    return count


def resolved_default(
    tokens: List[SyntaxToken],
    indent: String,
    facts: ExpansionFacts,
) -> ResolvedLines:
    var result = ResolvedLines(String("default_resolved"))
    for fact_index in range(len(facts.defaults)):
        var name = find_text(tokens, facts.defaults[fact_index].name)
        if name < 0 or name + 1 >= len(tokens) or tokens[name + 1].text != "(":
            continue
        if name > 0 and tokens[name - 1].text == "fn":
            continue
        var close = find_close_paren(tokens, name + 1)
        if close < 0:
            continue
        var actual = argument_count(tokens, name + 2, close - 1)
        if actual >= facts.defaults[fact_index].parameters:
            continue
        var missing = facts.defaults[fact_index].parameters - actual
        if missing > len(facts.defaults[fact_index].values):
            result.reason = String("default values do not cover the call boundary")
            return result^
        var prefix = format_range(tokens, 0, name + 2)
        var existing = format_range(tokens, name + 2, close)
        var call = prefix + existing
        for value_index in range(missing):
            if existing != "" or value_index > 0:
                call += ", "
            call += facts.defaults[fact_index].values[
                len(facts.defaults[fact_index].values) - missing + value_index
            ]
        call += ")" + format_range(tokens, close + 1, len(tokens))
        result.lines.append(indent + call)
        result.resolved = True
        return result^
    return result^


def resolve_line(
    tokens: List[SyntaxToken],
    indent: String,
    facts: ExpansionFacts,
) -> ResolvedLines:
    var kind = line_kind(tokens)
    if kind == "test_header":
        var test = resolved_test_header(tokens, indent)
        if test.resolved:
            return test^
    if kind == "optional_type_candidate":
        var optional_type = resolved_optional_type(tokens, indent)
        if optional_type.resolved:
            return optional_type^
    if kind == "default_candidate" and find_text(tokens, "fn") >= 0:
        var declaration = ResolvedLines(String("default_resolved"))
        declaration.lines.append(indent + format_line(tokens))
        declaration.resolved = True
        return declaration^
    if kind == "optional_chain_candidate":
        var optional_chain = resolved_optional_chain(tokens, indent, facts)
        if optional_chain.resolved or optional_chain.reason != "":
            return optional_chain^
    if kind == "coalesce_candidate":
        var coalesce = resolved_coalesce(tokens, indent, facts)
        if coalesce.resolved or coalesce.reason != "":
            return coalesce^
    if kind == "trailing_closure_candidate":
        var trailing = resolved_trailing_closure(tokens, indent, facts)
        if trailing.resolved or trailing.reason != "":
            return trailing^
    if kind == "ufcs_candidate":
        var ufcs = resolved_ufcs(tokens, indent, facts)
        if ufcs.resolved or ufcs.reason != "":
            return ufcs^
    var defaults = resolved_default(tokens, indent, facts)
    if defaults.resolved or defaults.reason != "":
        return defaults^
    return ResolvedLines(kind^)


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


def unresolved_reason(kind: String) -> String:
    if kind == "struct_update_candidate":
        return String("struct update awaits ownership and Copy/move facts")
    if kind == "optional_chain_candidate" or kind == "coalesce_candidate":
        return String("optional receiver type facts are unavailable")
    if kind == "ufcs_candidate":
        return String("UFCS candidate set is unresolved")
    if kind == "trailing_closure_candidate":
        return String("trailing closure signature is unresolved")
    if kind == "default_candidate":
        return String("default call boundary is unresolved")
    if kind == "test_header":
        return String("test header is malformed or unresolved")
    if kind == "optional_type_candidate":
        return String("optional type boundary is unresolved")
    return String("semantic expansion is unresolved")


def resolve_source(
    source: SourceFile,
    facts: ExpansionFacts,
) -> SemanticExpansion:
    var formatted = format_source(source)
    var formatted_source = SourceFile(SourceId(source.id.raw), formatted.copy())
    var tree = parse_source(formatted_source)
    var formatted_lines = split_lines(formatted_source)
    var original_lines = split_lines(source)
    var output = String("")
    var origins: List[ExpansionOrigin] = []
    var unresolved: List[ExpansionCandidate] = []
    var diagnostics = DiagnosticBag()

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
                    source_span.copy(),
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
                source_span.copy(),
                String("index_expansion"),
                newline,
            )
            continue

        var resolved = resolve_line(tokens, indent, facts)
        if resolved.resolved:
            for index in range(len(resolved.lines)):
                append_line(
                    output,
                    origins,
                    resolved.lines[index].copy(),
                    source_span.copy(),
                    resolved.kind.copy(),
                    True,
                )
            continue

        var kind = line_kind(tokens)
        append_line(
            output,
            origins,
            formatted_lines[line].copy(),
            source_span.copy(),
            kind.copy(),
            newline,
        )
        if candidate_kind(kind):
            var reason = resolved.reason.copy()
            if reason == "":
                reason = unresolved_reason(kind)
            var diagnostic_reason = reason.copy()
            unresolved.append(
                ExpansionCandidate(kind.copy(), source_span.copy(), reason^)
            )
            if kind != "struct_update_candidate":
                diagnostics.add(
                    Diagnostic(
                        resolved.code,
                        source_span.copy(),
                        diagnostic_reason^,
                    )
                )

    var result = SemanticExpansion(ExpansionView(output^, origins^))
    result.unresolved = unresolved^
    result.diagnostics = diagnostics^
    return result^
