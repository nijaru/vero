use std::{fs, path::Path};
use unicode_width::UnicodeWidthChar;

// Expected locations come from a uniquely named operation in the test input,
// not the checked program or lowering's diagnostic-site selection.
pub fn message(path: &Path, operation: &str, message: &str) -> String {
    let text = fs::read_to_string(path).unwrap();
    let offset = text.find(operation).expect("expected operation in source");
    assert!(
        text[offset + operation.len()..].find(operation).is_none(),
        "ambiguous expected operation: {operation}"
    );
    let before = &text[..offset];
    let line = before.bytes().filter(|&byte| byte == b'\n').count() + 1;
    // Match the displayed-column contract, independently of compiler rendering.
    let column = before
        .rsplit('\n')
        .next()
        .unwrap()
        .chars()
        .fold(0, |col, ch| {
            col + if ch == '\t' {
                4 - col % 4
            } else if ch.is_control() {
                1
            } else {
                ch.width().unwrap_or(0)
            }
        })
        + 1;
    format!(
        "vero trap: {message}\n  at {}:{line}:{column}\n",
        path.canonicalize().unwrap().display()
    )
}
