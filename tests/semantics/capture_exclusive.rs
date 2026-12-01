use crate::support::{Directory, expect};
use std::process::Command;
use vero::check_source;

fn output(source: &str, stdout: &[u8]) {
    let directory = Directory::new();
    let binary = directory.build(source, "exclusive-capture");
    expect(&Command::new(binary).output().unwrap(), 0, stdout, b"");
}

fn rejects(source: &str, code: &str) {
    let error = check_source(source).err().expect("invalid capture access");
    assert_eq!(error.code, code, "{error:?}");
}

#[test]
fn reading_an_exclusive_capture_does_not_require_a_writable_environment() {
    let source = r#"
fn twice[F: fn() -> i64](sample: ref F) -> i64 { sample() + sample() }
fn bump(value: mut i64) { deref value += 1 }
fn main() -> Result[void, IoError] {
    var count: i64 = 7
    let sample = fn[mut count]() -> i64 {
        let snapshot = count
        var count: i64 = 1
        count += 2
        snapshot + count
    }
    print_i64(twice(ref sample))?
    var change = fn[mut count]() -> i64 { bump(mut count); count }
    print_i64(change())?
    print_i64(count)
}
"#;
    let formatted = vero::format_source(source).unwrap();
    assert!(formatted.contains("fn[mut count]()"), "{formatted}");
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    output(&formatted, b"20\n8\n8\n");
    rejects(
        &source.replace(
            "    print_i64(twice(ref sample))?",
            "    count += 1\n    print_i64(twice(ref sample))?",
        ),
        "B002",
    );
    rejects(&source.replace("var change", "let change"), "B004");
    let source = "fn probe() { var count = [1, 2]; let _ = fn[mut count]() -> bool { true } }";
    let error = check_source(source)
        .err()
        .expect("unqualified capture target");
    assert_eq!(error.code, "T010", "{error:?}");
    assert!(
        error
            .message
            .contains("an exclusive capture currently needs a scalar target"),
        "{error:?}"
    );
}

#[test]
fn acquisition_and_invocation_each_cancel_before_activation() {
    let source = r#"
fn mark(value: i64) -> i64 { print_i64(value).unwrap(); value }
fn main() -> Result[void, IoError] {
    var count: i64 = 4
    let interrupted = loop {
        let _ = fn[mut count, saved = { let _ = mark(count); break 7 }]() -> i64 { 99 }
    }
    print_i64(interrupted)?
    count += 1
    var advance = fn[mut count, saved = count](step: i64) -> i64 {
        let _ = mark(99)
        count += saved + step
        count
    }
    let interrupted = loop { let _ = advance({ let _ = mark(2); break 6 }) }
    print_i64(interrupted)?
    print_i64(advance(1))?
    count += 1
    print_i64(count)
}
"#;
    output(source, b"4\n7\n2\n6\n99\n11\n12\n");
    rejects(
        &source.replace("saved = count", "saved = { count += 1; count }"),
        "B002",
    );
    rejects(
        &source
            .replace("saved = count", "saved = ref count")
            .replace("saved + step", "deref saved + step"),
        "B002",
    );
}

#[test]
fn writable_value_captures_initialize_once_and_duplicate_state_not_aliases() {
    let source = r#"
fn starting(n: i64) -> i64 { print_i64(n).unwrap(); n }
fn main() -> Result[void, IoError] {
    var outer: i64 = 3
    let stride: i64 = 2
    var next = fn[var count = starting(outer), stride]() -> i64 {
        count += stride
        count
    }
    var sibling = next
    outer = 100
    print_i64(next())?
    print_i64(next())?
    print_i64(sibling())?
    var bump = fn[var outer]() -> i64 { outer += 1; outer }
    outer = 0
    print_i64(bump())?
    print_i64(outer)
}
"#;
    let canonical = vero::format_source(source).unwrap();
    assert!(
        canonical.contains("fn[var count = starting(outer), stride]()"),
        "{canonical}"
    );
    output(&canonical, b"3\n5\n7\n5\n101\n0\n");
    rejects(
        &source.replace("var sibling = next", "let sibling = next"),
        "B004",
    );
    rejects(
        &source.replace("count += stride", "count += stride\n        stride += 1"),
        "B004",
    );
}

#[test]
fn a_moved_environment_keeps_its_actual_captured_places() {
    let source = r#"
fn hold[F: Sized](callback: F) -> F {
    var slots = List[F].new()
    slots.push(callback)
    slots.pop().unwrap()
}
fn main() -> Result[void, IoError] {
    var n: i64 = 1
    var other: i64 = 20
    let step: i64 = 1
    let count = fn[mut n, mut other, step](delta: i64) -> i64 {
        n += delta * step
        other -= delta
        n
    }
    var callback = hold(count)
    print_i64(callback(2))?
    print_i64(callback(3))?
    print_i64(n)?
    print_i64(other)
}
"#;
    output(source, b"3\n6\n6\n15\n");
    rejects(
        &source.replace(
            "    print_i64(callback(3))?",
            "    other += 1\n    print_i64(callback(3))?",
        ),
        "B002",
    );
    rejects(
        &source.replace(
            "var callback = hold(count)",
            "let previous = hold(count)\n    var callback = hold(count)",
        ),
        "B001",
    );
    rejects(
        &source.replace("n += delta * step", "n += delta * step\n        step += 1"),
        "B004",
    );
}
