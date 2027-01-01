use serde::Serialize;
use std::fmt::Write;
use std::path::PathBuf;
use std::sync::OnceLock;
use unicode_width::UnicodeWidthChar;

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct FileId(pub u32);

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Span {
    pub file: FileId,
    pub start: u32,
    pub end: u32,
}

impl Span {
    pub fn join(self, last: Self) -> Self {
        debug_assert_eq!(self.file, last.file);
        Self {
            end: last.end,
            ..self
        }
    }
}

#[derive(Debug)]
pub struct Source {
    pub path: PathBuf,
    pub package: Option<String>,
    pub text: String,
    pub(crate) bundled: bool,
    lines: OnceLock<Vec<usize>>,
}

impl Source {
    fn lines(&self) -> &[usize] {
        self.lines.get_or_init(|| {
            let bytes = self.text.as_bytes();
            std::iter::once(0)
                .chain(bytes.iter().enumerate().filter_map(|(i, &byte)| {
                    (byte == b'\n' || (byte == b'\r' && bytes.get(i + 1) != Some(&b'\n')))
                        .then_some(i + 1)
                }))
                .collect()
        })
    }

    fn line_end(&self, line: usize) -> usize {
        let Some(&next) = self.lines().get(line) else {
            return self.text.len();
        };
        if self.text.as_bytes()[..next].ends_with(b"\r\n") {
            next - 2
        } else {
            next - 1
        }
    }

    pub(crate) fn utf16_position(&self, offset: u32) -> (usize, usize) {
        let offset = self
            .text
            .floor_char_boundary((offset as usize).min(self.text.len()));
        let lines = self.lines();
        let line = lines.partition_point(|&start| start <= offset) - 1;
        let end = offset.min(self.line_end(line + 1));
        (line, self.text[lines[line]..end].encode_utf16().count())
    }

    pub(crate) fn utf16_offset(&self, line: usize, mut column: usize) -> Option<u32> {
        let start = *self.lines().get(line)?;
        let end = self.line_end(line + 1);
        for (offset, ch) in self.text[start..end].char_indices() {
            if column == 0 {
                return Some((start + offset) as u32);
            }
            column = column.checked_sub(ch.len_utf16())?;
        }
        // LSP clamps positions past the end of the line.
        Some(end as u32)
    }

    pub fn position(&self, offset: u32) -> (usize, usize) {
        let offset = offset as usize;
        let lines = self.lines();
        let line = lines.partition_point(|&start| start <= offset) - 1;
        (line + 1, self.text[lines[line]..offset].chars().count() + 1)
    }

    pub fn byte_offset(&self, line: usize, col: usize) -> Option<usize> {
        let line = line.checked_sub(1)?;
        let col = col.checked_sub(1)?;
        let start = *self.lines().get(line)?;
        let end = self.line_end(line + 1);
        self.text[start..end]
            .char_indices()
            .map(|(i, _)| start + i)
            .chain([end])
            .nth(col)
    }
}

#[derive(Debug, Default)]
pub struct SourceMap(Vec<Source>);

impl SourceMap {
    /// Insert text under its canonical absolute path, as selected by the package loader.
    pub fn add(&mut self, path: PathBuf, package: Option<String>, text: String) -> Result<FileId> {
        if !path.is_absolute() || path.to_str().is_none() {
            return Err(Diagnostic::invalid(
                "V0002",
                "source path must be absolute and UTF-8",
            ));
        }
        self.insert(path, package, text, false)
    }

    /// Insert compiler-bundled source under its private virtual path.
    pub(crate) fn add_bundled(&mut self, path: PathBuf, text: &str) -> Result<FileId> {
        debug_assert!(!path.is_absolute() && path.to_str().is_some());
        self.insert(path, Some("std".into()), text.into(), true)
    }

    fn insert(
        &mut self,
        path: PathBuf,
        package: Option<String>,
        text: String,
        bundled: bool,
    ) -> Result<FileId> {
        let id = u32::try_from(self.0.len())
            .ok()
            .filter(|_| u32::try_from(text.len()).is_ok())
            .ok_or_else(|| {
                Diagnostic::new(
                    "V0001",
                    DiagClass::ImplementationLimit,
                    "source map exceeds the 32-bit file or byte limit",
                )
            })?;
        self.0.push(Source {
            path,
            package,
            text,
            bundled,
            lines: OnceLock::new(),
        });
        Ok(FileId(id))
    }

    pub(crate) fn find(&self, path: &std::path::Path) -> Option<FileId> {
        self.0
            .iter()
            .position(|source| source.path == path)
            .map(|i| FileId(i as u32))
    }

    pub(crate) fn try_get(&self, id: FileId) -> Option<&Source> {
        self.0.get(id.0 as usize)
    }

    pub fn get(&self, id: FileId) -> &Source {
        &self.0[id.0 as usize]
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DiagClass {
    Warning,
    InvalidSource,
    Unsupported,
    ImplementationLimit,
    ToolchainTargetFailure,
}

#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub code: String,
    pub class: DiagClass,
    pub message: String,
    pub primary: Option<Span>,
    pub related: Vec<(Span, String)>,
    pub hint: Option<String>,
}

pub type Result<T> = std::result::Result<T, Diagnostic>;

impl Diagnostic {
    pub fn new(code: &str, class: DiagClass, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            class,
            message: message.into(),
            primary: None,
            related: Vec::new(),
            hint: None,
        }
    }

    pub fn invalid(code: &str, message: impl Into<String>) -> Self {
        Self::new(code, DiagClass::InvalidSource, message)
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn at(mut self, span: Span) -> Self {
        self.primary = Some(span);
        self
    }

    pub fn render_json_line(&self, sources: &SourceMap) -> String {
        use serde_json::{Value, json};
        let location = |span: Span| {
            let source = sources.get(span.file);
            let (line, col) = source.position(span.start);
            let mut value = json!({
                "file": source.path, "line": line, "col": col,
                "byte_start": span.start, "byte_end": span.end
            });
            if let Some(package) = &source.package {
                value["package"] = json!(package);
            }
            value
        };
        let related: Vec<Value> = self
            .related
            .iter()
            .map(|(span, label)| {
                let mut value = location(*span);
                value["label"] = json!(label);
                value
            })
            .collect();
        let mut value = json!({
            "schema_version": 1, "class": self.class, "code": self.code,
            "message": self.message, "related": related
        });
        if let Some(span) = self.primary {
            value["primary"] = location(span);
        }
        if let Some(hint) = &self.hint {
            value["hint"] = json!(hint);
        }
        value.to_string()
    }

    pub fn render_human(&self, sources: &SourceMap) -> String {
        let mut output = format!(
            "{}[{}]: {}",
            serde_json::to_value(self.class).unwrap().as_str().unwrap(),
            self.code,
            self.message
        );
        if let Some(span) = self.primary {
            excerpt(&mut output, sources, span, "");
        }
        for (span, label) in &self.related {
            excerpt(&mut output, sources, *span, label);
        }
        if let Some(hint) = &self.hint {
            write!(output, "\n  hint: {hint}").unwrap();
        }
        output
    }
}

fn display_width(text: &str, initial: usize) -> usize {
    text.chars()
        .fold(initial, |col, ch| col + cell_width(ch, col))
}

fn cell_width(ch: char, col: usize) -> usize {
    match ch {
        '\t' => 4 - col % 4,
        ch if ch.is_control() => 1,
        ch => ch.width().unwrap_or(0),
    }
}

fn excerpt(output: &mut String, sources: &SourceMap, span: Span, label: &str) {
    let source = sources.get(span.file);
    let text = &source.text;
    let (line, col) = source.position(span.start);
    let line_start = source.lines()[line - 1];
    let line_end = source.line_end(line);
    let start = (span.start as usize).min(line_end);
    let left = text[line_start..start]
        .char_indices()
        .rev()
        .nth(39)
        .map_or(line_start, |(i, _)| line_start + i);
    let right = text[start..line_end]
        .char_indices()
        .nth(80)
        .map_or(line_end, |(i, _)| start + i);
    let prefix = if left > line_start { "..." } else { "" };
    let suffix = if right < line_end { "..." } else { "" };
    let mut cells = display_width(&text[line_start..left], 0);
    let first = cells;
    let mut display = String::new();
    for ch in text[left..right].chars() {
        let width = cell_width(ch, cells);
        match ch {
            '\t' => display.extend(std::iter::repeat_n(' ', width)),
            ch if ch.is_control() => display.push('�'),
            ch => display.push(ch),
        }
        cells += width;
    }
    let caret = display_width(&text[left..start], first);
    let end = (span.end as usize).clamp(start, right);
    let count = display_width(&text[start..end], caret) - caret;
    let gutter = " ".repeat(line.to_string().len());
    let indent = " ".repeat(prefix.len() + caret - first);
    let underline = "^".repeat(count.max(1));
    write!(output, "\n  --> {}:{line}:{col}\n  {gutter} |\n  {line} | {prefix}{display}{suffix}\n  {gutter} | {indent}{underline}", source.path.display()).unwrap();
    if !label.is_empty() {
        write!(output, " {label}").unwrap();
    }
}
