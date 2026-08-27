from kero.diagnostics import Diagnostic, DiagnosticBag
from kero.source import SourceFile, SourceSpan
from kero.syntax import SyntaxNode, SyntaxToken, SyntaxTree, lex_source


def is_trivia(token: SyntaxToken) -> Bool:
    return token.kind == "WHITESPACE" or token.kind == "COMMENT"


def skip_trivia(tokens: List[SyntaxToken], index: Int) -> Int:
    var current = index
    while current < len(tokens) and is_trivia(tokens[current]):
        current += 1
    return current


def skip_line(tokens: List[SyntaxToken], index: Int) -> Int:
    var current = index
    while (
        current < len(tokens)
        and tokens[current].kind != "NEWLINE"
        and tokens[current].kind != "EOF"
    ):
        current += 1
    if current < len(tokens) and tokens[current].kind == "NEWLINE":
        current += 1
    return current


def declaration_kind(keyword: String) -> String:
    if keyword == "import":
        return String("import_item")
    if keyword == "from":
        return String("from_import_item")
    if keyword == "fn":
        return String("function_decl")
    if keyword == "struct":
        return String("struct_decl")
    if keyword == "enum":
        return String("enum_decl")
    if keyword == "protocol":
        return String("protocol_decl")
    if keyword == "extend":
        return String("extension_decl")
    if keyword == "implement":
        return String("implementation_decl")
    if keyword == "type":
        return String("type_alias")
    if keyword == "const":
        return String("const_decl")
    if keyword == "static":
        return String("static_decl")
    if keyword == "extern":
        return String("foreign_decl")
    if keyword == "export":
        return String("export_decl")
    if keyword == "test":
        return String("test_decl")
    return String("")


def needs_suite(keyword: String) -> Bool:
    return (
        keyword == "fn"
        or keyword == "struct"
        or keyword == "enum"
        or keyword == "protocol"
        or keyword == "extend"
        or keyword == "implement"
        or keyword == "export"
        or keyword == "test"
    )


def add_error(
    mut diagnostics: DiagnosticBag,
    source: SourceFile,
    code: String,
    start: Int,
    end: Int,
    message: String,
):
    diagnostics.add(
        Diagnostic(
            code,
            SourceSpan(source.id.copy(), start, end),
            message,
        )
    )


def add_unavailable(
    mut diagnostics: DiagnosticBag,
    source: SourceFile,
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
    form: String,
):
    diagnostics.add(
        Diagnostic(
            String("P1012"),
            SourceSpan(
                source.id.copy(),
                tokens[start].span.start,
                tokens[end].span.end,
            ),
            form + String(" is not available in general-program v0"),
        )
    )


def add_node(
    mut nodes: List[SyntaxNode],
    var kind: String,
    source: SourceFile,
    start: Int,
    end: Int,
    parent: Int,
    first_token: Int,
    last_token: Int,
):
    nodes.append(
        SyntaxNode(
            kind^,
            SourceSpan(source.id.copy(), start, end),
            parent,
            first_token,
            last_token,
        )
    )


def find_header_colon(tokens: List[SyntaxToken], index: Int) -> Int:
    var current = index
    var delimiters = 0
    var candidate = -1
    while current < len(tokens):
        if tokens[current].kind == "EOF" or (
            tokens[current].kind == "NEWLINE" and delimiters == 0
        ):
            break
        if tokens[current].kind == "PUNCT":
            if (
                tokens[current].text == "("
                or tokens[current].text == "["
                or tokens[current].text == "{"
            ):
                delimiters += 1
            elif (
                tokens[current].text == ")"
                or tokens[current].text == "]"
                or tokens[current].text == "}"
            ):
                if delimiters > 0:
                    delimiters -= 1
            elif tokens[current].text == ":" and delimiters == 0:
                # Capability and where clauses also contain top-level colons.
                # The final top-level colon is the suite introducer.
                candidate = current
        current += 1
    return candidate


def previous_nontrivia(tokens: List[SyntaxToken], index: Int) -> Int:
    var current = index - 1
    while current >= 0 and is_trivia(tokens[current]):
        current -= 1
    return current


def is_significant_in_line(token: SyntaxToken) -> Bool:
    return token.kind != "WHITESPACE" and token.kind != "COMMENT"


def next_in_line(tokens: List[SyntaxToken], index: Int, end: Int) -> Int:
    var current = index
    while current <= end and current < len(tokens):
        if is_significant_in_line(tokens[current]):
            return current
        current += 1
    return end + 1


def logical_line_end(tokens: List[SyntaxToken], index: Int) -> Int:
    var current = index
    while current < len(tokens):
        if tokens[current].kind == "NEWLINE" or tokens[current].kind == "EOF":
            current -= 1
            while current >= index and not is_significant_in_line(tokens[current]):
                current -= 1
            return current
        current += 1
    return len(tokens) - 1


def has_text(tokens: List[SyntaxToken], start: Int, end: Int, text: String) -> Bool:
    var current = start
    while current <= end and current < len(tokens):
        if tokens[current].text == text:
            return True
        current += 1
    return False


def has_pair(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
    left: String,
    right: String,
) -> Bool:
    var current = start
    while current <= end and current < len(tokens):
        if tokens[current].text == left:
            var next = next_in_line(tokens, current + 1, end)
            if next <= end and tokens[next].text == right:
                return True
        current += 1
    return False


def count_pair(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
    left: String,
    right: String,
) -> Int:
    var count = 0
    var current = start
    while current <= end and current < len(tokens):
        if tokens[current].text == left:
            var next = next_in_line(tokens, current + 1, end)
            if next <= end and tokens[next].text == right:
                count += 1
                current = next
        current += 1
    return count


def invalid_numeric_separator(text: String) -> Bool:
    var previous_underscore = False
    for codepoint in text.codepoint_slices():
        var value = String(codepoint)
        if value == "_":
            if previous_underscore:
                return True
            previous_underscore = True
        else:
            previous_underscore = False
    return False


def is_doc_comment(token: SyntaxToken) -> Bool:
    if token.kind != "COMMENT" or token.text.byte_length() < 2:
        return False
    return (
        String(token.text[byte=0]) == "#"
        and String(token.text[byte=1]) == "#"
    )


def has_adjacent_words_in_group(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
    opener: String,
    closer: String,
) -> Bool:
    var current = start
    while current <= end and current < len(tokens):
        if tokens[current].text == opener:
            var before_open = previous_nontrivia(tokens, current)
            if before_open >= start and tokens[before_open].text == "fn":
                current += 1
                continue
            var depth = 1
            var previous = -1
            var next = next_in_line(tokens, current + 1, end)
            while next <= end:
                if tokens[next].text == opener:
                    depth += 1
                elif tokens[next].text == closer:
                    depth -= 1
                    if depth == 0:
                        break
                elif depth == 1 and tokens[next].kind == "WORD":
                    if previous >= 0 and tokens[previous].kind == "WORD":
                        if (
                            tokens[previous].text != "using"
                            and tokens[previous].text != "mut"
                            and tokens[previous].text != "owned"
                            and tokens[previous].text != "borrow"
                            and tokens[previous].text != "var"
                            and tokens[previous].text != "read"
                        ):
                            return True
                    previous = next
                elif depth == 1 and tokens[next].kind == "STRING":
                    if previous >= 0 and tokens[previous].kind == "WORD":
                        return True
                    previous = next
                elif depth == 1 and tokens[next].kind == "PUNCT":
                    previous = -1
                next = next_in_line(tokens, next + 1, end)
        current += 1
    return False


def add_statement_diagnostics(
    tokens: List[SyntaxToken],
    source: SourceFile,
    mut diagnostics: DiagnosticBag,
    start: Int,
    end: Int,
    item_kind: String,
    suite_parent_kind: String,
):
    var first = next_in_line(tokens, start, end)
    if first > end:
        return
    var keyword = tokens[first].text.copy()

    # General-program-v0 profile gate: prototype-superset forms are rejected
    # before semantic analysis while their tree nodes remain for recovery.
    if item_kind == "async_let_stmt":
        add_unavailable(
            diagnostics,
            source,
            tokens,
            first,
            end,
            String("'async let' binding"),
        )
    if item_kind == "async_with_stmt":
        add_unavailable(
            diagnostics,
            source,
            tokens,
            first,
            end,
            String("'async with' scope"),
        )
    if item_kind == "region_stmt":
        add_unavailable(
            diagnostics,
            source,
            tokens,
            first,
            end,
            String("'region' allocation scope"),
        )
    if item_kind == "nosuspend_stmt":
        add_unavailable(
            diagnostics,
            source,
            tokens,
            first,
            end,
            String("'nosuspend' scope"),
        )
    if item_kind == "with_stmt":
        add_unavailable(
            diagnostics,
            source,
            tokens,
            first,
            end,
            String("'with' provider scope"),
        )
    if item_kind == "comptime_stmt":
        add_unavailable(
            diagnostics,
            source,
            tokens,
            first,
            end,
            String("'comptime' statement"),
        )
    if item_kind == "try_expression":
        add_unavailable(
            diagnostics,
            source,
            tokens,
            first,
            end,
            String("'try'/'catch' expression"),
        )
    if item_kind == "catch_clause":
        add_unavailable(
            diagnostics,
            source,
            tokens,
            first,
            end,
            String("'catch' clause"),
        )
    if item_kind == "nobreak_clause":
        add_unavailable(
            diagnostics,
            source,
            tokens,
            first,
            end,
            String("'nobreak' loop clause"),
        )
    if keyword == "errdefer":
        add_unavailable(
            diagnostics,
            source,
            tokens,
            first,
            end,
            String("'errdefer' cleanup action"),
        )
    if has_text(tokens, first, end, "await"):
        add_unavailable(
            diagnostics,
            source,
            tokens,
            first,
            end,
            String("'await' expression"),
        )
    if has_text(tokens, first, end, "using") and not has_word_sequence(
        tokens,
        first,
        end,
        "using",
        "region",
    ):
        add_unavailable(
            diagnostics,
            source,
            tokens,
            first,
            end,
            String("'using' capability clause"),
        )

    if keyword == "let" or keyword == "var" or item_kind == "async_let_stmt":
        if not has_text(tokens, first, end, "="):
            add_error(
                diagnostics,
                source,
                String("P1002"),
                tokens[start].span.start,
                tokens[end].span.end,
                String("bindings require an initializer"),
            )

    if item_kind == "let_else_stmt":
        var else_index = next_in_line(tokens, first + 1, end)
        while else_index <= end and tokens[else_index].text != "else":
            else_index = next_in_line(tokens, else_index + 1, end)
        var else_colon = next_in_line(tokens, else_index + 1, end)
        if else_index > end or else_colon > end or tokens[else_colon].text != ":":
            add_error(
                diagnostics,
                source,
                String("P1003"),
                tokens[end].span.end,
                tokens[end].span.end,
                String("let-else requires ':' before its else suite"),
            )

    if item_kind == "async_let_stmt" and not has_word_sequence(
        tokens,
        first,
        end,
        "async",
        "let",
    ):
        add_error(
            diagnostics,
            source,
            String("P1002"),
            tokens[first].span.start,
            tokens[end].span.end,
            String("async binding requires 'async let'"),
        )

    if item_kind == "async_with_stmt":
        var with_index = next_in_line(tokens, first + 1, end)
        while with_index <= end and tokens[with_index].text != "with":
            with_index = next_in_line(tokens, with_index + 1, end)
        var as_index = next_in_line(tokens, first + 1, end)
        while as_index <= end and tokens[as_index].text != "as":
            as_index = next_in_line(tokens, as_index + 1, end)
        var operand = next_in_line(tokens, with_index + 1, as_index - 1)
        var binding = next_in_line(tokens, as_index + 1, end)
        if (
            with_index > end
            or as_index > end
            or operand > as_index - 1
            or binding > end
            or tokens[binding].kind != "WORD"
        ):
            add_error(
                diagnostics,
                source,
                String("P1002"),
                tokens[first].span.start,
                tokens[end].span.end,
                String("async with requires 'as name'"),
            )

    if item_kind == "region_stmt":
        var region_keyword = first
        if tokens[first].text == "using":
            region_keyword = next_in_line(tokens, first + 1, end)
        var region_name = next_in_line(tokens, region_keyword + 1, end)
        if (
            region_name > end
            or tokens[region_name].kind != "WORD"
        ):
            add_error(
                diagnostics,
                source,
                String("P1002"),
                tokens[first].span.start,
                tokens[end].span.end,
                String("region requires a name before its suite"),
            )

    if has_word_sequence(tokens, first, end, "using", "region"):
        add_error(
            diagnostics,
            source,
            String("P1002"),
            tokens[first].span.start,
            tokens[end].span.end,
            String("use 'region name:' for a lexical allocation region"),
        )

    if item_kind == "defer_stmt":
        var defer_next = next_in_line(tokens, first + 1, end)
        if defer_next > end or tokens[defer_next].text == ":":
            add_error(
                diagnostics,
                source,
                String("P1002"),
                tokens[first].span.start,
                tokens[end].span.end,
                String("defer requires an expression on the same logical line"),
            )

    if (
        item_kind == "if_expression"
        or item_kind == "for_stmt"
        or item_kind == "while_stmt"
        or item_kind == "match_expression"
        or item_kind == "try_expression"
        or item_kind == "unsafe_stmt"
        or item_kind == "with_stmt"
        or item_kind == "region_stmt"
        or item_kind == "async_with_stmt"
        or item_kind == "nosuspend_stmt"
        or item_kind == "comptime_stmt"
    ) and find_header_colon(tokens, first) < 0:
        var suite_message = String("conditional expression requires ':' before its suite")
        if item_kind == "for_stmt" or item_kind == "while_stmt":
            suite_message = String("loop header requires ':' before its suite")
        add_error(
            diagnostics,
            source,
            String("P1003"),
            tokens[end].span.end,
            tokens[end].span.end,
            suite_message,
        )

    if (
        (has_text(tokens, first, end, "if")
            or has_text(tokens, first, end, "match")
            or has_text(tokens, first, end, "try"))
        and item_kind != "match_arm"
        and item_kind != "if_expression"
        and item_kind != "match_expression"
        and item_kind != "try_expression"
        and find_header_colon(tokens, first) < 0
    ):
        add_error(
            diagnostics,
            source,
            String("P1003"),
            tokens[end].span.end,
            tokens[end].span.end,
            String("conditional expression requires ':' before its suite"),
        )

    if has_text(tokens, first, end, "fn") and not has_match_arrow(tokens, first, end):
        var fn_index = next_in_line(tokens, first, end)
        while fn_index <= end and tokens[fn_index].text != "fn":
            fn_index = next_in_line(tokens, fn_index + 1, end)
        var fn_prefix = previous_nontrivia(tokens, fn_index)
        if (
            fn_index <= end
            and fn_index != first
            and not (
                fn_prefix >= first
                and tokens[fn_prefix].text == "pub"
            )
        ):
            var close = fn_index
            var depth = 0
            while close <= end:
                if tokens[close].text == "(":
                    depth += 1
                elif tokens[close].text == ")":
                    depth -= 1
                    if depth == 0:
                        break
                close += 1
            var after_close = next_in_line(tokens, close + 1, end)
            if after_close > end or (
                tokens[after_close].text != ":" and tokens[after_close].text != "=>"
            ):
                add_error(
                    diagnostics,
                    source,
                    String("P1002"),
                    tokens[fn_index].span.start,
                    tokens[end].span.end,
                    String("closure requires an expression arrow or suite colon"),
                )

    if count_pair(tokens, first, end, ".", ".") >= 2:
        add_error(
            diagnostics,
            source,
            String("P1006"),
            tokens[first].span.start,
            tokens[end].span.end,
            String("range expressions cannot be chained"),
        )

    if (
        count_pair(tokens, first, end, "=", "=") >= 2
        and not has_pair(tokens, first, end, "|", "|")
        and not has_text(tokens, first, end, "and")
        and not has_text(tokens, first, end, "or")
    ):
        add_error(
            diagnostics,
            source,
            String("P1005"),
            tokens[first].span.start,
            tokens[end].span.end,
            String("comparison expressions cannot be chained"),
        )

    if suite_parent_kind == "protocol_decl" and (
        keyword == "let" or keyword == "var"
    ):
        add_error(
            diagnostics,
            source,
            String("P1002"),
            tokens[first].span.start,
            tokens[end].span.end,
            String("protocol members are functions or associated types"),
        )

    if suite_parent_kind == "struct_decl" and not has_text(tokens, first, end, ":"):
        add_error(
            diagnostics,
            source,
            String("P1003"),
            tokens[first].span.start,
            tokens[end].span.end,
            String("struct member requires ':' before its type"),
        )

    if suite_parent_kind == "struct_decl" or suite_parent_kind == "enum_decl":
        # Stored fields and enum payloads are owning by default; borrow, mut,
        # and owned are reserved words and can only appear as qualifiers here.
        var qualifier = first
        while qualifier <= end:
            if tokens[qualifier].kind == "WORD" and (
                tokens[qualifier].text == "borrow"
                or tokens[qualifier].text == "mut"
                or tokens[qualifier].text == "owned"
            ):
                add_error(
                    diagnostics,
                    source,
                    String("P1013"),
                    tokens[qualifier].span.start,
                    tokens[qualifier].span.end,
                    String("'") + tokens[qualifier].text
                        + String("' is not allowed on a stored field or enum payload; they are owning by default"),
                )
                break
            qualifier += 1

    if has_pair(tokens, first, end, ",", ":"):
        add_error(
            diagnostics,
            source,
            String("P1002"),
            tokens[first].span.start,
            tokens[end].span.end,
            String("expected a variant field after ','"),
        )

    if has_pair(tokens, first, end, ".", ".") and has_pair(tokens, first, end, "=", ">"):
        var range_dot = first
        while range_dot <= end:
            if tokens[range_dot].text == ".":
                var range_next = next_in_line(tokens, range_dot + 1, end)
                if range_next <= end and tokens[range_next].text == ".":
                    var after_range = next_in_line(tokens, range_next + 1, end)
                    var after_range_next = next_in_line(tokens, after_range + 1, end)
                    if (
                        after_range <= end
                        and tokens[after_range].text == "="
                        and after_range_next <= end
                        and tokens[after_range_next].text == ">"
                    ):
                        add_error(
                            diagnostics,
                            source,
                            String("P1002"),
                            tokens[range_dot].span.start,
                            tokens[range_next].span.end,
                            String("range pattern requires an upper bound"),
                        )
                        break
            range_dot += 1

    var missing_call_separator = has_adjacent_words_in_group(tokens, first, end, "(", ")")
    var missing_list_separator = has_adjacent_words_in_group(tokens, first, end, "[", "]")
    if missing_call_separator or missing_list_separator:
        var separator_message = String("expected ',' between call arguments")
        if missing_list_separator and not missing_call_separator:
            separator_message = String("expected ',' between list elements")
        add_error(
            diagnostics,
            source,
            String("P1004"),
            tokens[first].span.start,
            tokens[end].span.end,
            separator_message,
        )

    if keyword == "type" and has_pair(tokens, first, end, ";", "]"):
        add_error(
            diagnostics,
            source,
            String("P1002"),
            tokens[first].span.start,
            tokens[end].span.end,
            String("fixed array requires a length expression"),
        )

    if keyword == "type" and has_pair(tokens, first, end, "owned", "?"):
        add_error(
            diagnostics,
            source,
            String("P1002"),
            tokens[first].span.start,
            tokens[end].span.end,
            String("optional marker follows a type, not an ownership modifier"),
        )

    var numeric = first
    while numeric <= end:
        if tokens[numeric].kind == "WORD" and invalid_numeric_separator(tokens[numeric].text):
            add_error(
                diagnostics,
                source,
                String("L1003"),
                tokens[numeric].span.start,
                tokens[numeric].span.end,
                String("numeric separators must occur between digits"),
            )
            break
        numeric += 1

    add_legacy_operator_diagnostic(
        tokens,
        source,
        diagnostics,
        first,
        end,
    )


def add_legacy_operator_diagnostic(
    tokens: List[SyntaxToken],
    source: SourceFile,
    mut diagnostics: DiagnosticBag,
    start: Int,
    end: Int,
):
    var current = start
    while current <= end:
        if tokens[current].text == "&" or tokens[current].text == "|":
            var next = next_in_line(tokens, current + 1, end)
            if next <= end and tokens[next].text == tokens[current].text:
                var spelling = tokens[current].text + tokens[next].text
                var replacement = String("and")
                if tokens[current].text == "|":
                    replacement = String("or")
                add_error(
                    diagnostics,
                    source,
                    String("P1015"),
                    tokens[current].span.start,
                    tokens[next].span.end,
                    String("'") + spelling + String("' is not canonical; use '")
                        + replacement + String("' for Boolean logic"),
                )
                return
        if tokens[current].text == "!":
            var next = next_in_line(tokens, current + 1, end)
            if next <= end and tokens[next].text == "=":
                current += 1
                continue
            var previous = previous_nontrivia(tokens, current)
            var prefix = previous < start
            if not prefix and tokens[previous].text == "=":
                prefix = True
            if not prefix and tokens[previous].text == ":":
                prefix = True
            if not prefix and tokens[previous].text == "(":
                prefix = True
            if not prefix and tokens[previous].text == "[":
                prefix = True
            if not prefix and tokens[previous].text == "{":
                prefix = True
            if not prefix and tokens[previous].text == ",":
                prefix = True
            if not prefix and tokens[previous].text == ">":
                var before_previous = previous_nontrivia(tokens, previous)
                if (
                    before_previous >= start
                    and tokens[before_previous].text == "-"
                ):
                    prefix = True
            if prefix:
                add_error(
                    diagnostics,
                    source,
                    String("P1015"),
                    tokens[current].span.start,
                    tokens[current].span.end,
                    String("expression-level '!' is not canonical; use 'not'"),
                )
                return
        current += 1


def has_assignment(tokens: List[SyntaxToken], start: Int, end: Int) -> Bool:
    var current = start
    while current <= end and current < len(tokens):
        if tokens[current].kind == "PUNCT":
            if tokens[current].text == "=":
                var previous = previous_nontrivia(tokens, current)
                var next = skip_trivia(tokens, current + 1)
                # Keep equality, inequality, and match/closure arrows as
                # expressions. They are lexed as separate punctuation tokens.
                if previous >= start and tokens[previous].text == "!":
                    current += 1
                    continue
                if next <= end and next < len(tokens):
                    if tokens[next].text == "=" or tokens[next].text == ">":
                        current += 1
                        continue
                return True
            if (
                tokens[current].text == "+"
                or tokens[current].text == "-"
                or tokens[current].text == "*"
                or tokens[current].text == "/"
                or tokens[current].text == "%"
            ):
                var next = skip_trivia(tokens, current + 1)
                if next <= end and next < len(tokens) and tokens[next].text == "=":
                    return True
        current += 1
    return False


def has_match_arrow(tokens: List[SyntaxToken], start: Int, end: Int) -> Bool:
    var current = start
    while current <= end and current < len(tokens):
        if tokens[current].kind == "PUNCT" and tokens[current].text == "=":
            var next = skip_trivia(tokens, current + 1)
            if next <= end and next < len(tokens) and tokens[next].text == ">":
                return True
        current += 1
    return False


def has_word_sequence(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
    first: String,
    second: String,
) -> Bool:
    var current = start
    while current <= end and current < len(tokens):
        if tokens[current].kind == "WORD" and tokens[current].text == first:
            var next = next_in_line(tokens, current + 1, end)
            if (
                next <= end
                and tokens[next].kind == "WORD"
                and tokens[next].text == second
            ):
                return True
        current += 1
    return False


def has_word_before(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
    word: String,
    before: String,
) -> Bool:
    var current = start
    while current <= end and current < len(tokens):
        if tokens[current].kind == "WORD" and tokens[current].text == word:
            var next = next_in_line(tokens, current + 1, end)
            if next <= end and tokens[next].text == before:
                return True
        current += 1
    return False


def has_let_else_marker(
    tokens: List[SyntaxToken],
    start: Int,
    end: Int,
) -> Bool:
    var equals = -1
    var current = start
    while current <= end and current < len(tokens):
        if tokens[current].text == "=":
            equals = current
            break
        current += 1
    if equals < 0:
        return False
    var saw_else = False
    var saw_if = False
    current = equals + 1
    while current <= end and current < len(tokens):
        if tokens[current].kind == "WORD":
            if tokens[current].text == "else":
                saw_else = True
            elif tokens[current].text == "if":
                saw_if = True
        current += 1
    return saw_else and not saw_if


def statement_kind(tokens: List[SyntaxToken], start: Int, end: Int) -> String:
    var current = start
    if tokens[current].kind == "PUNCT" and tokens[current].text == "@":
        current = skip_trivia(tokens, current + 1)
        if current < len(tokens) and tokens[current].kind == "WORD":
            current += 1
            current = skip_trivia(tokens, current)
    if current >= len(tokens) or tokens[current].kind != "WORD":
        return String("expression")

    var keyword = tokens[current].text
    if keyword == "let":
        if (
            has_word_before(tokens, current, end, "else", ":")
            or has_let_else_marker(tokens, current, end)
        ):
            return String("let_else_stmt")
        return String("let_stmt")
    if keyword == "var":
        return String("var_stmt")
    if keyword == "async":
        var next = next_in_line(tokens, current + 1, end)
        if next <= end and tokens[next].text == "let":
            return String("async_let_stmt")
        if next <= end and tokens[next].text == "with":
            return String("async_with_stmt")
    if keyword == "region":
        return String("region_stmt")
    if keyword == "nosuspend":
        return String("nosuspend_stmt")
    if keyword == "with":
        return String("with_stmt")
    if keyword == "defer" or keyword == "errdefer":
        return String("defer_stmt")
    if keyword == "return":
        return String("return_stmt")
    if keyword == "break":
        return String("break_stmt")
    if keyword == "continue":
        return String("continue_stmt")
    if keyword == "for":
        return String("for_stmt")
    if keyword == "while":
        return String("while_stmt")
    if keyword == "using":
        var next = skip_trivia(tokens, current + 1)
        if next < len(tokens) and tokens[next].text == "region":
            return String("region_stmt")
        return String("with_stmt")
    if keyword == "unsafe":
        return String("unsafe_stmt")
    if keyword == "assert" or keyword == "debug_assert":
        return String("assert_stmt")
    if keyword == "comptime":
        return String("comptime_stmt")
    if keyword == "if":
        return String("if_expression")
    if keyword == "match":
        return String("match_expression")
    if keyword == "try":
        return String("try_expression")
    if keyword == "else":
        return String("else_clause")
    if keyword == "nobreak":
        return String("nobreak_clause")
    if keyword == "catch":
        return String("catch_clause")
    if has_assignment(tokens, start, end):
        return String("assignment")
    return String("expression")


def find_suite_end(tokens: List[SyntaxToken], start: Int, limit: Int) -> Int:
    var depth = 1
    var current = start + 1
    while current < limit:
        if tokens[current].kind == "INDENT":
            depth += 1
        elif tokens[current].kind == "DEDENT":
            depth -= 1
            if depth == 0:
                return current
        current += 1
    return limit


def add_suite_items(
    tokens: List[SyntaxToken],
    source: SourceFile,
    mut nodes: List[SyntaxNode],
    mut diagnostics: DiagnosticBag,
    suite_index: Int,
    suite_start_token: Int,
    suite_end_token: Int,
):
    var current = suite_start_token + 1
    var previous_item_index = -1
    var is_match_suite = False
    var suite_parent = nodes[suite_index].parent
    if suite_parent >= 0:
        is_match_suite = nodes[suite_parent].kind == "match_expression"
        if not is_match_suite:
            is_match_suite = has_text(
                tokens,
                nodes[suite_parent].first_token,
                nodes[suite_parent].last_token,
                "match",
            )
    while current < suite_end_token:
        current = skip_trivia(tokens, current)
        while (
            current < suite_end_token
            and (
                tokens[current].kind == "NEWLINE"
                or tokens[current].kind == "INDENT"
                or tokens[current].kind == "DEDENT"
            )
        ):
            current += 1
            current = skip_trivia(tokens, current)
        if current >= suite_end_token:
            break

        var item_start = current
        while (
            current < suite_end_token
            and tokens[current].kind != "NEWLINE"
            and tokens[current].kind != "INDENT"
            and tokens[current].kind != "DEDENT"
        ):
            current += 1
        var item_end = current - 1
        if item_end >= item_start:
            var item_index = len(nodes)
            var item_kind = statement_kind(tokens, item_start, item_end)
            if is_match_suite and has_match_arrow(tokens, item_start, item_end):
                item_kind = String("match_arm")
            var suite_parent_kind = String("")
            if suite_parent >= 0:
                suite_parent_kind = nodes[suite_parent].kind.copy()
            add_statement_diagnostics(
                tokens,
                source,
                diagnostics,
                item_start,
                item_end,
                item_kind,
                suite_parent_kind,
            )
            var item_parent = suite_index
            if (
                previous_item_index >= 0
                and (
                    item_kind == "else_clause"
                    or item_kind == "nobreak_clause"
                    or item_kind == "catch_clause"
                )
            ):
                item_parent = previous_item_index
            add_node(
                nodes,
                item_kind^,
                source,
                tokens[item_start].span.start,
                tokens[item_end].span.end,
                item_parent,
                item_start,
                item_end,
            )
            previous_item_index = item_index

            var after_item = current
            if (
                after_item < suite_end_token
                and tokens[after_item].kind == "NEWLINE"
            ):
                after_item += 1
            after_item = skip_trivia(tokens, after_item)
            if (
                after_item < suite_end_token
                and tokens[after_item].kind == "INDENT"
            ):
                var nested_start = after_item
                var nested_end = find_suite_end(
                    tokens,
                    nested_start,
                    suite_end_token,
                )
                if nested_end < suite_end_token:
                    var nested_suite_index = len(nodes)
                    add_node(
                        nodes,
                        String("suite"),
                        source,
                        tokens[nested_start].span.start,
                        tokens[nested_end].span.end,
                        item_index,
                        nested_start,
                        nested_end,
                    )
                    add_suite_items(
                        tokens,
                        source,
                        nodes,
                        diagnostics,
                        nested_suite_index,
                        nested_start,
                        nested_end,
                    )
                    current = nested_end + 1
                    continue
            current = after_item


def is_open_delimiter(token: SyntaxToken) -> Bool:
    return (
        token.kind == "PUNCT"
        and (
            token.text == "("
            or token.text == "["
            or token.text == "{"
        )
    )


def is_close_delimiter(token: SyntaxToken) -> Bool:
    return (
        token.kind == "PUNCT"
        and (
            token.text == ")"
            or token.text == "]"
            or token.text == "}"
        )
    )


def delimiters_match(open_text: String, close_text: String) -> Bool:
    return (
        (open_text == "(" and close_text == ")")
        or (open_text == "[" and close_text == "]")
        or (open_text == "{" and close_text == "}")
    )


def delimiter_node_kind(open_text: String) -> String:
    if open_text == "[":
        return String("bracket_group")
    if open_text == "{":
        return String("brace_group")
    return String("paren_group")


def delimiter_recovery(
    tokens: List[SyntaxToken],
    opener_index: Int,
) -> String:
    var line_start = opener_index
    while line_start >= 0 and tokens[line_start].kind != "NEWLINE":
        line_start -= 1
    line_start += 1
    var line_end = opener_index
    while line_end < len(tokens) and tokens[line_end].kind != "NEWLINE":
        line_end += 1
    line_end -= 1
    if tokens[opener_index].text == "[" and has_text(
        tokens,
        line_start,
        line_end,
        "type",
    ):
        return String("generic")
    if tokens[opener_index].text == "(" and has_pair(
        tokens,
        line_start,
        line_end,
        "=",
        ">",
    ):
        return String("pattern")
    return String("")


def append_delimiter_nodes(
    tokens: List[SyntaxToken],
    source: SourceFile,
    mut nodes: List[SyntaxNode],
    mut diagnostics: DiagnosticBag,
):
    var stack: List[Int] = []
    for index in range(len(tokens)):
        if is_open_delimiter(tokens[index]):
            stack.append(index)
        elif is_close_delimiter(tokens[index]):
            if len(stack) == 0:
                add_error(
                    diagnostics,
                    source,
                    String("P1003"),
                    tokens[index].span.start,
                    tokens[index].span.end,
                    String("closing delimiter has no matching opener"),
                )
                add_node(
                    nodes,
                    String("error"),
                    source,
                    tokens[index].span.start,
                    tokens[index].span.end,
                    0,
                    index,
                    index,
                )
                continue

            var opener_index = stack[len(stack) - 1]
            if not delimiters_match(tokens[opener_index].text, tokens[index].text):
                add_error(
                    diagnostics,
                    source,
                    String("P1003"),
                    tokens[index].span.start,
                    tokens[index].span.end,
                    String("closing delimiter does not match its opener"),
                )
                _ = stack.pop()
                continue

            _ = stack.pop()
            add_node(
                nodes,
                delimiter_node_kind(tokens[opener_index].text),
                source,
                tokens[opener_index].span.start,
                tokens[index].span.end,
                0,
                opener_index,
                index,
            )

    while len(stack) > 0:
        var opener_index = stack[len(stack) - 1]
        _ = stack.pop()
        var recovery = delimiter_recovery(tokens, opener_index)
        var code = String("P1003")
        var message = String("opening delimiter is missing its closer")
        if recovery == "generic":
            code = String("P1007")
            message = String("unterminated generic parameter list")
        elif recovery == "pattern":
            code = String("P1007")
            message = String("unterminated variant pattern")
        add_error(
            diagnostics,
            source,
            code,
            tokens[opener_index].span.start,
            tokens[opener_index].span.end,
            message,
        )
        add_node(
            nodes,
            String("missing_group"),
            source,
            tokens[opener_index].span.start,
            source.byte_length(),
            0,
            opener_index,
            len(tokens) - 1,
        )


def parse_attribute(
    tokens: List[SyntaxToken],
    index: Int,
    source: SourceFile,
    mut nodes: List[SyntaxNode],
    mut diagnostics: DiagnosticBag,
):
    var start_token = index
    var current = skip_line(tokens, index)
    var end_token = current - 1
    var line_end = end_token
    if line_end >= start_token and tokens[line_end].kind == "NEWLINE":
        line_end -= 1
    var end = source.byte_length()
    if line_end >= start_token and line_end < len(tokens):
        end = tokens[line_end].span.end
    if has_text(tokens, start_token, line_end, "("):
        add_error(
            diagnostics,
            source,
            String("P1002"),
            tokens[start_token].span.start,
            end,
            String("attribute arguments require square brackets"),
        )
    var attribute_name = skip_trivia(tokens, start_token + 1)
    if (
        attribute_name < len(tokens)
        and tokens[attribute_name].kind == "WORD"
        and tokens[attribute_name].text == "inline"
    ):
        add_unavailable(
            diagnostics,
            source,
            tokens,
            start_token,
            attribute_name,
            String("'@inline' backend hint"),
        )
    add_node(
        nodes,
        String("attribute"),
        source,
        tokens[start_token].span.start,
        end,
        0,
        start_token,
        end_token,
    )


def flag_deferred_header_words(
    tokens: List[SyntaxToken],
    source: SourceFile,
    mut diagnostics: DiagnosticBag,
    start: Int,
    end: Int,
    name_index: Int,
):
    var current = start
    while current <= end and current < len(tokens):
        if (
            tokens[current].kind == "WORD"
            and current != name_index
            and (
                tokens[current].text == "async"
                or tokens[current].text == "blocking"
                or tokens[current].text == "using"
            )
        ):
            add_unavailable(
                diagnostics,
                source,
                tokens,
                current,
                current,
                String("'" + tokens[current].text + "' callable effect"),
            )
        current += 1


def flag_parameter_type_markers(
    tokens: List[SyntaxToken],
    source: SourceFile,
    mut diagnostics: DiagnosticBag,
    start: Int,
    end: Int,
):
    # Ownership markers on named parameters are canonical before the name
    # (owned value: T); the type-position marker is reserved for anonymous
    # type contexts such as function types and type aliases.
    var current = start
    var depth = 0
    while current <= end:
        if tokens[current].kind == "PUNCT" and tokens[current].text == "(":
            depth += 1
        elif tokens[current].kind == "PUNCT" and tokens[current].text == ")":
            if depth > 0:
                depth -= 1
                if depth == 0:
                    return
        elif (
            depth == 1
            and tokens[current].text == ":"
        ):
            var marker = current + 1
            while (
                marker <= end
                and (
                    tokens[marker].kind == "WHITESPACE"
                    or tokens[marker].kind == "COMMENT"
                )
            ):
                marker += 1
            if (
                marker < len(tokens)
                and tokens[marker].kind == "WORD"
                and (
                    tokens[marker].text == "owned"
                    or tokens[marker].text == "mut"
                    or tokens[marker].text == "borrow"
                )
            ):
                var follower = marker + 1
                while (
                    follower <= end
                    and (
                        tokens[follower].kind == "WHITESPACE"
                        or tokens[follower].kind == "COMMENT"
                    )
                ):
                    follower += 1
                if (
                    follower < len(tokens)
                    and tokens[follower].text != ","
                    and tokens[follower].text != ")"
                ):
                    add_error(
                        diagnostics,
                        source,
                        String("P1014"),
                        tokens[marker].span.start,
                        tokens[marker].span.end,
                        String("'") + tokens[marker].text
                            + String("' after ':' is not canonical on a named parameter; write it before the name"),
                    )
        current += 1


def first_text(tokens: List[SyntaxToken], start: Int, end: Int, text: String) -> Int:
    var current = start
    while current <= end and current < len(tokens):
        if tokens[current].text == text:
            return current
        current += 1
    return -1


def parse_declaration(
    tokens: List[SyntaxToken],
    keyword_index: Int,
    node_start: Int,
    source: SourceFile,
    mut nodes: List[SyntaxNode],
    mut diagnostics: DiagnosticBag,
) -> Int:
    var keyword = tokens[keyword_index].text.copy()
    var kind = declaration_kind(keyword)
    var start_token = node_start
    var current = keyword_index
    var end_token = keyword_index
    var suite_start_token = -1
    var line_end = logical_line_end(tokens, keyword_index)

    if keyword == "extern":
        add_unavailable(
            diagnostics,
            source,
            tokens,
            keyword_index,
            line_end,
            String("foreign declaration"),
        )
    if keyword == "export":
        add_unavailable(
            diagnostics,
            source,
            tokens,
            keyword_index,
            line_end,
            String("export declaration"),
        )

    if keyword == "extern":
        var abi = next_in_line(tokens, keyword_index + 1, line_end)
        if abi > line_end or tokens[abi].kind != "STRING":
            var abi_end = tokens[keyword_index].span.end
            if abi <= line_end:
                abi_end = tokens[abi].span.end
            var abi_start = tokens[keyword_index].span.end
            if abi <= line_end:
                abi_start = tokens[abi].span.start
            add_error(
                diagnostics,
                source,
                String("P1002"),
                abi_start,
                abi_end,
                String("foreign ABI must be a string literal"),
            )

    if keyword == "from":
        var import_start = next_in_line(tokens, keyword_index + 1, line_end)
        if (
            import_start <= line_end
            and (
                tokens[import_start].text == "."
                or has_text(tokens, import_start, line_end, "*")
            )
        ):
            add_error(
                diagnostics,
                source,
                String("P1008"),
                tokens[keyword_index].span.start,
                tokens[line_end].span.end,
                String("relative and wildcard imports are not grammar forms"),
            )

    if keyword == "fn":
        var name = next_in_line(tokens, keyword_index + 1, line_end)
        if name <= line_end and tokens[name].text == "if":
            add_error(
                diagnostics,
                source,
                String("P1010"),
                tokens[name].span.start,
                tokens[name].span.end,
                String("reserved word cannot be used as an identifier"),
            )
        if name <= line_end:
            flag_deferred_header_words(
                tokens,
                source,
                diagnostics,
                name,
                line_end,
                name,
            )
        flag_parameter_type_markers(
            tokens,
            source,
            diagnostics,
            keyword_index,
            line_end,
        )

    if keyword == "test":
        var test_name = next_in_line(tokens, keyword_index + 1, line_end)
        if test_name <= line_end:
            flag_deferred_header_words(
                tokens,
                source,
                diagnostics,
                test_name,
                line_end,
                -1,
            )

    if keyword == "const" or keyword == "static":
        var literal = keyword_index
        while literal <= line_end:
            if tokens[literal].kind == "WORD" and invalid_numeric_separator(tokens[literal].text):
                add_error(
                    diagnostics,
                    source,
                    String("L1003"),
                    tokens[literal].span.start,
                    tokens[literal].span.end,
                    String("numeric separators must occur between digits"),
                )
                break
            literal += 1

    if keyword == "implement":
        var implement_for = first_text(
            tokens,
            keyword_index + 1,
            line_end,
            "for",
        )
        if implement_for < 0:
            add_error(
                diagnostics,
                source,
                String("P1002"),
                tokens[keyword_index].span.start,
                tokens[line_end].span.end,
                String("implement declaration requires 'for' between protocol and type"),
            )
        elif next_in_line(tokens, implement_for + 1, line_end) > line_end:
            add_error(
                diagnostics,
                source,
                String("P1002"),
                tokens[keyword_index].span.start,
                tokens[line_end].span.end,
                String("implement declaration requires a nominal type after 'for'"),
            )

    if keyword == "type":
        var type_current = keyword_index
        while type_current <= line_end and type_current < len(tokens):
            if tokens[type_current].kind == "WORD" and (
                tokens[type_current].text == "dyn"
                or tokens[type_current].text == "async"
                or tokens[type_current].text == "blocking"
                or tokens[type_current].text == "using"
                or tokens[type_current].text == "extern"
            ):
                add_unavailable(
                    diagnostics,
                    source,
                    tokens,
                    type_current,
                    type_current,
                    String("'" + tokens[type_current].text + "' type form"),
                )
            type_current += 1
        if has_pair(tokens, keyword_index, line_end, ";", "]"):
            add_error(
                diagnostics,
                source,
                String("P1002"),
                tokens[keyword_index].span.start,
                tokens[line_end].span.end,
                String("fixed array requires a length expression"),
            )
        if has_pair(tokens, keyword_index, line_end, "owned", "?"):
            add_error(
                diagnostics,
                source,
                String("P1002"),
                tokens[keyword_index].span.start,
                tokens[line_end].span.end,
                String("optional marker follows a type, not an ownership modifier"),
            )

    if keyword == "extend" or keyword == "protocol":
        var first_colon = -1
        var colon_count = 0
        var delimiter_depth = 0
        var colon_scan = keyword_index + 1
        while colon_scan <= line_end:
            if tokens[colon_scan].text == "[" or tokens[colon_scan].text == "(":
                delimiter_depth += 1
            elif tokens[colon_scan].text == "]" or tokens[colon_scan].text == ")":
                if delimiter_depth > 0:
                    delimiter_depth -= 1
            elif tokens[colon_scan].text == ":" and delimiter_depth == 0:
                if first_colon < 0:
                    first_colon = colon_scan
                colon_count += 1
            colon_scan += 1
        var relationship_colon = False
        if first_colon >= 0:
            var after_first = next_in_line(tokens, first_colon + 1, line_end)
            relationship_colon = after_first <= line_end
        if (
            (keyword == "extend" and colon_count >= 2)
            or (keyword == "protocol" and relationship_colon and not has_text(
                tokens,
                keyword_index,
                line_end,
                "extends",
            ))
        ):
            var message = String("protocol conformance uses 'implement Protocol for Type'")
            if keyword == "protocol":
                message = String("protocol inheritance uses 'extends Base'")
            add_error(
                diagnostics,
                source,
                String("P1016"),
                tokens[first_colon].span.start,
                tokens[first_colon].span.end,
                message,
            )

    add_legacy_operator_diagnostic(
        tokens,
        source,
        diagnostics,
        keyword_index,
        line_end,
    )

    if not needs_suite(keyword):
        current = skip_line(tokens, current)
        end_token = current - 1
    else:
        var colon = find_header_colon(tokens, keyword_index)
        # Marker protocols may omit a suite entirely. A colon remains the
        # unambiguous suite introducer when requirements are present.
        if colon < 0 and keyword == "protocol":
            current = skip_line(tokens, keyword_index)
            end_token = current - 1
        elif colon < 0:
            add_error(
                diagnostics,
                source,
                String("P1001"),
                tokens[keyword_index].span.start,
                tokens[keyword_index].span.end,
                String("declaration requires a ':' before its suite"),
            )
            current = skip_line(tokens, keyword_index)
            end_token = current - 1
        else:
            current = skip_trivia(tokens, colon + 1)
            if current >= len(tokens) or tokens[current].kind != "NEWLINE":
                add_error(
                    diagnostics,
                    source,
                    String("P1001"),
                    tokens[colon].span.start,
                    tokens[colon].span.end,
                    String("suite header must end at a logical newline"),
                )
                current = skip_line(tokens, colon + 1)
                end_token = current - 1
            else:
                current = skip_trivia(tokens, current + 1)
                if current >= len(tokens) or tokens[current].kind != "INDENT":
                    var error_end = tokens[colon].span.end
                    if current < len(tokens):
                        error_end = tokens[current].span.end
                    var doc_comment = -1
                    var previous = node_start - 1
                    while previous >= 0:
                        if is_doc_comment(tokens[previous]):
                            doc_comment = previous
                            break
                        if (
                            tokens[previous].kind != "WHITESPACE"
                            and tokens[previous].kind != "NEWLINE"
                        ):
                            break
                        previous -= 1
                    if doc_comment >= 0 and current >= len(tokens) - 1:
                        add_error(
                            diagnostics,
                            source,
                            String("P1009"),
                            tokens[doc_comment].span.start,
                            tokens[doc_comment].span.end,
                            String("suite must contain at least one item"),
                        )
                    else:
                        add_error(
                            diagnostics,
                            source,
                            String("P1002"),
                            tokens[colon].span.start,
                            error_end,
                            String("declaration suite must be indented"),
                        )
                    end_token = current - 1
                else:
                    suite_start_token = current
                    current += 1
                    var suite_depth = 1
                    while current < len(tokens):
                        if tokens[current].kind == "INDENT":
                            suite_depth += 1
                        elif tokens[current].kind == "DEDENT":
                            suite_depth -= 1
                            if suite_depth == 0:
                                end_token = current
                                current += 1
                                break
                        elif tokens[current].kind == "EOF":
                            add_error(
                                diagnostics,
                                source,
                                String("P1002"),
                                tokens[keyword_index].span.start,
                                tokens[current].span.end,
                                String("declaration suite is missing a dedent"),
                            )
                            end_token = current
                            break
                        current += 1

    if end_token < start_token:
        end_token = start_token
    var end = tokens[end_token].span.end
    if end < tokens[start_token].span.end:
        end = tokens[start_token].span.end
    var declaration_index = len(nodes)
    add_node(
        nodes,
        kind.copy(),
        source,
        tokens[start_token].span.start,
        end,
        0,
        start_token,
        end_token,
    )
    if suite_start_token >= 0:
        var suite_index = len(nodes)
        add_node(
            nodes,
            String("suite"),
            source,
            tokens[suite_start_token].span.start,
            end,
            declaration_index,
            suite_start_token,
            end_token,
        )
        add_suite_items(
            tokens,
            source,
            nodes,
            diagnostics,
            suite_index,
            suite_start_token,
            end_token,
        )
    return current


def parse_source(source: SourceFile) -> SyntaxTree:
    var lexed = lex_source(source)
    var nodes: List[SyntaxNode] = []
    nodes.append(
        SyntaxNode(
            String("source_file"),
            SourceSpan(source.id.copy(), 0, source.byte_length()),
            -1,
            0,
            len(lexed.tokens) - 1,
        )
    )

    var current = 0
    while current < len(lexed.tokens):
        current = skip_trivia(lexed.tokens, current)
        while (
            current < len(lexed.tokens)
            and (
                lexed.tokens[current].kind == "NEWLINE"
                or lexed.tokens[current].kind == "DEDENT"
            )
        ):
            current += 1
            current = skip_trivia(lexed.tokens, current)
        if current >= len(lexed.tokens) or lexed.tokens[current].kind == "EOF":
            break

        var node_start = current
        if lexed.tokens[current].kind == "INDENT":
            add_error(
                lexed.layout.diagnostics,
                source,
                String("P1002"),
                lexed.tokens[current].span.start,
                lexed.tokens[current].span.end,
                String("top-level declaration cannot be indented"),
            )
            current += 1
            continue

        if (
            lexed.tokens[current].kind == "PUNCT"
            and lexed.tokens[current].text == "@"
        ):
            parse_attribute(
                lexed.tokens,
                current,
                source,
                nodes,
                lexed.layout.diagnostics,
            )
            current = skip_line(lexed.tokens, current)
            continue

        if (
            lexed.tokens[current].kind == "WORD"
            and lexed.tokens[current].text == "unsafe"
        ):
            var unsafe_target = skip_trivia(lexed.tokens, current + 1)
            if unsafe_target < len(lexed.tokens):
                var unsafe_kind = declaration_kind(lexed.tokens[unsafe_target].text)
                if (
                    unsafe_kind == "protocol_decl"
                    or unsafe_kind == "extension_decl"
                    or unsafe_kind == "implementation_decl"
                ):
                    current = parse_declaration(
                        lexed.tokens,
                        unsafe_target,
                        node_start,
                        source,
                        nodes,
                        lexed.layout.diagnostics,
                    )
                    continue

        if lexed.tokens[current].kind == "WORD" and lexed.tokens[current].text == "pub":
            current = skip_trivia(lexed.tokens, current + 1)
            if current < len(lexed.tokens):
                var prefixed_kind = declaration_kind(lexed.tokens[current].text)
                if prefixed_kind != "":
                    current = parse_declaration(
                        lexed.tokens,
                        current,
                        node_start,
                        source,
                        nodes,
                        lexed.layout.diagnostics,
                    )
                    continue
            add_error(
                lexed.layout.diagnostics,
                source,
                String("P1000"),
                lexed.tokens[node_start].span.start,
                lexed.tokens[node_start].span.end,
                String("visibility must be followed by a declaration"),
            )
            current = skip_line(lexed.tokens, current)
            continue

        if lexed.tokens[current].kind == "WORD":
            var kind = declaration_kind(lexed.tokens[current].text)
            if kind != "":
                current = parse_declaration(
                    lexed.tokens,
                    current,
                    node_start,
                    source,
                    nodes,
                    lexed.layout.diagnostics,
                )
                continue

        if len(lexed.layout.diagnostics.records) == 0:
            var top_level_code = String("P1001")
            var top_level_message = String("expected a declaration or import at top level")
            if lexed.tokens[current].text == "print":
                top_level_message = String(
                    "top-level source may contain imports and declarations only"
                )
            add_error(
                lexed.layout.diagnostics,
                source,
                top_level_code,
                lexed.tokens[current].span.start,
                lexed.tokens[current].span.end,
                top_level_message,
            )

        var error_end = lexed.tokens[current].span.end
        add_node(
            nodes,
            String("error"),
            source,
            lexed.tokens[current].span.start,
            error_end,
            0,
            current,
            current,
        )
        current = skip_line(lexed.tokens, current)

    append_delimiter_nodes(
        lexed.tokens,
        source,
        nodes,
        lexed.layout.diagnostics,
    )
    return SyntaxTree(lexed^, nodes^)
