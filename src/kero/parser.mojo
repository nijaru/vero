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
    while current < len(tokens):
        if tokens[current].kind == "EOF" or (
            tokens[current].kind == "NEWLINE" and delimiters == 0
        ):
            return -1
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
                return current
        current += 1
    return -1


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

    return SyntaxTree(lexed^, nodes^)
