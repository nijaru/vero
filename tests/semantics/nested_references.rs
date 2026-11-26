use crate::support;

use std::process::Command;
use support::{Directory, expect};

const SOURCE: &str = r#"
fn read(value: ref ref i64) -> i64 { deref deref value }
fn main() -> Result[i64, IoError] {
    let value = 42
    let descriptor = ref value
    let slot: ref ref i64 = ref descriptor
    print_i64(read(slot))?
    print_i64(read(ref ref value))?
    Ok(0)
}
"#;

#[test]
fn nested_references_check_format_and_execute_with_a_named_descriptor() {
    vero::check_source(SOURCE).unwrap();
    let formatted = vero::format_source(SOURCE).unwrap();
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    vero::check_source(&formatted).unwrap();
    let directory = Directory::new();
    let binary = directory.build(&formatted, "nested");
    let source = directory.as_ref().join("nested.vro");
    let checked = Command::new(env!("CARGO_BIN_EXE_vero"))
        .arg("check")
        .arg(&source)
        .output()
        .unwrap();
    expect(&checked, 0, b"checked 5 source file(s)\n", b"");
    expect(&Command::new(binary).output().unwrap(), 0, b"42\n42\n", b"");
}

#[test]
fn nested_references_do_not_extend_temporaries_or_upgrade_shared_access() {
    for (source, code, span_text) in [
        (
            "fn main()->i64{let value=42;let nested=ref ref value;deref deref nested}",
            "B003",
            "ref ref value",
        ),
        (
            "fn bad(value: ref mut i64)->void{deref deref value=2}\nfn main()->i64{0}",
            "B004",
            "deref deref value",
        ),
        (
            "fn main()->i64{let value=42;let nested=mut ref ref value;deref deref deref nested}",
            "B004",
            "mut ref ref value",
        ),
    ] {
        let Err(nested) = vero::check_source(source) else {
            panic!("accepted {source}")
        };
        assert_eq!(nested.code, code, "{nested:?}");
        assert_eq!(&source[nested.span.start..nested.span.end], span_text);
    }
}
