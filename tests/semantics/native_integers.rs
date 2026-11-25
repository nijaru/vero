use crate::support::{Directory, expect, trap};
use std::process::Command;
use vero::check_source;

#[test]
fn native_integer_identity_composes_without_implicit_fixed_width_conversion() {
    for source in [
        "fn f(n:int)->int{n}\nfn main()->I64{let n=7;I64.from(f(n))}",
        "fn f(n:uint)->uint{n}\nfn main()->I64{let n=7;I64.from(f(n))}",
        "type Count=int\nstruct Item{offset:Count,bits:uint}\nfn main()->I64{let x=Item{offset:-1,bits:uint.MAX};I64.from(x.offset)}",
        "fn id[T](value:T)->T{value}\nfn main()->I64{let f:fnptr(int)->int=id;I64.from(f(7))}",
        "fn change(n:mut int)->void{deref n=deref n+1}\nfn main()->I64{var n:int=0;change(mut n);I64.from(n)}",
        "fn main()->I64{let n:int=int.MIN;match n{-9223372036854775808..=-1=>{0},0..=9223372036854775807=>{1},_=>{2}}}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
        let formatted = vero::format_source(source).unwrap();
        check_source(&formatted).unwrap();
    }
    for source in [
        "fn main()->I64{let n:int=1;let _:I64=n;0}",
        "fn main()->I64{let n:uint=1;let _:U64=n;0}",
        "fn main()->I64{let n:int=1;let m:I64=1;let _=n+m;0}",
        "fn main()->I64{let n:uint=1;let m:U64=1;let _=n==m;0}",
        "fn main()->I64{let n:uint=0;let _=-n;0}",
        "fn main()->I64{let n:int=1;let _=print_i64(n);0}",
        "fn main()->I64{let n:I64=1;let _=print_int(n);0}",
        "fn main()->I64{let _:int=b'A';0}",
        "fn id(n:I64)->I64{n}\nfn main()->I64{let f:fnptr(int)->int=id;0}",
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, "T001", "{source}\n{error:?}");
    }
}

#[test]
fn native_size_patterns_require_portable_catchalls() {
    for source in [
        "fn bad(n:int)->I64{match n{-9223372036854775808..=9223372036854775807=>{0}}}",
        "fn bad(n:ref uint)->I64{match n{0..=18446744073709551615=>{0}}}",
        "fn bad()->I64{match 1{-9223372036854775808..=9223372036854775807=>{0}}}",
        "fn bad(n:int)->I64{let -9223372036854775808..=9223372036854775807=n;0}",
        "struct R{n:int}\nfn bad(r:R)->I64{let R{n:-9223372036854775808..=9223372036854775807}=r;0}",
        "fn bad(n:Result[int,Never])->I64{match n{Ok(-9223372036854775808..=9223372036854775807)=>{0}}}",
        "struct R{n:int,flag:Bool}\nfn bad(r:R)->I64{match r{R{n:-9223372036854775808..=9223372036854775807,flag:false}=>{0},R{n:_,flag:true}=>{1}}}",
        "fn bad(n:int)->I64{match n{-9223372036854775808..=9223372036854775807=>{0},_ if true=>{1}}}",
        "struct R{x:int,y:int}\nfn bad(r:R)->I64{match r{R{x:-9223372036854775808..=9223372036854775807,y:_}=>{0},R{x:_,y:-9223372036854775808..=9223372036854775807}=>{1}}}",
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("native range supplied portable exhaustiveness: {source}"));
        assert_eq!(error.code, "T004", "{source}\n{error:?}");
    }
    for source in [
        "fn good(n:int)->I64{match n{-9223372036854775808..=9223372036854775807=>{0},_=>{1}}}",
        "fn good(n:Result[int,Never])->I64{match n{Ok(-9223372036854775808..=9223372036854775807)=>{0},Ok(_)=>{1}}}",
        "fn good(n:int)->I64{let -9223372036854775808..=9223372036854775807=n else{return 1};0}",
        "fn good(n:int)->I64{let (-9223372036854775808..=9223372036854775807 | _)=n;0}",
        "struct R{x:int,y:int}\nfn good(r:R)->I64{match r{R{x:-9223372036854775808..=9223372036854775807,y:_}=>{0},R{x:_,y:-9223372036854775808..=9223372036854775807}=>{1},R{x:_,y:_}=>{2}}}",
        "enum Empty{}\nstruct Dead{n:int,empty:Empty}\nenum E{Live,Dead(Dead)}\nfn good(e:E)->I64{match e{E.Dead(Dead{n:-9223372036854775808..=9223372036854775807,empty:_})=>{0},E.Live()=>{1}}}",
        "struct R{value:Result[int,Never]}\nfn good(r:R)->I64{match r{R{value:Ok(-9223372036854775808..=9223372036854775807)}=>{0},R{value:Ok(_)}=>{1}}}",
        "struct R{n:int,flag:Bool}\nfn good(r:R)->I64{match r{R{n:-9223372036854775808..=9223372036854775807,flag:false}|R{n:_,flag:false}=>{0},R{n:_,flag:true}=>{1}}}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
}

#[test]
fn portable_irrefutability_does_not_invent_target_failure_or_retry_worlds() {
    let native = check_source("fn f(n:int)->I64{let result=loop{let -9223372036854775808..=9223372036854775807=n else{break true};break 7};result}").unwrap();
    assert!(
        native
            .warnings()
            .iter()
            .all(|warning| warning.code != "W002")
    );
    let fixed = check_source(
        "fn f(n:I64)->I64{let -9223372036854775808..=9223372036854775807=n else{return 1};0}",
    )
    .unwrap();
    assert!(
        fixed
            .warnings()
            .iter()
            .any(|warning| warning.code == "W002")
    );
    let prefix = "struct Ticket{};fn test(t:Ticket)->Bool{false};";
    for source in [
        "fn f(n:int,t:Ticket)->I64{match n{-9223372036854775808..=9223372036854775807=>{0},_ if test(t)=>{1},_=>{2}}}",
        "fn f(n:int,t:Ticket)->I64{match n{0|1 if test(t)=>{0},_=>{1}}}",
    ] {
        check_source(&format!("{prefix}{source}")).unwrap();
    }
    let error = check_source(&format!(
        "{prefix}fn f(n:int,t:Ticket)->I64{{match n{{0|0 if test(t)=>{{0}},_=>{{1}}}}}}"
    ))
    .err()
    .expect("overlapping native guards moved the ticket twice");
    assert_eq!(error.code, "B001", "{error:?}");
}

#[test]
fn native_integer_printing_and_source_defaulted_conversion_preserve_bounds() {
    let directory = Directory::new();
    let binary = directory.build(r#"
fn error_code(error:NumericError)->int{
    match error{NumericError.OutOfRange=>{1},NumericError.Overflow=>{2},NumericError.ZeroDivisor=>{3},NumericError.InvalidShift=>{4},NumericError.Inexact=>{5}}
}
fn main()->Result[void,IoError]{
    print_int(int.MIN)?
    print_int(int.MAX)?
    print_uint(uint.MAX)?
    print_int(match uint.try_from(1<<63){Ok(_)=>{99},Err(error)=>{error_code(error)}})?
    print_int(match int.try_from(uint.MAX){Ok(_)=>{99},Err(error)=>{error_code(error)}})?
    print_int(int.saturating_from(uint.MAX))?
    print_uint(uint.wrapping_from(-1))?
    print_int(int.from_trunc(-1.5))?
    print_uint(uint.from_trunc(-0.5))?
    Ok(())
}
"#, "native-bounds");
    expect(&Command::new(binary).output().unwrap(), 0,
        b"-9223372036854775808\n9223372036854775807\n18446744073709551615\n1\n1\n9223372036854775807\n18446744073709551615\n-1\n0\n", b"");
}

#[test]
fn native_integer_traps_are_checked_before_poison_or_later_effects() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"import std.process

fn main()->Result[void,IoError]{
    let mode=int.from(process.args().get(0).ok_or(IoError.Argument)?.len())
    print_view(b"A")?
    if mode==1{let _=int.MAX+mode}
    if mode==2{let _=uint.MAX+uint.from(mode-1)}
    if mode==3{let _=int.MIN/(mode-4)}
    if mode==4{let _=int.from(1)<<(mode+60)}
    if mode==5{let _=uint.from(-mode)}
    if mode==6{let _=uint.from(1)<<(-mode)}
    print_view(b"B")?
    Ok(())
}
"#,
        "native-traps",
    );
    for (index, (operation, message)) in [
        (
            "int.MAX+mode",
            "integer arithmetic overflow or zero divisor",
        ),
        (
            "uint.MAX+uint.from(mode-1)",
            "integer arithmetic overflow or zero divisor",
        ),
        (
            "int.MIN/(mode-4)",
            "integer arithmetic overflow or zero divisor",
        ),
        (
            "int.from(1)<<(mode+60)",
            "shift count outside the integer width",
        ),
        (
            "uint.from(-mode)",
            "integer conversion outside the destination range",
        ),
        (
            "uint.from(1)<<(-mode)",
            "shift count outside the integer width",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let output = Command::new(&binary)
            .arg("x".repeat(index + 1))
            .output()
            .unwrap();
        expect(
            &output,
            70,
            b"A",
            trap::message(&binary.with_extension("vro"), operation, message).as_bytes(),
        );
    }
}
