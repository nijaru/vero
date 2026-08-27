from kero.layout import LayoutResult, lex_layout
from kero.source import SourceFile, SourceId, SourceSpan


struct SyntaxToken(Movable):
    var kind: String
    var text: String
    var span: SourceSpan

    def __init__(
        out self,
        var kind: String,
        var text: String,
        var span: SourceSpan,
    ):
        self.kind = kind^
        self.text = text^
        self.span = span^


struct SyntaxNode(Movable):
    var kind: String
    var span: SourceSpan
    var parent: Int
    var first_token: Int
    var last_token: Int

    def __init__(
        out self,
        var kind: String,
        var span: SourceSpan,
        parent: Int,
        first_token: Int,
        last_token: Int,
    ):
        self.kind = kind^
        self.span = span^
        self.parent = parent
        self.first_token = first_token
        self.last_token = last_token


struct SyntaxLexResult(Movable):
    var tokens: List[SyntaxToken]
    var layout: LayoutResult

    def __init__(
        out self,
        var tokens: List[SyntaxToken],
        var layout: LayoutResult,
    ):
        self.tokens = tokens^
        self.layout = layout^


struct SyntaxTree(Movable):
    var lexed: SyntaxLexResult
    var nodes: List[SyntaxNode]

    def __init__(
        out self,
        var lexed: SyntaxLexResult,
        var nodes: List[SyntaxNode],
    ):
        self.lexed = lexed^
        self.nodes = nodes^


def emit_token(
    mut tokens: List[SyntaxToken],
    source: SourceFile,
    var kind: String,
    var text: String,
    start: Int,
    end: Int,
):
    if end > start:
        tokens.append(
            SyntaxToken(
                kind^,
                text^,
                SourceSpan(source.id.copy(), start, end),
            )
        )


def is_space(var codepoint: String) -> Bool:
    return (
        codepoint == " "
        or codepoint == "\t"
        or codepoint == "\r"
        or codepoint == "\n"
    )


def is_punctuation(var codepoint: String) -> Bool:
    return (
        codepoint == "("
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
    )


def has_triple_quote(source: SourceFile, offset: Int, quote: String) -> Bool:
    if offset + 2 >= source.byte_length():
        return False
    return (
        String(source.text[byte=offset + 1]) == quote
        and String(source.text[byte=offset + 2]) == quote
    )


def lex_physical(source: SourceFile) -> List[SyntaxToken]:
    var tokens: List[SyntaxToken] = []
    var mode = String("")
    var token_start = 0
    var token_text = String("")
    var quote = String("")
    var escaped = False
    var triple_quote_run = 0
    var offset = 0

    for codepoint_slice in source.text.codepoint_slices():
        var codepoint = String(codepoint_slice)
        var width = codepoint_slice.byte_length()
        var handled = False

        if mode == "string":
            token_text += codepoint
            if escaped:
                escaped = False
            elif codepoint == "\\":
                escaped = True
            elif codepoint == quote:
                emit_token(
                    tokens,
                    source,
                    String("STRING"),
                    token_text.copy(),
                    token_start,
                    offset + width,
                )
                token_text = String("")
                mode = String("")
            handled = True
        elif mode == "triple_string":
            token_text += codepoint
            if escaped:
                escaped = False
                triple_quote_run = 0
            elif codepoint == "\\":
                escaped = True
                triple_quote_run = 0
            elif codepoint == quote:
                triple_quote_run += 1
                if triple_quote_run == 3:
                    emit_token(
                        tokens,
                        source,
                        String("STRING"),
                        token_text.copy(),
                        token_start,
                        offset + width,
                    )
                    token_text = String("")
                    mode = String("")
                    triple_quote_run = 0
            else:
                triple_quote_run = 0
            handled = True
        elif mode == "comment":
            if codepoint == "\n":
                emit_token(
                    tokens,
                    source,
                    String("COMMENT"),
                    token_text.copy(),
                    token_start,
                    offset,
                )
                token_text = String("")
                mode = String("")
            else:
                token_text += codepoint
                handled = True
        elif mode == "word":
            if (
                (codepoint == "\"" or codepoint == "'")
                and (
                    token_text == "f"
                    or token_text == "r"
                    or token_text == "b"
                    or token_text == "t"
                )
            ):
                token_text += codepoint
                quote = codepoint.copy()
                escaped = False
                triple_quote_run = 0
                if has_triple_quote(source, offset, quote):
                    mode = String("triple_string")
                else:
                    mode = String("string")
                handled = True
            elif is_space(codepoint) or is_punctuation(codepoint) or codepoint == "#":
                emit_token(
                    tokens,
                    source,
                    String("WORD"),
                    token_text.copy(),
                    token_start,
                    offset,
                )
                token_text = String("")
                mode = String("")
            else:
                token_text += codepoint
                handled = True
        elif mode == "space":
            if is_space(codepoint):
                token_text += codepoint
                handled = True
            else:
                emit_token(
                    tokens,
                    source,
                    String("WHITESPACE"),
                    token_text.copy(),
                    token_start,
                    offset,
                )
                token_text = String("")
                mode = String("")

        if handled:
            offset += width
            continue

        if is_space(codepoint):
            mode = String("space")
            token_start = offset
            token_text = codepoint.copy()
        elif codepoint == "#":
            mode = String("comment")
            token_start = offset
            token_text = codepoint.copy()
        elif codepoint == "\"" or codepoint == "'":
            quote = codepoint.copy()
            escaped = False
            triple_quote_run = 0
            token_start = offset
            token_text = codepoint.copy()
            if has_triple_quote(source, offset, quote):
                mode = String("triple_string")
            else:
                mode = String("string")
        elif is_punctuation(codepoint):
            emit_token(
                tokens,
                source,
                String("PUNCT"),
                codepoint.copy(),
                offset,
                offset + width,
            )
        else:
            mode = String("word")
            token_start = offset
            token_text = codepoint.copy()

        offset += width

    if mode == "word":
        emit_token(
            tokens,
            source,
            String("WORD"),
            token_text.copy(),
            token_start,
            offset,
        )
    elif mode == "space":
        emit_token(
            tokens,
            source,
            String("WHITESPACE"),
            token_text.copy(),
            token_start,
            offset,
        )
    elif mode == "comment":
        emit_token(
            tokens,
            source,
            String("COMMENT"),
            token_text.copy(),
            token_start,
            offset,
        )
    elif mode == "string":
        emit_token(
            tokens,
            source,
            String("STRING"),
            token_text.copy(),
            token_start,
            offset,
        )

    return tokens^


def append_virtual(
    mut tokens: List[SyntaxToken],
    var kind: String,
    var span: SourceSpan,
):
    tokens.append(SyntaxToken(kind^, String(""), span^))


def append_physical(mut tokens: List[SyntaxToken], token: SyntaxToken):
    tokens.append(
        SyntaxToken(
            token.kind.copy(),
            token.text.copy(),
            token.span.copy(),
        )
    )


def lex_source(source: SourceFile) -> SyntaxLexResult:
    var physical = lex_physical(source)
    var layout = lex_layout(source)
    var merged: List[SyntaxToken] = []
    var virtual_index = 0

    for physical_index in range(len(physical)):
        while virtual_index < len(layout.tokens):
            if layout.tokens[virtual_index].span.start > physical[physical_index].span.start:
                break
            append_virtual(
                merged,
                layout.tokens[virtual_index].kind.copy(),
                layout.tokens[virtual_index].span.copy(),
            )
            virtual_index += 1
        append_physical(merged, physical[physical_index])

    while virtual_index < len(layout.tokens):
        append_virtual(
            merged,
            layout.tokens[virtual_index].kind.copy(),
            layout.tokens[virtual_index].span.copy(),
        )
        virtual_index += 1

    return SyntaxLexResult(merged^, layout^)
