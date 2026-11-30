use crate::support::{Directory, expect};
use std::process::Command;
use vero::check_source;

const CAPTURED: &str = r#"fn[ref key](bytes: ref Slice[u8]) -> bool {
        bytes.len() != 0 and bytes[0] == key
    }"#;

fn run_case(source: &str, status: i32, stdout: &[u8]) {
    let directory = Directory::new();
    let binary = directory.build(source, "capture");
    expect(&Command::new(binary).output().unwrap(), status, stdout, b"");
}

#[test]
fn snapshot_search_matches_a_named_callable_and_lends_from_the_image_only() {
    let directory = Directory::new();
    let source = include_str!("../../examples/fixed-page/main.vro");
    directory.write(
        "header.vro",
        include_str!("../../examples/fixed-page/header.vro"),
    );
    let named = r#"
pub struct MatchByte { key: u8 }

impl MatchByte {
    pub fn call(self: ref Self, bytes: ref Slice[u8]) -> bool {
        bytes.len() != 0 and bytes[0] == self.key
    }
}
"#;
    assert_eq!(source.matches(CAPTURED).count(), 1);
    let nominal = source
        .replace(CAPTURED, "MatchByte {key}")
        .replace("fn find_first(", &format!("{named}\nfn find_first("));
    let snapshot = source.replace("fn[ref key]", "fn[key]");
    for (source, variant) in [
        (source, "shared"),
        (&snapshot, "snapshot"),
        (&nominal, "nominal"),
    ] {
        let file = directory.write("page.vro", source);
        let binary = directory.build_file(&file, variant);
        expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
        let write = "    image[9] = b'C'\n";
        let last_read = "    assert(match_found.offset == 6 and match_found.payload[0] == b'B')";
        let early = source
            .replace(write, "")
            .replace(last_read, &format!("{write}{last_read}"));
        assert_ne!(early, source);
        let file = directory.write("early.vro", &early);
        let result = Command::new(env!("CARGO_BIN_EXE_vero"))
            .arg("check")
            .arg(file)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        assert!(result.stdout.is_empty());
        let message = String::from_utf8_lossy(&result.stderr);
        assert!(
            message.contains("B002: live loan") && message.contains(write.trim()),
            "{message}"
        );
    }
}

#[test]
fn initializers_snapshot_in_written_order_under_the_enclosing_names() {
    run_case(
        r#"
fn stamp(log: mut int, digit: int) -> int {
    deref log = deref log * 10 + digit
    digit
}
fn main() -> Result[void, IoError] {
    var log = 0
    let chosen = 7
    var data = [10, 20]
    let compute = fn[chosen = stamp(mut log, 1), second = { let _ = stamp(mut log, 2); chosen }, data](index: int) -> int {
        chosen * 100 + second * 10 + data[index]
    }
    data[0] = 99
    let copy = compute
    print_int(log)?
    print_int(compute(0))?
    print_int(compute(1))?
    print_int(copy(0))
}
"#,
        0,
        b"12\n180\n190\n180\n",
    );
}

#[test]
fn nested_captures_resolve_parameter_shadowing() {
    run_case(
        r#"
fn shadow(value: i64) -> i64 {
    let twice = fn[value](value: i64) -> i64 {
        let nested = fn[value]() -> i64 { value * 2 }
        nested()
    }
    twice(21)
}
fn main() { assert(shadow(1) == 42) }
"#,
        0,
        b"",
    );
}

#[test]
fn interruption_skips_remaining_initializers_or_the_invocation() {
    run_case(
        r#"
fn stamp(value: i64) -> i64 { let _ = print_i64(value); value }
fn prepare() -> i64 {
    let _ = fn[first = stamp(1), stop = { let _ = stamp(2); return 7 }, late = stamp(3)]() -> void {}
}
fn main() -> i64 { prepare() }
"#,
        7,
        b"1\n2\n",
    );
    run_case(
        r#"
fn stamp(value: i64) -> i64 { let _ = print_i64(value); value }
fn main() -> i64 {
    let next = fn[number = stamp(4)](index: i64) -> i64 { stamp(number + index) }
    next({ let _ = stamp(5); return 7 })
}
"#,
        7,
        b"4\n5\n",
    );
}

#[test]
fn a_result_can_come_from_a_written_input_but_not_from_the_hidden_receiver() {
    run_case(
        r#"
fn main() {
    var data = [b'A', b'B']
    let tail = {
        let offset = 1
        let cut = fn[offset](bytes: ref Slice[u8]) -> ref Slice[u8] {
            bytes.slice(offset, bytes.len())
        }
        cut(data.view())
    }
    assert(tail.len() == 1 and tail[0] == b'B')
    data[1] = b'C'
    assert(data[1] == b'C')
}
"#,
        0,
        b"",
    );
    let invalid = "fn f() { let x = 1; let _ = fn[x](other: ref int) -> ref int { ref x } }";
    let error = check_source(invalid)
        .err()
        .expect("result cannot borrow the environment");
    assert_eq!(error.code, "B003", "{error:?}");
    assert_eq!(&invalid[error.span.start..error.span.end], "ref x");
}

#[test]
fn explicit_capture_list_does_not_grant_other_access_or_erase_the_environment() {
    for (source, code, message) in [
        (
            "fn f() { let x = 1; let _ = fn[x, x]() -> int { x } }",
            "N001",
            "duplicate",
        ),
        (
            "fn f() { let x = 1; let y = 2; let _ = fn[x]() -> int { y } }",
            "T001",
            "does not include outer local y",
        ),
        (
            "fn f() { let x = 1; let _ = fn[x]() -> int { x = 2; x } }",
            "B004",
            "modification requires",
        ),
        (
            "fn f() { let x = 1; let _: fnptr() -> int = fn[x]() -> int { x } }",
            "T001",
            "expected fnptr() -> int, found <closure",
        ),
        (
            "fn f() { let x = Bytes.new(); let _ = fn[x]() -> int { x.len() } }",
            "T010",
            "capture needs a closed Copy value or one shared descriptor",
        ),
        (
            "fn f[origin a](input: ref[a] int) { let x = 1; let _ = fn[x]() -> int { x } }",
            "T010",
            "cannot fix enclosing type or origin binders",
        ),
    ] {
        let error = check_source(source).err().expect(source);
        assert_eq!(error.code, code, "{source}\n{error:?}");
        assert!(error.message.contains(message), "{source}\n{error:?}");
    }
}
