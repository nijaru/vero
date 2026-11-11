use std::{fs, path::Path};

// Expected locations come from a uniquely named operation in the test input,
// not the checked program or lowering's diagnostic-site selection.
pub fn message(path: &Path, operation: &str, message: &str) -> String {
    let text = fs::read_to_string(path).unwrap();
    source_message(
        &path.canonicalize().unwrap().display().to_string(),
        &text,
        operation,
        message,
    )
}

pub fn source_message(name: &str, text: &str, operation: &str, message: &str) -> String {
    let offset = text.find(operation).expect("expected operation in source");
    assert!(
        text[offset + operation.len()..].find(operation).is_none(),
        "ambiguous expected operation: {operation}"
    );
    let before = &text[..offset];
    let line = before.bytes().filter(|&byte| byte == b'\n').count() + 1;
    let column = before.rsplit('\n').next().unwrap().len() + 1;
    format!("vero trap: {message}\n  at {name}:{line}:{column}\n")
}
