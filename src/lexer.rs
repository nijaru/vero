use crate::source::{Diagnostic, Result, Span};

#[derive(Debug, PartialEq)]
pub(crate) enum Kind<'a> {
    Ident(&'a str),
    Origin(&'a str),
    Int(&'a str),
    Bytes(Vec<u8>),
    Fn,
    Pub,
    Struct,
    Enum,
    Type,
    Import,
    Let,
    Var,
    Mut,
    Move,
    While,
    Loop,
    Break,
    Continue,
    Return,
    If,
    Else,
    Match,
    Where,
    True,
    False,
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Colon,
    Comma,
    Dot,
    Semi,
    Newline,
    Arrow,
    FatArrow,
    Assign,
    Question,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Bang,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Amp,
    Pipe,
    Caret,
    Tilde,
    Shl,
    Shr,
    And,
    Or,
    Eof,
}

#[derive(Debug)]
pub(crate) struct Token<'a> {
    pub kind: Kind<'a>,
    pub span: Span,
}

pub(crate) fn lex(text: &str, source: usize) -> Result<Vec<Token<'_>>> {
    let mut lexer = Lexer {
        text,
        source,
        offset: 0,
    };
    let mut tokens = Vec::new();
    while lexer.offset < text.len() {
        let start = lexer.offset;
        let byte = text.as_bytes()[start];
        if matches!(byte, b' ' | b'\t') {
            lexer.offset += 1;
            continue;
        }
        if byte == b'#' {
            while lexer.offset < text.len()
                && !matches!(text.as_bytes()[lexer.offset], b'\n' | b'\r')
            {
                lexer.offset += 1;
            }
            continue;
        }
        let kind = if byte.is_ascii_alphabetic() || byte == b'_' {
            lexer.offset += 1;
            while lexer.offset < text.len()
                && (text.as_bytes()[lexer.offset].is_ascii_alphanumeric()
                    || text.as_bytes()[lexer.offset] == b'_')
            {
                lexer.offset += 1;
            }
            let word = &text[start..lexer.offset];
            match word {
                "fn" => Kind::Fn,
                "pub" => Kind::Pub,
                "struct" => Kind::Struct,
                "type" => Kind::Type,
                "enum" => Kind::Enum,
                "import" => Kind::Import,
                "let" => Kind::Let,
                "var" => Kind::Var,
                "mut" => Kind::Mut,
                "move" => Kind::Move,
                "while" => Kind::While,
                "loop" => Kind::Loop,
                "break" => Kind::Break,
                "continue" => Kind::Continue,
                "return" => Kind::Return,
                "if" => Kind::If,
                "else" => Kind::Else,
                "match" => Kind::Match,
                "where" => Kind::Where,
                "true" => Kind::True,
                "false" => Kind::False,
                _ => Kind::Ident(word),
            }
        } else if byte == b'\'' {
            lexer.offset += 1;
            let name_start = lexer.offset;
            if !text
                .as_bytes()
                .get(name_start)
                .is_some_and(|byte| byte.is_ascii_alphabetic() || *byte == b'_')
            {
                return Err(lexer.error(
                    start,
                    lexer.offset,
                    "expected an ASCII origin name after apostrophe",
                ));
            }
            lexer.offset += 1;
            while lexer.offset < text.len()
                && (text.as_bytes()[lexer.offset].is_ascii_alphanumeric()
                    || text.as_bytes()[lexer.offset] == b'_')
            {
                lexer.offset += 1;
            }
            Kind::Origin(&text[name_start..lexer.offset])
        } else if byte.is_ascii_digit() {
            lexer.offset += 1;
            while lexer.offset < text.len() && text.as_bytes()[lexer.offset].is_ascii_digit() {
                lexer.offset += 1;
            }
            if lexer.offset < text.len()
                && (text.as_bytes()[lexer.offset].is_ascii_alphabetic()
                    || text.as_bytes()[lexer.offset] == b'_')
            {
                return Err(lexer.error(
                    start,
                    lexer.offset + 1,
                    "integer suffixes are not supported",
                ));
            }
            Kind::Int(&text[start..lexer.offset])
        } else if byte == b'"' {
            Kind::Bytes(lexer.string()?)
        } else {
            lexer.offset += 1;
            match byte {
                b'\n' => Kind::Newline,
                b'\r' => {
                    if text.as_bytes().get(lexer.offset) == Some(&b'\n') {
                        lexer.offset += 1;
                    }
                    Kind::Newline
                }
                b'(' => Kind::LParen,
                b')' => Kind::RParen,
                b'{' => Kind::LBrace,
                b'}' => Kind::RBrace,
                b'[' => Kind::LBracket,
                b']' => Kind::RBracket,
                b':' => Kind::Colon,
                b',' => Kind::Comma,
                b'.' => Kind::Dot,
                b';' => Kind::Semi,
                b'?' => Kind::Question,
                b'+' => Kind::Plus,
                b'*' => Kind::Star,
                b'/' => Kind::Slash,
                b'%' => Kind::Percent,
                b'-' if lexer.take(b'>') => Kind::Arrow,
                b'-' => Kind::Minus,
                b'=' if lexer.take(b'>') => Kind::FatArrow,
                b'=' if lexer.take(b'=') => Kind::Eq,
                b'=' => Kind::Assign,
                b'!' if lexer.take(b'=') => Kind::Ne,
                b'!' => Kind::Bang,
                b'<' if lexer.take(b'<') => Kind::Shl,
                b'<' if lexer.take(b'=') => Kind::Le,
                b'<' => Kind::Lt,
                b'>' if lexer.take(b'>') => Kind::Shr,
                b'>' if lexer.take(b'=') => Kind::Ge,
                b'>' => Kind::Gt,
                b'&' if lexer.take(b'&') => Kind::And,
                b'&' => Kind::Amp,
                b'|' if lexer.take(b'|') => Kind::Or,
                b'|' => Kind::Pipe,
                b'^' => Kind::Caret,
                b'~' => Kind::Tilde,
                _ => {
                    // start is a UTF-8 boundary even when the byte is non-ASCII.
                    let ch = text[start..]
                        .chars()
                        .next()
                        .expect("nonempty source suffix");
                    let message = if !ch.is_ascii() {
                        "identifiers must contain only ASCII letters, digits, and underscores"
                            .into()
                    } else {
                        format!("unsupported character {ch:?}")
                    };
                    return Err(lexer.error(start, start + ch.len_utf8(), message));
                }
            }
        };
        tokens.push(Token {
            kind,
            span: lexer.span(start, lexer.offset),
        });
    }
    tokens.push(Token {
        kind: Kind::Eof,
        span: lexer.span(text.len(), text.len()),
    });
    Ok(tokens)
}

struct Lexer<'a> {
    text: &'a str,
    source: usize,
    offset: usize,
}

impl Lexer<'_> {
    fn span(&self, start: usize, end: usize) -> Span {
        Span {
            source: self.source,
            start,
            end,
        }
    }

    fn error(&self, start: usize, end: usize, message: impl Into<String>) -> Diagnostic {
        Diagnostic::new(self.span(start, end), "lex", message)
    }

    fn take(&mut self, byte: u8) -> bool {
        if self.text.as_bytes().get(self.offset) == Some(&byte) {
            self.offset += 1;
            true
        } else {
            false
        }
    }

    fn string(&mut self) -> Result<Vec<u8>> {
        let start = self.offset;
        self.offset += 1;
        let mut bytes = Vec::new();
        while self.offset < self.text.len() {
            let at = self.offset;
            let ch = self.text[at..]
                .chars()
                .next()
                .expect("nonempty source suffix");
            self.offset += ch.len_utf8();
            match ch {
                '"' => return Ok(bytes),
                '\n' | '\r' => {
                    return Err(self.error(at, self.offset, "unescaped newline in string"));
                }
                '\\' => {
                    let Some(escape) = self.text[self.offset..].chars().next() else {
                        break;
                    };
                    self.offset += escape.len_utf8();
                    bytes.push(match escape {
                        'n' => b'\n',
                        'r' => b'\r',
                        't' => b'\t',
                        '0' => 0,
                        '\\' => b'\\',
                        '"' => b'"',
                        _ => return Err(self.error(at, self.offset, "unsupported string escape")),
                    });
                }
                _ => bytes.extend_from_slice(&self.text.as_bytes()[at..self.offset]),
            }
        }
        Err(self.error(start, self.offset, "unterminated string"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_bytes_comments_and_crlf_have_byte_spans() {
        let text = "# λ\r\n\"é\\n\\r\\t\\0\\\\\\\"\"";
        let tokens = lex(text, 7).unwrap();
        assert_eq!(
            tokens[0].span,
            Span {
                source: 7,
                start: 4,
                end: 6
            }
        );
        assert_eq!(
            tokens[1].kind,
            Kind::Bytes(b"\xc3\xa9\n\r\t\0\\\"".to_vec())
        );
        assert_eq!(&text[tokens[1].span.start..tokens[1].span.end], &text[6..]);
        assert_eq!(tokens[2].span.start, text.len());
    }

    #[test]
    fn loop_control_keywords_are_distinct_from_identifiers_and_label_tokens() {
        let tokens = lex(
            "loop break continue 'outer: while looped breaker continued",
            0,
        )
        .unwrap();
        assert_eq!(
            tokens
                .into_iter()
                .map(|token| token.kind)
                .collect::<Vec<_>>(),
            [
                Kind::Loop,
                Kind::Break,
                Kind::Continue,
                Kind::Origin("outer"),
                Kind::Colon,
                Kind::While,
                Kind::Ident("looped"),
                Kind::Ident("breaker"),
                Kind::Ident("continued"),
                Kind::Eof,
            ]
        );
    }

    #[test]
    fn origins_exclude_apostrophes_from_values_but_include_them_in_spans() {
        let text = "'a '_ 'static 'out2 where";
        let tokens = lex(text, 3).unwrap();
        for (token, name) in tokens.iter().zip(["a", "_", "static", "out2"]) {
            assert_eq!(token.kind, Kind::Origin(name));
            assert_eq!(token.span.source, 3);
            assert_eq!(&text[token.span.start..token.span.end], format!("'{name}"));
        }
        assert_eq!(tokens[4].kind, Kind::Where);
    }

    #[test]
    fn integer_and_logical_operators_use_maximal_munch() {
        let tokens = lex("&& & & &&& &mut | || ^ ~ < <= << > >= >>", 0).unwrap();
        assert_eq!(
            tokens
                .into_iter()
                .map(|token| token.kind)
                .collect::<Vec<_>>(),
            [
                Kind::And,
                Kind::Amp,
                Kind::Amp,
                Kind::And,
                Kind::Amp,
                Kind::Amp,
                Kind::Mut,
                Kind::Pipe,
                Kind::Or,
                Kind::Caret,
                Kind::Tilde,
                Kind::Lt,
                Kind::Le,
                Kind::Shl,
                Kind::Gt,
                Kind::Ge,
                Kind::Shr,
                Kind::Eof
            ]
        );
    }

    #[test]
    fn malformed_apostrophes_are_lex_errors_with_valid_byte_spans() {
        for text in ["'", "'1", "' a", "''a", "'a'", "'é", "'aé"] {
            let error = lex(text, 1).unwrap_err();
            assert_eq!(error.code, "lex", "{text}");
            assert_eq!(error.span.source, 1);
            assert!(text.is_char_boundary(error.span.start));
            assert!(text.is_char_boundary(error.span.end));
            assert!(error.span.start < error.span.end);
        }
    }

    #[test]
    fn invalid_lexemes_are_diagnosed_at_utf8_boundaries() {
        for text in ["café", "λ", "\"bad\\x\"", "\"missing", "\"end\\", "1_000"] {
            let error = lex(text, 0).unwrap_err();
            assert_eq!(error.code, "lex", "{text}");
            assert!(text.is_char_boundary(error.span.start));
            assert!(text.is_char_boundary(error.span.end));
        }
    }
}
