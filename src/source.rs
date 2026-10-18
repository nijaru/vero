use std::{fmt::Write, path::PathBuf};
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
    pub text: String,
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

/// Share sparse source/column indexes across a diagnostic stream. Each lookup
/// scans at most 64 scalars, including on a single very long source line.
pub(crate) struct Renderer<'a> {
    sources: &'a [Source],
    indexes: Vec<Index>,
}

impl<'a> Renderer<'a> {
    pub(crate) fn new(sources: &'a [Source]) -> Self {
        Self {
            sources,
            indexes: sources
                .iter()
                .map(|source| Index::new(&source.text))
                .collect(),
        }
    }

    fn location(&self, span: Span) -> String {
        let source = &self.sources[span.source];
        let index = &self.indexes[span.source];
        let (line, _) = index.position(&source.text, span.start);
        // Source labels use byte columns; excerpt padding uses display cells.
        let column = span.start - index.lines[line];
        format!("{}:{}:{}", source.path.display(), line + 1, column + 1)
    }

    pub(crate) fn render(&self, diagnostic: &Diagnostic) -> String {
        let mut rendered = format!(
            "{}: {}: {}",
            self.location(diagnostic.span),
            diagnostic.code,
            diagnostic.message
        );
        self.excerpt(&mut rendered, diagnostic.span);
        for related in &diagnostic.related {
            write!(
                rendered,
                "\n  --> {}: {}",
                self.location(related.span),
                related.message
            )
            .expect("write to String");
        }
        rendered
    }

    fn excerpt(&self, rendered: &mut String, span: Span) {
        let text = &self.sources[span.source].text;
        let index = &self.indexes[span.source];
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

pub(crate) fn location(sources: &[Source], span: Span) -> String {
    // Parsed/checked spans always refer to one ingested source, at UTF-8 boundaries.
    let source = &sources[span.source];
    let before = &source.text[..span.start];
    let line = before.bytes().filter(|&byte| byte == b'\n').count() + 1;
    let col = before.rsplit('\n').next().expect("source line").len() + 1;
    format!("{}:{line}:{col}", source.path.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rendered(text: &str, start: usize, end: usize) -> String {
        render(
            &[Source {
                path: "test.vro".into(),
                text: text.into(),
            }],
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
