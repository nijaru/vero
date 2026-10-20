mod support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn native_irrefutable_ranges_preserve_acquisition_projection_and_cleanup() {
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
struct Box[T]{item:T}
struct Trace{n:I64}
impl Drop for Trace{fn drop(self:&mut Trace)->Unit{let _=print_i64(self.n)}}
struct Frame{first:Trace,byte:U8,last:Trace}
struct Watched{byte:U8}
impl Drop for Watched{fn drop(self:&mut Watched)->Unit{let _=print_i64(I64.from(self.byte))}}
enum Event{Byte(U8),Other}
fn id[T](value:T)->T{value}
fn head(count:&mut I64)->U8{*count=*count+1;17}
fn late()->Unit{let n=7;let 0..=255=n;let _:U8=n}
fn dependent()->U8{
    let a=300
    let b=8
    let 0..=255=b
    let result:U8=match a{0..=255=>{1},_=>{b}}
    result
}
fn main()->Result[I64,IoError]{
    late()
    let -9223372036854775808..=9223372036854775807=7
    let Box{item:0..=255}=&Box{item:U8.from(6)}
    print_i64(I64.from(dependent()))?
    var count=0
    let 0..=255=head(&mut count)
    print_i64(count)?
    var value:U8=17
    let r=&mut value
    let 0..=255=&mut *r
    *r=18
    let 0..=255=r
    print_i64(I64.from(value))?
    {
        let watched=Watched{byte:U8.from(45)}
        let Watched{byte:0..=255}=&watched
        print_i64(41)?
        ()
    }
    let holder=Box{item:U8.from(9)}
    let Box{item:0..=255}=id(loop{break &holder})
    var nested=Box{item:&mut value}
    let Box{item:0..=255}=&nested
    let Box{item:0..=255}=&mut nested
    let Box{item:0..=255}=nested
    print_i64(I64.from(value))?
    var event=Event.Byte(U8.from(10))
    match &mut event{Event.Byte(0..=255)=>{()},Event.Other()=>{()}}
    match &event{Event.Byte(0..=255)=>{()},Event.Other()=>{()}}
    match event{Event.Byte(0..=255)=>{()},Event.Other()=>{()}}
    let Frame{last:_,byte:0..=255,first:kept}=Frame{
        first:Trace{n:31},byte:U8.from(7),last:Trace{n:32}
    }
    print_i64(40)?
"#,
    );
    for (name, min, max) in kinds {
        source.push_str(&format!("check_{name}({min});check_{name}({max})\n"));
    }
    source.push_str("Ok(0)}\n");
    for (name, min, max) in kinds {
        source.push_str(&format!("fn check_{name}(var value:{name})->Unit{{let {min}..={max}=value;var {min}..={max}=&value;let {min}..={max}=&mut value;let {min}..={max}=&&value}}\n"));
    }
    let formatted = vero::format_source(&source).unwrap();
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    let directory = Directory::new();
    let binary = directory.build(&formatted, "range-bindings");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"8\n1\n18\n41\n45\n18\n32\n40\n31\n",
        b"",
    );
}

#[test]
fn integer_bindings_reject_refutable_domains_invalid_bounds_and_suspended_access() {
    for (source, code, message) in [
        (
            "fn f(n:U8)->Unit{let 0..=254=n}",
            "T004",
            "entire scrutinee type",
        ),
        (
            "fn f(n:I8)->Unit{var -127..=127=n}",
            "T004",
            "entire scrutinee type",
        ),
        (
            "fn f(n:U8)->Unit{let 5..=3=n}",
            "T004",
            "entire scrutinee type",
        ),
        ("fn f()->Unit{let 7=7}", "T004", "entire scrutinee type"),
        (
            "fn f()->Unit{let 0..=255=7}",
            "T004",
            "entire scrutinee type",
        ),
        ("fn f(n:U8)->Unit{let 0..=256=n}", "T001", ""),
        ("fn f(n:U8)->Unit{let 256..=0=n}", "T001", ""),
        ("fn f(n:U8)->Unit{let -1..=255=n}", "T001", ""),
        ("fn f(n:I8)->Unit{let -129..=127=n}", "T001", ""),
        ("fn f()->Unit{let 0..=18446744073709551615=7}", "T001", ""),
        ("fn f[T](n:T)->Unit{let 0..=255=n}", "T001", ""),
        ("fn f(n:F64)->Unit{let 0..=255=n}", "T001", ""),
        ("fn f(n:Bool)->Unit{let 0..=1=n}", "T001", ""),
        (
            "struct R{n:U8};fn f(r:R)->Unit{let R{n:0..=254}=r}",
            "T004",
            "entire scrutinee type",
        ),
        (
            "struct R{n:U8};fn f(n:Result[R,I64])->Unit{match n{Ok(R{n:0..=9})=>{()},_=>{()}}}",
            "T010",
            "refutable integer subpatterns",
        ),
        (
            "fn f()->Unit{var n:U8=7;let r=&mut n;let 0..=255=r;let again=r}",
            "B001",
            "",
        ),
        (
            "fn f()->Unit{var n:U8=7;let r=&mut n;let child=&*r;let 0..=255=r;let _=*child}",
            "B002",
            "",
        ),
        (
            "struct R{n:U8};impl Drop for R{fn drop(self:&mut R)->Unit{}};fn f(r:R)->Unit{let R{n:0..=255}=r}",
            "B001",
            "custom Drop",
        ),
        ("fn f(n:U8)->Unit{let 0..=n=n}", "parse", "integer literal"),
        ("fn f(n:U8)->Unit{let ..=255=n}", "parse", ""),
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
        assert!(error.message.contains(message), "{source}\n{error:?}");
    }
    // Even a range with negative endpoints must remain a pattern, not an
    // expression subtraction, when formatting rejected-but-parseable source.
    let source = "fn f(n:I8)->Unit{let -128..=-1=n}";
    let formatted = vero::format_source(source).unwrap();
    assert_eq!(
        check_source(&formatted)
            .err()
            .expect("refutable range")
            .code,
        "T004"
    );
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
}
