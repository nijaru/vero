use crate::support;

use std::process::Command;
use support::{Directory, expect};

const SOURCE: &str = r#"
fn read(value: &&I64) -> I64 { deref deref value }
fn main() -> Result[I64, IoError] {
    let value = 42
    let descriptor = &value
    let slot: &&I64 = &descriptor
    print_i64(read(slot))?
    print_i64(read(&&value))?
    Ok(0)
}
"#;

#[test]
fn compact_references_check_format_and_execute_with_a_named_descriptor() {
    vero::check_source(SOURCE).unwrap();
    let formatted = vero::format_source(SOURCE).unwrap();
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    vero::check_source(&formatted).unwrap();
    let directory = Directory::new();
    let binary = directory.build(&formatted, "compact");
    let source = directory.as_ref().join("compact.vro");
    let checked = Command::new(env!("CARGO_BIN_EXE_vero"))
        .arg("check")
        .arg(&source)
        .output()
        .unwrap();
    expect(&checked, 0, b"checked 5 source file(s)\n", b"");
    expect(&Command::new(binary).output().unwrap(), 0, b"42\n42\n", b"");
}

#[test]
fn compact_references_do_not_extend_temporaries_or_upgrade_shared_access() {
    for (source, code, span_text) in [
        (
            "fn main()->I64{let value=42;let nested=&&value;deref deref nested}",
            "B003",
            "&&value",
        ),
        (
            "fn bad(value: &&mut I64)->void{deref deref value=2}\nfn main()->I64{0}",
            "B004",
            "deref deref value",
        ),
        (
            "fn main()->I64{let value=42;let nested=&mut &&value;deref deref deref nested}",
            "B004",
            "&mut &&value",
        ),
    ] {
        let Err(compact) = vero::check_source(source) else {
            panic!("accepted {source}")
        };
        assert_eq!(compact.code, code, "{compact:?}");
        assert_eq!(&source[compact.span.start..compact.span.end], span_text);
        let Err(spaced) = vero::check_source(&source.replace("&&", "& &")) else {
            panic!("accepted spaced spelling of {source}")
        };
        assert_eq!(compact.code, spaced.code);
        assert_eq!(compact.message, spaced.message);
    }
}
