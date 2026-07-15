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
        return String("let_stmt")
    if keyword == "var":
        return String("var_stmt")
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
    suite_index: Int,
    suite_start_token: Int,
    suite_end_token: Int,
):
    var current = suite_start_token + 1
    var previous_item_index = -1
    var is_match_suite = False
    var suite_parent = nodes[suite_index].parent
    if suite_parent >= 0 and nodes[suite_parent].kind == "match_expression":
        is_match_suite = True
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
        add_error(
            diagnostics,
            source,
            String("P1003"),
            tokens[opener_index].span.start,
            tokens[opener_index].span.end,
            String("opening delimiter is missing its closer"),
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
):
    var start_token = index
    var current = skip_line(tokens, index)
    var end_token = current - 1
    var end = source.byte_length()
    if end_token >= start_token and end_token < len(tokens):
        end = tokens[end_token].span.end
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

    if not needs_suite(keyword):
        current = skip_line(tokens, current)
        end_token = current - 1
    else:
        var colon = find_header_colon(tokens, keyword_index)
        if colon < 0:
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
            parse_attribute(lexed.tokens, current, source, nodes)
            current = skip_line(lexed.tokens, current)
            continue

        if lexed.tokens[current].kind == "WORD" and (
            lexed.tokens[current].text == "pub"
            or lexed.tokens[current].text == "priv"
        ):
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

        add_error(
            lexed.layout.diagnostics,
            source,
            String("P1000"),
            lexed.tokens[current].span.start,
            lexed.tokens[current].span.end,
            String("expected a top-level declaration"),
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
