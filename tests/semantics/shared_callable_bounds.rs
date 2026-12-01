use crate::support::{Directory, expect};
use std::process::Command;
use vero::check_source;

const INVOKE: &str = r#"
fn invoke[F: fn(ref Slice[u8]) -> bool](select: ref F, bytes: ref Slice[u8]) -> bool {
    select(bytes)
}
pub fn retain[origin data, F](select: ref F, bytes: ref[data] Slice[u8]) -> Option[ref[data] Slice[u8]]
where F: for[origin argument] fn(ref[argument] Slice[u8]) -> bool {
    if invoke(select, bytes) { Some(bytes) } else { None }
}
"#;

#[test]
fn imported_callable_bound_uses_a_closure_a_named_callable_or_a_pointer() {
    let directory = Directory::new();
    let module = directory.write("selection.vro", INVOKE);
    let inspected = Command::new(env!("CARGO_BIN_EXE_vero"))
        .arg("inspect")
        .arg(&module)
        .output()
        .unwrap();
    assert!(inspected.status.success(), "{inspected:?}");
    assert!(inspected.stderr.is_empty(), "{inspected:?}");
    let text = String::from_utf8(inspected.stdout).unwrap();
    assert!(
        text.contains("F: for[origin ") && text.contains("] fn(ref["),
        "{text}"
    );
    let formatted = vero::format_source(INVOKE).unwrap();
    assert!(
        formatted.contains("F: fn(ref Slice[u8]) -> bool"),
        "{formatted}"
    );
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    let source = r#"
import "selection.vro" as selection
pub struct MatchByte { key: u8 }
impl MatchByte {
    pub fn call(self: ref Self, input: ref Slice[u8]) -> bool {
        input.len() != 0 and input[0] == self.key
    }
}
fn starts_a(input: ref Slice[u8]) -> bool {
    input.len() != 0 and input[0] == b'A'
}
fn found(result: Option[ref Slice[u8]]) -> bool {
    match result { Some(_) => true, .None => false }
}
fn main() -> Result[void, IoError] {
    var needle = b'B'
    var yes = [b'B']
    let no = [b'A']
    let accepts = fn[ref needle](bytes: ref Slice[u8]) -> bool {
        bytes.len() != 0 and bytes[0] == needle
    }
    assert(not found(selection.retain(ref accepts, no.view())))
    let retained = selection.retain(ref accepts, yes.view()).unwrap()
    needle = b'C'
    print_i64(i64.from(needle))?
    print_i64(i64.from(retained[0]))?

    yes[0] = b'D'
    let object = MatchByte {key: b'D'}
    assert(found(selection.retain(ref object, yes.view())))
    let code: fnptr(ref Slice[u8]) -> bool = starts_a
    assert(found(selection.retain(ref code, no.view())))
    assert(not found(selection.retain(ref code, yes.view())))
    Ok(())
}
"#;
    let file = directory.write("main.vro", source);
    let binary = directory.build_file(&file, "aliases");
    expect(&Command::new(binary).output().unwrap(), 0, b"67\n66\n", b"");

    for (write, before) in [
        ("    needle = b'C'\n", "    let retained ="),
        (
            "    yes[0] = b'D'\n",
            "    print_i64(i64.from(retained[0]))?",
        ),
    ] {
        let early = source
            .replace(write, "")
            .replace(before, &format!("{write}{before}"));
        assert_ne!(early, source);
        let file = directory.write("early.vro", &early);
        let output = Command::new(env!("CARGO_BIN_EXE_vero"))
            .arg("check")
            .arg(file)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(output.stdout.is_empty());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            error.contains("B002: live loan") && error.contains(write.trim()),
            "{error}"
        );
    }
}

#[test]
fn generic_search_accepts_a_shared_borrow_of_opaque_rows() {
    let directory = Directory::new();
    let source = include_str!("../../examples/basics/find_row.vro");
    let algorithm = include_str!("../../examples/basics/find_algorithm.vro");
    directory.write("find_algorithm.vro", algorithm);
    let binary = directory.build(source, "find-row");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"B7\nA2\nB7\nABCBQ",
        b"",
    );

    for early in [
        source
            .replace("    request.push(b'Q').unwrap()\n", "")
            .replace(
                "    let picked =",
                "    request.push(b'Q').unwrap()\n    let picked =",
            ),
        source.replace(
            "    describe(picked)?",
            "    list.push(Row {label: b\"C\", value: 8})\n    describe(picked)?",
        ),
    ] {
        let path = directory.write("early.vro", early);
        let failure = vero::compile(&path).err().expect("retained loan");
        assert!(failure.contains("B002: live loan"), "{failure}");
    }

    let path = directory.write(
        "fixed.vro",
        r#"
import "find_algorithm.vro" as query
struct Row[origin data] { label: ByteView[origin data] }
fn always(row: ref[static] Row[origin static]) -> bool { true }
fn check(rows: ref Slice[Row[origin static]]) {
    let fixed: fnptr(ref[static] Row[origin static]) -> bool = always
    let _ = query.find[Row[origin static]](rows, ref fixed)
}
"#,
    );
    let failure = vero::compile(&path).err().expect("fresh call domain");
    assert!(
        failure.contains("T001:") && failure.contains("shared callable requirement"),
        "{failure}"
    );
}

#[test]
fn a_shared_predicate_does_not_open_an_exclusive_descriptor_in_its_input() {
    let source = r#"
struct Port[origin backing] { output: mut[backing] Bytes }

fn see[T, F: fn(ref T) -> bool](value: ref T, f: ref F) -> bool { f(value) }

fn main() -> Result[void, IoError] {
    var bytes = Bytes.new()
    bytes.push(b'A').unwrap()
    let port = Port {output: mut bytes}
    let predicate = fn[expected = 1](port: ref Port) -> bool { port.output.len() == expected }
    assert(see(ref port, ref predicate))
    port.output.push(b'B').unwrap()
    let _ = port
    print_view(bytes.view())
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "shared-exclusive-field");
    expect(&Command::new(binary).output().unwrap(), 0, b"AB", b"");
    let publish = source.replace(
        "port.output.len() == expected",
        "port.output.push(b'X').unwrap(); true",
    );
    let error = check_source(&publish)
        .err()
        .expect("a shared receiver cannot write");
    assert_eq!(error.code, "B004", "{error:?}");
    assert!(
        error.message.contains("exclusive mut reference access"),
        "{error:?}"
    );
}

#[test]
fn an_explicit_callable_pointer_type_is_closed_before_proving_its_bound() {
    let code = format!(
        "{INVOKE}\n{}",
        r#"
fn accepts(input: ref Slice[u8]) -> bool { input.len() == 1 }
fn main() {
    let bytes = [b'A']
    let callback: fnptr(ref Slice[u8]) -> bool = accepts
    assert(invoke[fnptr(ref Slice[u8]) -> bool](ref callback, bytes.view()))
}
"#
    );
    let directory = Directory::new();
    let binary = directory.build(&code, "explicit");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn an_exiting_argument_does_not_invoke_the_selected_callable() {
    let source = r#"
fn stamp(x: i64) -> i64 { let _ = print_i64(x); x }
fn skip[F: fn(i64) -> i64](action: ref F) -> i64 {
    action({ let _ = stamp(2); return 7 })
}
fn main() -> i64 {
    let action = fn[mark = stamp(1)](value: i64) -> i64 { stamp(mark + value) }
    skip(ref action)
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "skipped");
    expect(&Command::new(binary).output().unwrap(), 7, b"1\n2\n", b"");
}

#[test]
fn shared_call_requires_a_published_compatible_receiver_and_signature() {
    let require = "fn invoke[F: fn(i64) -> i64](f: ref F) -> i64 { f(42) }";
    for source in [
        "struct Hidden {}; impl Hidden { fn call(self: ref Self, n: i64) -> i64 { n } }; fn f() -> i64 { let c = Hidden {}; invoke(ref c) }",
        "pub struct Mutating {}; impl Mutating { pub fn call(self: mut Self, n: i64) -> i64 { n } }; fn f() -> i64 { let c = Mutating {}; invoke(ref c) }",
        "fn invert(n: bool) -> bool { not n }; fn f() -> i64 { let p: fnptr(bool) -> bool = invert; invoke(ref p) }",
    ] {
        let source = format!("{require}\n{source}");
        let error = check_source(&source)
            .err()
            .expect("callable bound cannot be satisfied");
        assert_eq!(error.code, "T001", "{source}\n{error:?}");
        assert!(
            error.message.contains("shared callable"),
            "{source}\n{error:?}"
        );
    }
}

#[test]
fn a_public_callable_bound_cannot_hide_its_input_type() {
    let source =
        "struct Secret {}; pub fn run[F: fn(ref Secret) -> bool](f: ref F) -> bool { false }";
    let error = check_source(source)
        .err()
        .expect("private domain is not public");
    assert_eq!(error.code, "N003", "{error:?}");
    assert!(
        error
            .message
            .contains("public contract names private type Secret"),
        "{error:?}"
    );
}

#[test]
fn fixed_origin_is_not_reopened_as_a_fresh_callable_input() {
    let source = format!(
        "{INVOKE}\n{}",
        r#"
fn bad[origin data](input: ref[data] Slice[u8]) -> bool {
    let key = b'B'
    let check = fn[key](bytes: ref[data] Slice[u8]) -> bool { bytes.len() != 0 and bytes[0] == key }
    invoke(ref check, input)
}
"#
    );
    let error = check_source(&source)
        .err()
        .expect("fixed origin cannot satisfy a fresh bound");
    assert_eq!(error.code, "T001", "{error:?}");
    assert!(error.message.contains("shared callable"), "{error:?}");
}
