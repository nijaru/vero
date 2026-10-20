mod support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn native_scalar_payload_tests_select_before_transfer_and_cleanup() {
    let kinds = [
        ("I8", i8::MIN as i128, i8::MAX as i128),
        ("I16", i16::MIN as i128, i16::MAX as i128),
        ("I32", i32::MIN as i128, i32::MAX as i128),
        ("I64", i64::MIN as i128, i64::MAX as i128),
        ("U8", 0, u8::MAX as i128),
        ("U16", 0, u16::MAX as i128),
        ("U32", 0, u32::MAX as i128),
        ("U64", 0, u64::MAX as i128),
    ];
    let mut source = String::from(
        r#"
struct Trace{n:I64}
impl Drop for Trace{fn drop(self:&mut Trace)->Unit{let _=print_i64(self.n)}}
enum Event['a]{Byte(&'a mut U8),Other(Trace)}
enum Choice[T]{Empty,Value(T)}
fn root_remaining(flag:Bool)->U8{
    let n=8
    let value=if flag{Choice.Empty()}else{Choice.Value(n)}
    match value{Choice.Value(0..=255)=>{1},Choice.Value(_)=>{2},_=>{n}}
}
fn head['a](count:&mut I64,byte:&'a mut U8)->Event['a]{*count=*count+1;Event.Byte(byte)}
fn choose[T](value:Result[U8,T],fallback:T)->T{
    match value{Ok(0..=9)=>{fallback},Ok(_)=>{fallback},Err(owned)=>{owned}}
}
fn make[T](value:T)->Result[T,Never]{Ok(value)}
fn first_whole()->U8{
    let value=7
    match make(value){Ok(item)=>{item},Ok(0)=>{99},Err(_)=>{loop{}}}
}
fn dependent()->U8{
    let a=300
    let b=8
    let _=match make(b){Ok(0..=255)=>{()},Ok(_)=>{()},Err(_)=>{loop{}}}
    let result:U8=match make(a){Ok(0..=255)=>{1},Ok(_)=>{b},Err(_)=>{loop{}}}
    result
}
fn escaping()->U8{
    let a=300
    let b=8
    let result=loop{match make(a){Ok(0..=255)=>{()},Ok(_)=>{break b},Err(_)=>{loop{}}}}
    let _=match make(result){Ok(0..=255)=>{()},Ok(_)=>{()},Err(_)=>{loop{}}}
    result
}
fn defaults(flag:Bool)->I64{
    let value=if flag{Ok(7)}else{Err(8)}
    match value{
        Ok(-9223372036854775808..=9223372036854775807)=>{1},Ok(_)=>{false},
        Err(-9223372036854775808..=9223372036854775807)=>{2},Err(_)=>{true}
    }
}
fn bools(value:Result[Bool,I64])->I64{
    match value{Ok(true)=>{1},Ok(false)=>{2},Err(_)=>{3}}
}
fn intervals(value:Result[U8,I64])->I64{
    match value{Ok(8..=3)=>{false},Ok(0..=9)=>{1},Ok(5..=19)=>{2},Ok(20..=255)=>{3},Err(_)=>{4},_=>{true}}
}
fn main()->Result[I64,IoError]{
    print_i64(I64.from(root_remaining(true)))?
    print_i64(I64.from(root_remaining(false)))?
    print_i64(I64.from(first_whole()))?
    print_i64(I64.from(dependent()))?
    print_i64(I64.from(escaping()))?
    print_i64(defaults(true))?;print_i64(defaults(false))?
    print_i64(bools(Ok(true)))?;print_i64(bools(Ok(false)))?;print_i64(bools(Err(0)))?
    var errors=0
    var index=0
    while index<256{
        let expected=if index<10{1}else{if index<20{2}else{3}}
        if intervals(Ok(U8.from(index)))!=expected{errors=errors+1}
        index=index+1
    }
    print_i64(errors)?
    var byte:U8=40
    var count=0
    let selected=match head(&mut count,&mut byte){
        Event.Byte(0..=9)=>{0},
        Event.Byte(var descriptor)=>{*descriptor=41;I64.from(*descriptor)},
        Event.Other(owner)=>{owner.n}
    }
    print_i64(selected)?;print_i64(count)?;print_i64(I64.from(byte))?
    let other:Event['static]=Event.Other(Trace{n:51})
    let result=match other{Event.Byte(0..=9)=>{0},rest=>{let _=rest;52}}
    print_i64(result)?
    let first=choose(Ok(U8.from(7)),Trace{n:61});let _=first
    let second=choose(Ok(U8.from(20)),Trace{n:62});let _=second
    let third=choose(Err(Trace{n:63}),Trace{n:64});let _=third
    var flag=true
    let descriptor=&mut flag
    let event:Result[&mut Bool,I64]=Ok(&mut *descriptor)
    let _=match &event{Ok(false)=>{0},Ok(true)=>{1},Err(_)=>{2}}
    let _=match event{Ok(false)=>{0},Ok(value)=>{*value=false;1},Err(_)=>{2}}
    print_i64(if *descriptor{1}else{0})?
"#,
    );
    for (name, min, max) in kinds {
        source.push_str(&format!(
            "print_i64(edge_{name}(Ok({min})))?;print_i64(edge_{name}(Ok({max})))?\n"
        ));
    }
    source.push_str("Ok(0)}\n");
    for (name, min, max) in kinds {
        source.push_str(&format!("fn edge_{name}(value:Result[{name},I64])->I64{{match value{{Ok({min})=>{{1}},Ok({min}..={max})=>{{2}},Err(_)=>{{3}}}}}}\n"));
    }
    let formatted = vero::format_source(&source).unwrap();
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    let directory = Directory::new();
    let binary = directory.build(&formatted, "payload-patterns");
    let mut output =
        String::from("8\n1\n7\n8\n8\n1\n2\n1\n2\n3\n0\n41\n1\n41\n51\n52\n61\n62\n64\n63\n0\n");
    for _ in kinds {
        output.push_str("1\n2\n");
    }
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        output.as_bytes(),
        b"",
    );
}

#[test]
fn scalar_payload_patterns_check_domains_coverage_and_remaining_limits() {
    for (source, code) in [
        (
            "fn f(value:Result[U8,I64])->I64{match value{Ok(0..=254)=>{1},Err(_)=>{2}}}",
            "T004",
        ),
        (
            "fn f(value:Result[Bool,I64])->I64{match value{Ok(true)=>{1},Err(_)=>{2}}}",
            "T004",
        ),
        (
            "fn f(value:Result[Bool,I64])->I64{match value{Ok(true)=>{1},Ok(true)=>{2},_=>{3}}}",
            "T004",
        ),
        (
            "fn f(value:Result[U8,I64])->I64{match value{Ok(0..=256)=>{1},_=>{2}}}",
            "T001",
        ),
        (
            "fn f(value:Result[U8,I64])->I64{match value{Ok(300..=200)=>{1},_=>{2}}}",
            "T001",
        ),
        (
            "fn f(value:Result[F64,I64])->I64{match value{Ok(0)=>{1},_=>{2}}}",
            "T001",
        ),
        (
            "fn f[T](value:Result[T,I64])->I64{match value{Ok(0..=255)=>{1},_=>{2}}}",
            "T001",
        ),
        (
            "fn f(value:Result[U8,I64])->I64{match value{Ok(true)=>{1},_=>{2}}}",
            "T001",
        ),
        ("fn f()->Unit{let true=true}", "T004"),
        (
            "struct R{n:U8};fn f(value:Result[R,I64])->I64{match value{Ok(R{n:0..=9})=>{1},_=>{2}}}",
            "T010",
        ),
        (
            "fn f(value:Result[U8,I64])->I64{match value{Ok(8..=3)=>{missing},_=>{2}}}",
            "N002",
        ),
        (
            "fn f(value:Result[U8,I64])->I64{match value{Ok(0..=255)=>{1},Ok(_)=>{missing},Err(_)=>{2}}}",
            "N002",
        ),
        (
            "fn f()->Unit{var n:U8=7;let r=&mut n;let value:Result[&mut U8,I64]=Ok(r);let _=match value{Ok(0..=9)=>{0},_=>{1}};let again=value}",
            "B001",
        ),
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
    }
}
