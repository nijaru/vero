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
        vero::check_source(&format!(
            "import std.io.read_file\nimport std.process\nfn main()->void{{{body};()}}"
        ))
        .unwrap();
    }
    for body in [
        "let index:u64=1;let _=process.args().get(index)",
        "let limit:u64=1;let _=read_file(b\"missing\",limit)",
        "let source:i64=1;let _=process.args().get(source)",
        "let source:i64=1;let _=read_file(b\"missing\",source)",
        "let source:i64=1;let _=print_u64(source)",
        "let source:u64=1;let _=print_i64(source)",
    ] {
        let error = vero::check_source(&format!(
            "import std.io.read_file\nimport std.process\nfn main()->void{{{body};()}}"
        ))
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
fn named_file_read_checks_arguments_once_and_returns_an_independent_error() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"import std.io

fn limit(trace: mut int) -> int {
    deref trace = 1
    0
}

fn path[origin a](bytes: ByteView[origin a], trace: mut int) -> ByteView[origin a] {
    deref trace = deref trace * 10 + 2
    bytes
}

fn main() -> i64 {
    var trace = 0
    let outcome = {
        var bytes = Bytes.new()
        bytes.extend_from_slice(b"some\0path").unwrap()
        io.read_file(max_bytes: limit(mut trace), path: path(bytes.view(), mut trace))
    }
    assert(trace == 12)
    let Err(IoError.InvalidPath) = outcome else { return 1 }
    let Err(IoError.TooLarge) = io.read_file(b"some\0path", max_bytes: -1) else { return 2 }
    0
}
"#,
        "named-file-read",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn the_raw_file_read_is_private_to_the_embedded_module() {
    for call in ["read_file", "_read_file"] {
        let source = format!("fn probe()->Result[Bytes,IoError]{{{call}(b\"path\",0)}}");
        let error = vero::check_source(&source)
            .err()
            .expect("private intrinsic");
        assert_eq!(error.code, "N002", "{error:?}");
    }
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
                r#"import std.io.read_file
import std.process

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
