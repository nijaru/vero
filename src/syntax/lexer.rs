use crate::diag::{DiagClass, Diagnostic, FileId, Result, Span};

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub kind: Kind,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Ident(String),
    Keyword(&'static str),
    Label(String),
    Symbol(&'static str),
    Literal(Literal),
    Interpolated(Vec<Fragment>),
    Newline,
    Eof,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Literal {
    Integer {
        digits: String,
        radix: u32,
        suffix: Option<String>,
    },
    Float {
        digits: String,
        suffix: Option<String>,
    },
    Text(String),
    Bytes(Vec<u8>),
    Byte(u8),
    Bool(bool),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Fragment {
    Text(String),
    Expression(Vec<Token>),
}

const KEYWORDS: &[&str] = &[
    "and",
    "as",
    "break",
    "catch",
    "comptime",
    "const",
    "continue",
    "defer",
    "dyn",
    "else",
    "enum",
    "extern",
    "fail",
    "false",
    "fn",
    "for",
    "if",
    "impl",
    "implements",
    "import",
    "in",
    "kernel",
    "let",
    "loop",
    "match",
    "mut",
    "not",
    "once",
    "opaque",
    "or",
    "own",
    "portable",
    "pub",
    "read",
    "region",
    "return",
    "scope",
    "self",
    "Self",
    "some",
    "struct",
    "take",
    "test",
    "trait",
    "true",
    "type",
    "unsafe",
    "var",
    "view",
    "where",
    "while",
    "bool",
    "void",
    "never",
    "int",
    "uint",
    "i8",
    "i16",
    "i32",
    "i64",
    "u8",
    "u16",
    "u32",
    "u64",
    "f32",
    "f64",
];

pub(super) fn is_primitive(word: &str) -> bool {
    matches!(word, "bool" | "void" | "never") || integer_suffix(word) || float_suffix(word)
}

fn integer_suffix(word: &str) -> bool {
    matches!(
        word,
        "int" | "uint" | "i8" | "i16" | "i32" | "i64" | "u8" | "u16" | "u32" | "u64"
    )
}

fn float_suffix(word: &str) -> bool {
    matches!(word, "f32" | "f64")
}

pub fn is_identifier(word: &str) -> bool {
    word.as_bytes().first().is_some_and(|b| ident_start(*b))
        && word.bytes().all(ident_continue)
        && !KEYWORDS.contains(&word)
}

fn ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn ident_continue(b: u8) -> bool {
    ident_start(b) || b.is_ascii_digit()
}

const SYMBOLS: &[&str] = &[
    "...", "<<=", ">>=", "..=", "??", "..", "->", "=>", "==", "!=", "<=", ">=", "<<", ">>", "+=",
    "-=", "*=", "/=", "%=", "&=", "|=", "^=", "||", "(", ")", "{", "}", "[", "]", ":", ",", ".",
    ";", "=", "?", "+", "-", "*", "/", "%", "!", "<", ">", "&", "|", "^", "~", "@",
];

pub fn lex(text: &str, file: FileId) -> Result<Vec<Token>> {
    lex_inner(text, file, None)
}

/// Report the source opener of each interpolation, indexed by its closing brace.
pub(super) fn lex_with_interpolations(
    text: &str,
    file: FileId,
    openers: &mut std::collections::HashMap<u32, u32>,
) -> Result<Vec<Token>> {
    lex_inner(text, file, Some(openers))
}

fn lex_inner(
    text: &str,
    file: FileId,
    openers: Option<&mut std::collections::HashMap<u32, u32>>,
) -> Result<Vec<Token>> {
    if u32::try_from(text.len()).is_err() {
        return Err(Diagnostic::new(
            "V0001",
            DiagClass::ImplementationLimit,
            "source exceeds the 32-bit byte limit",
        ));
    }
    Lexer {
        text,
        file,
        pos: 0,
        openers,
    }
    .tokens(false, 0)
}

pub(super) fn symbols_need_space(left: &str, right: &str) -> bool {
    // Maximal munch must not turn separate source tokens into one symbol.
    SYMBOLS.iter().any(|symbol| {
        symbol.len() > left.len()
            && symbol.starts_with(left)
            && right.starts_with(&symbol[left.len()..])
    })
}

struct Lexer<'a> {
    text: &'a str,
    file: FileId,
    pos: usize,
    openers: Option<&'a mut std::collections::HashMap<u32, u32>>,
}

impl Lexer<'_> {
    fn span(&self, start: usize) -> Span {
        Span {
            file: self.file,
            start: start as u32,
            end: self.pos as u32,
        }
    }

    fn error(&self, start: usize, message: &str) -> Diagnostic {
        Diagnostic::invalid("V0201", message).at(self.span(start))
    }

    fn byte(&self) -> Option<u8> {
        self.text.as_bytes().get(self.pos).copied()
    }

    fn eat(&mut self, byte: u8) -> bool {
        if self.byte() == Some(byte) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn word(&mut self) -> &str {
        let start = self.pos;
        while self.byte().is_some_and(ident_continue) {
            self.pos += 1;
        }
        &self.text[start..self.pos]
    }

    fn tokens(&mut self, interpolation: bool, depth: usize) -> Result<Vec<Token>> {
        let mut tokens: Vec<Token> = Vec::new();
        let mut braces = 0usize;
        while let Some(byte) = self.byte() {
            let start = self.pos;
            let rest = &self.text[start..];
            let kind = match byte {
                b' ' | b'\t' => {
                    self.pos += 1;
                    continue;
                }
                b'#' => {
                    while self.byte().is_some_and(|b| !matches!(b, b'\r' | b'\n')) {
                        self.pos += 1;
                    }
                    continue;
                }
                b'\r' | b'\n' => {
                    self.pos += 1;
                    if byte == b'\r' {
                        self.eat(b'\n');
                    }
                    Kind::Newline
                }
                b'}' if interpolation && braces == 0 => {
                    tokens.push(Token {
                        kind: Kind::Eof,
                        span: self.span(start),
                    });
                    self.pos += 1;
                    return Ok(tokens);
                }
                b'f' if rest.starts_with("f\"") => {
                    if depth >= 64 {
                        return Err(Diagnostic::new(
                            "V0202",
                            DiagClass::ImplementationLimit,
                            "interpolation nesting exceeds 64 levels",
                        )
                        .at(self.span(start)));
                    }
                    self.pos += 2;
                    Kind::Interpolated(self.interpolate(start, depth + 1)?)
                }
                b'b' if rest.starts_with("b\"") || rest.starts_with("b'") => {
                    let quote = rest.as_bytes()[1];
                    self.pos += 2;
                    let value = self.literal(start, quote, false)?;
                    let literal = if quote == b'\'' {
                        let [byte] = value.as_slice() else {
                            return Err(self.error(start, "byte character must decode to one byte"));
                        };
                        Literal::Byte(*byte)
                    } else {
                        Literal::Bytes(value)
                    };
                    Kind::Literal(literal)
                }
                b'"' => {
                    self.pos += 1;
                    let value = self.literal(start, b'"', true)?;
                    Kind::Literal(Literal::Text(self.utf8(value, start)?))
                }
                b'\'' => {
                    self.pos += 1;
                    if !self.byte().is_some_and(ident_start) {
                        return Err(self.error(start, "expected an ASCII loop label"));
                    }
                    Kind::Label(self.word().to_owned())
                }
                b'0'..=b'9' => {
                    let after_dot = tokens
                        .last()
                        .is_some_and(|token| token.kind == Kind::Symbol("."));
                    Kind::Literal(self.number(start, after_dot)?)
                }
                b if ident_start(b) => {
                    let word = self.word();
                    match word {
                        "true" => Kind::Literal(Literal::Bool(true)),
                        "false" => Kind::Literal(Literal::Bool(false)),
                        _ => match KEYWORDS.iter().find(|&&key| key == word) {
                            Some(key) => Kind::Keyword(key),
                            None => Kind::Ident(word.to_owned()),
                        },
                    }
                }
                _ => {
                    let Some(symbol) = SYMBOLS.iter().find(|&&symbol| rest.starts_with(symbol))
                    else {
                        self.pos += rest.chars().next().unwrap().len_utf8();
                        return Err(self.error(start, "unexpected character"));
                    };
                    self.pos += symbol.len();
                    if interpolation {
                        match *symbol {
                            "{" => braces += 1,
                            "}" => braces -= 1,
                            _ => {}
                        }
                    }
                    Kind::Symbol(symbol)
                }
            };
            tokens.push(Token {
                kind,
                span: self.span(start),
            });
        }
        if interpolation {
            return Err(self.error(self.pos, "unterminated interpolation expression"));
        }
        tokens.push(Token {
            kind: Kind::Eof,
            span: self.span(self.pos),
        });
        Ok(tokens)
    }

    fn digits(&mut self, start: usize, radix: u32) -> Result<()> {
        let valid = |b| char::from(b).is_digit(radix);
        if !self.byte().is_some_and(valid) {
            return Err(self.error(start, "expected a digit in numeric literal"));
        }
        while self.byte().is_some_and(valid) {
            self.pos += 1;
            if self.eat(b'_') && !self.byte().is_some_and(valid) {
                return Err(self.error(start, "numeric separator must sit between digits"));
            }
        }
        Ok(())
    }

    fn number(&mut self, start: usize, after_dot: bool) -> Result<Literal> {
        let rest = &self.text[start..];
        let radix = if rest.starts_with("0x") {
            16
        } else if rest.starts_with("0b") {
            2
        } else if rest.starts_with("0o") {
            8
        } else {
            10
        };
        if radix != 10 {
            self.pos += 2;
        }
        let body = self.pos;
        self.digits(start, radix)?;
        let mut float = false;
        if radix == 10 && !after_dot {
            if self.byte() == Some(b'.')
                && self
                    .text
                    .as_bytes()
                    .get(self.pos + 1)
                    .is_some_and(u8::is_ascii_digit)
            {
                self.pos += 1;
                self.digits(start, 10)?;
                float = true;
            }
            if self.eat(b'e') || self.eat(b'E') {
                if !self.eat(b'+') {
                    self.eat(b'-');
                }
                self.digits(start, 10)?;
                float = true;
            }
        }
        let end = self.pos;
        let suffix = self.word();
        let suffix = if suffix.is_empty() {
            None
        } else if (float && float_suffix(suffix)) || (!float && integer_suffix(suffix)) {
            Some(suffix.to_owned())
        } else {
            return Err(self.error(start, "invalid numeric suffix or digit"));
        };
        let digits = self.text[body..end].replace('_', "");
        Ok(if float {
            Literal::Float { digits, suffix }
        } else {
            Literal::Integer {
                digits,
                radix,
                suffix,
            }
        })
    }

    fn utf8(&self, bytes: Vec<u8>, start: usize) -> Result<String> {
        String::from_utf8(bytes)
            .map_err(|_| self.error(start, "text literal must decode to valid UTF-8"))
    }

    fn escape(&mut self, dest: &mut Vec<u8>, text: bool) -> Result<()> {
        let start = self.pos;
        self.pos += 1;
        let escaped = match self.byte() {
            Some(byte) if byte.is_ascii() => {
                self.pos += 1;
                byte
            }
            _ => return Err(self.error(start, "invalid literal escape")),
        };
        let value = match escaped {
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'0' => 0,
            b'\\' | b'"' | b'\'' => escaped,
            b'x' => {
                let mut value = 0;
                for _ in 0..2 {
                    let digit = self
                        .byte()
                        .and_then(|b| (b as char).to_digit(16))
                        .ok_or_else(|| {
                            self.error(start, "byte escape needs two hexadecimal digits")
                        })?;
                    self.pos += 1;
                    value = value * 16 + digit as u8;
                }
                value
            }
            b'u' if text && self.eat(b'{') => {
                let mut value = 0;
                let digits = self.pos;
                while let Some(digit) = self.byte().and_then(|b| (b as char).to_digit(16)) {
                    if self.pos - digits == 6 {
                        return Err(
                            self.error(start, "Unicode escape exceeds six hexadecimal digits")
                        );
                    }
                    value = value * 16 + digit;
                    self.pos += 1;
                }
                if self.pos == digits || !self.eat(b'}') {
                    return Err(self.error(
                        start,
                        "expected one to six hexadecimal digits followed by }",
                    ));
                }
                let scalar = char::from_u32(value)
                    .ok_or_else(|| self.error(start, "invalid Unicode scalar"))?;
                dest.extend_from_slice(scalar.encode_utf8(&mut [0; 4]).as_bytes());
                return Ok(());
            }
            _ => return Err(self.error(start, "unknown literal escape")),
        };
        dest.push(value);
        Ok(())
    }

    fn raw_scalar(&mut self, bytes: &mut Vec<u8>, text: bool, start: usize) -> Result<()> {
        let ch = self.text[self.pos..].chars().next().unwrap();
        self.pos += ch.len_utf8();
        if matches!(ch, '\r' | '\n') || (!text && !ch.is_ascii()) {
            return Err(self.error(start, "invalid unescaped character in literal"));
        }
        bytes.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
        Ok(())
    }

    fn literal(&mut self, start: usize, quote: u8, text: bool) -> Result<Vec<u8>> {
        let mut value = Vec::new();
        while let Some(byte) = self.byte() {
            if self.eat(quote) {
                return Ok(value);
            }
            if byte == b'\\' {
                self.escape(&mut value, text)?;
            } else {
                self.raw_scalar(&mut value, text, start)?;
            }
        }
        Err(self.error(start, "unterminated literal"))
    }

    fn interpolate(&mut self, start: usize, depth: usize) -> Result<Vec<Fragment>> {
        let mut fragments = Vec::new();
        let mut value = Vec::new();
        while let Some(byte) = self.byte() {
            match byte {
                b'"' => {
                    self.pos += 1;
                    fragments.push(Fragment::Text(self.utf8(value, start)?));
                    return Ok(fragments);
                }
                b'\\' => self.escape(&mut value, true)?,
                b'{' | b'}' => {
                    let opener = self.pos as u32;
                    self.pos += 1;
                    if self.eat(byte) {
                        value.push(byte);
                    } else if byte == b'{' {
                        fragments.push(Fragment::Text(
                            self.utf8(std::mem::take(&mut value), start)?,
                        ));
                        let tokens = self.tokens(true, depth)?;
                        if let Some(openers) = &mut self.openers {
                            openers.insert(self.pos as u32 - 1, opener);
                        }
                        fragments.push(Fragment::Expression(tokens));
                    } else {
                        return Err(self.error(start, "unmatched } in interpolated string"));
                    }
                }
                _ => self.raw_scalar(&mut value, true, start)?,
            }
        }
        Err(self.error(start, "unterminated interpolated string"))
    }
}
