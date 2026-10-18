use std::process::Output;

/// Native fixtures may discard ordinary values. Accept only the current W001
/// diagnostic shape here, at the compiler-build boundary, never at runtime.
pub fn expect_build(mut output: Output) {
    output.stderr = without_unused_warnings(&output.stderr);
    super::expect(&output, 0, b"", b"");
}

fn without_unused_warnings(stderr: &[u8]) -> Vec<u8> {
    let Ok(text) = std::str::from_utf8(stderr) else {
        return stderr.to_vec();
    };
    let lines = text.split_inclusive('\n').collect::<Vec<_>>();
    let mut remaining = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        if unused_warning(&lines[index..]) {
            index += 4;
        } else {
            remaining.extend_from_slice(lines[index].as_bytes());
            index += 1;
        }
    }
    remaining
}

fn unused_warning(lines: &[&str]) -> bool {
    let [header, blank, source, underline, ..] = lines else {
        return false;
    };
    let Some(location) = header
        .strip_suffix(": W001: unused value; bind or use it, or write `let _ =` to discard it\n")
    else {
        return false;
    };
    let mut parts = location.rsplitn(3, ':');
    let (Some(column), Some(line), Some(path)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    if path.is_empty()
        || ![line, column].iter().all(|part| {
            !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()) && *part != "0"
        })
    {
        return false;
    }
    let gutter = format!("  {} |", " ".repeat(line.len()));
    *blank == format!("{gutter}\n")
        && source.starts_with(&format!("  {line} | "))
        && source.ends_with('\n')
        && underline
            .strip_prefix(&format!("{gutter} "))
            .and_then(|marks| marks.strip_suffix('\n'))
            .is_some_and(|marks| {
                let carets = marks.trim_start_matches(' ');
                !carets.is_empty() && carets.bytes().all(|byte| byte == b'^')
            })
}
