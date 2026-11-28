use crate::support;
use std::process::Command;
use support::{Directory, expect};

#[test]
fn literals_keep_validated_text_distinct_from_arbitrary_bytes() {
    for source in [
        r#"fn bytes_of[origin a](text:TextView[origin a])->ByteView[origin a]{text.as_bytes()}
fn forward[origin a](text:TextView[origin a])->TextView[origin a]{text}
fn main()->i64{let text:TextView[origin static]="é";let raw:ByteView[origin static]=b"\xff";let _=bytes_of(forward(text));let _=raw;0}"#,
        r#"fn main()->i64{let _="\xF0\x90\x80\x80";let _=b"\xff\x00";0}"#,
        r#"fn choose[origin a,origin b](text:TextView[origin a],raw:ref[b] Bytes)->TextView[origin a]{text}
fn main()->i64{var raw=Bytes.new();let text=choose("é",ref raw);raw.push(255).unwrap();i64.from(text.count_scalars())}"#,
    ] {
        vero::check_source(source).unwrap();
    }
    for source in [
        r#"fn main()->i64{let x:ByteView[origin static]="x";let _=x;0}"#,
        r#"fn main()->i64{let x:TextView[origin static]=b"x";let _=x;0}"#,
        r#"fn bad[origin a](raw:ByteView[origin a])->TextView[origin a]{raw}
fn main()->i64{0}"#,
        r#"fn main()->i64{let _=print_view("x");0}"#,
        r#"fn main()->i64{let _=b"é".count_scalars();0}"#,
    ] {
        assert_eq!(
            vero::check_source(source)
                .err()
                .expect("rejected type mismatch")
                .code,
            "T001",
            "{source}"
        );
    }
    for bytes in [
        r"\xff",
        r"\xc0\x80",
        r"\xed\xa0\x80",
        r"\xf4\x90\x80\x80",
        r"\xe2\x82",
    ] {
        let invalid = format!(r#"fn main()->i64{{let _="{bytes}";0}}"#);
        assert_eq!(
            vero::check_source(&invalid)
                .err()
                .expect("rejected invalid UTF-8")
                .code,
            "lex",
            "{bytes}"
        );
        let raw = format!(r#"fn main()->i64{{let _=b"{bytes}";0}}"#);
        vero::check_source(&raw).unwrap();
    }
    for malformed in [r"\x", r"\xz0", r"\x1"] {
        let source = format!(r#"fn main()->i64{{let _=b"{malformed}";0}}"#);
        assert_eq!(
            vero::check_source(&source)
                .err()
                .expect("malformed hex escape")
                .code,
            "lex"
        );
    }
    assert_eq!(
        vero::check_source("fn old(x:View[origin static])->void{}\nfn main()->i64{0}")
            .err()
            .expect("no obsolete View alias")
            .code,
        "N002"
    );
}

#[test]
fn native_static_text_views_preserve_bytes_scalars_and_explicit_lending() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/static_views/native_static_text_views_preserve_bytes_scalars_and_explicit_lending.vro"),
        "static-views",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        "1\n11\n6\nAé🌍\0é255\n0\n0\n6\n2\n".as_bytes(),
        b"",
    );
}
