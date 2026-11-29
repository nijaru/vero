use crate::support;
use std::process::Command;
use support::{Directory, expect};

#[test]
fn validation_preserves_source_origins_and_readonly_retention() {
    for source in [
        // Unrelated functions and nominal associated functions own their own
        // specialization syntax; the text intrinsic must not intercept it.
        r#"fn validate[origin a](raw:ByteView[origin a])->ByteView[origin a]{raw}
struct Decoder{}
impl Decoder{fn validate[origin a](raw:ByteView[origin a])->ByteView[origin a]{raw}}
fn main()->i64{i64.from(validate[origin static](b"x").len()+Decoder.validate[origin static](b"y").len())}"#,
        // The alias prefix's independent (including phantom) origins are not
        // the validation argument/result origin inference site.
        r#"type Valid[origin prefix,origin data]=TextView[origin data] where origin prefix:static
fn decode[origin a](raw:ByteView[origin a])->Result[TextView[origin a],Utf8Error]{Valid.validate(raw)}
fn main()->i64{0}"#,
        r#"type Valid[origin a]=TextView[origin a]
fn decode[origin a](raw:ByteView[origin a])->Result[TextView[origin a],Utf8Error]{Valid.validate(raw)}
fn main()->Result[i64,Utf8Error]{let text=decode(b"é")?;Ok(i64.from(text.count_scalars()))}"#,
        r#"fn decode[origin a](raw:ref[a] Bytes)->Result[TextView[origin a],Utf8Error]{TextView.validate(raw.view())}
fn main()->i64{var raw=Bytes.new();raw.push(65).unwrap();let result=decode(ref raw);let _=result;raw.push(66).unwrap();0}"#,
        r#"struct Row[origin a]{text:TextView[origin a]}
fn decode[origin a](raw:ByteView[origin a])->Result[Row[origin a],Utf8Error]{Ok(Row{text:TextView.validate(raw)?})}
fn main()->Result[i64,Utf8Error]{let row=decode(b"é")?;var saved:List[TextView]=List[_].new();saved.try_push(row.text).unwrap();Ok(i64.from(saved[0].count_scalars()))}"#,
        r#"fn main()->i64{var raw=Bytes.new();raw.push(255).unwrap();match TextView.validate(raw.view()){
Ok(text)=>{i64.from(text.len())},Err(error)=>{raw.push(65).unwrap();match error{Utf8Error.InvalidSequence(offset)=>{i64.from(offset)}}}}}"#,
    ] {
        vero::check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
    for source in [
        r#"fn decode[origin a](raw:ref[a] Bytes)->Result[TextView[origin a],Utf8Error]{TextView.validate(raw.view())}
fn main()->i64{var raw=Bytes.new();let text=match decode(ref raw){Ok(text)=>{text},Err(error)=>{let _=error;return 0}};raw.push(255).unwrap();i64.from(text.count_scalars())}"#,
        r#"fn main()->i64{let result=TextView.validate(Bytes.new().view());match result{Ok(text)=>{i64.from(text.len())},Err(error)=>{let _=error;0}}}"#,
        r#"fn main()->i64{var raw=Bytes.new();let result=TextView.validate(raw.view());raw.push(65).unwrap();match result{Ok(text)=>{i64.from(text.len())},Err(error)=>{let _=error;0}}}"#,
        r#"fn main()->i64{var raw=Bytes.new();let text=match TextView.validate(raw.view()){Ok(text)=>{text},Err(error)=>{let _=error;return 0}};raw.set(0,255);i64.from(text.count_scalars())}"#,
        r#"fn main()->i64{var raw=Bytes.new();let text={let local=Bytes.new();match TextView.validate(local.view()){Ok(text)=>{text},Err(error)=>{let _=error;return 0}}};let _=raw;i64.from(text.len())}"#,
        r#"fn main()->i64{var raw=Bytes.new();let parent=mut raw;let text=match TextView.validate(parent.view()){Ok(text)=>{text},Err(error)=>{let _=error;return 0}};parent.push(255).unwrap();i64.from(text.count_scalars())}"#,
        // Either input is a legitimate text supplier now. Private body choice
        // cannot exempt compatible raw storage from conservative retention.
        r#"fn choose[origin a](text:TextView[origin a],raw:ref[a] Bytes)->TextView[origin a]{text}
fn main()->i64{var raw=Bytes.new();let text=choose("é",ref raw);raw.push(255).unwrap();i64.from(text.count_scalars())}"#,
        r#"fn choose[origin a](text:TextView[origin a],raw:ByteView[origin a])->TextView[origin a]{text}
fn main()->i64{var raw=Bytes.new();let text=choose("é",raw.view());raw.push(255).unwrap();i64.from(text.count_scalars())}"#,
    ] {
        assert!(
            vero::check_source(source).is_err_and(|error| error.code.starts_with('B')),
            "must reject invalid source lifetime/access: {source}"
        );
    }
    for source in [
        r#"fn bad(raw:Bytes)->Result[TextView,Utf8Error]{TextView.validate(raw.view())}
fn main()->i64{0}"#,
        r#"fn bad[origin a](raw:ByteView[origin a])->Result[TextView[origin static],Utf8Error]{TextView.validate(raw)}
fn main()->i64{0}"#,
        r#"fn main()->i64{let _=TextView.validate("é");0}"#,
        r#"fn main()->i64{let _=TextView.validate(Bytes.new());0}"#,
        r#"type StaticText=TextView[origin static]
fn bad[origin a](raw:ByteView[origin a])->Result[TextView[origin a],Utf8Error]{StaticText.validate(raw)}
fn main()->i64{0}"#,
        r#"fn main()->i64{let _=TextView.validate();0}"#,
        r#"fn main()->i64{let _=Utf8Error.InvalidSequence();0}"#,
    ] {
        assert!(vero::check_source(source).is_err(), "{source}");
    }
}

#[test]
fn native_validation_reports_sequence_offsets_and_keeps_borrowed_text() {
    let directory = Directory::new();
    // Expected offsets are explicit UTF-8 contracts, not generated by the
    // runtime's reference decoder. Offsets are relative to the supplied view.
    let cases = [
        (r"\xff", 0),
        (r"a\x80", 1),
        (r"a\xc0\x80", 1),
        (r"é\xe0\x80\x80", 2),
        (r"é\xed\xa0\x80", 2),
        (r"é\xf0\x80\x80\x80", 2),
        (r"é\xf4\x90\x80\x80", 2),
        (r"é\xf5\x80\x80\x80", 2),
        (r"a\xc2", 1),
        (r"a\xe2\x82", 1),
        (r"a\xf0\x90\x80", 1),
        (r"ab\xe2A\x80", 2),
        (r"ab\xf0\x90A\x80", 2),
        (r"ab\xc2\xff\xff", 2),
    ];
    let calls = cases
        .iter()
        .map(|(bytes, _)| format!("report(b\"{bytes}\")\n"))
        .collect::<String>();
    let source = format!(
        r#"
type Valid[origin a]=TextView[origin a]
type Failure=Utf8Error
struct Row[origin a]{{text:TextView[origin a]}}
struct Mark{{number:i64}}
impl Drop for Mark{{fn drop(self:mut Mark)->void{{let _=print_i64(self.number)}}}}
fn decode[origin a](raw:ByteView[origin a])->Result[TextView[origin a],Utf8Error]{{Valid.validate(raw)}}
fn from_owner[origin a](raw:ref[a] Bytes)->Result[TextView[origin a],Utf8Error]{{decode(raw.view())}}
fn report(raw:ByteView)->void{{match decode(raw){{
    Ok(text)=>{{let _=print_i64(i64.from(text.count_scalars()))}},
    Err(error)=>{{match error{{Failure.InvalidSequence(offset)=>{{let _=print_i64(i64.from(offset))}}}}}}
}}}}
fn early()->Result[i64,Utf8Error]{{let _mark=Mark{{number:99}};let text=decode(b"x\xff")?;Ok(i64.from(text.len()))}}
fn main()->Result[i64,Utf8Error]{{
    {calls}
    report(b"")
    report(b"Aé🌍\0é")
    report(b"\x7f\xc2\x80\xdf\xbf\xe0\xa0\x80\xed\x9f\xbf\xee\x80\x80\xef\xbf\xbf\xf0\x90\x80\x80\xf4\x8f\xbf\xbf")
    report(b"prefixé\xff".slice(6,9))
    var raw=Bytes.new()
    raw.push(195).unwrap()
    raw.push(169).unwrap()
    let row=Row{{text:from_owner(ref raw)?}}
    let _=print_view(row.text.as_bytes())
    let _=print_i64(i64.from(row.text.len()))
    let _=print_i64(i64.from(row.text.count_scalars()))
    raw.push(255).unwrap()
    match from_owner(ref raw){{Ok(text)=>{{let _=print_i64(i64.from(text.len()))}},Err(error)=>{{
        raw.push(65).unwrap()
        match error{{Utf8Error.InvalidSequence(offset)=>{{let _=print_i64(i64.from(offset))}}}}
    }}}}
    let explicit:Utf8Error=Failure.InvalidSequence(9223372036854775807)
    match explicit{{Utf8Error.InvalidSequence(offset)=>{{let _=print_i64(if offset==9223372036854775807{{1}}else{{0}})}}}}
    early()
}}
"#
    );
    let binary = directory.build(&source, "text-validation");
    let offsets = cases
        .iter()
        .map(|(_, offset)| format!("{offset}\n"))
        .collect::<String>();
    expect(
        &Command::new(binary).output().unwrap(),
        1,
        format!("{offsets}0\n6\n9\n2\né2\n1\n2\n1\n99\n").as_bytes(),
        b"Utf8Error.InvalidSequence\n",
    );
}
