use crate::support::{Directory, expect};
use std::{path::Path, process::Command};

#[test]
fn named_defaults_across_modules_preserve_full_arity_and_written_order() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/default_arguments");
    let directory = Directory::new();
    let binary = directory.as_ref().join("defaults");
    let built = Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(directory.as_ref())
        .arg("build")
        .arg(&fixture)
        .arg("--source-root")
        .arg(&fixture)
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    expect(&built, 0, b"", b"");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n2\n8\n9\n3\n1\n2\n11\n14\n2\n7\n12\n9\n4\n14\n5\n99\n",
        b"",
    );

    let inspection = Command::new(env!("CARGO_BIN_EXE_vero"))
        .args(["inspect", "--decl", "numbers"])
        .arg(fixture.join("api/lib.vro"))
        .env("PATH", "/nonexistent")
        .output()
        .unwrap();
    assert!(inspection.status.success(), "{inspection:?}");
    let text = String::from_utf8(inspection.stdout).unwrap();
    assert!(text.contains("pub fn numbers(small: i8 = -128, wide: u64 = 18446744073709551615, real: f32 = -1.25) -> bool"), "{text}");
}

#[test]
fn invalid_defaults_fail_in_unused_declarations() {
    let literal_required = "requires a literal of the declared scalar or static-view type";
    for (signature, reason) in [
        ("[T](value: T = 7u8)", literal_required),
        ("(left: int, right: int = left)", literal_required),
        ("(value: int = runtime())", literal_required),
        (r#"(value: ByteView = "text")"#, literal_required),
        (r#"(value: TextView = b"bytes")"#, literal_required),
        (r#"(value: Bytes = b"owned")"#, literal_required),
        ("(left: TextView, right: TextView = left)", literal_required),
        ("(value: ref int = ref 1)", literal_required),
        ("(value: u8 = 256)", "outside the u8 range"),
        (
            "(value: u8 = 1i8)",
            "does not match the declared scalar type",
        ),
        (
            "(value: u8 = -0)",
            "does not match the declared scalar type",
        ),
    ] {
        let source =
            format!("fn runtime() -> int {{ 1 }}\nfn unused{signature} {{}}\nfn main() {{}}");
        let diagnostic = vero::check_source(&source).err().expect(signature);
        assert_eq!(diagnostic.code, "T001", "{diagnostic:?}");
        assert!(diagnostic.message.contains(reason), "{diagnostic:?}");
    }
}

#[test]
fn static_view_defaults_preserve_exact_bytes_and_elided_origins() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/default_views/main.vro");
    let directory = Directory::new();
    let output = Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(directory.as_ref())
        .arg("run")
        .arg(&fixture)
        .output()
        .unwrap();
    expect(
        &output,
        0,
        b"\xc3\xa9:\xff \xc3\x97\nother:\xff!\nlast\0\nAAB",
        b"",
    );

    let inspection = Command::new(env!("CARGO_BIN_EXE_vero"))
        .args(["inspect", "--decl", "frame"])
        .arg(&fixture)
        .env("PATH", "/nonexistent")
        .output()
        .unwrap();
    assert!(inspection.status.success(), "{inspection:?}");
    let text = String::from_utf8(inspection.stdout).unwrap();
    assert!(text.contains(r#" = b":\xff""#), "{text}");
    assert!(text.contains(r#" = " \xc3\x97\n""#), "{text}");
}

#[test]
fn omitted_static_view_does_not_discharge_the_other_possible_supplier() {
    let source = include_str!("../fixtures/default_views/main.vro").replace(
        "    print_view(name)?\n    bytes.push(66).unwrap()",
        "    bytes.push(66).unwrap()\n    print_view(name)?",
    );
    let diagnostic = vero::check_source(&source)
        .err()
        .expect("conflicting append");
    assert_eq!(diagnostic.code, "B002", "{diagnostic:?}");
    assert!(
        diagnostic
            .message
            .contains("live loan prevents conflicting storage access"),
        "{diagnostic:?}"
    );
}

#[test]
fn inherent_defaults_keep_receiver_preparation_and_full_arity() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/default_members/main.vro");
    let directory = Directory::new();
    let output = Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(directory.as_ref())
        .arg("run")
        .arg(&fixture)
        .output()
        .unwrap();
    expect(
        &output,
        0,
        b"dot: 3\nqualified: 6\nTA: 14\npointer: 17\n-1\ndot: 34\n",
        b"",
    );
}

#[test]
fn inherent_omission_does_not_remove_activation_checks_or_change_pointer_arity() {
    let fixture = include_str!("../fixtures/default_members/main.vro");
    let conflict = fixture.replace(
        "    print_int(count.add(count.total)?)",
        "    let loan = ref count.total\n    print_int(count.add(count.total)?)?\n    print_int(deref loan)",
    );
    let diagnostic = vero::check_source(&conflict)
        .err()
        .expect("receiver conflict");
    assert_eq!(diagnostic.code, "B002", "{diagnostic:?}");
    assert!(
        diagnostic
            .message
            .contains("live loan prevents conflicting storage access"),
        "{diagnostic:?}"
    );

    let missing = fixture.replace(
        "call(mut count, 1, 3, \"pointer: \")",
        "call(mut count, 1, 3)",
    );
    let diagnostic = vero::check_source(&missing).err().expect("full arity");
    assert_eq!(diagnostic.code, "T001", "{diagnostic:?}");
    assert!(
        diagnostic
            .message
            .contains("function pointer expects 4 argument(s), found 3"),
        "{diagnostic:?}"
    );
}

#[test]
fn concrete_trait_calls_use_the_imported_requirement_defaults() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/default_traits");
    let directory = Directory::new();
    let output = Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(directory.as_ref())
        .arg("run")
        .arg(&fixture)
        .arg("--source-root")
        .arg(&fixture)
        .output()
        .unwrap();
    expect(&output, 0, b"requirement: 2\n11\noverride: 14\n", b"");

    let inspection = Command::new(env!("CARGO_BIN_EXE_vero"))
        .args(["inspect", "--decl", "Tick"])
        .arg(fixture.join("api/lib.vro"))
        .env("PATH", "/nonexistent")
        .output()
        .unwrap();
    assert!(inspection.status.success(), "{inspection:?}");
    let text = String::from_utf8(inspection.stdout).unwrap();
    assert!(text.contains("amount: int = 2"), "{text}");
    assert!(text.contains(r#"= "requirement: ""#), "{text}");
}

#[test]
fn an_override_cannot_change_the_requirement_default() {
    let source = r#"
struct Counter {}
trait Tick { fn tick(self: mut Self, amount: int = 1) }
impl Tick for Counter { fn tick(self: mut Counter, delta: int = 2) {} }
fn main() {}
"#;
    let diagnostic = vero::check_source(source).err().expect("competing default");
    assert_eq!(diagnostic.code, "T010", "{diagnostic:?}");
    assert!(
        diagnostic
            .message
            .contains("trait implementations and Drop hooks cannot declare parameter defaults"),
        "{diagnostic:?}"
    );
}

#[test]
fn default_omission_does_not_enable_an_unsupported_generic_bound_call() {
    let source = r#"
trait Tick {
    type Output
    fn tick(self: mut Self, amount: int = 1) -> Self.Output
}
fn run[T: Tick](counter: mut T) -> T.Output { counter.tick() }
fn main() {}
"#;
    let diagnostic = vero::check_source(source)
        .err()
        .expect("unsupported projected result");
    assert_eq!(diagnostic.code, "T010", "{diagnostic:?}");
    assert!(
        diagnostic
            .message
            .contains("bound method requires a single whole-result relay on its original receiver"),
        "{diagnostic:?}"
    );
}

#[test]
fn omission_fills_only_declared_defaults_on_resolved_calls() {
    for (body, reason) in [
        ("echo()", "missing argument `value`"),
        ("echo(scale: 4)", "missing argument `value`"),
        ("echo(1, 2, 3)", "too many positional arguments"),
        ("echo(1, value: 2)", "argument `value` is already supplied"),
        ("echo(1, label: 2)", "unknown argument label `label`"),
        (
            "let ptr: fnptr(int, int) -> void = echo\n    ptr(1)",
            "function pointer expects 2 argument(s), found 1",
        ),
    ] {
        let source =
            format!("fn echo[T](value: T, scale: int = 2) {{}}\nfn main() {{\n    {body}\n}}");
        let diagnostic = vero::check_source(&source).err().expect(body);
        assert_eq!(diagnostic.code, "T001", "{diagnostic:?}");
        assert!(diagnostic.message.contains(reason), "{diagnostic:?}");
    }
}
