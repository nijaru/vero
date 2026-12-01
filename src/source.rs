use std::{fmt::Write, path::PathBuf, sync::OnceLock};
use unicode_width::UnicodeWidthChar;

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
    text: String,
    generated: Vec<Span>,
    index: OnceLock<Index>,
}

impl Source {
    pub fn new(path: impl Into<PathBuf>, text: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            text: text.into(),
            generated: vec![],
            index: OnceLock::new(),
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Generated AST nodes need distinct checker sites, even when they all
    /// report to one written field. Reserve zero-width sites after EOF.
    pub(crate) fn generated_site(&mut self, written: Span) -> Span {
        debug_assert!(written.end <= self.text.len());
        self.generated.push(written);
        let offset = self.text.len() + self.generated.len();
        Span {
            source: written.source,
            start: offset,
            end: offset,
        }
    }

    fn written(&self, span: Span) -> Span {
        if span.start <= self.text.len() {
            span
        } else {
            self.generated[span.start - self.text.len() - 1]
        }
    }

    pub(crate) fn byte_offset(&self, line: usize, column: usize) -> Option<usize> {
        let line = line.checked_sub(1)?;
        let column = column.checked_sub(1)?;
        let lines = &self.index().lines;
        let start = *lines.get(line)?;
        let end = lines
            .get(line + 1)
            .map_or(self.text.len(), |&next| next - 1);
        let offset = start.checked_add(column)?;
        (offset <= end && self.text.is_char_boundary(offset)).then_some(offset)
    }

    pub(crate) fn byte_position(&self, offset: usize) -> (usize, usize) {
        let index = self.index();
        let line = index.lines.partition_point(|&start| start <= offset) - 1;
        (line + 1, offset - index.lines[line] + 1)
    }

    // Ingested text is immutable, so diagnostics and native trap labels share
    // one lazy index without rescanning source prefixes or unrelated modules.
    fn index(&self) -> &Index {
        self.index.get_or_init(|| Index::new(&self.text))
    }
}

// Display columns use four-column tab stops and Unicode scalar cell widths
// (not grapheme clusters). Replace terminal controls rather than emitting them.
fn width(character: char, column: usize) -> usize {
    if character == '\t' {
        4 - column % 4
    } else if character.is_control() {
        1
    } else {
        character.width().unwrap_or(0)
    }
}

fn column(text: &str, initial: usize) -> usize {
    text.chars().fold(initial, |col, ch| col + width(ch, col))
}

struct Checkpoint {
    offset: usize,
    line: usize,
    column: usize,
}

struct Index {
    lines: Vec<usize>,
    checkpoints: Vec<Checkpoint>,
}

impl Index {
    fn new(text: &str) -> Self {
        let mut index = Self {
            lines: vec![0],
            checkpoints: vec![Checkpoint {
                offset: 0,
                line: 0,
                column: 0,
            }],
        };
        let mut col = 0;
        let mut count = 0;
        for (offset, ch) in text.char_indices() {
            if count == 64 {
                index.checkpoints.push(Checkpoint {
                    offset,
                    line: index.lines.len() - 1,
                    column: col,
                });
                count = 0;
            }
            if ch == '\n' {
                index.lines.push(offset + 1);
                index.checkpoints.push(Checkpoint {
                    offset: offset + 1,
                    line: index.lines.len() - 1,
                    column: 0,
                });
                col = 0;
                count = 0;
            } else {
                col += width(ch, col);
                count += 1;
            }
        }
        index
    }

    fn position(&self, text: &str, offset: usize) -> (usize, usize) {
        let point = &self.checkpoints[self.checkpoints.partition_point(|p| p.offset <= offset) - 1];
        (
            point.line,
            column(&text[point.offset..offset], point.column),
        )
    }
}

struct Renderer<'a> {
    sources: &'a [Source],
}

impl<'a> Renderer<'a> {
    fn new(sources: &'a [Source]) -> Self {
        Self { sources }
    }

    fn render(&self, diagnostic: &Diagnostic) -> String {
        let mut rendered = format!(
            "{}: {}: {}",
            location(self.sources, diagnostic.span),
            diagnostic.code,
            diagnostic.message
        );
        self.excerpt(&mut rendered, diagnostic.span);
        for related in &diagnostic.related {
            write!(
                rendered,
                "\n  --> {}: {}",
                location(self.sources, related.span),
                related.message
            )
            .expect("write to String");
        }
        rendered
    }

    fn excerpt(&self, rendered: &mut String, span: Span) {
        let source = &self.sources[span.source];
        let span = source.written(span);
        let text = &source.text;
        let index = source.index();
        let (line, caret_column) = index.position(text, span.start);
        let line_start = index.lines[line];
        let line_end = index.lines.get(line + 1).map_or(text.len(), |end| end - 1);
        // Bound both output and work by scalars, even for zero-width marks.
        // Keep the start of a long span visible and clip its underline too.
        let window_start = text[line_start..span.start]
            .char_indices()
            .rev()
            .take(40)
            .last()
            .map_or(span.start, |(offset, _)| line_start + offset);
        let window_end = text[span.start..line_end]
            .char_indices()
            .nth(80)
            .map_or(line_end, |(offset, _)| span.start + offset);
        let clipped_start = window_start != line_start;
        let clipped_end = window_end != line_end;
        let (_, first_column) = index.position(text, window_start);
        let mut displayed = String::new();
        let mut col = first_column;
        for ch in text[window_start..window_end].chars() {
            let cells = width(ch, col);
            if ch == '\t' {
                displayed.extend(std::iter::repeat_n(' ', cells));
            } else if ch.is_control() {
                displayed.push('\u{fffd}');
            } else {
                displayed.push(ch);
            }
            col += cells;
        }
        let marked_end = span.end.max(span.start).min(window_end);
        let caret_width = column(&text[span.start..marked_end], caret_column) - caret_column;
        let gutter = (line + 1).to_string();
        let padding = " ".repeat(gutter.len());
        let left = if clipped_start { "..." } else { "" };
        let right = if clipped_end { "..." } else { "" };
        let spaces = " ".repeat(left.len() + caret_column - first_column);
        let carets = "^".repeat(caret_width.max(1));
        write!(
            rendered,
            "\n  {padding} |\n  {gutter} | {left}{displayed}{right}\n  {padding} | {spaces}{carets}"
        )
        .expect("write to String");
    }
}

pub fn render(sources: &[Source], diagnostic: &Diagnostic) -> String {
    Renderer::new(sources).render(diagnostic)
}

pub(crate) fn written_diagnostic(sources: &[Source], mut error: Diagnostic) -> Diagnostic {
    error.span = sources[error.span.source].written(error.span);
    for related in &mut error.related {
        related.span = sources[related.span.source].written(related.span);
    }
    error
}

pub(crate) fn location(sources: &[Source], span: Span) -> String {
    let source = &sources[span.source];
    let span = source.written(span);
    let (line, column) = source.byte_position(span.start);
    format!("{}:{line}:{column}", source.path.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rendered(text: &str, start: usize, end: usize) -> String {
        render(
            &[Source::new("test.vro", text)],
            &Diagnostic::new(
                Span {
                    source: 0,
                    start,
                    end,
                },
                "test",
                "message",
            ),
        )
    }

    #[test]
    fn generated_sites_have_distinct_identity_and_written_locations() {
        let mut source = Source::new("derive.vro", "# é\nfield: Value");
        let field = Span {
            source: 0,
            start: 5,
            end: 17,
        };
        let a = source.generated_site(field);
        let b = source.generated_site(field);
        assert_ne!(a, b);
        let sources = [source];
        let error = Diagnostic::new(a, "T001", "missing field implementation")
            .related(b, "same generated field");
        assert_eq!(location(&sources, a), "derive.vro:2:1");
        assert!(render(&sources, &error).contains("  2 | field: Value\n    | ^^^^^^^^^^^^"));
        let mapped = written_diagnostic(&sources, error);
        assert_eq!(mapped.span, field);
        assert_eq!(mapped.related[0].span, field);
    }

    #[test]
    fn tabs_wide_characters_and_combining_marks_share_display_columns() {
        let text = "\t界e\u{301}\tx";
        assert_eq!(
            rendered(text, text.find('x').unwrap(), text.len()),
            "test.vro:1:9: test: message\n    |\n  1 |     界e\u{301} x\n    |         ^"
        );
        assert_eq!(
            rendered(text, text.find('界').unwrap(), text.rfind('\t').unwrap()),
            "test.vro:1:2: test: message\n    |\n  1 |     界e\u{301} x\n    |     ^^^"
        );
    }

    #[test]
    fn clipped_unicode_excerpts_keep_original_tab_stops_and_columns() {
        let text = format!("first\n{}!", "界\t".repeat(80));
        let output = rendered(&text, text.find('!').unwrap(), text.len());
        assert!(
            output.starts_with("test.vro:2:321: test: message\n"),
            "{output}"
        );
        assert!(
            output.contains(&format!("  2 | ...{}!", "界  ".repeat(20))),
            "{output}"
        );
        assert!(
            output.ends_with(&format!("| {}^", " ".repeat(83))),
            "{output}"
        );
    }

    #[test]
    fn long_and_multiline_spans_have_bounded_underlines() {
        let text = format!("{}\nend", "a".repeat(4000));
        let output = rendered(&text, 0, text.len());
        assert!(output.len() < 300);
        assert!(output.contains(&format!("{}...", "a".repeat(80))));
        assert!(output.ends_with(&"^".repeat(80)));
        let eof = rendered(&text, text.len(), text.len());
        assert!(eof.contains("test.vro:2:4:"));
        assert!(eof.ends_with("   ^"));
        let empty = rendered("", 0, 0);
        assert!(empty.contains("test.vro:1:1:"));
        assert!(empty.ends_with("| ^"));
    }

    #[test]
    fn excerpts_do_not_emit_terminal_controls() {
        let output = rendered("\u{1b}[31mx", 0, 1);
        assert!(!output.contains('\u{1b}'));
        assert!(output.contains("�[31mx"));
        assert!(output.ends_with("| ^"));
    }

    #[test]
    fn render_includes_the_source_excerpt_and_related_location() {
        let text = "fn main()->i64{\n    let a=T{};let b=a;a;0\n}\n";
        let moved = text.find("T{}").unwrap();
        let used = text.rfind("a;0").unwrap();
        let sources = vec![Source::new("move.vro", text)];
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
