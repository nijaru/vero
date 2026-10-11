use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Span {
    pub source: usize,
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn join(self, end: Self) -> Self {
        Self {
            end: end.end,
            ..self
        }
    }
}

#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub span: Span,
    pub code: &'static str,
    pub message: String,
}

impl Diagnostic {
    pub fn new(span: Span, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            span,
            code,
            message: message.into(),
        }
    }
}

pub type Result<T> = std::result::Result<T, Diagnostic>;

pub struct Source {
    pub path: PathBuf,
    pub text: String,
}

pub fn render(sources: &[Source], diagnostic: &Diagnostic) -> String {
    format!(
        "{}: {}: {}",
        location(sources, diagnostic.span),
        diagnostic.code,
        diagnostic.message
    )
}

pub(crate) fn location(sources: &[Source], span: Span) -> String {
    // Parsed/checked spans always refer to one ingested source.
    let source = &sources[span.source];
    let before = &source.text[..span.start];
    let line = before.bytes().filter(|&byte| byte == b'\n').count() + 1;
    let column = before.rsplit('\n').next().map_or(1, |part| part.len() + 1);
    format!("{}:{line}:{column}", source.path.display())
}
