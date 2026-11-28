use crate::support;
use std::process::Command;
use support::{Directory, expect};

#[test]
fn owning_text_is_a_private_library_record_with_ordinary_moves_and_loans() {
    for source in [
        r#"import std.text
type Text=text.Text
fn lend[origin a](value:ref[a] Text)->TextView[origin a]{value.view()}
fn main()->i64{var value=Text.from_view("é").unwrap();let part=lend(ref value);let n=part.count_scalars();value.append("🌍").unwrap();let raw=(move value).into_bytes();i64.from(n+raw.len())}"#,
        r#"import std.text as words
fn main()->Result[i64,words.InvalidText]{var raw=Bytes.new();raw.push(195).unwrap();raw.push(169).unwrap();let value=words.Text.from_bytes(move raw)?;Ok(i64.from(value.count_scalars()))}"#,
        r#"import std.text
struct Row[origin a]{part:TextView[origin a]}
fn main()->Result[i64,SliceError]{let value=text.Text.from_view("Aé").unwrap();let row=Row{part:value.try_slice(1,3)?};var saved:List[TextView]=List[_].new();saved.push(row.part).unwrap();Ok(i64.from(saved[0].count_scalars()))}"#,
        r#"import std.text
fn main()->i64{var value=text.Text.from_view("A").unwrap();let copy=text.Text.from_view(value.view()).unwrap();value.append(copy.view()).unwrap();let raw=(move value).into_bytes();i64.from(raw.len())}"#,
        r#"import std.text
fn main()->i64{match text.Text.from_bytes(Bytes.new()){Ok(value)=>{let raw=(move value).into_bytes();i64.from(raw.len())},Err(error)=>{let text.InvalidText{bytes,error}=move error;let _=error;i64.from(bytes.len())}}}"#,
    ] {
        vero::check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
    for source in [
        r#"import std.text
fn main()->i64{var value=text.Text.from_view("A").unwrap();let part=value.view();value.append("é").unwrap();i64.from(part.len())}"#,
        r#"import std.text
fn main()->i64{let value=text.Text.from_view("A").unwrap();let part=value.view();let raw=(move value).into_bytes();let _=raw;i64.from(part.len())}"#,
        r#"import std.text
fn main()->i64{let part={let value=text.Text.from_view("A").unwrap();value.view()};i64.from(part.len())}"#,
        r#"import std.text
fn main()->i64{let part=text.Text.from_view("A").unwrap().view();i64.from(part.len())}"#,
        r#"import std.text
fn main()->i64{var value=text.Text.from_view("A").unwrap();value.append(value.view()).unwrap();0}"#,
        r#"import std.text
fn main()->i64{let value=text.Text.from_view("A").unwrap();let again=value;i64.from(value.len()+again.len())}"#,
    ] {
        assert!(
            vero::check_source(source).is_err_and(|error| error.code.starts_with('B')),
            "must preserve ownership and borrowing: {source}"
        );
    }
    for source in [
        r#"import std.text
fn main()->i64{let value=text.Text{data:Bytes.new()};let _=value;0}"#,
        r#"import std.text
fn main()->i64{let value=text.Text.new();let _=value.data;0}"#,
        r#"import std.text
fn main()->i64{let _=text.Text.from_view(b"\xff");0}"#,
        r#"import std.text
fn main()->i64{var value=text.Text.new();value.append(b"\xff").unwrap();0}"#,
        r#"fn main()->i64{let _=_text_view(ref Bytes.new());0}"#,
        r#"import std.text
fn main()->i64{let _=text._text_view(ref Bytes.new());0}"#,
    ] {
        assert!(vero::check_source(source).is_err(), "{source}");
    }
}

#[test]
fn native_text_transfers_bytes_returns_invalid_owners_and_appends_valid_text() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/text/native_text_transfers_bytes_returns_invalid_owners_and_appends_valid_text.vro"),
        "owning-text",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        1,
        b"2\n1\n\xc3\xa918\n9\n\xc3\xa9\xf0\x9f\x8c\x8d\0e\xcc\x81\xf0\x9f\x8c\x8d\0e\xcc\x8118\n4\n\xf0\x9f\x8c\x8d\0e\xcc\x810\nA\xff1\n99\n",
        b"std::text.InvalidText\n",
    );
}

#[test]
fn standard_text_identity_is_shared_across_files_and_cannot_be_forged() {
    let directory = Directory::new();
    directory.write(
        "nested/writer.vro",
        r#"import std.text as words
pub fn make()->words.Text{words.Text.from_view("é").unwrap()}"#,
    );
    let binary = directory.build(
        r#"import std.text
import "nested/writer.vro" as maker
fn main()->i64{let value:text.Text=maker.make();i64.from(value.count_scalars())}"#,
        "text-identity",
    );
    expect(&Command::new(binary).output().unwrap(), 1, b"", b"");
    directory.write(
        "std/text.vro",
        r#"pub struct Text{pub data:Bytes}
pub fn forge[origin a](raw:ref[a] Bytes)->TextView[origin a]{_text_view(raw)}"#,
    );
    let main = directory.write(
        "forged.vro",
        r#"import "std/text.vro" as text
fn main()->i64{0}"#,
    );
    let error = vero::compile(&main)
        .err()
        .expect("file names cannot grant trusted primitives");
    assert!(error.contains("N002"), "{error}");
    assert!(error.contains("_text_view"), "{error}");
    for source in [
        "import std.missing\nfn main()->i64{0}",
        "import std.text as Bytes\nfn main()->i64{0}",
        "import std.text\nimport std.text\nfn main()->i64{0}",
    ] {
        assert_eq!(
            vero::check_source(source)
                .err()
                .expect("invalid module import")
                .code,
            "N004"
        );
    }
}
