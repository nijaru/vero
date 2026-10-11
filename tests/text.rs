mod support;
use std::process::Command;
use support::{Directory, expect};

#[test]
fn owning_text_is_a_private_library_record_with_ordinary_moves_and_loans() {
    for source in [
        r#"import std.text
type Text=text.Text
fn lend['a](value:&'a Text)->TextView['a]{value.view()}
fn main()->I64{var value=Text.from_view("é");let part=lend(&value);let n=part.count_scalars();value.append("🌍");let raw=(move value).into_bytes();I64.from(n+raw.len())}"#,
        r#"import std.text as words
fn main()->Result[I64,words.InvalidText]{var raw=bytes();raw.push(195);raw.push(169);let value=words.Text.from_bytes(move raw)?;Ok(I64.from(value.count_scalars()))}"#,
        r#"import std.text
struct Row['a]{part:TextView['a]}
fn main()->Result[I64,SliceError]{let value=text.Text.from_view("Aé");let row=Row{part:value.try_slice(1,3)?};var saved:List[TextView]=list();saved.push(row.part);Ok(I64.from(saved.at(0).count_scalars()))}"#,
        r#"import std.text
fn main()->I64{var value=text.Text.from_view("A");let copy=text.Text.from_view(value.view());value.append(copy.view());let raw=(move value).into_bytes();I64.from(raw.len())}"#,
        r#"import std.text
fn main()->I64{match move text.Text.from_bytes(bytes()){Ok(value)=>{let raw=(move value).into_bytes();I64.from(raw.len())},Err(error)=>{let text.InvalidText{bytes,error}=move error;let _=error;I64.from(bytes.len())}}}"#,
    ] {
        kero::check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
    for source in [
        r#"import std.text
fn main()->I64{var value=text.Text.from_view("A");let part=value.view();value.append("é");I64.from(part.len())}"#,
        r#"import std.text
fn main()->I64{let value=text.Text.from_view("A");let part=value.view();let raw=(move value).into_bytes();let _=raw;I64.from(part.len())}"#,
        r#"import std.text
fn main()->I64{let part={let value=text.Text.from_view("A");value.view()};I64.from(part.len())}"#,
        r#"import std.text
fn main()->I64{let part=text.Text.from_view("A").view();I64.from(part.len())}"#,
        r#"import std.text
fn main()->I64{var value=text.Text.from_view("A");value.append(value.view());0}"#,
        r#"import std.text
fn main()->I64{let value=text.Text.from_view("A");let again=value;I64.from(value.len()+again.len())}"#,
    ] {
        assert!(
            kero::check_source(source).is_err_and(|error| error.code.starts_with('B')),
            "must preserve ownership and borrowing: {source}"
        );
    }
    for source in [
        r#"import std.text
fn main()->I64{let value=text.Text{data:bytes()};let _=value;0}"#,
        r#"import std.text
fn main()->I64{let value=text.Text.new();let _=value.data;0}"#,
        r#"import std.text
fn main()->I64{let _=text.Text.from_view(b"\xff");0}"#,
        r#"import std.text
fn main()->I64{var value=text.Text.new();value.append(b"\xff");0}"#,
        r#"fn main()->I64{let _=_text_view(&bytes());0}"#,
        r#"import std.text
fn main()->I64{let _=text._text_view(&bytes());0}"#,
    ] {
        assert!(kero::check_source(source).is_err(), "{source}");
    }
}

#[test]
fn native_text_transfers_bytes_returns_invalid_owners_and_appends_valid_text() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
import std.text
type Text=text.Text
struct Mark{number:I64}
impl Drop for Mark{fn drop(mut self:Mark)->Unit{let _=print_i64(self.number)}}
fn reject()->Result[I64,text.InvalidText]{let _guard=Mark{number:99};var raw=bytes();raw.push(65);raw.push(255);let value=Text.from_bytes(move raw)?;Ok(I64.from(value.len()))}
fn main()->Result[I64,text.InvalidText]{
    var raw=bytes()
    raw.push(195);raw.push(169)
    var value=Text.from_bytes(move raw)?
    let _=print_i64(I64.from(value.len()))
    let _=print_i64(I64.from(value.count_scalars()))
    let part=value.try_slice(0,2)
    match part{Ok(part)=>{let _=print_view(part.as_bytes())},Err(error)=>{let _=error;return Ok(5)}}
    value.append("🌍\0é")
    let _=print_i64(I64.from(value.len()))
    let _=print_i64(I64.from(value.count_scalars()))
    let _=print_view(value.as_bytes())
    let copy=Text.from_view(value.view())
    let back=(move value).into_bytes()
    let _=print_i64(I64.from(back.len()))
    let _=print_i64(I64.from(copy.count_scalars()))
    var empty=Text.new()
    empty.append("")
    let _=print_i64(I64.from(empty.view().count_scalars()))
    var invalid=bytes()
    invalid.push(65);invalid.push(255)
    match move Text.from_bytes(move invalid){
        Ok(value)=>{let _=move value;return Ok(6)},
        Err(error)=>{
            let text.InvalidText{bytes,error}=move error
            let _=print_view(bytes.view())
            match error{Utf8Error.InvalidSequence(offset)=>{let _=print_i64(I64.from(offset))}}
        }
    }
    reject()
}
"#,
        "owning-text",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        1,
        b"2\n1\n\xc3\xa910\n5\n\xc3\xa9\xf0\x9f\x8c\x8d\0e\xcc\x8110\n5\n0\nA\xff1\n99\n",
        b"std::text.InvalidText\n",
    );
}

#[test]
fn standard_text_identity_is_shared_across_files_and_cannot_be_forged() {
    let directory = Directory::new();
    directory.write(
        "nested/writer.kero",
        r#"import std.text as words
pub fn make()->words.Text{words.Text.from_view("é")}"#,
    );
    let binary = directory.build(
        r#"import std.text
import "nested/writer.kero" as maker
fn main()->I64{let value:text.Text=maker.make();I64.from(value.count_scalars())}"#,
        "text-identity",
    );
    expect(&Command::new(binary).output().unwrap(), 1, b"", b"");
    directory.write(
        "std/text.kero",
        r#"pub struct Text{pub data:Bytes}
pub fn forge['a](raw:&'a Bytes)->TextView['a]{_text_view(raw)}"#,
    );
    let main = directory.write(
        "forged.kero",
        r#"import "std/text.kero" as text
fn main()->I64{0}"#,
    );
    let error = kero::compile(&main)
        .err()
        .expect("file names cannot grant trusted primitives");
    assert!(error.contains("N002"), "{error}");
    assert!(error.contains("_text_view"), "{error}");
    for source in [
        "import std.missing\nfn main()->I64{0}",
        "import std.text as Bytes\nfn main()->I64{0}",
        "import std.text\nimport std.text\nfn main()->I64{0}",
    ] {
        assert_eq!(
            kero::check_source(source)
                .err()
                .expect("invalid module import")
                .code,
            "N004"
        );
    }
}
