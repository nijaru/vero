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
    for (signature, reason) in [
        (
            "[T](value: T = 7u8)",
            "requires a literal of the declared fixed scalar type",
        ),
        (
            "(left: int, right: int = left)",
            "requires a literal of the declared fixed scalar type",
        ),
        (
            "(value: int = runtime())",
            "requires a literal of the declared fixed scalar type",
        ),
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
