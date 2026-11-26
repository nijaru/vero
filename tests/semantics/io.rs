use crate::support;

use std::process::Command;
use support::{Directory, expect};

#[test]
fn io_numeric_signatures_distinguish_native_counts_from_fixed_widths() {
    for body in [
        "let index:int=-1;let _=process.args().get(index)",
        "let limit:int=-1;let _=read_file(b\"missing\",limit)",
        "let _=print_u64(18446744073709551615)",
        "let source:i64=-1;let _=process.args().get(int.from(source))",
        "let source:i64=-1;let _=read_file(b\"missing\",int.from(source))",
    ] {
        vero::check_source(&format!("import std.process\nfn main()->void{{{body};()}}")).unwrap();
    }
    for body in [
        "let index:u64=1;let _=process.args().get(index)",
        "let limit:u64=1;let _=read_file(b\"missing\",limit)",
        "let source:i64=1;let _=process.args().get(source)",
        "let source:i64=1;let _=read_file(b\"missing\",source)",
        "let source:i64=1;let _=print_u64(source)",
        "let source:u64=1;let _=print_i64(source)",
    ] {
        let error =
            vero::check_source(&format!("import std.process\nfn main()->void{{{body};()}}"))
                .err()
                .unwrap_or_else(|| panic!("accepted: {body}"));
        assert_eq!(error.code, "T001", "{}: {body}", error.message);
    }
}

#[test]
fn native_size_io_bounds_and_fixed_width_output() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/io/native_size_io_bounds_and_fixed_width_output.vro"),
        "io-bounds",
    );
    for (argument, expected) in [
        ("", b"9223372036854775807\n-1\n-1\n0\n18446744073709551615\n-9223372036854775808\n9223372036854775807\n".as_slice()),
        ("x", b"9223372036854775807\n-2\n-1\n0\n18446744073709551615\n-9223372036854775808\n9223372036854775807\n".as_slice()),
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
fn native_negative_dynamic_io_counts_return_typed_errors() {
    let directory = Directory::new();
    let empty = directory.write("empty.txt", "");
    for (operation, negative) in [
        (
            "process.args().get(index).ok_or(IoError.Argument)".to_owned(),
            b"argument".as_slice(),
        ),
        (
            format!("read_file(b\"{}\",index)", empty.display()),
            b"limit".as_slice(),
        ),
    ] {
        let binary = directory.build(
            &format!(
                r#"import std.process

fn checked(index:int)->Result[void,IoError]{{
    let _={operation}?
    Ok(())
}}
fn main()->Result[i64,IoError]{{
    let index=process.args().get(0).ok_or(IoError.Argument)?.len()-1
    match checked(index){{Ok(_)=>{{print_view(b"accepted")?}},Err(error)=>{{
        match error{{
            IoError.Argument=>{{print_view(b"argument")?}},
            IoError.TooLarge=>{{print_view(b"limit")?}},
            _=>{{return Err(error)}}
        }}
    }}}}
    Ok(0)
}}"#
            ),
            "io-native-count",
        );
        for (argument, expected) in [("", negative), ("x", b"accepted".as_slice())] {
            expect(
                &Command::new(&binary).arg(argument).output().unwrap(),
                0,
                expected,
                b"",
            );
        }
    }
}
