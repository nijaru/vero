use crate::support;
use crate::support::trap;
use std::{path::Path, process::Command};
use support::{Directory, expect};

#[test]
fn beginner_examples_build_and_run_from_their_published_paths() {
    let cases: [(&str, &[u8]); 10] = [
        ("hello", b"Hello, Vero!\n"),
        ("functions", b"42\n0\n1\n2\n"),
        ("callbacks", b"42\n"),
        ("borrowed_callbacks", b"1\n0\n"),
        ("search", b"0\n0\n2\n3\n4\n0\n-1\n"),
        ("sort", b"4\n0\n2\n11\n12\n30\n40\n"),
        ("collections", b"30\n2\n60\n3\n"),
        ("borrowing", b"AB\nAB\n"),
        ("generics", b"42\n65\n"),
        ("errors", b"11\ndivision by zero\n"),
    ];
    let directory = Directory::new();
    for (name, stdout) in cases {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples/basics")
            .join(format!("{name}.vro"));
        let binary = directory.build_file(&source, name);
        expect(&Command::new(binary).output().unwrap(), 0, stdout, b"");
    }
}

#[test]
fn library_checking_does_not_require_an_entry_or_skip_function_bodies() {
    for source in [
        "",
        "pub fn answer()->i64{42}",
        "pub fn identity[T](value:T)->T{value}",
    ] {
        vero::check_source(source).unwrap_or_else(|error| panic!("{source}: {error:?}"));
    }
    let error = vero::check_source("fn invalid()->i64{true}")
        .err()
        .expect("library bodies must still be checked");
    assert_eq!(error.code, "T001");
}

#[test]
fn library_cli_checks_imports_but_native_output_requires_root_main() {
    let directory = Directory::new();
    directory.write("dependency.vro", "pub fn main(value:i64)->i64{value}");
    let library = directory
        .write(
            "library.vro",
            "import \"dependency.vro\" as dependency\npub fn answer()->i64{dependency.main(42)}",
        )
        .canonicalize()
        .unwrap();
    let compilation = vero::compile(&library).expect("library graph must check");
    let checked = Command::new(env!("CARGO_BIN_EXE_vero"))
        .arg("check")
        .arg(&library)
        .env("RUSTC", directory.as_ref().join("unavailable-rustc"))
        .output()
        .unwrap();
    expect(
        &checked,
        0,
        format!("checked {} source file(s)\n", compilation.source_count()).as_bytes(),
        b"",
    );

    let output = directory.write("output", b"existing executable");
    for command in ["build", "run"] {
        let mut cli = Command::new(env!("CARGO_BIN_EXE_vero"));
        cli.arg(command).arg(&library);
        if command == "build" {
            cli.arg("-o").arg(&output);
        }
        let rejected = cli
            .env("RUSTC", directory.as_ref().join("unavailable-rustc"))
            .output()
            .unwrap();
        assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
        assert!(rejected.stdout.is_empty(), "{rejected:?}");
        let stderr = String::from_utf8_lossy(&rejected.stderr);
        assert!(
            stderr.contains("N002: native output requires a main function in the root module"),
            "{stderr}"
        );
        assert!(
            stderr.contains("1 | import \"dependency.vro\" as dependency"),
            "{stderr}"
        );
        assert_eq!(std::fs::read(&output).unwrap(), b"existing executable");
    }
    let driver = directory.write(
        "driver.vro",
        "import \"library.vro\" as library\nfn main()->i64{library.answer()}",
    );
    let binary = directory.build_file(&driver, "driver");
    expect(&Command::new(binary).output().unwrap(), 42, b"", b"");

    directory.write("dependency.vro", "pub fn main(value:i64)->i64{true}");
    let invalid = Command::new(env!("CARGO_BIN_EXE_vero"))
        .arg("check")
        .arg(&library)
        .output()
        .unwrap();
    assert_eq!(invalid.status.code(), Some(1), "{invalid:?}");
    let diagnostic = String::from_utf8(invalid.stderr).unwrap();
    assert!(diagnostic.contains("dependency.vro:"), "{diagnostic}");
    assert!(diagnostic.contains("T001"), "{diagnostic}");
}

#[test]
fn hosted_signatures_accept_closed_errors_without_erasing_borrow_obligations() {
    for source in [
        "fn main()->void{}",
        "fn main[origin a]()->i64{0}",
        "fn main()->Result[void,IoError]{Ok(())}",
        "fn main()->Result[i64,NumericError]{(1).try_add(2)}",
        "fn main()->Result[void,bool]{Err(true)}",
        "fn main()->Result[void,f32]{Err(f32.NAN)}",
        "fn main()->Result[void,Bytes]{Err(Bytes.new())}",
        "fn main()->Result[void,List[ref[static] i64]]{Err(List[_].new())}",
        "struct Fault[origin a]{v:ByteView[origin a]}\ntype Exit=Result[void,Fault[origin static]]\nfn main()->Exit{Err(Fault{v:b\"static\"})}",
        "struct Phantom[origin a]{}\nfn main()->Result[i64,Phantom[origin static]]{Err(Phantom{})}",
        "enum Empty{}\nfn main()->Result[void,Empty]{Ok(())}",
        "fn main()->Result[void,Result[Bytes,NumericError]]{Err(Err(NumericError.Inexact))}",
    ] {
        vero::check_source(source).unwrap_or_else(|error| panic!("{source}: {error:?}"));
    }
    for (source, code) in [
        ("fn main(n:i64)->i64{n}", "T001"),
        ("fn main[T]()->i64{0}", "T001"),
        ("fn main[origin a,T]()->i64{0}", "T001"),
        (
            "struct Phantom[origin a]{}\nfn main[origin a]()->Result[i64,Phantom[origin a]]{Err(Phantom{})}",
            "T001",
        ),
        ("fn main()->bool{true}", "T001"),
        ("fn main()->u8{0}", "T001"),
        ("fn main()->Result[u8,IoError]{Ok(0)}", "T001"),
        (
            "fn main()->Result[void,ByteView[origin static]]{Err(b\"x\")}",
            "T001",
        ),
        ("fn main()->Result[void,ref[static] i64]{loop{}}", "T001"),
        (
            "struct Fault[origin a]{v:ByteView[origin a]}\nfn main()->Result[void,Fault[origin static]]{let b=Bytes.new();Err(Fault{v:b.view()})}",
            "B003",
        ),
        (
            "struct Fault[origin a]{v:ByteView[origin a]}\nfn main[origin a]()->Result[void,Fault[origin a]]{loop{}}",
            "T001",
        ),
        (
            "fn main()->Result[void,NumericError]{print_view(b\"x\")?;Ok(())}",
            "T001",
        ),
    ] {
        let error = vero::check_source(source).err().expect(source);
        assert_eq!(error.code, code, "{source}: {error:?}");
    }
}

#[test]
fn native_entry_reports_only_closed_types_and_outer_variants() {
    let directory = Directory::new();
    for (name, source, status, stderr) in [
        ("unit", "fn main()->void{}", 0, ""),
        (
            "unit_result",
            "fn main()->Result[void,IoError]{Ok(())}",
            0,
            "",
        ),
        (
            "numeric_ok",
            "fn main()->Result[i64,NumericError]{Ok(255)}",
            255,
            "",
        ),
        (
            "numeric_error",
            "fn main()->Result[i64,NumericError]{Err(NumericError.Inexact)}",
            1,
            "NumericError.Inexact\n",
        ),
        (
            "scalar_error",
            "fn main()->Result[void,f32]{Err(f32.NAN)}",
            1,
            "f32\n",
        ),
        (
            "owned_error",
            "fn main()->Result[void,Bytes]{Err(Bytes.new())}",
            1,
            "Bytes\n",
        ),
        (
            "list_error",
            "fn main()->Result[void,List[i8]]{Err(List[_].new())}",
            1,
            "List[i8]\n",
        ),
        (
            "nested_error",
            "enum Fault{Payload(Bytes)}\nfn main()->Result[void,Result[i64,Fault]]{Err(Err(Fault.Payload(Bytes.new())))}",
            1,
            "Result[i64, nested_error.Fault].Err\n",
        ),
        (
            "static_error",
            "struct Fault[origin a]{v:ByteView[origin a],b:Bytes}\nfn main()->Result[void,Fault[origin static]]{Err(Fault{v:b\"payload is not reported\",b:Bytes.new()})}",
            1,
            "static_error.Fault\n",
        ),
        (
            "empty_error",
            "enum Empty{}\nfn main()->Result[void,Empty]{Ok(())}",
            0,
            "",
        ),
        (
            "status_trap",
            "fn main()->Result[i64,NumericError]{Ok(256)}",
            70,
            "vero trap: exit status outside 0..255\n",
        ),
    ] {
        let binary = directory.build(source, name);
        let stderr = if status == 70 {
            trap::message(
                &binary.with_extension("vro"),
                "{Ok(256)}",
                "exit status outside 0..255",
            )
        } else {
            stderr.into()
        };
        expect(
            &Command::new(binary).output().unwrap(),
            status,
            b"",
            stderr.as_bytes(),
        );
    }
}

#[test]
fn returned_errors_report_before_drop_with_the_hosted_context() {
    let directory = Directory::new();
    directory.write(
        "errors/failure-file.vro",
        r#"import std.process

        pub struct Resource{n:i64}
        impl Resource{pub fn new(n:i64)->Resource{Resource{n:n}}}
        impl Drop for Resource{
            fn drop(self:mut Resource)->void{
                let _=print_i64(self.n);
                if self.n==1{
                    match process.args().get(0){
                        Some(b)=>{let _=print_view(b.view())},.None=>{()}
                    }
                }
            }
        }
        pub enum Failure{Bare,Full(Resource)}
        impl Drop for Failure{fn drop(self:mut Failure)->void{let _=print_view(b"D")}}
        pub type Fault=Failure
        pub fn fail(flag:bool)->Fault{
            if flag{Failure.Full(Resource.new(1))}else{Failure.Bare}
        }
    "#,
    );
    let binary = directory.build(
        r#"import std.process

        import "errors/failure-file.vro" as application
        import "errors/failure-file.vro" as same
        fn main()->Result[void,application.Fault]{
            let local=application.Resource.new(0);
            let count=match process.args().get(0){Some(b)=>{b.len()},.None=>{0}};
            if count==0{Ok(())}else{Err(same.fail(count==2))}
        }
    "#,
        "cleanup",
    );
    expect(&Command::new(&binary).output().unwrap(), 0, b"0\n", b"");
    expect(
        &Command::new(&binary).arg("A").output().unwrap(),
        1,
        b"0\nD",
        b"errors::failure-file.Failure.Bare\n",
    );
    expect(
        &Command::new(&binary).arg("AB").output().unwrap(),
        1,
        b"0\nD1\nAB",
        b"errors::failure-file.Failure.Full\n",
    );

    #[cfg(unix)]
    {
        use std::{os::fd::OwnedFd, os::unix::net::UnixStream, process::Stdio};
        let (reader, writer) = UnixStream::pair().unwrap();
        drop(reader);
        let output = Command::new(&binary)
            .arg("AB")
            .stderr(Stdio::from(OwnedFd::from(writer)))
            .output()
            .unwrap();
        expect(&output, 1, b"0\nD1\nAB", b"");
    }
    let trapping = directory.build(
        r#"
        struct Fault{}
        impl Drop for Fault{fn drop(self:mut Fault)->void{var zero=0;let _=1/zero}}
        fn main()->Result[void,Fault]{Err(Fault{})}
    "#,
        "trapping",
    );
    expect(
        &Command::new(&trapping).output().unwrap(),
        70,
        b"",
        format!(
            "trapping.Fault\n{}",
            trap::message(
                &trapping.with_extension("vro"),
                "1/zero",
                "integer arithmetic overflow or zero divisor"
            )
        )
        .as_bytes(),
    );
}
