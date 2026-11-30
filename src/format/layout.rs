use std::collections::BTreeMap;

use super::plan::Plan;
use crate::{
    lexer::{Kind, Token},
    source::Span,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Word,
    Keyword,
    Fn,
    Access,
    Open(char),
    Close(char),
    Comma,
    Colon,
    Dot,
    Question,
    Semi,
    Operator,
    Attribute,
    Derive,
    Newline,
    Eof,
}

struct LayoutToken {
    span: Span,
    class: Class,
}

pub(super) struct Tokens {
    tokens: Vec<LayoutToken>,
    parentheses: BTreeMap<usize, usize>,
    braces: BTreeMap<usize, Span>,
}

impl Tokens {
    pub fn new(tokens: &[Token<'_>]) -> Self {
        let tokens = tokens
            .iter()
            .map(|token| LayoutToken {
                span: token.span,
                class: class(&token.kind),
            })
            .collect();
        Self {
            tokens,
            parentheses: BTreeMap::new(),
            braces: BTreeMap::new(),
        }
    }

    // Only called after the ordinary parser has validated the token stream.
    pub fn validated(&mut self) {
        let mut opens = Vec::new();
        for token in &self.tokens {
            if let Class::Open(delimiter) = token.class {
                opens.push((delimiter, token.span));
            } else if let Class::Close(_) = token.class {
                let (delimiter, open) = opens.pop().expect("parsed delimiter pairing");
                match delimiter {
                    '(' => {
                        self.parentheses.insert(open.start, token.span.end);
                    }
                    '{' => {
                        self.braces.insert(open.start, token.span);
                    }
                    '[' => {}
                    _ => unreachable!("lexer delimiter"),
                }
            }
        }
    }

    pub fn parenthesized(&self, span: Span) -> bool {
        self.parentheses.get(&span.start) == Some(&span.end)
    }

    pub fn braced(&self, span: Span) -> bool {
        self.braces
            .get(&span.start)
            .is_some_and(|close| close.end == span.end)
    }

    pub fn first_brace(&self, span: Span) -> Span {
        self.in_span(span.start, span.end)
            .find(|token| token.class == Class::Open('{'))
            .expect("parsed braced declaration")
            .span
    }

    pub fn closing_brace(&self, open: Span) -> Span {
        self.braces[&open.start]
    }

    pub fn first_dot(&self, span: Span) -> usize {
        self.in_span(span.start, span.end)
            .find(|token| token.class == Class::Dot)
            .expect("parsed contextual case")
            .span
            .start
    }

    pub fn prefixes(&self, start: usize, end: usize) -> impl Iterator<Item = usize> + '_ {
        self.in_span(start, end)
            .filter(|token| token.class == Class::Operator)
            .map(|token| token.span.start)
    }

    fn in_span(&self, start: usize, end: usize) -> impl Iterator<Item = &LayoutToken> {
        let from = self
            .tokens
            .partition_point(|token| token.span.start < start);
        self.tokens[from..]
            .iter()
            .take_while(move |token| token.span.start < end)
    }

    pub fn render(&self, text: &str, comments: &[Span], plan: &Plan) -> String {
        let mut writer = Writer::default();
        let mut comments = comments.iter().peekable();
        // Layout-inserted breaks must not become blank lines on the next pass.
        let mut source_newlines: usize = 0;
        let mut import_prefix = false;
        let mut relative_dots = false;
        let mut deriving = false;
        let mut after_attribute = false;
        for token in &self.tokens {
            while comments
                .peek()
                .is_some_and(|span| span.start < token.span.start || token.class == Class::Eof)
            {
                let span = comments.next().expect("peeked comment");
                if source_newlines > 1 {
                    writer.blank_line();
                }
                source_newlines = 0;
                writer.comment(&text[span.start..span.end]);
            }
            if token.class == Class::Newline {
                source_newlines += 1;
            } else if token.class != Class::Eof {
                if source_newlines > 1 {
                    writer.blank_line();
                }
                source_newlines = 0;
            }
            if std::mem::take(&mut after_attribute) || plan.before.contains(&token.span.start) {
                writer.newline();
            }
            for _ in 0..plan.open.get(&token.span.start).copied().unwrap_or(0) {
                writer.token(Class::Open('('), "(", false);
            }
            let spelling = &text[token.span.start..token.span.end];
            let is_relative_dot =
                (import_prefix || relative_dots) && matches!(spelling, "." | "..");
            writer.token(
                if is_relative_dot {
                    Class::Dot
                } else if plan.keyword.contains(&token.span.start) {
                    Class::Keyword
                } else {
                    token.class
                },
                spelling,
                (is_relative_dot && import_prefix) || plan.prefix.contains(&token.span.start),
            );
            import_prefix = spelling == "import";
            relative_dots = is_relative_dot;
            match token.class {
                Class::Derive => deriving = true,
                // A validated derive list has no nested delimiters.
                Class::Close(')') if deriving => {
                    deriving = false;
                    after_attribute = true;
                }
                Class::Attribute => after_attribute = true,
                _ => {}
            }
            for _ in 0..plan.close.get(&token.span.end).copied().unwrap_or(0) {
                writer.token(Class::Close(')'), ")", false);
            }
            if plan.after.contains(&token.span.end) {
                writer.newline();
            }
        }
        writer.newline();
        writer.output
    }
}

fn class(kind: &Kind<'_>) -> Class {
    match kind {
        Kind::DotDot
        | Kind::Ident(_)
        | Kind::Label(_)
        | Kind::Int(_)
        | Kind::Byte(_)
        | Kind::Float(_)
        | Kind::Suffixed(..)
        | Kind::Bytes(_)
        | Kind::Text(_)
        | Kind::True
        | Kind::False => Class::Word,
        Kind::LParen => Class::Open('('),
        Kind::LBracket => Class::Open('['),
        Kind::LBrace => Class::Open('{'),
        Kind::RParen => Class::Close(')'),
        Kind::RBracket => Class::Close(']'),
        Kind::RBrace => Class::Close('}'),
        Kind::Comma => Class::Comma,
        Kind::Colon => Class::Colon,
        Kind::Dot => Class::Dot,
        Kind::Question => Class::Question,
        Kind::Semi => Class::Semi,
        Kind::Newline => Class::Newline,
        Kind::Eof => Class::Eof,
        Kind::MustUse => Class::Attribute,
        Kind::Derive => Class::Derive,
        Kind::Arrow
        | Kind::DotDotEq
        | Kind::FatArrow
        | Kind::Assign
        | Kind::CompoundAssign(_)
        | Kind::Plus
        | Kind::Minus
        | Kind::Star
        | Kind::Slash
        | Kind::Percent
        | Kind::Eq
        | Kind::Ne
        | Kind::Lt
        | Kind::Le
        | Kind::Gt
        | Kind::Ge
        | Kind::Amp
        | Kind::Pipe
        | Kind::PipeForward
        | Kind::Caret
        | Kind::Tilde
        | Kind::Shl
        | Kind::Shr => Class::Operator,
        Kind::Ref | Kind::Mut => Class::Access,
        Kind::Fn => Class::Fn,
        Kind::Impl
        | Kind::Trait
        | Kind::Pub
        | Kind::Struct
        | Kind::Enum
        | Kind::Type
        | Kind::Import
        | Kind::Let
        | Kind::Var
        | Kind::Deref
        | Kind::Not
        | Kind::And
        | Kind::Or
        | Kind::Move
        | Kind::While
        | Kind::For
        | Kind::Loop
        | Kind::Break
        | Kind::Continue
        | Kind::Return
        | Kind::If
        | Kind::Else
        | Kind::Match
        | Kind::Catch
        | Kind::Where => Class::Keyword,
    }
}

#[derive(Default)]
struct Writer {
    output: String,
    depth: usize,
    access_origin_depth: Option<usize>,
    previous: Option<(Class, bool)>,
}

impl Writer {
    fn newline(&mut self) {
        if !self.output.is_empty() && !self.output.ends_with('\n') {
            self.output.push('\n');
        }
        self.previous = None;
    }

    fn blank_line(&mut self) {
        self.newline();
        if !self.output.is_empty() && !self.output.ends_with("\n\n") {
            self.output.push('\n');
        }
    }

    fn indent(&mut self) {
        if self.output.is_empty() || self.output.ends_with('\n') {
            for _ in 0..self.depth {
                self.output.push_str("    ");
            }
        }
    }

    fn comment(&mut self, comment: &str) {
        if !self.output.is_empty() && !self.output.ends_with('\n') {
            self.output.push(' ');
        } else {
            self.indent();
        }
        self.output.push_str(comment.trim_end_matches([' ', '\t']));
        self.newline();
    }

    fn token(&mut self, class: Class, text: &str, prefix: bool) {
        if class == Class::Newline {
            self.newline();
            return;
        }
        if class == Class::Eof {
            return;
        }
        if matches!(class, Class::Close(_)) {
            self.depth = self.depth.checked_sub(1).expect("parsed delimiter balance");
        }
        let closes_access_origin =
            class == Class::Close(']') && self.access_origin_depth == Some(self.depth + 1);
        if closes_access_origin {
            self.access_origin_depth = None;
        }
        self.indent();
        if let Some((previous, previous_prefix)) = self.previous {
            if class == Class::Open('[') && previous == Class::Access {
                self.access_origin_depth = Some(self.depth + 1);
            }
            let space = match class {
                Class::Close(_) | Class::Comma | Class::Colon | Class::Question | Class::Semi => {
                    false
                }
                Class::Dot if !prefix => false,
                Class::Open('[') if matches!(previous, Class::Access | Class::Fn) => false,
                Class::Open('(') if previous == Class::Access => true,
                Class::Open('(' | '[') => {
                    matches!(
                        previous,
                        Class::Keyword | Class::Fn | Class::Comma | Class::Colon
                    ) || (previous == Class::Operator && !previous_prefix)
                }
                _ if matches!(previous, Class::Open(_)) => false,
                _ if previous == Class::Dot => false,
                Class::Operator => true,
                _ if previous == Class::Operator && previous_prefix => false,
                _ => true,
            };
            if space {
                self.output.push(' ');
            }
        }
        self.output.push_str(text);
        self.previous = Some((
            if closes_access_origin {
                Class::Access
            } else {
                class
            },
            prefix,
        ));
        if let Class::Open(_) = class {
            self.depth += 1;
        }
    }
}
