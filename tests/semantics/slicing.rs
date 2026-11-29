use crate::support;
use crate::support::trap;
use std::process::Command;
use support::{Directory, expect};

#[test]
fn slices_preserve_descriptor_types_origins_and_source_retention() {
    for source in [
        r#"fn cut[origin a](text:TextView[origin a])->TextView[origin a]{text.slice(0,text.len())}
fn try_cut[origin a](text:TextView[origin a])->Result[TextView[origin a],SliceError]{text.try_slice(0,text.len())}
fn main()->Result[i64,SliceError]{let text=try_cut(cut("é"))?;Ok(i64.from(text.count_scalars()))}"#,
        r#"type Failure=SliceError
fn cut[origin a](raw:ref[a] Bytes)->Result[ByteView[origin a],Failure]{raw.try_slice(0,raw.len())}
fn main()->i64{var raw=Bytes.new();match cut(ref raw){Ok(part)=>{i64.from(part.len())},Err(error)=>{raw.push(255).unwrap();match error{Failure.Bounds=>{1},Failure.Boundary(offset)=>{i64.from(offset)}}}}}"#,
        r#"struct Row[origin a]{part:TextView[origin a]}
fn main()->Result[i64,SliceError]{let row=Row{part:"é".try_slice(0,2)?};var saved:List[TextView]=List[_].new();saved.try_push(row.part).unwrap();Ok(i64.from(saved[0].count_scalars()))}"#,
    ] {
        vero::check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
    for source in [
        r#"fn main()->i64{var raw=Bytes.new();let result=raw.try_slice(0,0);raw.push(255).unwrap();match result{Ok(part)=>{i64.from(part.len())},Err(error)=>{let _=error;0}}}"#,
        r#"fn cut[origin a](raw:ref[a] Bytes)->Result[ByteView[origin a],SliceError]{raw.try_slice(0,raw.len())}
fn main()->i64{var raw=Bytes.new();let result=cut(ref raw);raw.push(255).unwrap();match result{Ok(part)=>{i64.from(part.len())},Err(error)=>{let _=error;0}}}"#,
        r#"fn main()->i64{var raw=Bytes.new();let text=match TextView.validate(raw.view()){Ok(text)=>{text},Err(error)=>{let _=error;return 0}};let part=text.slice(0,0);raw.push(255).unwrap();i64.from(part.count_scalars())}"#,
        r#"fn main()->i64{var raw=Bytes.new();let text=match TextView.validate(raw.view()){Ok(text)=>{text},Err(error)=>{let _=error;return 0}};let result=text.try_slice(0,0);raw.push(255).unwrap();match result{Ok(part)=>{i64.from(part.count_scalars())},Err(error)=>{let _=error;0}}}"#,
        r#"fn main()->i64{let result=Bytes.new().try_slice(0,0);match result{Ok(part)=>{i64.from(part.len())},Err(error)=>{let _=error;0}}}"#,
        r#"fn main()->i64{let part={let raw=Bytes.new();match raw.try_slice(0,0){Ok(part)=>{part},Err(error)=>{let _=error;return 0}}};i64.from(part.len())}"#,
        r#"fn main()->i64{var raw=Bytes.new();let parent=mut raw;let result=parent.try_slice(0,0);parent.push(255).unwrap();match result{Ok(part)=>{i64.from(part.len())},Err(error)=>{let _=error;0}}}"#,
    ] {
        assert!(
            vero::check_source(source).is_err_and(|error| error.code.starts_with('B')),
            "must preserve source loan: {source}"
        );
    }
    for source in [
        r#"fn main()->i64{let part:ByteView="é".slice(0,2);let _=part;0}"#,
        r#"fn main()->i64{let part:Result[TextView,SliceError]=b"é".try_slice(0,2);let _=part;0}"#,
        r#"fn main()->i64{let offset:i64=1;let _=b"a".try_slice(0,offset);0}"#,
        r#"fn main()->i64{let xs:List[u8]=List[_].new();let _=xs.try_slice(0,0);0}"#,
        r#"fn main()->i64{let _=SliceError.Boundary();0}"#,
    ] {
        assert_eq!(
            vero::check_source(source).err().expect("type error").code,
            "T001",
            "{source}"
        );
    }
}

#[test]
fn native_fallible_slices_check_native_bounds_then_text_endpoints() {
    let directory = Directory::new();
    let text_cases = [
        (0, 11, 1116),
        (1, 3, 1021),
        (3, 7, 1041),
        (7, 8, 1011),
        (8, 11, 1032),
        (9, 11, 1021),
        (11, 11, 1000),
        (2, 2, 2),
        (1, 2, 2),
        (2, 3, 2),
        (4, 6, 4),
        (0, 12, -1),
        (2, 12, -1),
        (4, 2, -1),
        (i64::MAX, i64::MAX, -1),
        (0, i64::MAX, -1),
        (-1, 2, -1),
        (0, -1, -1),
        (i64::MIN, i64::MIN, -1),
    ];
    let byte_cases = [
        (0, 3, 1003),
        (1, 2, 1001),
        (3, 3, 1000),
        (2, 1, -1),
        (0, 4, -1),
        (-1, -1, -1),
        (0, -1, -1),
        (i64::MAX, i64::MAX, -1),
    ];
    let calls = text_cases
        .iter()
        .map(|(start, end, _)| format!("let _=print_i64(text_outcome(text,{start},{end}))\n"))
        .chain(byte_cases.iter().map(|(start, end, _)| {
            format!("let _=print_i64(byte_outcome(b\"a\\xc0\\x80\",{start},{end}))\n")
        }))
        .collect::<String>();
    let source = format!(
        r#"
type Failure=SliceError
fn text_outcome(text:TextView,start:int,end:int)->i64{{match text.try_slice(start,end){{
    Ok(part)=>{{1000+i64.from(part.len())*10+i64.from(part.count_scalars())}},
    Err(error)=>{{match error{{Failure.Bounds=>{{-1}},Failure.Boundary(offset)=>{{i64.from(offset)}}}}}}
}}}}
fn byte_outcome(raw:ByteView,start:int,end:int)->i64{{match raw.try_slice(start,end){{
    Ok(part)=>{{1000+i64.from(part.len())}},
    Err(error)=>{{match error{{Failure.Bounds=>{{-1}},Failure.Boundary(offset)=>{{i64.from(offset)}}}}}}
}}}}
fn from_owner[origin a](raw:ref[a] Bytes)->Result[ByteView[origin a],Failure]{{raw.try_slice(0,raw.len())}}
fn validated[origin a](raw:ByteView[origin a])->TextView[origin a]{{match TextView.validate(raw){{Ok(text)=>{{text}},Err(error)=>{{let _=error;""}}}}}}
fn main()->Result[i64,SliceError]{{
    let text="Aé🌍\0é"
    {calls}
    let _=print_i64(text_outcome("pAé🌍".slice(1,8),2,3))
    let _=print_i64(text_outcome("",0,0))
    let _=print_i64(byte_outcome(b"",0,0))
    let _=print_view(text.slice(1,7).as_bytes())
    let _=print_view(b"\xc0\x80".try_slice(0,2)?)
    var raw=Bytes.new()
    raw.push(195).unwrap();raw.push(169).unwrap()
    let whole=from_owner(ref raw)?
    let part=validated(whole).try_slice(0,2)?
    let _=print_i64(i64.from(part.count_scalars()))
    raw.push(65).unwrap()
    match raw.try_slice(0,4){{Ok(part)=>{{let _=print_view(part)}},Err(error)=>{{
        raw.push(66).unwrap()
        match error{{SliceError.Bounds=>{{let _=print_i64(i64.from(raw.len()))}},SliceError.Boundary(offset)=>{{let _=offset}}}}
    }}}}
    Ok(0)
}}
"#
    );
    let binary = directory.build(&source, "slicing");
    let mut expected = text_cases
        .iter()
        .chain(byte_cases.iter())
        .map(|(_, _, outcome)| format!("{outcome}\n"))
        .collect::<String>()
        .into_bytes();
    expected.extend_from_slice("2\n1000\n1000\né🌍".as_bytes());
    expected.extend_from_slice(b"\xc0\x801\n4\n");
    expect(&Command::new(binary).output().unwrap(), 0, &expected, b"");
}

#[test]
fn native_slicing_operands_run_once_before_errors_and_traps() {
    let directory = Directory::new();
    for (expression, stdout, status, stderr) in [
        (
            "let _=mark().slice(offset(2,2),offset(3,3));0",
            "1\n2\n3\n",
            70,
            "vero trap: text slice boundary invalid\n",
        ),
        (
            "let _=mark().slice(offset(2,1),offset(3,2));0",
            "1\n2\n3\n",
            70,
            "vero trap: text slice boundary invalid\n",
        ),
        (
            "let _=mark().slice(offset(2,-1),offset(3,2));0",
            "1\n2\n3\n",
            70,
            "vero trap: slice bounds invalid\n",
        ),
        (
            "let _=mark().slice(offset(2,2),offset(3,4));0",
            "1\n2\n3\n",
            70,
            "vero trap: slice bounds invalid\n",
        ),
        (
            "let _=b\"abc\".slice(offset(2,2),offset(3,1));0",
            "2\n3\n",
            70,
            "vero trap: slice bounds invalid\n",
        ),
        (
            "let _=mark().try_slice(offset(2,2),offset(3,3))?;Ok(0)",
            "1\n2\n3\n9\n",
            1,
            "SliceError.Boundary\n",
        ),
        (
            "let _=mark().try_slice(offset(2,2),offset(3,4))?;Ok(0)",
            "1\n2\n3\n9\n",
            1,
            "SliceError.Bounds\n",
        ),
        (
            "let text=mark().slice(offset(2,1),offset(3,3));i64.from(text.count_scalars())",
            "1\n2\n3\n9\n",
            1,
            "",
        ),
    ] {
        let output = if expression.contains('?') {
            "Result[i64,SliceError]"
        } else {
            "i64"
        };
        let source = format!(
            r#"
struct Mark{{n:i64}}
impl Drop for Mark{{fn drop(self:mut Mark)->void{{let _=print_i64(self.n)}}}}
fn mark()->TextView[origin static]{{let _=print_i64(1);"Aé"}}
fn offset(mark:i64,value:int)->int{{let _=print_i64(mark);value}}
fn main()->{output}{{let _guard=Mark{{n:9}};{expression}}}
"#
        );
        let binary = directory.build(&source, "slice-order");
        let stderr = if status == 70 {
            let operation = expression
                .strip_prefix("let _=")
                .unwrap()
                .strip_suffix(";0")
                .unwrap();
            trap::message(
                &binary.with_extension("vro"),
                operation,
                stderr.strip_prefix("vero trap: ").unwrap().trim_end(),
            )
        } else {
            stderr.into()
        };
        expect(
            &Command::new(binary).output().unwrap(),
            status,
            stdout.as_bytes(),
            stderr.as_bytes(),
        );
    }
}
