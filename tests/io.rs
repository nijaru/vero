mod support;

use std::process::Command;
use support::{Directory, expect};

#[test]
fn io_numeric_signatures_require_explicit_signed_conversion() {
    for body in [
        "let index:U64=18446744073709551615;let _=argument(index)",
        "let limit:U64=18446744073709551615;let _=read_file(b\"missing\",limit)",
        "let _=print_u64(18446744073709551615)",
        "let source:I64=-1;let _=argument(U64.from(source))",
        "let source:I64=-1;let _=read_file(b\"missing\",U64.from(source))",
    ] {
        vero::check_source(&format!("fn main()->Unit{{{body};()}}")).unwrap();
    }
    for body in [
        "let _=argument(-1)",
        "let _=read_file(b\"missing\",-1)",
        "let source:I64=1;let _=argument(source)",
        "let source:I64=1;let _=read_file(b\"missing\",source)",
        "let source:I64=1;let _=print_u64(source)",
        "let source:U64=1;let _=print_i64(source)",
    ] {
        let error = vero::check_source(&format!("fn main()->Unit{{{body};()}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted: {body}"));
        assert_eq!(error.code, "T001", "{}: {body}", error.message);
    }
}

#[test]
fn native_high_io_bounds_and_unsigned_decimal_output() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
fn io_code(error:IoError)->I64{match error{
    IoError.Argument=>{1},IoError.Open=>{2},IoError.Read=>{3},IoError.TooLarge=>{4},IoError.Write=>{5}
}}
fn rejected(n:U64)->Result[Unit,IoError]{
    match move argument(n){Ok(bytes)=>{return Err(IoError.Read)},Err(error)=>{
        if io_code(error)!=1{return Err(error)}
    }}
    match move read_file(b"missing\0path",n){Ok(bytes)=>{return Err(IoError.Read)},Err(error)=>{
        if io_code(error)!=4{return Err(error)}
    }}
    print_u64(n)?
    Ok(())
}
fn marked(n:U64)->U64{let _=print_i64(-1);n}
fn main()->Result[I64,IoError]{
    let delta=argument(1)?.len()
    rejected(9223372036854775808-delta)?
    rejected(18446744073709551615-delta)?
    print_u64(marked(0))?
    print_i64(-9223372036854775808)?
    print_i64(9223372036854775807)?
    Ok(0)
}"#,
        "io-bounds",
    );
    for (argument, expected) in [
        ("", b"9223372036854775808\n18446744073709551615\n-1\n0\n-9223372036854775808\n9223372036854775807\n".as_slice()),
        ("x", b"9223372036854775807\n18446744073709551614\n-1\n0\n-9223372036854775808\n9223372036854775807\n".as_slice()),
    ] {
        expect(&Command::new(&binary).arg(argument).output().unwrap(), 0, expected, b"");
    }
    let (reader, writer) = std::os::unix::net::UnixStream::pair().unwrap();
    drop(reader);
    expect(
        &Command::new(&binary)
            .arg("")
            .stdout(std::os::fd::OwnedFd::from(writer))
            .output()
            .unwrap(),
        1,
        b"",
        b"IoError.Write\n",
    );
}

#[test]
fn native_negative_dynamic_io_inputs_fail_checked_conversion() {
    let directory = Directory::new();
    for operation in ["argument(index)", "read_file(b\"missing\",index)"] {
        let binary = directory.build(
            &format!(
                r#"
fn checked(n:I64)->Result[Unit,NumericError]{{
    let index=U64.try_from(n)?
    let _={operation}
    Ok(())
}}
fn main()->Result[I64,IoError]{{
    let n=I64.from(argument(1)?.len())-1
    match checked(n){{Ok(_)=>{{print_view(b"accepted")?}},Err(error)=>{{
        match error{{
            NumericError.OutOfRange=>{{print_view(b"negative")?}},
            NumericError.Overflow=>{{return Ok(99)}},NumericError.ZeroDivisor=>{{return Ok(99)}},
            NumericError.InvalidShift=>{{return Ok(99)}},NumericError.Inexact=>{{return Ok(99)}}
        }}
    }}}}
    Ok(0)
}}"#
            ),
            "io-conversion",
        );
        for (argument, expected) in [("", b"negative".as_slice()), ("x", b"accepted".as_slice())] {
            expect(
                &Command::new(&binary).arg(argument).output().unwrap(),
                0,
                expected,
                b"",
            );
        }
    }
}
