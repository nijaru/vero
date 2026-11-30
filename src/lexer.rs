use crate::{
    ast::Binary,
    ir::{FloatType, IntegerType, NumericType},
    source::{Diagnostic, Result, Span},
};

#[derive(Debug, PartialEq)]
pub(crate) enum Kind<'a> {
    Ident(&'a str),
    Label(&'a str),
    Int(&'a str),
    Float(&'a str),
    Suffixed(&'a str, NumericType),
    Byte(u8),
    Bytes(Vec<u8>),
    Text(Vec<u8>),
    Fn,
    Impl,
    Trait,
    For,
    Pub,
    MustUse,
    Derive,
    Struct,
    Enum,
    Type,
    Import,
    Let,
    Var,
    Mut,
    Ref,
    Deref,
    Move,
    While,
    Loop,
    Break,
    Continue,
    Return,
    If,
    Else,
    Match,
    Catch,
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
    DotDot,
    DotDotEq,
    Semi,
    Newline,
    Arrow,
    FatArrow,
    Assign,
    CompoundAssign(Binary),
    Question,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Not,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    Amp,
    Pipe,
    PipeForward,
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
    scan(text, source, None)
}

pub(crate) fn lex_with_comments(text: &str, source: usize) -> Result<(Vec<Token<'_>>, Vec<Span>)> {
    let mut comments = Vec::new();
    let tokens = scan(text, source, Some(&mut comments))?;
    Ok((tokens, comments))
}

fn scan<'a>(
    text: &'a str,
    source: usize,
    mut comments: Option<&mut Vec<Span>>,
) -> Result<Vec<Token<'a>>> {
    let mut lexer = Lexer {
        text,
        source,
        offset: 0,
    };
    let mut tokens = Vec::new();
    let mut after_dot = false;
    while lexer.offset < text.len() {
        let start = lexer.offset;
        let byte = text.as_bytes()[start];
        if matches!(byte, b' ' | b'\t') {
            lexer.offset += 1;
            continue;
        }
        if byte == b'#' {
            if text[start..].starts_with("#[") {
                return Err(lexer.error(
                    start,
                    start + 2,
                    "`#[...]` attributes are retired; use `@derive(Copy)` or `@must_use`",
                ));
            }
            while lexer.offset < text.len()
                && !matches!(text.as_bytes()[lexer.offset], b'\n' | b'\r')
            {
                lexer.offset += 1;
            }
            if let Some(comments) = &mut comments {
                comments.push(lexer.span(start, lexer.offset));
            }
            continue;
        }
        let kind = if byte == b'@' {
            lexer.attribute()?
        } else if byte == b'b' && text.as_bytes().get(lexer.offset + 1) == Some(&b'\'') {
            Kind::Byte(lexer.byte()?)
        } else if byte == b'b' && text.as_bytes().get(lexer.offset + 1) == Some(&b'"') {
            lexer.offset += 1;
            Kind::Bytes(lexer.string()?)
        } else if byte.is_ascii_alphabetic() || byte == b'_' {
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
                "impl" => Kind::Impl,
                "trait" => Kind::Trait,
                "for" => Kind::For,
                "pub" => Kind::Pub,
                "struct" => Kind::Struct,
                "type" => Kind::Type,
                "enum" => Kind::Enum,
                "import" => Kind::Import,
                "let" => Kind::Let,
                "var" => Kind::Var,
                "mut" => Kind::Mut,
                "ref" => Kind::Ref,
                "not" => Kind::Not,
                "and" => Kind::And,
                "or" => Kind::Or,
                "deref" => Kind::Deref,
                "move" => Kind::Move,
                "while" => Kind::While,
                "loop" => Kind::Loop,
                "break" => Kind::Break,
                "continue" => Kind::Continue,
                "return" => Kind::Return,
                "if" => Kind::If,
                "else" => Kind::Else,
                "match" => Kind::Match,
                "catch" => Kind::Catch,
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
                    "expected an ASCII loop label after apostrophe",
                ));
            }
            lexer.offset += 1;
            while lexer.offset < text.len()
                && (text.as_bytes()[lexer.offset].is_ascii_alphanumeric()
                    || text.as_bytes()[lexer.offset] == b'_')
            {
                lexer.offset += 1;
            }
            Kind::Label(&text[name_start..lexer.offset])
        } else if byte.is_ascii_digit() {
            lexer.number(!after_dot)?
        } else if byte == b'"' {
            let bytes = lexer.string()?;
            if std::str::from_utf8(&bytes).is_err() {
                return Err(lexer.error(
                    start,
                    lexer.offset,
                    "text literal must contain valid UTF-8; use a byte literal for arbitrary bytes",
                ));
            }
            Kind::Text(bytes)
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
                b'.' if lexer.take(b'.') => {
                    if lexer.take(b'=') {
                        Kind::DotDotEq
                    } else {
                        Kind::DotDot
                    }
                }
                b'.' => Kind::Dot,
                b';' => Kind::Semi,
                b'?' => Kind::Question,
                b'+' => lexer.operator(Kind::Plus, Binary::Add),
                b'*' => lexer.operator(Kind::Star, Binary::Mul),
                b'/' => lexer.operator(Kind::Slash, Binary::Div),
                b'%' => lexer.operator(Kind::Percent, Binary::Rem),
                b'-' if lexer.take(b'>') => Kind::Arrow,
                b'-' => lexer.operator(Kind::Minus, Binary::Sub),
                b'=' if lexer.take(b'>') => Kind::FatArrow,
                b'=' if lexer.take(b'=') => Kind::Eq,
                b'=' => Kind::Assign,
                b'!' if lexer.take(b'=') => Kind::Ne,
                b'<' if lexer.take(b'<') => lexer.operator(Kind::Shl, Binary::Shl),
                b'<' if lexer.take(b'=') => Kind::Le,
                b'<' => Kind::Lt,
                b'>' if lexer.take(b'>') => lexer.operator(Kind::Shr, Binary::Shr),
                b'>' if lexer.take(b'=') => Kind::Ge,
                b'>' => Kind::Gt,
                b'&' if lexer.take(b'&') => {
                    return Err(lexer.error(start, lexer.offset, "unsupported token '&&'"));
                }
                b'&' => lexer.operator(Kind::Amp, Binary::BitAnd),
                b'|' if lexer.take(b'|') => {
                    return Err(lexer.error(start, lexer.offset, "unsupported token '||'"));
                }
                b'|' if lexer.take(b'>') => Kind::PipeForward,
                b'|' => lexer.operator(Kind::Pipe, Binary::BitOr),
                b'^' => lexer.operator(Kind::Caret, Binary::BitXor),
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
        // Selector chains remain separate across comments and permitted
        // newlines; ordinary decimal literals still use maximal munch.
        if !matches!(kind, Kind::Newline) {
            after_dot = matches!(kind, Kind::Dot);
        }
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

impl<'a> Lexer<'a> {
    fn attribute(&mut self) -> Result<Kind<'a>> {
        let start = self.offset;
        self.offset += 1;
        let name_start = self.offset;
        let bytes = self.text.as_bytes();
        if !bytes
            .get(name_start)
            .is_some_and(|byte| byte.is_ascii_alphabetic() || *byte == b'_')
        {
            return Err(self.error(
                start,
                self.offset,
                "expected an ASCII attribute name after '@'",
            ));
        }
        while bytes
            .get(self.offset)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        {
            self.offset += 1;
        }
        match &self.text[name_start..self.offset] {
            "must_use" => Ok(Kind::MustUse),
            "derive" => Ok(Kind::Derive),
            name => Err(self.error(start, self.offset, format!("unknown attribute @{name}"))),
        }
    }

    fn number(&mut self, allow_fraction: bool) -> Result<Kind<'a>> {
        let start = self.offset;
        if matches!(
            self.text.as_bytes().get(start..start + 2),
            Some(b"0x" | b"0b")
        ) {
            return self.radix_integer();
        }
        self.decimal_digits()?;
        let mut floating = false;
        if allow_fraction
            && self.text.as_bytes().get(self.offset) == Some(&b'.')
            && self
                .text
                .as_bytes()
                .get(self.offset + 1)
                .is_some_and(u8::is_ascii_digit)
        {
            floating = true;
            self.offset += 1;
            self.decimal_digits()?;
        }
        if matches!(self.text.as_bytes().get(self.offset), Some(b'e' | b'E')) {
            floating = true;
            self.offset += 1;
            if matches!(self.text.as_bytes().get(self.offset), Some(b'+' | b'-')) {
                self.offset += 1;
            }
            self.decimal_digits()?;
        }
        self.number_suffix(start, floating, true)
    }

    fn decimal_digits(&mut self) -> Result<()> {
        let start = self.offset;
        while self
            .text
            .as_bytes()
            .get(self.offset)
            .is_some_and(|ch| ch.is_ascii_digit() || *ch == b'_')
        {
            self.offset += 1;
        }
        let digits = &self.text.as_bytes()[start..self.offset];
        if digits.is_empty() {
            return Err(self.error(start, self.offset, "numeric component needs digits"));
        }
        for (index, &digit) in digits.iter().enumerate() {
            if digit == b'_'
                && (index == 0
                    || !digits[index - 1].is_ascii_digit()
                    || !digits.get(index + 1).is_some_and(u8::is_ascii_digit))
            {
                return Err(self.error(
                    start + index,
                    start + index + 1,
                    "numeric separators must occur between digits",
                ));
            }
        }
        Ok(())
    }

    fn radix_integer(&mut self) -> Result<Kind<'a>> {
        let start = self.offset;
        let radix = match &self.text.as_bytes()[start..start + 2] {
            b"0x" => 16,
            b"0b" => 2,
            _ => unreachable!("validated radix prefix"),
        };
        self.offset += 2;
        let digits_start = self.offset;
        let digit = |byte: u8| char::from(byte).is_digit(radix);
        while self
            .text
            .as_bytes()
            .get(self.offset)
            .is_some_and(|&byte| digit(byte) || byte == b'_')
        {
            self.offset += 1;
        }
        let digits = &self.text.as_bytes()[digits_start..self.offset];
        if digits.is_empty() {
            return Err(self.error(start, self.offset, "integer prefix needs digits"));
        }
        for (index, &byte) in digits.iter().enumerate() {
            if byte == b'_'
                && (index == 0
                    || !digit(digits[index - 1])
                    || !digits.get(index + 1).is_some_and(|&next| digit(next)))
            {
                return Err(self.error(
                    digits_start + index,
                    digits_start + index + 1,
                    "integer separators must occur between digits",
                ));
            }
        }
        self.number_suffix(start, false, false)
    }

    fn number_suffix(&mut self, start: usize, floating: bool, decimal: bool) -> Result<Kind<'a>> {
        let suffix_start = self.offset;
        let digits = &self.text[start..suffix_start];
        while self
            .text
            .as_bytes()
            .get(self.offset)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        {
            self.offset += 1;
        }
        let suffix = &self.text[suffix_start..self.offset];
        if suffix.is_empty() {
            return Ok(if floating {
                Kind::Float(digits)
            } else {
                Kind::Int(digits)
            });
        }
        if !floating && let Some(ty) = IntegerType::named(suffix) {
            return Ok(Kind::Suffixed(digits, NumericType::Integer(ty)));
        }
        if decimal && let Some(ty) = FloatType::named(suffix) {
            return Ok(Kind::Suffixed(digits, NumericType::Float(ty)));
        }
        Err(self.error(
            suffix_start,
            self.offset,
            "invalid digit or suffix in numeric literal",
        ))
    }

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

    fn operator(&mut self, plain: Kind<'a>, op: Binary) -> Kind<'a> {
        if self.take(b'=') {
            Kind::CompoundAssign(op)
        } else {
            plain
        }
    }

    fn take(&mut self, byte: u8) -> bool {
        if self.text.as_bytes().get(self.offset) == Some(&byte) {
            self.offset += 1;
            true
        } else {
            false
        }
    }

    fn byte(&mut self) -> Result<u8> {
        let start = self.offset;
        self.offset += 2; // b'
        let Some(ch) = self.text[self.offset..].chars().next() else {
            return Err(self.error(start, self.offset, "unterminated scalar byte literal"));
        };
        self.offset += ch.len_utf8();
        let value = match ch {
            '\\' => {
                let Some(escape) = self.text[self.offset..].chars().next() else {
                    return Err(self.error(start, self.offset, "unterminated scalar byte escape"));
                };
                self.offset += escape.len_utf8();
                match escape {
                    'n' => b'\n',
                    'r' => b'\r',
                    't' => b'\t',
                    '0' => 0,
                    '\\' => b'\\',
                    '\'' => b'\'',
                    '"' => b'"',
                    'x' => {
                        let mut value = 0;
                        for _ in 0..2 {
                            let Some(digit) = self.text[self.offset..].chars().next() else {
                                return Err(self.error(
                                    start,
                                    self.offset,
                                    "hex escape requires two hexadecimal digits",
                                ));
                            };
                            self.offset += digit.len_utf8();
                            let Some(digit) = digit.to_digit(16) else {
                                return Err(self.error(
                                    start,
                                    self.offset,
                                    "hex escape requires two hexadecimal digits",
                                ));
                            };
                            value = value * 16 + digit as u8;
                        }
                        value
                    }
                    _ => {
                        return Err(self.error(
                            start,
                            self.offset,
                            "unsupported scalar byte escape",
                        ));
                    }
                }
            }
            ' '..='~' if ch != '\'' => ch as u8,
            _ => {
                return Err(self.error(
                    start,
                    self.offset,
                    "scalar byte literal requires one printable ASCII character or escape",
                ));
            }
        };
        if !self.take(b'\'') {
            return Err(self.error(
                start,
                self.offset,
                "scalar byte literal must contain exactly one byte and a closing apostrophe",
            ));
        }
        if self
            .text
            .as_bytes()
            .get(self.offset)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        {
            while self
                .text
                .as_bytes()
                .get(self.offset)
                .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
            {
                self.offset += 1;
            }
            return Err(self.error(
                start,
                self.offset,
                "scalar byte literals do not accept suffixes",
            ));
        }
        Ok(value)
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
                        'x' => {
                            let digit = |offset| {
                                self.text
                                    .as_bytes()
                                    .get(offset)
                                    .and_then(|byte| char::from(*byte).to_digit(16))
                            };
                            let (Some(high), Some(low)) =
                                (digit(self.offset), digit(self.offset + 1))
                            else {
                                return Err(self.error(
                                    at,
                                    self.offset,
                                    "hex escape requires two hexadecimal digits",
                                ));
                            };
                            self.offset += 2;
                            (high * 16 + low) as u8
                        }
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
        assert_eq!(tokens[1].kind, Kind::Text(b"\xc3\xa9\n\r\t\0\\\"".to_vec()));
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
                Kind::Label("outer"),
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
    fn loop_label_spans_include_the_apostrophe() {
        let text = "'a '_ 'static 'out2 where";
        let tokens = lex(text, 3).unwrap();
        for (token, name) in tokens.iter().zip(["a", "_", "static", "out2"]) {
            assert_eq!(token.kind, Kind::Label(name));
            assert_eq!(token.span.source, 3);
            assert_eq!(&text[token.span.start..token.span.end], format!("'{name}"));
        }
        assert_eq!(tokens[4].kind, Kind::Where);
    }

    #[test]
    fn integer_and_logical_operators_use_maximal_munch() {
        let tokens = lex("& ref mut | and or ^ ~ < <= << > >= >>", 0).unwrap();
        assert_eq!(
            tokens
                .into_iter()
                .map(|token| token.kind)
                .collect::<Vec<_>>(),
            [
                Kind::Amp,
                Kind::Ref,
                Kind::Mut,
                Kind::Pipe,
                Kind::And,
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
    fn positional_selector_chains_do_not_merge_into_float_literals() {
        for (source, expected) in [
            (
                "nested.0.1",
                vec![
                    Kind::Ident("nested"),
                    Kind::Dot,
                    Kind::Int("0"),
                    Kind::Dot,
                    Kind::Int("1"),
                    Kind::Eof,
                ],
            ),
            (
                "nested.\n# comment\n12.034",
                vec![
                    Kind::Ident("nested"),
                    Kind::Dot,
                    Kind::Newline,
                    Kind::Newline,
                    Kind::Int("12"),
                    Kind::Dot,
                    Kind::Int("034"),
                    Kind::Eof,
                ],
            ),
            (
                "1.0 1.0e+2 1e2 0..1 0..=1",
                vec![
                    Kind::Float("1.0"),
                    Kind::Float("1.0e+2"),
                    Kind::Float("1e2"),
                    Kind::Int("0"),
                    Kind::DotDot,
                    Kind::Int("1"),
                    Kind::Int("0"),
                    Kind::DotDotEq,
                    Kind::Int("1"),
                    Kind::Eof,
                ],
            ),
            (
                "nested.1e2 nested.0x10 nested.0_1",
                vec![
                    Kind::Ident("nested"),
                    Kind::Dot,
                    Kind::Float("1e2"),
                    Kind::Ident("nested"),
                    Kind::Dot,
                    Kind::Int("0x10"),
                    Kind::Ident("nested"),
                    Kind::Dot,
                    Kind::Int("0_1"),
                    Kind::Eof,
                ],
            ),
        ] {
            let actual = lex(source, 9).unwrap();
            assert_eq!(
                actual.iter().map(|token| &token.kind).collect::<Vec<_>>(),
                expected.iter().collect::<Vec<_>>(),
                "{source}"
            );
            for token in actual {
                assert_eq!(token.span.source, 9);
                assert!(source.is_char_boundary(token.span.start));
                assert!(source.is_char_boundary(token.span.end));
                if let Kind::Int(digits) | Kind::Float(digits) = token.kind {
                    assert_eq!(&source[token.span.start..token.span.end], digits);
                }
            }
        }
    }

    #[test]
    fn integer_radices_and_separators_are_validated_without_range_clipping() {
        let text = "1_000 0xAB_cd 0b10_01 18446744073709551616000";
        let tokens = lex(text, 4).unwrap();
        for (token, expected) in tokens.iter().zip(text.split_whitespace()) {
            assert_eq!(token.kind, Kind::Int(expected));
            assert_eq!(&text[token.span.start..token.span.end], expected);
        }
        for text in [
            "0x", "0b", "0x_1", "0b2", "0b1_2", "1__0", "1_", "0x1_", "0xG", "1u8extra", "0XFF",
        ] {
            let error = lex(text, 1).unwrap_err();
            assert_eq!(error.code, "lex", "{text}");
            assert!(
                error.span.start < error.span.end && error.span.end <= text.len(),
                "{text}: {error:?}"
            );
        }
    }

    #[test]
    fn scalar_bytes_accept_printable_ascii_escapes_and_every_hex_value() {
        let mut cases = vec![
            (r"b'\n'".to_string(), b'\n'),
            (r"b'\r'".to_string(), b'\r'),
            (r"b'\t'".to_string(), b'\t'),
            (r"b'\0'".to_string(), 0),
            (r"b'\\'".to_string(), b'\\'),
            (r"b'\''".to_string(), b'\''),
            (r#"b'\"'"#.to_string(), b'"'),
        ];
        for byte in b' '..=b'~' {
            if !matches!(byte, b'\'' | b'\\') {
                cases.push((format!("b'{}'", char::from(byte)), byte));
            }
        }
        for byte in 0..=u8::MAX {
            cases.push((format!("b'\\x{byte:02x}'"), byte));
            cases.push((format!("b'\\x{byte:02X}'"), byte));
        }
        for (source, value) in cases {
            let tokens = lex(&source, 7).unwrap();
            assert_eq!(tokens.len(), 2, "{source}");
            assert_eq!(tokens[0].kind, Kind::Byte(value), "{source}");
            assert_eq!(
                tokens[0].span,
                Span {
                    source: 7,
                    start: 0,
                    end: source.len()
                }
            );
        }
        let tokens = lex("b'\\xe9' b\"é\" 'data byte", 0).unwrap();
        assert_eq!(tokens[0].kind, Kind::Byte(233));
        assert_eq!(tokens[1].kind, Kind::Bytes(vec![0xc3, 0xa9]));
        assert_eq!(tokens[2].kind, Kind::Label("data"));
        assert_eq!(tokens[3].kind, Kind::Ident("byte"));
    }

    #[test]
    fn malformed_scalar_bytes_reject_without_splitting_utf8_spans() {
        let mut cases = [
            "b'",
            "b''",
            "b'ab'",
            "b'é'",
            "b'\\",
            "b'\\q'",
            "b'\\u{41}'",
            "b'\\101'",
            "b'\\x'",
            "b'\\x0'",
            "b'\\xGG'",
            "b'\\x000'",
            "b'\\xé0'",
            "b'\\x0é'",
            "b'\\é'",
            "b'a'u8",
            "b'a'0",
            "b'a'_",
            "b'a",
            "b'\\n",
            "b'\\x00",
        ]
        .into_iter()
        .map(str::to_string)
        .collect::<Vec<_>>();
        for byte in 0..=0x7f {
            if !(b' '..=b'~').contains(&byte) {
                cases.push(format!("b'{}'", char::from(byte)));
            }
        }
        for source in cases {
            let error = lex(&source, 3).unwrap_err();
            assert_eq!(error.code, "lex", "{source:?}");
            assert_eq!(error.span.source, 3);
            assert!(error.span.start < error.span.end, "{error:?}");
            assert!(source.is_char_boundary(error.span.start), "{error:?}");
            assert!(source.is_char_boundary(error.span.end), "{error:?}");
        }
    }

    #[test]
    fn invalid_lexemes_are_diagnosed_at_utf8_boundaries() {
        for text in ["café", "λ", "\"bad\\x\"", "\"missing", "\"end\\"] {
            let error = lex(text, 0).unwrap_err();
            assert_eq!(error.code, "lex", "{text}");
            assert!(text.is_char_boundary(error.span.start));
            assert!(text.is_char_boundary(error.span.end));
        }
    }
}
