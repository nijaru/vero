use crate::support::{Directory, expect};
use std::process::Command;
use vero::check_source;

const NAMED: &str = include_str!("../fixtures/traits/projected_write/named.vro");
const DUPLEX: &str = include_str!("../fixtures/traits/projected_write/duplex.vro");
const LINE_RANGES: &str = include_str!("../../examples/basics/line_ranges.vro");

fn run(source: &str, name: &str, output: &[u8]) {
    let directory = Directory::new();
    let binary = directory.build(source, name);
    expect(&Command::new(binary).output().unwrap(), 0, output, b"");
}

fn check_error(source: &str, code: &str, site: &str, message: &str) {
    let error = check_source(source)
        .err()
        .expect("intended checker-only rejection");
    assert_eq!(error.code, code, "{error:?}");
    assert!(error.message.contains(message), "{error:?}");
    assert_eq!(
        error.span.start,
        source.rfind(site).expect(site),
        "{error:?}"
    );
}

#[test]
fn a_projected_named_error_retains_the_sink_backing_and_not_the_request() {
    run(NAMED, "named-write-error", b"XYZ\n1\nAAB");
    let early = NAMED.replace(
        "    print_view(tail)?\n    suffix.push(66).unwrap()",
        "    suffix.push(66).unwrap()\n    print_view(tail)?",
    );
    assert_ne!(early, NAMED);
    check_error(
        &early,
        "B002",
        "suffix.push(66)",
        "conflicting storage access",
    );
}

#[test]
fn early_projected_refusal_skips_the_second_write_without_changing_the_selected_backing() {
    run(DUPLEX, "second-write-refused", b"1\n2\nXYZ\nA\nAaBb");
    let first_refused = DUPLEX.replace("b\".\", request.view()", "b\"long\", request.view()");
    assert_ne!(first_refused, DUPLEX);
    run(&first_refused, "first-write-refused", b"0\n1\nXYZ\nB\nAaBb");

    for (buffer, value) in [("a", 97), ("b", 98)] {
        let grow = format!("    {buffer}.push({value}).unwrap()\n");
        let early = DUPLEX.replace(&grow, "").replace(
            "    print_view(message)?\n",
            &format!("{grow}    print_view(message)?\n"),
        );
        assert_ne!(early, DUPLEX);
        check_error(&early, "B002", grow.trim(), "conflicting storage access");
    }
}

#[test]
fn a_local_cursor_releases_its_input_but_the_typed_refusal_retains_the_sink() {
    let source = DUPLEX
        .replace("import std.io.Write", LINE_RANGES)
        .replace("if input.len() != 1", "if self.attempts == 5")
        .replace(
            "request.push(89).unwrap()",
            "request.extend_from_slice(b\"\\nY\").unwrap()",
        )
        .replace(
            "write_pair(mut writer, b\".\", request.view())",
            "write_ranges(request.view(), mut writer)",
        );
    for change in [
        "self.attempts == 5",
        "request.extend_from_slice",
        "write_ranges(request.view(), mut writer)",
    ] {
        assert!(source.contains(change));
    }
    run(&source, "range-write-refusal", b"4\n5\nX\nYZ\nB\nAaBb");
    for (buffer, value) in [("a", 97), ("b", 98)] {
        let grow = format!("    {buffer}.push({value}).unwrap()\n");
        let early = source.replace(&grow, "").replace(
            "    print_view(message)?\n",
            &format!("{grow}    print_view(message)?\n"),
        );
        assert_ne!(early, source);
        check_error(&early, "B002", grow.trim(), "conflicting storage access");
    }
}

#[test]
fn a_literal_does_not_reselect_a_projection_from_an_enclosing_binder() {
    let source = r#"
import std.io.Write
fn probe[W: Write](output: mut W) -> Result[void, W.Error] {
    let tagged = true
    let _ = fn[tagged](error: W.Error) -> bool { tagged }
    Ok(())
}
"#;
    check_error(source, "T010", "W.Error", "declared on the function itself");
}

#[test]
fn another_trait_with_the_same_shape_can_forward_the_checked_associated_error() {
    let renamed = NAMED
        .replace(" Write", " Emit")
        .replace("write_all", "emit")
        .replace(
            "import std.io.Write",
            "trait Emit { type Error; fn emit(self: mut Self, request: ByteView) -> Result[void, Self.Error] }",
        );
    assert_ne!(renamed, NAMED);
    run(&renamed, "projected-emit", b"XYZ\n1\nAAB");
}

#[test]
fn applicable_projected_ownership_is_required_even_with_a_matching_associated_type() {
    let invalid = format!(
        r#"{NAMED}
fn escaped[W: Write](sink: W, request: ByteView) -> Result[void, W.Error] {{
    var owner = sink
    owner.write_all(request)
}}"#
    );
    check_error(
        &invalid,
        "T010",
        "owner.write_all(request)",
        "original opaque receiver slot",
    );

    let ambiguous = format!(
        r#"{NAMED}
fn unqualified[W: Write](enabled: bool, first: mut W, second: mut W) -> Result[void, W.Error] {{
    if enabled {{ first.write_all(b"1") }} else {{ second.write_all(b"2") }}
}}"#
    );
    let error = check_source(&ambiguous)
        .err()
        .expect("more than one writable receiver");
    assert_eq!(error.code, "T010", "{error:?}");
    assert!(
        error.message.contains("original opaque receiver slot"),
        "{error:?}"
    );

    let invalid = NAMED.replace("tail: self.unflushed", "tail: request");
    assert_ne!(invalid, NAMED);
    let error = check_source(&invalid)
        .err()
        .expect("request origin is independent");
    assert_eq!(error.code, "B003", "{error:?}");
    assert!(error.message.contains("outlive"), "{error:?}");
    assert_eq!(
        error.span.start,
        invalid.find("tail: request").unwrap() + "tail: ".len()
    );
}

#[test]
fn a_scalar_can_select_fresh_byte_input_without_a_view_parameter() {
    run(
        r#"
import std.io.{Write, stdout}

fn write_status[W: Write](passed: bool, output: mut W) -> Result[void, W.Error] {
    let line = if passed { b"pass\n" } else { b"fail\n" }
    output.write_all(line)
}

fn main() -> Result[void, IoError] {
    var output = stdout()
    write_status(true, mut output)?
    write_status(false, mut output)
}
"#,
        "write-chosen-input",
        b"pass\nfail\n",
    );
}

#[test]
fn the_same_projected_interface_can_return_success_without_calling_the_requirement() {
    let idle = r#"
import std.io.Write
import std.io.stdout

fn submit[W: Write](output: mut W, request: ByteView) -> Result[void, W.Error] {
    assert(request.len() > 0)
    Ok(())
}

fn forward[W: Write](output: mut W, request: ByteView) -> Result[void, W.Error] {
    submit(output, request)
}

fn main() -> Result[void, IoError] {
    var output = stdout()
    forward(mut output, b"not delivered")?
    print_int(1)
}
"#;
    run(idle, "idle-projected", b"1\n");

    let cancelled = idle.replace(
        "    assert(request.len() > 0)\n    Ok(())",
        "    output.write_all({ return Ok(()) })",
    );
    assert_ne!(cancelled, idle);
    run(&cancelled, "cancelled-projected", b"1\n");
}
