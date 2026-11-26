use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn native_irrefutable_ranges_preserve_acquisition_projection_and_cleanup() {
    let kinds = [
        ("i8", i8::MIN as i128, i8::MAX as i128),
        ("i16", i16::MIN as i128, i16::MAX as i128),
        ("i32", i32::MIN as i128, i32::MAX as i128),
        ("i64", i64::MIN as i128, i64::MAX as i128),
        ("u8", 0, u8::MAX as i128),
        ("u16", 0, u16::MAX as i128),
        ("u32", 0, u32::MAX as i128),
        ("u64", 0, u64::MAX as i128),
    ];
    let mut source = String::from(
        r#"
struct Box[T]{item:T}
struct Trace{n:i64}
impl Drop for Trace{fn drop(self:mut Trace)->void{let _=print_i64(self.n)}}
struct Frame{first:Trace,byte:u8,last:Trace}
struct Watched{byte:u8}
impl Drop for Watched{fn drop(self:mut Watched)->void{let _=print_i64(i64.from(self.byte))}}
enum Event{Byte(u8),Other}
fn id[T](value:T)->T{value}
fn head(count:mut i64)->u8{deref count=deref count+1;17}
fn late()->void{let n=7;let 0..=255=n;let _:u8=n}
fn dependent()->u8{
    let a=300
    let b=8
    let 0..=255=b
    let result:u8=match a{0..=255=>{1},_=>{b}}
    result
}
fn main()->Result[i64,IoError]{
    late()
    let -9223372036854775808..=9223372036854775807=i64.from(7)
    let Box{item:0..=255}=ref Box{item:u8.from(6)}
    print_i64(i64.from(dependent()))?
    var count=0
    let 0..=255=head(mut count)
    print_i64(count)?
    var value:u8=17
    let r=mut value
    let 0..=255=mut deref r
    deref r=18
    let 0..=255=r
    print_i64(i64.from(value))?
    {
        let watched=Watched{byte:u8.from(45)}
        let Watched{byte:0..=255}=ref watched
        print_i64(41)?
        ()
    }
    let holder=Box{item:u8.from(9)}
    let Box{item:0..=255}=id(loop{break ref holder})
    var nested=Box{item:mut value}
    let Box{item:0..=255}=ref nested
    let Box{item:0..=255}=mut nested
    let Box{item:0..=255}=nested
    print_i64(i64.from(value))?
    var event=Event.Byte(u8.from(10))
    match mut event{Event.Byte(0..=255)=>{()},Event.Other()=>{()}}
    match ref event{Event.Byte(0..=255)=>{()},Event.Other()=>{()}}
    match event{Event.Byte(0..=255)=>{()},Event.Other()=>{()}}
    let Frame{last:_,byte:0..=255,first:kept}=Frame{
        first:Trace{n:31},byte:u8.from(7),last:Trace{n:32}
    }
    print_i64(40)?
"#,
    );
    for (name, min, max) in kinds {
        source.push_str(&format!("check_{name}({min});check_{name}({max})\n"));
    }
    source.push_str("Ok(0)}\n");
    for (name, min, max) in kinds {
        source.push_str(&format!("fn check_{name}(var value:{name})->void{{let {min}..={max}=value;var {min}..={max}=ref value;let {min}..={max}=mut value;let {min}..={max}=ref ref value}}\n"));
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
            "fn f(n:u8)->void{let 0..=254=n}",
            "T004",
            "entire scrutinee type",
        ),
        (
            "fn f(n:i8)->void{var -127..=127=n}",
            "T004",
            "entire scrutinee type",
        ),
        (
            "fn f(n:u8)->void{let 5..=3=n}",
            "T004",
            "entire scrutinee type",
        ),
        ("fn f()->void{let 7=7}", "T004", "entire scrutinee type"),
        (
            "fn f()->void{let 0..=255=7}",
            "T004",
            "entire scrutinee type",
        ),
        ("fn f(n:u8)->void{let 0..=256=n}", "T001", ""),
        ("fn f(n:u8)->void{let 256..=0=n}", "T001", ""),
        ("fn f(n:u8)->void{let -1..=255=n}", "T001", ""),
        ("fn f(n:i8)->void{let -129..=127=n}", "T001", ""),
        ("fn f()->void{let 0..=18446744073709551615=7}", "T001", ""),
        ("fn f[T](n:T)->void{let 0..=255=n}", "T001", ""),
        ("fn f(n:f64)->void{let 0..=255=n}", "T001", ""),
        ("fn f(n:bool)->void{let 0..=1=n}", "T001", ""),
        (
            "struct R{n:u8};fn f(r:R)->void{let R{n:0..=254}=r}",
            "T004",
            "entire scrutinee type",
        ),
        (
            "fn f()->void{var n:u8=7;let r=mut n;let 0..=255=r;let again=r}",
            "B001",
            "",
        ),
        (
            "fn f()->void{var n:u8=7;let r=mut n;let child=ref deref r;let 0..=255=r;let _=deref child}",
            "B002",
            "",
        ),
        (
            "struct R{n:u8,payload:Bytes};impl Drop for R{fn drop(self:mut R)->void{}};fn f(r:R)->void{let R{n:0..=255,payload}=r}",
            "B001",
            "custom Drop",
        ),
        ("fn f(n:u8)->void{let 0..=n=n}", "parse", "integer literal"),
        ("fn f(n:u8)->void{let ..=255=n}", "parse", ""),
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
        assert!(error.message.contains(message), "{source}\n{error:?}");
    }
    // Even a range with negative endpoints must remain a pattern, not an
    // expression subtraction, when formatting rejected-but-parseable source.
    let source = "fn f(n:i8)->void{let -128..=-1=n}";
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
