mod support;
use std::process::Command;
use support::{Directory, expect};

#[test]
fn literals_keep_validated_text_distinct_from_arbitrary_bytes() {
    for source in [
        r#"fn bytes_of['a](text:TextView['a])->ByteView['a]{text.as_bytes()}
fn forward['a](text:TextView['a])->TextView['a]{text}
fn main()->I64{let text:TextView['static]="é";let raw:ByteView['static]=b"\xff";let _=bytes_of(forward(text));let _=raw;0}"#,
        r#"fn main()->I64{let _="\xF0\x90\x80\x80";let _=b"\xff\x00";0}"#,
        r#"fn choose['a,'b](text:TextView['a],raw:&'b Bytes)->TextView['a]{text}
fn main()->I64{var raw=bytes();let text=choose("é",&raw);raw.push(255);I64.from(text.count_scalars())}"#,
    ] {
        kero::check_source(source).unwrap();
    }
    for source in [
        r#"fn main()->I64{let x:ByteView['static]="x";let _=x;0}"#,
        r#"fn main()->I64{let x:TextView['static]=b"x";let _=x;0}"#,
        r#"fn bad['a](raw:ByteView['a])->TextView['a]{raw}
fn main()->I64{0}"#,
        r#"fn main()->I64{let _=print_view("x");0}"#,
        r#"fn main()->I64{let _=b"é".count_scalars();0}"#,
    ] {
        assert_eq!(
            kero::check_source(source)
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
        let invalid = format!(r#"fn main()->I64{{let _="{bytes}";0}}"#);
        assert_eq!(
            kero::check_source(&invalid)
                .err()
                .expect("rejected invalid UTF-8")
                .code,
            "lex",
            "{bytes}"
        );
        let raw = format!(r#"fn main()->I64{{let _=b"{bytes}";0}}"#);
        kero::check_source(&raw).unwrap();
    }
    for malformed in [r"\x", r"\xz0", r"\x1"] {
        let source = format!(r#"fn main()->I64{{let _=b"{malformed}";0}}"#);
        assert_eq!(
            kero::check_source(&source)
                .err()
                .expect("malformed hex escape")
                .code,
            "lex"
        );
    }
    assert_eq!(
        kero::check_source("fn old(x:View['static])->Unit{}\nfn main()->I64{0}")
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
        r#"
struct Row['a]{text:TextView['a]}
fn mark()->TextView['static]{let _=print_i64(1);"Aé🌍\0é"}
fn choose['a,'b](text:TextView['a],raw:&'b Bytes)->TextView['a]{let _=raw; text}
fn bytes_of['a](text:TextView['a])->ByteView['a]{text.as_bytes()}
fn main()->Result[I64,IoError]{
    let row=Row{text:mark()}
    var raw=bytes()
    let text=choose(row.text,&raw)
    raw.push(255)
    print_i64(I64.from(text.len()))?
    print_i64(I64.from(text.count_scalars()))?
    print_view(bytes_of(text))?
    print_i64(I64.from(b"\xff\x00".at(0)))?
    print_i64(I64.from(b"\xff\x00".at(1)))?
    print_i64(I64.from("".count_scalars()))?
    print_i64(I64.from("世界".len()))?
    print_i64(I64.from("世界".count_scalars()))?
    Ok(0)
}
"#,
        "static-views",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        "1\n11\n6\nAé🌍\0é255\n0\n0\n6\n2\n".as_bytes(),
        b"",
    );
}
