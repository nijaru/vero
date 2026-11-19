use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn native_integer_patterns_cover_all_widths_and_first_match_intervals() {
    let kinds = [
        ("I8", i8::MIN as i128, i8::MAX as i128),
        ("I16", i16::MIN as i128, i16::MAX as i128),
        ("I32", i32::MIN as i128, i32::MAX as i128),
        ("I64", i64::MIN as i128, i64::MAX as i128),
        ("U8", 0, u8::MAX as i128),
        ("U16", 0, u16::MAX as i128),
        ("U32", 0, u32::MAX as i128),
        ("U64", 0, u64::MAX as i128),
        ("int", i64::MIN as i128, i64::MAX as i128),
        ("uint", 0, u64::MAX as i128),
    ];
    let mut source = String::from(
        r#"
struct Trace{n:I64}
impl Drop for Trace{fn drop(self:&mut Trace)->void{let _=print_i64(self.n)}}
fn choose[T](n:U8,left:T,right:T)->T{match n{0..=9=>{left},_=>{right}}}
fn nibble(n:U8)->I64{match n{5..=3=>{true},0..=9=>{1},10..=15=>{2},0..=255=>{3},_=>{false}}}
fn middle(n:U8)->I64{match n{64..=191=>{1},128..=255=>{2},0..=127=>{3}}}
fn signed(n:I8)->I64{match n{-128..=-65=>{1},-64..=-1=>{2},0=>{3},1..=63=>{4},64..=127=>{5}}}
fn whole()->U8{match 7{x=>{x}}}
fn whole_float()->F32{match 7.0{x=>{x}}}
fn deferred_break()->U8{
    let a=300
    let b=8
    let _=match b{0..=255=>{()},_=>{()}}
    loop{match a{0..=255=>{()},_=>{break b}}}
}
fn late_break()->U8{
    let a=300
    let b=8
    let c=9
    let _=match c{0..=255=>{()},_=>{()}}
    let result=loop{
        match a{0..=255=>{()},_=>{break b}}
        break c
    }
    result
}
fn provisional_loop()->U8{
    let a=300
    let b=8
    let c=loop{match a{0..=255=>{()},_=>{break b}}}
    let _=match c{0..=255=>{()},_=>{()}}
    c
}
fn admitted_break()->U8{
    let a=8
    let c=loop{match a{0..=255=>{break a},_=>{break a}}}
    c
}
fn contextual()->U8{match 7{0=>{1},_=>{2}}}
fn dependent()->U8{
    let a=300
    let b=8
    let _=match b{0..=255=>{()},_=>{()}}
    let result:U8=match a{0..=255=>{1},_=>{b}}
    result
}
fn cycle_context()->int{
    let a=300
    let b=301
    let c=8
    let _=match c{0..=255=>{()},_=>{()}}
    let x=match a{0..=255=>{0},_=>{b}}
    let y=match b{0..=255=>{0},_=>{a}}
    let z:U8=match a{0..=255=>{0},_=>{c}}
    x+y+int.from(z)
}
fn head(counter:&mut I64)->U8{deref counter=deref counter+1;11}
fn main()->Result[I64,IoError]{
    var failures=0
    var index=0
    while index<256{
        let byte=U8.from(index)
        let expected=if index<=9{1}else{if index<=15{2}else{3}}
        if nibble(byte)!=expected{failures=failures+1}
        let expected=if index<64{3}else{if index<192{1}else{2}}
        if middle(byte)!=expected{failures=failures+1}
        let value=I8.from(index-128)
        let expected=if index<64{1}else{if index<128{2}else{if index==128{3}else{if index<192{4}else{5}}}}
        if signed(value)!=expected{failures=failures+1}
        index=index+1
    }
    print_i64(failures)?
    print_i64(I64.from(whole()))?
    print_i64(if whole_float()==7.0{7}else{0})?
    print_i64(I64.from(deferred_break()))?
    print_i64(I64.from(late_break()))?
    print_i64(I64.from(provisional_loop()))?
    print_i64(I64.from(admitted_break()))?
    print_i64(I64.from(contextual()))?
    print_i64(I64.from(dependent()))?
    print_int(cycle_context())?
    var counter=0
    print_i64(match head(&mut counter){0=>{0},10..=12=>{7},_=>{9}})?
    print_i64(counter)?
    var byte:U8=17
    {
        var inner=&mut byte
        let outer=&mut inner
        match outer{0..=9=>{()},remaining=>{deref deref remaining=23;()}}
    }
    print_i64(match &byte{0x00..=0b1111=>{0},remaining=>{I64.from(deref remaining)}})?
    let n=7
    let late=match n{0..=255=>{29},_=>{true}}
    let fixed:U8=n
    print_i64(late+I64.from(fixed))?
    print_i64(match 7{-9223372036854775808..=9223372036854775807=>{31},_=>{true}})?
    {
        let winner=choose[Trace](3,Trace{n:41},Trace{n:43})
        print_i64(winner.n)?
    }
"#,
    );
    let mut expected =
        String::from("0\n7\n7\n8\n8\n8\n8\n2\n8\n609\n7\n1\n23\n36\n31\n43\n41\n41\n");
    for (name, min, max) in kinds {
        let middle = if min < 0 { -1 } else { max / 2 };
        source.push_str(&format!(
            "print_i64(edge_{name}({min}))?\nprint_i64(edge_{name}({middle}))?\nprint_i64(edge_{name}({next}))?\nprint_i64(edge_{name}({max}))?\n",
            next = middle + 1,
        ));
        expected.push_str("1\n1\n2\n2\n");
    }
    source.push_str("Ok(0)\n}\n");
    for (name, min, max) in kinds {
        let middle = if min < 0 { -1 } else { max / 2 };
        let fallback = if matches!(name, "int" | "uint") {
            ",_=>{3}"
        } else {
            ""
        };
        source.push_str(&format!("fn edge_{name}(n:{name})->I64{{match n{{{min}..={middle}=>{{1}},{next}..={max}=>{{2}}{fallback}}}}}\n", next=middle+1));
    }
    let formatted = vero::format_source(&source).unwrap();
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    let directory = Directory::new();
    let binary = directory.build(&formatted, "integer-patterns");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        expected.as_bytes(),
        b"",
    );
}

#[test]
fn integer_patterns_validate_domain_coverage_bounds_and_reference_acquisition() {
    for (source, code) in [
        ("fn f(n:U8)->I64{match n{0..=254=>{1}}}", "T004"),
        (
            "fn f(n:I8)->I64{match n{-128..=-1=>{1},1..=127=>{2}}}",
            "T004",
        ),
        ("fn f(n:U8)->I64{match n{0..=256=>{1},_=>{2}}}", "T001"),
        ("fn f(n:U8)->I64{match n{-1=>{1},_=>{2}}}", "T001"),
        ("fn f(n:I8)->I64{match n{-129..=127=>{1},_=>{2}}}", "T001"),
        ("fn f(n:I8)->I64{match n{128..=1=>{1},_=>{2}}}", "T001"),
        ("fn f()->I64{match 1{0..=255=>{1},_=>{true}}}", "T001"),
        (
            "fn f()->I64{match 18446744073709551615{0..=18446744073709551615=>{1},_=>{2}}}",
            "T001",
        ),
        (
            "fn f(n:U64)->I64{match n{18446744073709551616=>{1},_=>{2}}}",
            "T001",
        ),
        ("fn f(n:F64)->I64{match n{1=>{1},_=>{2}}}", "T001"),
        ("fn f(n:Bool)->I64{match n{0..=1=>{1},_=>{2}}}", "T001"),
        ("fn f[T](n:T)->I64{match n{0=>{1},_=>{2}}}", "T001"),
        (
            "fn f(n:U8)->I64{match n{0..=255=>{1},_=>{missing}}}",
            "N002",
        ),
        ("fn f(n:U8)->I64{match n{5..=3=>{missing},_=>{2}}}", "N002"),
        ("fn f(n:U8)->I64{match n{_=>{1},0=>{2}}}", "T004"),
        (
            "fn f()->I64{var n:U8=5;let r=&mut n;match r{0..=9=>{()},_=>{()}};let again=r;0}",
            "B001",
        ),
        (
            "fn f()->I64{let n:U8=5;match &n{0..=9=>{()},var r=>{deref r=3;()}};0}",
            "B004",
        ),
        ("fn f(n:U8)->I64{match n{0..=>{1},_=>{2}}}", "parse"),
        ("fn f(n:U8)->I64{match n{0..= =>{1},_=>{2}}}", "parse"),
        ("fn f(n:F64)->I64{match n{0.0..=9.0=>{1},_=>{2}}}", "parse"),
        ("fn f(n:U8)->I64{match n{..=9=>{1},_=>{2}}}", "parse"),
        ("fn f(n:U8)->I64{match n{0..=n=>{1},_=>{2}}}", "parse"),
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
    }
}
