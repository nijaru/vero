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
pub struct Related {
    pub span: Span,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub span: Span,
    pub code: &'static str,
    pub message: String,
    pub related: Vec<Related>,
}

impl Diagnostic {
    pub fn new(span: Span, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            span,
            code,
            message: message.into(),
            related: Vec::new(),
        }
    }

    pub fn related(mut self, span: Span, message: impl Into<String>) -> Self {
        self.related.push(Related {
            span,
            message: message.into(),
        });
        self
    }
}

pub type Result<T> = std::result::Result<T, Diagnostic>;

pub struct Source {
    pub path: PathBuf,
    pub text: String,
}

pub fn render(sources: &[Source], diagnostic: &Diagnostic) -> String {
    let mut rendered = format!(
        "{}: {}: {}",
        location(sources, diagnostic.span),
        diagnostic.code,
        diagnostic.message
    );
    excerpt(&mut rendered, sources, diagnostic.span);
    for related in &diagnostic.related {
        rendered.push_str(&format!(
            "\n  --> {}: {}",
            location(sources, related.span),
            related.message
        ));
    }
    rendered
}

fn excerpt(rendered: &mut String, sources: &[Source], span: Span) {
    let source = &sources[span.source];
    let text = &source.text;
    let start = span.start.min(text.len());
    let end = span.end.min(text.len());
    let line_start = text[..start].rfind('\n').map_or(0, |index| index + 1);
    let line_end = text[start..]
        .find('\n')
        .map_or(text.len(), |index| start + index);
    let line = &text[line_start..line_end];
    let line_number = text[..line_start]
        .bytes()
        .filter(|&byte| byte == b'\n')
        .count()
        + 1;
    let gutter = line_number.to_string();
    let padding = " ".repeat(gutter.len());
    let caret_start = start.saturating_sub(line_start).min(line.len());
    let caret_end = end.max(start).saturating_sub(line_start).min(line.len());
    let prefix = &line[..caret_start];
    let marked = &line[caret_start..caret_end.max(caret_start)];
    let spaces = " ".repeat(prefix.chars().count());
    let carets = "^".repeat(marked.chars().count().max(1));
    rendered.push_str(&format!(
        "\n  {padding} |\n  {gutter} | {line}\n  {padding} | {spaces}{carets}"
    ));
}

pub(crate) fn location(sources: &[Source], span: Span) -> String {
    // Parsed/checked spans always refer to one ingested source.
    let source = &sources[span.source];
    let before = &source.text[..span.start];
    let line = before.bytes().filter(|&byte| byte == b'\n').count() + 1;
    let column = before.rsplit('\n').next().map_or(1, |part| part.len() + 1);
    format!("{}:{line}:{column}", source.path.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_includes_the_source_excerpt_and_related_location() {
        let text = "fn main()->I64{\n    let a=T{};let b=a;a;0\n}\n";
        let moved = text.find("T{}").unwrap();
        let used = text.rfind("a;0").unwrap();
        let sources = vec![Source {
            path: PathBuf::from("move.vro"),
            text: text.to_string(),
        }];
        let diagnostic = Diagnostic::new(
            Span {
                source: 0,
                start: used,
                end: used + 1,
            },
            "B001",
            "a was moved",
        )
        .related(
            Span {
                source: 0,
                start: moved,
                end: moved + 1,
            },
            "moved here",
        );
        let rendered = render(&sources, &diagnostic);
        assert!(
            rendered.contains("move.vro:2:23: B001: a was moved"),
            "{rendered}"
        );
        assert!(
            rendered.contains("  2 |     let a=T{};let b=a;a;0"),
            "{rendered}"
        );
        assert!(rendered.contains("^"), "{rendered}");
        assert!(
            rendered.contains("--> move.vro:2:11: moved here"),
            "{rendered}"
        );
    }
}
