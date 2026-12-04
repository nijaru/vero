mod support;

use std::{fs, process::Command};
use support::{Directory, expect, trap};

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_vero"))
}

#[test]
fn current_ownership_walkthrough_checks_and_runs_from_documentation() {
    let lesson = include_str!("../docs/learn.md")
        .split_once("## Own a value or borrow access\n")
        .expect("ownership lesson section")
        .1;
    let source = lesson
        .split_once("```vero\n")
        .expect("ownership program opening fence")
        .1
        .split_once("\n```")
        .expect("ownership program closing fence")
        .0;
    let directory = Directory::new();
    let path = directory.write("ownership.vro", source);
    let checked = cli().arg("check").arg(&path).output().unwrap();
    assert!(checked.status.success(), "{checked:?}");
    assert!(checked.stderr.is_empty(), "{checked:?}");
    expect(
        &cli().arg("run").arg(&path).output().unwrap(),
        0,
        b"1\n2\n",
        b"",
    );
}

#[test]
fn bounded_text_records_cli_validates_before_traversal() {
    let project =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/text-records/vero.toml");
    let directory = Directory::new();
    let binary = directory.as_ref().join("text-records");
    let built = cli()
        .args(["build", "--project"])
        .arg(project)
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    assert!(built.status.success(), "{built:?}");

    let run = |path: &std::path::Path| Command::new(&binary).arg(path).output().unwrap();
    expect(
        &Command::new(&binary).output().unwrap(),
        1,
        b"",
        b"IoError.Argument\n",
    );
    expect(&run(directory.as_ref()), 1, b"", b"IoError.Read\n");
    let valid = directory.write("records-é.txt", b"a=\xc3\xa9\na=\nz=cpu\n");
    expect(&run(&valid), 0, b"\xc3\xa9\n\ncpu\n", b"");
    let empty = directory.write("empty.txt", b"");
    expect(&run(&empty), 0, b"", b"");
    let malformed = directory.write("malformed.txt", b"a=valid\nmissing\n");
    expect(&run(&malformed), 2, b"", b"invalid record\n");
    let invalid = directory.write("invalid.txt", b"a=valid\nb=\xff\n");
    expect(&run(&invalid), 2, b"", b"invalid UTF-8\n");
    expect(
        &run(&directory.as_ref().join("absent.txt")),
        1,
        b"",
        b"IoError.Open\n",
    );

    const LIMIT: usize = 1_048_576;
    let mut bytes = vec![b'x'; LIMIT];
    bytes[..2].copy_from_slice(b"a=");
    bytes[LIMIT - 1] = b'\n';
    let exact = directory.write("exact.txt", &bytes);
    expect(&run(&exact), 0, &bytes[2..], b"");
    bytes.push(b'\n');
    let too_long = directory.write("too-long.txt", &bytes);
    expect(&run(&too_long), 1, b"", b"IoError.TooLarge\n");

    let (reader, writer) = std::os::unix::net::UnixStream::pair().unwrap();
    drop(reader);
    expect(
        &Command::new(&binary)
            .arg(&valid)
            .stdout(std::os::fd::OwnedFd::from(writer))
            .output()
            .unwrap(),
        1,
        b"",
        b"IoError.Write\n",
    );
}

#[test]
fn text_records_project_preserves_policy_and_writer_refusals() {
    let project =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/text-records/vero.toml");
    let tests = project.parent().unwrap().join("tests");
    let output = cli()
        .args(["test", "--project"])
        .arg(project)
        .output()
        .unwrap();
    expect(
        &output,
        0,
        format!(
            "ok {0}/batches\nok {0}/output\nok {0}/delivery\n",
            tests.display()
        )
        .as_bytes(),
        b"",
    );
}

#[test]
fn progress_write_traps_before_using_an_invalid_count_even_on_refusal() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
import std.io.{ProgressWrite, write_all_progress}
import std.process
struct Sink { count: int }
impl ProgressWrite for Sink {
    type Error = void
    fn write_some(self, input) {
        (self.count, Err(()))
    }
}
fn main() {
    let args = process.args()
    var sink = Sink {count: if args.len() == 0 { -1 } else { 2 }}
    let _ = write_all_progress(mut sink, b"x")
}
"#,
        "invalid-progress",
    );
    for args in [vec![], vec!["over"]] {
        let output = Command::new(&binary).args(args).output().unwrap();
        assert!(!output.status.success(), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(
            stderr,
            "vero trap: precondition failed\n  at <std/core.vro>:3:9\n"
        );
    }
}

#[test]
fn hosted_text_report_outputs_exact_totals_and_propagates_stdout_refusal() {
    let directory = Directory::new();
    let entry =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/text-records/hosted");
    let binary = directory.build_file(&entry, "text-report");
    let run = |input| {
        let path = directory.write("input.txt", input);
        Command::new(&binary).arg(path).output().unwrap()
    };
    expect(
        &run(b"left=19\nright=23\n" as &[u8]),
        0,
        b"count: 2\nsum: 42\n",
        b"",
    );
    expect(
        &run(b"below=9\nkept=18446744073709551615\n"),
        0,
        b"count: 1\nsum: 18446744073709551615\n",
        b"",
    );
    expect(&run(b""), 0, b"count: 0\nsum: 0\n", b"");
    expect(&run(b"a=25\nmissing\n"), 2, b"", b"invalid record\n");
    expect(&run(b"a=25\nb=\xff\n"), 2, b"", b"invalid UTF-8\n");
    expect(&run(b"a=25\nb=x\n"), 2, b"", b"invalid decimal value\n");
    expect(
        &run(b"a=18446744073709551615\nb=25\n"),
        2,
        b"",
        b"sum overflow\n",
    );

    let (reader, writer) = std::os::unix::net::UnixStream::pair().unwrap();
    drop(reader);
    let path = directory.write("input.txt", b"a=25\n");
    expect(
        &Command::new(&binary)
            .arg(path)
            .stdout(std::os::fd::OwnedFd::from(writer))
            .output()
            .unwrap(),
        1,
        b"",
        b"IoError.Write\n",
    );
}

#[test]
fn reconciled_report_keeps_the_last_good_snapshot_and_keeps_trying() {
    let directory = Directory::new();
    let entry =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/text-records/reconcile");
    let binary = directory.build_file(&entry, "reconcile");
    directory.write("base.txt", b"cpu=10\ndisk=30\n");
    directory.write("update.txt", b"cpu=25\ndisk=20\n");
    directory.write("bad.txt", b"cpu=99\ndisk=x\n");
    directory.write("missing-key.txt", b"disk=55\n");
    directory.write("overflow.txt", b"cpu=18446744073709551615\ndisk=20\n");
    directory.write("next.txt", b"cpu=00040\ncpu=99\ndisk=15\n");
    let command = || {
        let mut cmd = Command::new(&binary);
        cmd.current_dir(directory.as_ref());
        cmd
    };
    let run = |args: &[&str]| command().args(args).output().unwrap();
    expect(
        &run(&["cpu", "20", "base.txt"]),
        0,
        b"baseline: 10\nactive: 10\ncount: 1\nsum: 30\n",
        b"",
    );
    expect(
        &run(&["cpu", "20", "base.txt", "update.txt", "bad.txt"]),
        2,
        b"baseline: 10\nactive: 25\ncount: 2\nsum: 45\n",
        b"b\"bad.txt\": invalid decimal value at row 2\n",
    );
    expect(
        &run(&[
            "cpu", "20", "base.txt", "missing-key.txt", "overflow.txt", "gone.txt", "next.txt",
        ]),
        2,
        b"baseline: 10\nactive: 00040\ncount: 2\nsum: 139\n",
        b"b\"missing-key.txt\": key not found\nb\"overflow.txt\": sum overflow at row 2\nb\"gone.txt\": cannot open input\n",
    );
    expect(
        &run(&["disk", "21", "base.txt", "update.txt"]),
        0,
        b"baseline: 30\nactive: 20\ncount: 1\nsum: 25\n",
        b"",
    );
    expect(
        &run(&["cpu", "20", "bad.txt", "update.txt"]),
        1,
        b"",
        b"b\"bad.txt\": invalid decimal value at row 2\n",
    );
    expect(
        &run(&["cpu", "18446744073709551616", "base.txt"]),
        1,
        b"",
        b"minimum must be an unsigned decimal fitting u64\n",
    );
    let (reader, writer) = std::os::unix::net::UnixStream::pair().unwrap();
    drop(reader);
    expect(
        &command()
            .args(["cpu", "20", "base.txt"])
            .stdout(std::os::fd::OwnedFd::from(writer))
            .output()
            .unwrap(),
        1,
        b"",
        b"IoError.Write\n",
    );
}

#[test]
fn native_evaluation_and_affine_transfers_preserve_checked_meaning() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!(
            "fixtures/native/native_evaluation_and_affine_transfers_preserve_checked_meaning.vro"
        ),
        "evaluation",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"12\n2\n43\n2\n5\n1\nA\n2\n1\n4\n",
        b"",
    );
}

#[test]
fn value_arguments_snapshot_before_later_argument_mutation() {
    let directory = Directory::new();
    let source = directory.write(
        "main.vro",
        include_str!("fixtures/native/value_arguments_snapshot_before_later_argument_mutation.vro"),
    );
    let binary = directory.build_file(&source, "value-snapshots");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"12\n23\n3\n2\n6\n5\n9\n",
        b"",
    );
}

#[test]
fn acquired_copies_are_independent_of_borrowed_storage() {
    let directory = Directory::new();
    let source = directory.write(
        "main.vro",
        include_str!("fixtures/native/acquired_copies_are_independent_of_borrowed_storage.vro"),
    );
    let binary = directory.build_file(&source, "acquired-copies");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"3\n9\n3\n4\n5\n0\n1\n",
        b"",
    );
}

#[test]
fn explicit_references_forward_and_resume_checked_capabilities() {
    let directory = Directory::new();
    let source = directory.write(
        "references.vro",
        include_str!(
            "fixtures/native/explicit_references_forward_and_resume_checked_capabilities.vro"
        ),
    );
    let binary = directory.build_file(&source, "references");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n2\n11\nA\n51\n31\n21\nhe\n1\n2\nA\n7\n7\n8\nB\n9\n1\n3\n4\n50\n70\n80\n10\n10\n30\n30\n",
        b"",
    );
}

#[test]
fn taken_parameters_have_independent_storage_permissions() {
    let directory = Directory::new();
    let source = directory.write(
        "main.vro",
        include_str!("fixtures/native/taken_parameters_have_independent_storage_permissions.vro"),
    );
    let binary = directory.build_file(&source, "taken-writable");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"CB\n2\n1\n73\n6\n5\n95\n9\n",
        b"",
    );
}

#[test]
fn resolved_last_use_overwrites_and_reinitialization_execute_natively() {
    let directory = Directory::new();
    let source = directory.write(
        "flow.vro",
        include_str!(
            "fixtures/native/resolved_last_use_overwrites_and_reinitialization_execute_natively.vro"
        ),
    );
    let binary = directory.build_file(&source, "flow");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n0\n0\n8\n0\n0\n1\n0\n1\n1\n2\n0\n2\n1\n3\n",
        b"",
    );
}

#[test]
fn whole_record_destructuring_executes_transfer_rebinding_and_error_cleanup() {
    let directory = Directory::new();
    let source=directory.write("destructure.vro",include_str!("fixtures/native/whole_record_destructuring_executes_transfer_rebinding_and_error_cleanup.vro"));
    let binary = directory.build_file(&source, "destructure");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"A5\n3\n7\n",
        b"",
    );
}

#[test]
fn marked_and_wrapped_results_keep_native_copy_semantics_across_modules() {
    let directory = Directory::new();
    directory.write(
        "library.vro",
        r#"
        @derive(Copy)
        @must_use
        pub struct Receipt{pub number:i64}
        @derive(Copy) @must_use pub enum Ack{Ready(Receipt),Empty}
        pub type Ticket=Receipt
        @derive(Copy) pub struct Envelope{pub result:Result[Ticket,IoError]}
        pub enum Carrier{Full(Envelope),Empty}
        pub struct Opaque{hidden:Result[i64,IoError]}
        pub fn issue(number:i64)->Ticket{Receipt{number:number}}
        pub fn identity(receipt:Receipt)->Receipt{receipt}
        pub fn opaque()->Opaque{Opaque{hidden:Ok(4)}}
    "#,
    );
    let source = directory.write(
        "main.vro",
        r#"
        import "library.vro" as lib
        fn main()->Result[i64,IoError]{
            let receipt=lib.issue(3)
            let copied=receipt
            let _=lib.identity(receipt)
            print_i64(receipt.number+copied.number)?
            let ack=lib.Ack.Ready(receipt)
            match ack{
                lib.Ack.Ready(ticket)=>{print_i64(ticket.number)?},
                lib.Ack.Empty=>{}
            }
            let envelope=lib.Envelope{result:Ok(copied)}
            let other=envelope
            let ticket=other.result?
            print_i64(ticket.number)?
            let _=lib.opaque()
            let _=lib.issue(9)
            Ok(0)
        }
    "#,
    );
    let check = cli().arg("check").arg(&source).output().unwrap();
    assert_eq!(check.status.code(), Some(0), "{check:?}");
    let binary = directory.build_file(&source, "must-use");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"6\n3\n3\n",
        b"",
    );
    for expression in ["lib.issue(1)", "lib.Ack.Empty"] {
        directory.write(
            "main.vro",
            format!("import \"library.vro\" as lib\nfn main()->i64{{{expression};0}}"),
        );
        let output = cli().arg("check").arg(&source).output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("T003"),
            "{output:?}"
        );
    }
    for expression in [
        "lib.Carrier.Empty",
        "lib.opaque()",
        "lib.Envelope{result:Ok(lib.issue(1))}",
    ] {
        directory.write(
            "main.vro",
            format!("import \"library.vro\" as lib\nfn main()->i64{{{expression};0}}"),
        );
        let output = cli().arg("check").arg(&source).output().unwrap();
        assert_eq!(output.status.code(), Some(0), "{output:?}");
    }
}

#[test]
fn explicit_constructor_origins_preserve_native_patterns_and_owned_cleanup() {
    let directory = Directory::new();
    directory.write(
        "library.vro",
        r#"
        pub struct Packet[origin a,origin unused]{pub tag:ByteView[origin a],pub data:Bytes}
        pub type Family[origin a,origin unused]=Packet[origin a,origin unused]
        pub enum Choice[origin a]{Full(Packet[origin a,origin static]),Empty}
        pub type Selected[origin a]=Choice[origin a]
        pub type Answer[origin a]=Result[Packet[origin a,origin static],IoError]
        pub type Count[origin a]=i64 where origin a:static
        pub struct Handle[origin a]{pub p:mut[a] i64}
        pub struct Secret[origin a]{hidden:ByteView[origin a]}
        pub fn make[origin a](tag:ByteView[origin a])->Answer[origin a]{
            var data:Bytes=Bytes.new()
            data.push(88).unwrap()
            Answer[origin a].Ok(Family[origin a,origin static]{tag:tag,data:move data})
        }
    "#,
    );
    let source = directory.write(
        "main.vro",
        r#"
        import "library.vro" as lib
        fn main()->Result[i64,IoError]{
            var input:Bytes=Bytes.new()
            input.push(65).unwrap()
            let family=lib.Family[origin _,origin static]{tag:input.view(),data:Bytes.new()}
            let lib.Packet[origin _,origin static]{tag:first,data:_}=move family
            print_view(first)?
            let choice=lib.Selected[origin _].Full(lib.make[origin _](input.view())?)
            match choice {
                lib.Selected[origin _].Full(packet)=>{
                    let lib.Family[origin _,origin static]{tag,data}=move packet
                    print_view(tag)?
                    print_i64(i64.from(data.len()))?
                },
                lib.Choice[origin _].Empty=>{}
            }
            let literal=lib.Family[origin static,origin static]{tag:b"B",data:Bytes.new()}
            print_view(literal.tag)?
            print_view(b"\n")?
            print_i64(lib.Count[origin static].from(7))?
            var value=5
            let handle=lib.Handle[origin _]{p:mut value}
            let lib.Handle[origin _]{p}=move handle
            deref p=9
            print_i64(deref p)?
            Ok(0)
        }
    "#,
    );
    let check = cli().arg("check").arg(&source).output().unwrap();
    assert_eq!(check.status.code(), Some(0), "{check:?}");
    let binary = directory.build_file(&source, "constructors");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"AA1\nB\n7\n9\n",
        b"",
    );
    for (program, code) in [
        (
            "import \"library.vro\" as lib\nfn main()->i64{let secret=lib.Secret[origin static]{hidden:missing};0}",
            "N003",
        ),
        (
            "import \"library.vro\" as lib\nfn main()->i64{var data:Bytes=Bytes.new();data.push(65).unwrap();let packet=lib.Family[origin static,origin static]{tag:data.view(),data:Bytes.new()};i64.from(packet.tag.len())}",
            "B003",
        ),
        (
            "import \"library.vro\" as lib\nfn f[origin a](p:lib.Packet[origin a,origin static])->i64{let lib.Family[origin static,origin static]{tag,data}=move p;0}\nfn main()->i64{0}",
            "B003",
        ),
    ] {
        directory.write("main.vro", program);
        let output = cli().arg("check").arg(&source).output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(code),
            "{output:?}"
        );
    }
}

#[test]
fn explicit_function_origins_use_native_calls_without_erasing_aliases_or_slots() {
    let directory = Directory::new();
    directory.write(
        "library.vro",
        r#"
        pub fn echo[origin a](v:ByteView[origin a])->ByteView[origin a]{v}
        pub fn forward[origin a](v:ByteView[origin a])->ByteView[origin a]{echo[origin a](v)}
        pub fn cleanup[origin a](owner:Bytes,v:ByteView[origin a])->Result[ByteView[origin a],IoError]{Ok(echo[origin a](v))}
        pub fn bump[origin a](p:mut[a] i64)->mut[a] i64{deref p=deref p+1;p}
        pub fn rebind[origin a](slot:mut ref[a] i64,next:ref[a] i64)->ref[a] i64{deref slot=next;deref slot}
        fn hidden[origin a](v:ByteView[origin a])->ByteView[origin a]{v}
    "#,
    );
    let source = directory.write(
        "main.vro",
        r#"
        import "library.vro" as lib
        fn main()->Result[i64,IoError]{
            print_view(lib.echo[origin static](b"A"))?
            var buffer:Bytes=Bytes.new()
            buffer.push(66).unwrap()
            print_view(lib.forward[origin _](buffer.view()))?
            print_view(lib.cleanup[origin _](Bytes.new(),b"C")?)?
            var number=6
            let p=lib.bump[origin _](mut number)
            print_i64(deref p)?
            number=8
            print_i64(number)?
            let left=12
            let right=13
            var slot:ref i64=ref left
            let result=lib.rebind[origin _](mut slot,ref right)
            print_i64(deref result)?
            print_i64(deref slot)?
            Ok(0)
        }
    "#,
    );
    let check = cli().arg("check").arg(&source).output().unwrap();
    assert_eq!(check.status.code(), Some(0), "{check:?}");
    let binary = directory.build_file(&source, "specialized");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"ABC7\n8\n13\n13\n",
        b"",
    );
    for (program, code) in [
        (
            "import \"library.vro\" as lib\nfn main()->i64{i64.from(lib.hidden[origin static](b\"A\").len())}",
            "N003",
        ),
        (
            "import \"library.vro\" as lib\nfn main()->i64{var data:Bytes=Bytes.new();data.push(65).unwrap();i64.from(lib.echo[origin static](data.view()).len())}",
            "B003",
        ),
    ] {
        directory.write("main.vro", program);
        let output = cli().arg("check").arg(&source).output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(code),
            "{output:?}"
        );
    }
}

#[test]
fn explicit_i64_conversions_preserve_values_effects_and_typed_success() {
    let directory = Directory::new();
    directory.write(
        "numbers.vro",
        r#"
        pub type Count=i64
        type Hidden=i64
        pub fn convert(owned:Bytes,n:i64)->Result[i64,NumericError]{Ok(Count.try_from(n)?)}
        pub enum Wrapper{from(i64)}
        pub type Wrapped=Wrapper
    "#,
    );
    let mut text = String::from(
        "import std.process\nimport \"numbers.vro\" as numbers\nfn main()->Result[i64,IoError]{\n",
    );
    let mut expected = String::new();
    for value in [i64::MIN, -1, 0, 1, i64::MAX] {
        for method in ["from", "wrapping_from", "saturating_from"] {
            text.push_str(&format!("print_i64(numbers.Count.{method}({value}))?\n"));
            expected.push_str(&format!("{value}\n"));
        }
        text.push_str(&format!("match numbers.convert(Bytes.new(),{value}){{Ok(n)=>{{print_i64(n)?;()}},Err(e)=>{{print_i64(999)?;()}}}}\n"));
        expected.push_str(&format!("{value}\n"));
    }
    text.push_str(r#"

        var number=1
        print_i64(i64.from({print_i64(2)?;number=3;number}))?
        print_i64(number)?
        match i64.try_from({print_i64(4)?;5}){Ok(n)=>{print_i64(n)?;()},Err(e)=>{print_i64(999)?;()}}
        match numbers.Wrapped.from(6){numbers.Wrapped.from(n)=>{print_i64(n)?;()}}
        let dynamic=i64.from(process.args().get(0).ok_or(IoError.Argument)?.len())-1
        print_i64(i64.from(dynamic))?
        print_i64(i64.wrapping_from(dynamic))?
        print_i64(i64.saturating_from(dynamic))?
        match numbers.Count.try_from(dynamic){Ok(n)=>{print_i64(n)?;()},Err(e)=>{print_i64(999)?;()}}
        Ok(0)
    }
    "#);
    expected.push_str("2\n3\n3\n4\n5\n6\n");
    let source = directory.write("main.vro", &text);
    let binary = directory.build_file(&source, "conversions");
    for input in ["", "X", "ABCD"] {
        let number = input.len() as i64 - 1;
        let output = format!("{expected}{number}\n{number}\n{number}\n{number}\n");
        expect(
            &Command::new(&binary).arg(input).output().unwrap(),
            0,
            output.as_bytes(),
            b"",
        );
    }
    directory.write(
        "main.vro",
        "import \"numbers.vro\" as numbers\nfn main()->i64{numbers.Hidden.from(1)}",
    );
    let output = cli().arg("check").arg(&source).output().unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("N003"),
        "{output:?}"
    );
}

#[test]
fn origin_aliases_elaborate_across_modules_and_preserve_native_cleanup() {
    let directory = Directory::new();
    directory.write(
        "library.vro",
        r#"
        import "main.vro" as app
        pub struct Packet[origin a]{pub tag:ByteView[origin a],pub owned:Bytes,pub values:List[Bytes]}
        pub enum Reply[origin a]{Full(ByteView[origin a]),None}
        pub type Family[origin a]=Packet[origin a]
        pub type Choice[origin a]=Reply[origin a]
        pub type Outcome[origin a]=Result[Family[origin a],IoError]
        pub type Gate[origin a]=i64 where origin a:static
        pub type Relay[origin b]=Gate[origin b]
        pub type Ref[origin a]=ref[a] i64
        pub type Exclusive[origin a]=mut[a] i64
        pub fn make[origin a](tag:ByteView[origin a])->Outcome[origin a]{
            var owned=Bytes.new()
            owned.push(88).unwrap()
            var values:List[Bytes]=List[_].new()
            values.try_push(Bytes.new()).unwrap()
            Ok(Family{tag:tag,owned:move owned,values:move values})
        }
        pub fn identity[origin a](p:Ref[origin a])->Ref[origin a]{p}
        pub fn mutate[origin a](p:Exclusive[origin a])->void{deref p=7}
        pub fn strict[origin a](tag:ByteView[origin a],token:Relay[origin a])->i64{i64.from(tag.len())+token+app.tick()}
    "#,
    );
    let source = directory.write(
        "main.vro",
        r#"
        import "library.vro" as lib
        pub fn tick()->i64{3}
        fn main()->Result[i64,IoError]{
            var data=Bytes.new()
            data.push(65).unwrap()
            let packet=lib.make(data.view())?
            let lib.Family{tag,owned,values}=move packet
            print_view(tag)?
            print_view(owned.view())?
            print_i64(i64.from(values.len()))?
            let choice:lib.Choice[origin _]=lib.Choice.Full(data.view())
            match choice{lib.Choice.Full(piece)=>{print_view(piece)?;()},lib.Choice.None=>{()}}
            var number=1
            let exclusive=mut number
            lib.mutate(move exclusive)
            let shared:lib.Ref[origin _]=lib.identity(ref number)
            print_i64(deref shared)?
            print_i64(lib.strict(b"Q",4))?
            Ok(0)
        }
    "#,
    );
    expect(
        &cli().arg("check").arg(&source).output().unwrap(),
        0,
        b"checked 6 source file(s)\n",
        b"",
    );
    let binary = directory.build_file(&source, "origin-aliases");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"AX1\nA7\n8\n",
        b"",
    );
    directory.write(
        "main.vro",
        r#"
        import "library.vro" as lib
        pub fn tick()->i64{3}
        fn main()->i64{let data=Bytes.new();lib.strict(data.view(),4)}
    "#,
    );
    let output = cli().arg("check").arg(&source).output().unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("B003"),
        "{output:?}"
    );
}

#[test]
fn transparent_aliases_use_defining_modules_and_native_owned_layouts() {
    let directory = Directory::new();
    directory.write(
        "library.vro",
        r#"
        import "main.vro" as app
        pub type Count=app.Count
        pub struct Packet {pub data:Bytes,pub n:Count}
        pub type Bag=Packet
        pub enum Choice {Data(Bag),Empty}
        pub type Outcome=Choice
        pub type Label=ByteView[origin static]
        type Private=i64
        pub struct Opaque {secret:Count}
        pub type Token=Opaque
        pub fn make()->Bag {
            var b=Bytes.new();b.push(65).unwrap()
            Bag{data:move b,n:7}
        }
        pub fn label(v:Label)->ByteView {v}
    "#,
    );
    let source = directory.write(
        "main.vro",
        r#"
        import "library.vro" as library
        pub type Count=i64
        type Payload=library.Bag
        type Exit=Result[Count,IoError]
        fn main()->Exit {
            let Payload{data,n}=library.make()
            print_view(data.view())?
            print_i64(n)?
            print_i64(i64.from(library.label(b"hello").len()))?
            let choice=library.Outcome.Data(library.Bag{data:Bytes.new(),n:8})
            match choice {
                library.Outcome.Data(p)=>{
                    let Payload{data:_,n}=move p
                    print_i64(n)?
                },
                library.Outcome.Empty=>{}
            }
            Ok(0)
        }
    "#,
    );
    expect(
        &cli().arg("check").arg(&source).output().unwrap(),
        0,
        b"checked 6 source file(s)\n",
        b"",
    );
    let binary = directory.build_file(&source, "aliases");
    expect(
        &Command::new(&binary).output().unwrap(),
        0,
        b"A7\n5\n8\n",
        b"",
    );
    for (name, body, code) in [
        (
            "private-alias",
            "pub type Count=i64\ntype X=library.Private\nfn main()->i64{0}",
            "N003",
        ),
        (
            "private-field",
            "pub type Count=i64\nfn main()->i64{let token=library.Token{secret:7};0}",
            "N003",
        ),
        (
            "alias-cycle",
            "pub type Count=library.Count\nfn main()->i64{0}",
            "T001",
        ),
    ] {
        let source = directory.write(
            "main.vro",
            format!("import \"library.vro\" as library\n{body}"),
        );
        let output = cli().arg("check").arg(source).output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{name}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(code),
            "{name}: {output:?}"
        );
    }
}

#[test]
fn targeted_loops_transfer_values_and_unwind_only_crossed_regions() {
    let directory = Directory::new();
    let source = directory.write(
        "loops.vro",
        r#"
        fn unfinished(b:Bytes,n:i64)->i64 { 999 }
        fn keep(b:ref Bytes,n:i64)->i64 { i64.from(b.len())+n }
        fn early()->Bytes {
            'done:loop {
                var discarded=Bytes.new();discarded.push(90).unwrap()
                var returned=Bytes.new();returned.push(65).unwrap()
                unfinished(move discarded,{break 'done returned})
            }
        }
        fn parts()->List[Bytes] {
            loop {
                var parts:List[Bytes]=List[_].new()
                var piece=Bytes.new();piece.push(66).unwrap()
                parts.try_push(move piece).unwrap()
                break parts
            }
        }
        fn forward[origin a](p:mut[a] i64)->mut[a] i64 { loop{break p} }
        fn run()->Result[void,IoError] {
            let returned=early();print_view(returned.view())?
            let pieces=parts();print_i64(i64.from(pieces.len()))?
            var prefix=Bytes.new();prefix.push(67).unwrap()
            print_i64(keep(ref prefix,loop{break 4}))?
            var n=0
            let found='outer:loop {
                n=n+1
                loop {
                    if n<3{continue 'outer}
                    break 'outer n
                }
            }
            print_i64(found)?
            n=0
            'scan:while {
                n=n+1
                if n<3{continue 'scan}
                if n==5{break 'scan}
                true
            } { n=n+1 }
            print_i64(n)?
            n=0
            let last=loop {
                var work=Bytes.new();work.push(68).unwrap()
                n=n+1
                if n<3{continue}
                break work.len()
            }
            print_i64(i64.from(last))?
            var x=1;var y=2;var p=mut x
            let old=loop{let saved=move p;p=mut y;break saved}
            deref old=7;deref p=8
            print_i64(x)?;print_i64(y)?
            let final_pointer=forward(mut x)
            deref final_pointer=9
            print_i64(x)?
            Ok(())
        }
        fn main()->i64{match run(){Ok(u)=>{0},Err(e)=>{1}}}
    "#,
    );
    let binary = directory.build_file(&source, "loops");
    expect(
        &Command::new(&binary).output().unwrap(),
        0,
        b"A1\n5\n3\n5\n1\n7\n8\n9\n",
        b"",
    );
}

#[test]
fn nonreturning_evaluation_has_no_phantom_continuation_or_invocation() {
    let directory = Directory::new();
    for (name, body, prefix) in [
        (
            "short-move",
            "let b = Bytes.new()\nlet n = flag and { let _ = consume(move b)\nreturn 7 }\ni64.from(b.len())",
            "",
        ),
        (
            "short-origin",
            "let a = Bytes.new()\nvar b = Bytes.new()\nvar v = a.view()\nlet n = flag or { v = b.view()\nreturn 7 }\nb.push(1).unwrap()\ni64.from(v.len())",
            "",
        ),
        (
            "assignment",
            "var b = Bytes.new()\nlet v = b.view()\nif flag { b = { return 7 } }\ni64.from(v.len())",
            "",
        ),
        (
            "if-condition",
            "let b = Bytes.new()\nif flag { if { let _ = consume(move b)\nreturn 7 } {} }\ni64.from(b.len())",
            "",
        ),
        (
            "while-condition",
            "let b = Bytes.new()\nif flag { while { let _ = consume(move b)\nreturn 7 } {} }\ni64.from(b.len())",
            "",
        ),
        (
            "call",
            "let b = Bytes.new()\nif flag { let n = number({ let _ = consume(move b)\nreturn 7 }) }\ni64.from(b.len())",
            "",
        ),
        (
            "unary",
            "let b = Bytes.new()\nif flag { let n = -{ let _ = consume(move b)\nreturn 7 } }\ni64.from(b.len())",
            "",
        ),
        (
            "binary",
            "let b = Bytes.new()\nif flag { let n = effect(3) + { let _ = consume(move b)\nreturn 7 } }\ni64.from(b.len())",
            "3\n",
        ),
        (
            "record",
            "let b = Bytes.new()\nif flag { let n = Pending { data: Bytes.new(), marker: effect(4), n: { let _ = consume(move b)\nreturn 7 } } }\ni64.from(b.len())",
            "4\n",
        ),
        (
            "variant",
            "let b = Bytes.new()\nif flag { let n = Choice.Value({ let _ = consume(move b)\nreturn 7 }) }\ni64.from(b.len())",
            "",
        ),
        (
            "builtin",
            "let b = Bytes.new()\nif flag { let _ = print_i64({ let _ = consume(move b)\nreturn 7 }) }\ni64.from(b.len())",
            "",
        ),
        (
            "mut-argument",
            "let b = Bytes.new()\nif flag { let n = mutate({ let _ = consume(move b)\nreturn 7 }) }\ni64.from(b.len())",
            "",
        ),
    ] {
        // Both flags execute through the same checked function. The OR case
        // continues for true; the others continue for false.
        let returning_flag = if name == "short-origin" {
            "false"
        } else {
            "true"
        };
        let continuing_flag = if returning_flag == "true" {
            "false"
        } else {
            "true"
        };
        let source = directory.write(
            "never.vro",
            format!(
                r#"
struct Pending {{ data: Bytes, marker: i64, n: i64 }}
enum Choice {{ Value(i64) }}
fn consume(b: Bytes) -> i64 {{ i64.from(b.len()) }}
fn number(n: i64) -> i64 {{ n }}
fn mutate(n: mut i64) -> i64 {{ deref n = deref n + 1
deref n }}
fn effect(n: i64) -> i64 {{ let _ = print_i64(n)
n }}
fn scenario(flag: bool) -> i64 {{ {body} }}
fn main() -> Result[i64, IoError] {{
    print_i64(scenario({continuing_flag}))?
    print_i64(scenario({returning_flag}))?
    Ok(0)
}}
"#
            ),
        );
        let binary = directory.build_file(&source, name);
        let expected = format!("0\n{prefix}7\n");
        expect(
            &Command::new(binary).output().unwrap(),
            0,
            expected.as_bytes(),
            b"",
        );
    }
    let source = directory.write(
        "inhabitation.vro",
        include_str!(
            "fixtures/native/nonreturning_evaluation_has_no_phantom_continuation_or_invocation.vro"
        ),
    );
    let binary = directory.build_file(&source, "inhabitation");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n8\n1\n",
        b"",
    );
    for (name, body) in [
        ("bottom-operand", "target(effect(),stop())"),
        (
            "bottom-suffix",
            "target({let _=effect();stop()},{return 9})",
        ),
        (
            "bottom-condition",
            "if {let _=effect();stop()}{target(9,9)}else{true}",
        ),
    ] {
        let source = directory.write(
            "bottom.vro",
            format!(
                r#"
fn stop()->never{{let list:List[never]=List[_].new();list[0]}}
fn target(a:i64,b:i64)->i64{{let _=print_i64(999);a+b}}
fn effect()->i64{{let _=print_i64(2);2}}
fn main()->i64{{{body}}}
"#
            ),
        );
        let binary = directory.build_file(&source, name);
        expect(
            &Command::new(binary).output().unwrap(),
            70,
            b"2\n",
            trap::message(&source, "list[0]", "index out of bounds").as_bytes(),
        );
    }
}

#[cfg(unix)]
#[test]
fn cli_forwards_non_utf8_program_arguments_without_parsing_them() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    let directory = Directory::new();
    let source = directory.write("main.vro", "import std.process\nfn main() -> Result[i64, IoError] { let data = process.args().get(0).ok_or(IoError.Argument)?\nprint_view(data.view())?\nOk(0) }");
    let argument = OsString::from_vec(b"-\xff".to_vec());
    let binary = directory.build_file(&source, "arguments");
    expect(
        &Command::new(binary).arg(&argument).output().unwrap(),
        0,
        b"-\xff",
        b"",
    );
    let output = cli()
        .arg("run")
        .arg(source)
        .arg("--")
        .arg(argument)
        .output()
        .unwrap();
    expect(&output, 0, b"-\xff", b"");
}

#[test]
fn inferred_applications_execute_constraints_without_freezing_descriptors() {
    let directory = Directory::new();
    let source = directory.write("inference.vro", include_str!("fixtures/native/inferred_applications_execute_constraints_without_freezing_descriptors.vro"));
    let binary = directory.build_file(&source, "inference");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"65\n66\n9\n65\n67\n68\n",
        b"",
    );
}

#[test]
fn stored_record_exclusives_execute_peers_replacement_and_cleanup() {
    let directory = Directory::new();
    for (name, source, expected) in [
        (
            "constructor",
            r#"
struct Handle[origin a] { p: mut[a] i64 }
fn make[origin a](p: mut[a] i64)->Handle[origin a] { Handle {p:move p} }
fn read[origin a](h:ref Handle[origin a])->i64 {deref h.p}
fn increment[origin a](h:mut Handle[origin a])->void {deref h.p = deref h.p + 1}
fn main()->Result[i64,IoError] {
 var x = 10
 var h = make(mut x)
 print_i64(read(ref h))?
 increment(mut h)
 print_i64(read(ref h))?
 let moved = move h
 print_i64(read(ref moved))?
 Ok(0)
}
"#,
            b"10\n11\n11\n".as_slice(),
        ),
        (
            "peers",
            r#"
struct Point { x:i64,y:i64 }
struct Pair[origin a] { left:mut[a] i64,right:mut[a] i64 }
fn split[origin a](p:mut[a] Point)->Pair[origin a] {Pair{left:mut p.x,right:mut p.y}}
fn edit[origin a](p:ref Pair[origin a])->i64 {deref p.left+deref p.right}
fn main()->Result[i64,IoError]{
 var point=Point{x:1,y:2}
 let pair=split(mut point)
 deref pair.left=3
 deref pair.right=4
 print_i64(edit(ref pair))?
 print_i64(point.x+point.y)?
 Ok(0)
}
"#,
            b"7\n7\n".as_slice(),
        ),
        (
            "replacement",
            // Both handles must be owned results: references to their caller slots
            // would not establish independence of the slots' mutable contents.
            r#"
struct Handle[origin a] { p: mut[a] i64 }
fn rebind_field[origin outer,origin a](h:mut[outer] Handle[origin a], n:mut[a] i64)->mut[outer] i64 {
 h.p = move n
 mut deref h.p
}
struct Rebound[origin a] { original:Handle[origin a], current:Handle[origin a] }
fn rebind[origin a](var h:Handle[origin a], n:Handle[origin a])->Rebound[origin a] {
 let original=replace(mut h,n)
 Rebound{original:original,current:h}
}
fn main()->Result[i64,IoError] {
 var a=10
 var b=20
 var c=30
 var d=40
 var h=Handle {p:mut a}
 let old=ref deref h.p
 h.p=mut b
 deref h.p=21
 print_i64(deref old)?
 let child=rebind_field(mut h,mut c)
 deref child=31
 print_i64(deref child)?
 deref h.p=32
 print_i64(deref h.p)?
 var other=Handle {p:mut d}
 let Rebound{original:original,current:other}=rebind(h,other)
 let rebound=mut deref other.p
 deref rebound=41
 print_i64(deref rebound)?
 deref other.p=42
 print_i64(deref other.p)?
 print_i64(deref original.p)?
 Ok(0)
}
"#,
            b"10\n31\n32\n41\n42\n32\n".as_slice(),
        ),
        (
            "cleanup",
            r#"
struct Bundle[origin a] { p:mut[a] i64, data:Bytes }
fn bundle[origin a](p:mut[a] i64, mark:i64)->Bundle[origin a] {
 var data=Bytes.new()
 data.push(u8.from(mark)).unwrap()
 Bundle{p:move p,data:move data}
}
fn fail()->Result[Bytes,IoError]{Err(IoError.Open)}
fn attempt[origin a](b:mut Bundle[origin a],replacement:mut[a] i64)->Result[i64,IoError]{
 deref b=Bundle{p:move replacement,data:fail()?}
 Ok(deref b.p)
}
fn consume[origin a](b:Bundle[origin a])->Result[void,IoError]{
 print_i64(deref b.p)?
 print_view(b.data.view())?
 Ok(())
}
fn main()->Result[i64,IoError]{
 var x=5
 var y=6
 var b=bundle(mut x,65)
 let moved=move b
 b=move moved
 match attempt(mut b,mut y){Ok(n)=>{print_i64(n)?},Err(error)=>{print_i64(deref b.p)?}}
 consume(move b)?
 print_i64(x)?
 print_i64(y)?
 Ok(0)
}
"#,
            b"5\n5\nA5\n6\n".as_slice(),
        ),
    ] {
        let source = directory.write("records.vro", source);
        let binary = directory.build_file(&source, name);
        expect(&Command::new(binary).output().unwrap(), 0, expected, b"");
    }
}

#[test]
fn modular_shifts_and_rotations_reduce_only_nonnegative_counts() {
    let operations = [
        ("wrapping_shl", i64::wrapping_shl as fn(i64, u32) -> i64),
        ("wrapping_shr", i64::wrapping_shr),
        ("rotate_left", i64::rotate_left),
        ("rotate_right", i64::rotate_right),
    ];
    let directory = Directory::new();
    let mut source = String::from("fn main()->Result[i64,IoError]{\n");
    let mut expected = String::new();
    for (method, reference) in operations {
        for value in [0, 1, -1, i64::MIN, i64::MAX, 0x1234_5678_9abc_def0] {
            for count in [0, 1, 63, 64, 65, 127, i64::MAX] {
                source.push_str(&format!("print_i64(({value}).{method}({count}))?\n"));
                expected.push_str(&format!("{}\n", reference(value, (count % 64) as u32)));
            }
        }
    }
    source.push_str("var value=1\nprint_i64(value.rotate_left({value=2;1}))?\nprint_i64(value)?\nlet reference=ref value\nprint_i64(reference.wrapping_shr(65))?\nOk(0)\n}");
    expected.push_str("2\n2\n1\n");
    let source = directory.write("modular-bits.vro", source);
    let binary = directory.build_file(&source, "modular-bits");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        expected.as_bytes(),
        b"",
    );
    for (method, reference) in operations {
        let source = directory.write(
            &format!("{method}.vro"),
            format!(
                r#"import std.process

            fn left()->Result[i64,IoError]{{print_i64(1)?;Ok(-9223372036854775807)}}
            fn right()->Result[i64,IoError]{{print_i64(2)?;Ok(i64.from(process.args().get(0).ok_or(IoError.Argument)?.len())-1)}}
            fn main()->Result[i64,IoError]{{
                print_i64(left()?.{method}(right()?))?
                print_i64(999)?
                Ok(0)
            }}
        "#
            ),
        );
        let binary = directory.build_file(&source, method);
        for length in [1, 2, 64, 65, 66, 128] {
            let count = ((length - 1) % 64) as u32;
            let value = reference(i64::MIN + 1, count);
            let expected = format!("1\n2\n{value}\n999\n");
            expect(
                &Command::new(&binary)
                    .arg("x".repeat(length))
                    .output()
                    .unwrap(),
                0,
                expected.as_bytes(),
                b"",
            );
        }
        expect(
            &Command::new(&binary).arg("").output().unwrap(),
            70,
            b"1\n2\n",
            trap::message(
                &source,
                &format!("left()?.{method}(right()?)"),
                "negative wrapping shift or rotation count",
            )
            .as_bytes(),
        );
    }
}

#[test]
fn fallible_integer_operations_return_errors_without_poison_or_skipped_effects() {
    const HELPERS: &str = r#"
        type Fault=NumericError
        type Answer=Result[i64,Fault]
        fn classify(error:Fault)->i64 {
            match error {
                Fault.Overflow=>{0},Fault.ZeroDivisor=>{1},Fault.OutOfRange=>{2},
                Fault.InvalidShift=>{3},Fault.Inexact=>{4}
            }
        }
        fn show(answer:Answer)->Result[void,IoError] {
            match answer {
                Ok(value)=>{print_view(b"O")?;print_i64(value)?},
                Err(error)=>{print_view(b"E")?;print_i64(classify(error))?}
            }
            Ok(())
        }
        struct Owned {data:Bytes,nested:List[Bytes]}
        fn owned()->Owned {
            var nested:List[Bytes]=List[_].new()
            nested.try_push(Bytes.new()).unwrap()
            Owned{data:Bytes.new(),nested:move nested}
        }
        fn consume(var owner:Owned)->Result[Owned,Fault] {
            owner.data.push(10).unwrap()
            let _scratch=Bytes.new()
            let amount=(9223372036854775807).try_add(1)?
            owner.data.push(u8.from(amount)).unwrap()
            Ok(move owner)
        }
        fn caught()->i64 {
            match consume(owned()) {
                Ok(value)=>{let _=move value;9},
                Err(error)=>{classify(error)}
            }
        }
    "#;
    fn remainder(left: i64, right: i64) -> Option<i64> {
        if right == -1 {
            Some(0)
        } else {
            left.checked_rem(right)
        }
    }
    fn shl(left: i64, right: i64) -> Option<i64> {
        u32::try_from(right)
            .ok()
            .and_then(|count| left.checked_shl(count))
    }
    fn shr(left: i64, right: i64) -> Option<i64> {
        u32::try_from(right)
            .ok()
            .and_then(|count| left.checked_shr(count))
    }
    let operations = [
        ("add", i64::checked_add as fn(i64, i64) -> Option<i64>),
        ("sub", i64::checked_sub),
        ("mul", i64::checked_mul),
        ("div", i64::checked_div),
        ("rem", remainder),
        ("shl", shl),
        ("shr", shr),
    ];
    let cases = [
        (i64::MAX, 1),
        (i64::MIN, -1),
        (i64::MIN, 1),
        (i64::MAX, -1),
        (i64::MAX, 2),
        (i64::MIN, 2),
        (i64::MAX, -2),
        (i64::MIN, i64::MIN),
        (-7, 3),
        (7, -3),
        (-2, 63),
        (-2, 64),
        (1, 99),
        (0, 0),
        (i64::MIN, 0),
        (1, 0),
    ];
    let expectation =
        |operation: &str, left: i64, right: i64, reference: fn(i64, i64) -> Option<i64>| {
            if let Some(value) = reference(left, right) {
                format!("O{value}\n")
            } else if matches!(operation, "div" | "rem") && right == 0 {
                "E1\n".to_owned()
            } else if matches!(operation, "shl" | "shr") {
                "E3\n".to_owned()
            } else {
                "E0\n".to_owned()
            }
        };
    let directory = Directory::new();
    let mut source = format!("{HELPERS}\nfn main()->Result[i64,IoError]{{\n");
    let mut expected = String::new();
    for (operation, reference) in operations {
        for (left, right) in cases {
            source.push_str(&format!("show(({left}).try_{operation}({right}))?\n"));
            expected.push_str(&expectation(operation, left, right, reference));
        }
    }
    for value in [i64::MIN, i64::MAX, -1, 0, 1] {
        source.push_str(&format!("show(({value}).try_neg())?\n"));
        expected.push_str(
            &value
                .checked_neg()
                .map_or_else(|| "E0\n".to_owned(), |value| format!("O{value}\n")),
        );
    }
    source.push_str(
        "show(Err(Fault.OutOfRange))?\nshow(Err(Fault.Inexact))?\nprint_i64(caught())?\nOk(0)\n}",
    );
    expected.push_str("E2\nE4\n0\n");
    let source = directory.write("try-numeric.vro", source);
    let binary = directory.build_file(&source, "try-numeric");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        expected.as_bytes(),
        b"",
    );

    let mut source = format!(
        r#"import std.process
{HELPERS}
        fn left()->Result[i64,IoError]{{print_i64(1)?;Ok(-9223372036854775808)}}
        fn right()->Result[i64,IoError]{{print_i64(2)?;Ok(i64.from(process.args().get(0).ok_or(IoError.Argument)?.len())-1)}}
        fn main()->Result[i64,IoError]{{
    "#
    );
    for operation in ["div", "rem", "shl", "shr"] {
        source.push_str(&format!("show(left()?.try_{operation}(right()?))?\n"));
    }
    source.push_str("Ok(0)\n}");
    let source = directory.write("try-dynamic.vro", source);
    let binary = directory.build_file(&source, "try-dynamic");
    for length in [0, 1, 2, 64, 65, 100] {
        let count = length - 1;
        let mut expected = String::new();
        for (operation, reference) in operations {
            if matches!(operation, "div" | "rem" | "shl" | "shr") {
                expected.push_str("1\n2\n");
                expected.push_str(&expectation(operation, i64::MIN, count, reference));
            }
        }
        expect(
            &Command::new(&binary)
                .arg("x".repeat(length as usize))
                .output()
                .unwrap(),
            0,
            expected.as_bytes(),
            b"",
        );
    }
}

#[test]
fn integer_arithmetic_policies_match_fixed_width_reference_and_preserve_evaluation() {
    let directory = Directory::new();
    let mut source = String::from("fn main()->Result[i64,IoError]{\n");
    let mut expected = String::new();
    for (policy, operations) in [
        (
            "wrapping",
            [
                ("add", i64::wrapping_add as fn(i64, i64) -> i64),
                ("sub", i64::wrapping_sub),
                ("mul", i64::wrapping_mul),
                ("div", i64::wrapping_div),
            ],
        ),
        (
            "saturating",
            [
                ("add", i64::saturating_add as fn(i64, i64) -> i64),
                ("sub", i64::saturating_sub),
                ("mul", i64::saturating_mul),
                ("div", i64::saturating_div),
            ],
        ),
    ] {
        for (operation, reference) in operations {
            for (left, right) in [
                (i64::MAX, 1),
                (i64::MIN, -1),
                (i64::MIN, 1),
                (i64::MAX, -1),
                (i64::MAX, 2),
                (i64::MIN, 2),
                (i64::MAX, -2),
                (i64::MIN, i64::MIN),
                (i64::MAX, i64::MIN),
                (-3, -4),
                (-7, 3),
                (7, -3),
                (0, 1),
            ] {
                source.push_str(&format!(
                    "print_i64(({left}).{policy}_{operation}({right}))?\n"
                ));
                expected.push_str(&format!("{}\n", reference(left, right)));
            }
        }
        for left in [i64::MIN, i64::MAX, -1, 0, 1] {
            source.push_str(&format!("print_i64(({left}).{policy}_neg())?\n"));
            let result = if policy == "wrapping" {
                left.wrapping_neg()
            } else {
                left.saturating_neg()
            };
            expected.push_str(&format!("{result}\n"));
        }
    }
    // The receiver is copied before later arguments change its source slot.
    source.push_str("var x=7\nprint_i64(x.wrapping_add({x=9;1}))?\nprint_i64(x)?\nlet pointer=ref x\nprint_i64(pointer.saturating_mul(2))?\nOk(0)\n}");
    expected.push_str("8\n9\n18\n");
    let source = directory.write("arithmetic.vro", &source);
    let binary = directory.build_file(&source, "arithmetic");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        expected.as_bytes(),
        b"",
    );

    for (policy, bound) in [("wrapping", i64::MIN), ("saturating", i64::MAX)] {
        let source = directory.write(
            &format!("{policy}-division.vro"),
            format!(
                r#"import std.process

            fn left()->Result[i64,IoError]{{ print_i64(1)?; Ok(-9223372036854775808) }}
            fn right()->Result[i64,IoError]{{ print_i64(2)?; Ok(i64.from(process.args().get(0).ok_or(IoError.Argument)?.len())-3) }}
            fn main()->Result[i64,IoError]{{
                print_i64(left()?.{policy}_div(right()?))?
                print_i64(999)?
                Ok(0)
            }}
        "#
            ),
        );
        let binary = directory.build_file(&source, &format!("{policy}-division"));
        for (argument, value) in [("xx", bound), ("xxxx", i64::MIN), ("xxxxx", i64::MIN / 2)] {
            expect(
                &Command::new(&binary).arg(argument).output().unwrap(),
                0,
                format!("1\n2\n{value}\n999\n").as_bytes(),
                b"",
            );
        }
        expect(
            &Command::new(&binary).arg("xxx").output().unwrap(),
            70,
            b"1\n2\n",
            trap::message(
                &source,
                &format!("left()?.{policy}_div(right()?)"),
                "integer arithmetic overflow or zero divisor",
            )
            .as_bytes(),
        );
    }
}

#[test]
fn integer_radices_and_parenthesized_minimum_literals_execute_without_casts() {
    let directory = Directory::new();
    let source = directory.write(
        "literals.vro",
        r#"
        fn main()->Result[i64,IoError]{
            print_i64(1_000)?
            print_i64(0xAB_cd)?
            print_i64(0b1010_1010)?
            print_i64(-(9_223_372_036_854_775_808))?
            print_i64(-((0x8000_0000_0000_0000)))?
            print_i64(-0x7fff_ffff_ffff_ffff)?
            print_i64(-0)?
            Ok(0)
        }
    "#,
    );
    let binary = directory.build_file(&source, "literals");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1000\n43981\n170\n-9223372036854775808\n-9223372036854775808\n-9223372036854775807\n0\n",
        b"",
    );
}

#[test]
fn integer_bits_and_comparisons_execute_with_fixed_width_and_checked_counts() {
    let directory = Directory::new();
    let source = directory.write(
        "bits.vro",
        r#"
        fn left()->Result[i64,IoError]{print_i64(1)?;Ok(0)}
        fn right()->Result[i64,IoError]{print_i64(2)?;Ok(3)}
        fn equal(a:bool,b:bool)->i64{if a==b {11} else {22}}
        fn flag(mark:i64,value:bool)->Result[bool,IoError]{print_i64(mark)?;Ok(value)}
        fn main()->Result[i64,IoError]{
            print_i64(~0)?
            print_i64(~-9223372036854775808)?
            print_i64(-9223372036854775808 & -1)?
            print_i64(-16 & 15)?
            print_i64(255 ^ 85)?
            print_i64(-9223372036854775808 | 1)?
            print_i64(1 << 0)?
            print_i64(1 << 63)?
            print_i64(9223372036854775807 << 1)?
            print_i64(-9223372036854775808 << 1)?
            print_i64(-1 >> 63)?
            print_i64(-9223372036854775808 >> 63)?
            print_i64(9223372036854775807 >> 63)?
            print_i64(-3 >> 1)?
            print_i64(8 >> 1 >> 1)?
            print_i64(1 << 2+1)?
            print_i64(1 | 2 ^ 3 & 6 << 1+2*1)?
            print_i64(equal(true,true))?
            print_i64(equal(true,false))?
            print_i64(if (1<2)!=false {1} else {0})?
            print_i64(left()? & right()?)?
            print_i64(if flag(5,false)?==flag(6,false)? {7} else {8})?
            if false and
                1<<64==0 {return Ok(99)}
            if true or # The RHS would trap if evaluated.
                1>>-1==0 {print_i64(4)?}
            Ok(0)
        }
    "#,
    );
    let binary = directory.build_file(&source, "bits");
    expect(&Command::new(binary).output().unwrap(),0,b"-1\n9223372036854775807\n-9223372036854775808\n0\n170\n-9223372036854775807\n1\n-9223372036854775808\n-2\n0\n-1\n-1\n0\n-2\n2\n8\n3\n11\n22\n1\n1\n2\n0\n5\n6\n7\n4\n",b"");

    for (name, operator, high_bit) in [
        ("left-shift", "<<", b"-9223372036854775808\n".as_slice()),
        ("right-shift", ">>", b"0\n".as_slice()),
    ] {
        let source = directory.write(
            "shift.vro",
            format!(
                r#"import std.process

            fn left()->Result[i64,IoError]{{print_i64(1)?;Ok(1)}}
            fn right(count:i64)->Result[i64,IoError]{{print_i64(2)?;Ok(count)}}
            fn main()->Result[i64,IoError]{{
                let count=i64.from(process.args().get(0).ok_or(IoError.Argument)?.len())-1
                print_i64(left()? {operator} right(count)?)?
                Ok(0)
            }}
        "#
            ),
        );
        let binary = directory.build_file(&source, name);
        for (length, tail) in [(1, b"1\n".as_slice()), (64, high_bit)] {
            let mut expected = b"1\n2\n".to_vec();
            expected.extend_from_slice(tail);
            expect(
                &Command::new(&binary)
                    .arg("x".repeat(length))
                    .output()
                    .unwrap(),
                0,
                &expected,
                b"",
            );
        }
        for length in [0, 65, 100] {
            expect(
                &Command::new(&binary)
                    .arg("x".repeat(length))
                    .output()
                    .unwrap(),
                70,
                b"1\n2\n",
                trap::message(
                    &source,
                    &format!("left()? {operator} right(count)?"),
                    "shift count outside the integer width",
                )
                .as_bytes(),
            );
        }
    }
}

#[test]
fn optimized_native_numeric_and_bounds_failures_are_defined_traps() {
    let directory = Directory::new();
    let source = directory.write(
        "remainder.vro",
        r#"import std.process

        fn main()->Result[i64,IoError] {
            let minus_one = if process.args().len() == 0 {-1} else {-2}
            print_i64(-9223372036854775808 % minus_one)?
            print_i64(9223372036854775807 % minus_one)?
            print_i64(-7 % 3)?
            print_i64(7 % -3)?
            print_i64(-9223372036854775808 % 3)?
            Ok(0)
        }
    "#,
    );
    let binary = directory.build_file(&source, "remainder");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"0\n0\n-1\n1\n-2\n",
        b"",
    );
    for (name, body) in [
        ("add", "9223372036854775807 + 1"),
        ("sub", "-9223372036854775808 - 1"),
        ("mul", "9223372036854775807 * 2"),
        ("div", "1 / 0"),
        ("div-overflow", "-9223372036854775808 / -1"),
        ("rem-zero", "1 % 0"),
        ("neg", "let n = -9223372036854775808\n-n"),
        (
            "neg-parenthesized",
            "let n = -((0x8000_0000_0000_0000))\n-n",
        ),
        ("maximum-native-index", "i64.from(b\"x\".at(int.MAX))"),
        ("bounds", "i64.from(b\"x\".at(1))"),
        ("slice", "let v = b\"x\".slice(1, 0)\ni64.from(v.len())"),
        (
            "byte-conversion",
            "var b = Bytes.new()\nb.push(u8.from(256)).unwrap()\n0",
        ),
        ("set", "var b = Bytes.new()\nb.set(0, 1)\n0"),
        ("status", "256"),
    ] {
        let source = directory.write("trap.vro", format!("fn main() -> i64 {{ {body} }}"));
        let binary = directory.build_file(&source, name);
        let output = Command::new(binary).output().unwrap();
        assert_eq!(output.status.code(), Some(70), "{name}: {output:?}");
        assert!(output.stdout.is_empty(), "{name}: {output:?}");
        assert!(
            output.stderr.starts_with(b"vero trap: "),
            "{name}: {output:?}"
        );
    }
}

#[test]
fn aggregate_layout_and_owned_error_payloads_survive_scope_transfers() {
    let directory = Directory::new();
    let source = directory.write(
        "owners.vro",
        include_str!(
            "fixtures/native/aggregate_layout_and_owned_error_payloads_survive_scope_transfers.vro"
        ),
    );
    // One temporary read + four records + three zero-sized items + two effects.
    let binary = directory.build_file(&source, "owners");
    expect(&Command::new(binary).output().unwrap(), 10, b"", b"");
}

#[test]
fn checking_is_toolchain_independent_and_failed_builds_preserve_artifacts() {
    let directory = Directory::new();
    let source = directory.write("main.vro", "fn main() -> i64 { 0 }");
    let binary = directory.build_file(&source, "existing");
    let missing_llvm = directory.as_ref().join("no-llvm");
    let failed_toolchain = directory.write("failed-rustc", "#!/bin/sh\nexit 23\n");
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&failed_toolchain, fs::Permissions::from_mode(0o755)).unwrap();
    // Runtime diagnostics take precedence even if LLVM discovery also fails.
    let failed = cli()
        .env("RUSTC", &failed_toolchain)
        .env("LLVM_BIN_DIR", &missing_llvm)
        .arg("build")
        .arg(&source)
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    let diagnostic = String::from_utf8(failed.stderr).unwrap();
    assert!(
        diagnostic.contains("runtime Rust compiler failed"),
        "{diagnostic}"
    );
    assert!(diagnostic.contains("exit status: 23"), "{diagnostic}");
    expect(&Command::new(&binary).output().unwrap(), 0, b"", b"");
    let missing_toolchain = directory.as_ref().join("no-rustc");
    let output = cli()
        .env("RUSTC", &missing_toolchain)
        .arg("build")
        .arg(&source)
        .arg("-o")
        .arg(&source)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("overwrite a source file")
    );
    assert_eq!(
        fs::read_to_string(&source).unwrap(),
        "fn main() -> i64 { 0 }"
    );
    let output = cli()
        .env("RUSTC", &missing_toolchain)
        .arg("check")
        .arg(&source)
        .output()
        .unwrap();
    expect(&output, 0, b"checked 5 source file(s)\n", b"");
    for invalid in [false, true] {
        fs::write(
            &source,
            if invalid {
                "fn main() -> i64 { missing() }"
            } else {
                "fn main() -> i64 { 7 }"
            },
        )
        .unwrap();
        let output = cli()
            .env("RUSTC", &missing_toolchain)
            .arg("build")
            .arg(&source)
            .arg("--out")
            .arg(&binary)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(
            error.contains(if invalid {
                "N002"
            } else {
                "cannot invoke runtime Rust compiler"
            }),
            "{error}"
        );
        expect(&Command::new(&binary).output().unwrap(), 0, b"", b"");
    }
    fs::write(&source, "fn main() -> i64 { 7 }").unwrap();
    expect(
        &cli()
            .env("LLVM_BIN_DIR", &missing_llvm)
            .arg("check")
            .arg(&source)
            .output()
            .unwrap(),
        0,
        b"checked 5 source file(s)\n",
        b"",
    );
    let failed = cli()
        .env("LLVM_BIN_DIR", &missing_llvm)
        .arg("build")
        .arg(&source)
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    assert!(
        String::from_utf8(failed.stderr)
            .unwrap()
            .contains("cannot invoke mlir-opt")
    );
    expect(&Command::new(&binary).output().unwrap(), 0, b"", b"");
    assert!(!fs::read_dir(directory.as_ref()).unwrap().any(|entry| {
        entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".vero-")
    }));
}

#[test]
fn project_cli_checks_directory_modules_and_preserves_private_helpers() {
    let directory = Directory::new();
    let app = directory.write(
        "root/app/main.vro",
        "import \"../parser\"
fn main() -> i64 { parser.parse() }",
    );
    let parser = directory.write("root/parser/index.vro", "pub fn parse() -> i64 { digit() }");
    let digits = directory.write("root/parser/digits.vro", "fn digit() -> i64 { 0 }");
    directory.write("root/parser/notes.txt", "not Vero source");
    directory.write("elsewhere/outside.vro", "pub fn value() -> i64 { 1 }");
    let root = app.parent().unwrap().parent().unwrap();
    let outside = root.parent().unwrap().join("elsewhere");
    let invoke = |verb: &str, target: &std::path::Path| {
        cli()
            .current_dir(&outside)
            .arg(verb)
            .arg("--source-root")
            .arg(root)
            .arg(target)
            .output()
            .unwrap()
    };
    let listed = cli()
        .current_dir(&outside)
        .args(["check", "--list-sources", "--source-root"])
        .arg(root)
        .arg(&parser)
        .output()
        .unwrap();
    assert!(
        listed.status.success(),
        "{}",
        String::from_utf8_lossy(&listed.stderr)
    );
    let listed = String::from_utf8(listed.stdout).unwrap();
    let files: Vec<_> = listed
        .lines()
        .filter(|path| !path.starts_with('<'))
        .collect();
    let digits = digits.canonicalize().unwrap();
    let parser = parser.canonicalize().unwrap();
    assert_eq!(files, [digits.to_str().unwrap(), parser.to_str().unwrap()]);
    let out = invoke("run", &app);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    fs::write(
        &app,
        "import \"../parser\"
fn main() -> i64 { parser.digit() }",
    )
    .unwrap();
    let out = invoke("check", &app);
    assert!(String::from_utf8_lossy(&out.stderr).contains("parser.digit is private"));
    fs::write(
        &app,
        "import \"../../elsewhere\"
fn main() -> i64 { 0 }",
    )
    .unwrap();
    let out = invoke("check", &app);
    assert!(String::from_utf8_lossy(&out.stderr).contains("outside source root"));
}

#[test]
fn project_discovery_follows_target_and_respects_nested_boundaries() {
    let directory = Directory::new();
    let manifest = directory.write(
        "outer/vero.toml",
        "source-root = \"src\"\nentry = \"app\"\n",
    );
    let app = directory.write("outer/src/app/main.vro", "fn main() -> i64 { 0 }");
    let nested = directory.write("outer/src/nested/vero.toml", "");
    let client = directory.write("outer/src/nested/main.vro", "pub fn value() -> i64 { 0 }");
    let other = directory.write("elsewhere/vero.toml", "not valid TOML");
    let standalone = directory.write(
        "adhoc/main.vro",
        "import \"../outer/src/nested/main.vro\" as nested\nfn main() -> i64 { nested.value() }",
    );
    let out = cli().arg("check").arg(&standalone).output().unwrap();
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(
        error.contains("standalone file imports cannot enter a declared project"),
        "{error}"
    );
    let check = || {
        let mut cmd = cli();
        cmd.current_dir(other.parent().unwrap()).arg("check");
        cmd
    };
    let out = cli()
        .current_dir(app.parent().unwrap())
        .arg("check")
        .output()
        .unwrap();
    expect(&out, 0, b"checked 5 source file(s)\n", b"");
    let out = check().arg("--project").arg(&manifest).output().unwrap();
    expect(&out, 0, b"checked 5 source file(s)\n", b"");
    let out = cli()
        .current_dir(client.parent().unwrap())
        .arg("check")
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("no default entry"));

    let out = check().arg("--list-sources").arg(&app).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("outer/vero.toml"));
    let out = check().arg("--list-sources").arg(&client).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("nested/vero.toml"));
    let out = check()
        .arg("--project")
        .arg(&manifest)
        .arg(&client)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("is not in project"));
    fs::write(
        &app,
        "import \"../nested\"\nfn main() -> i64 { nested.value() }",
    )
    .unwrap();
    let out = check().arg(&app).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("is not in project"));
    let out = check()
        .arg("--source-root")
        .arg(manifest.parent().unwrap())
        .arg(&client)
        .output()
        .unwrap();
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(
        error.contains("belongs to project") && error.contains("nested/vero.toml"),
        "{error}"
    );

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(
            client.parent().unwrap(),
            app.parent().unwrap().join("alias"),
        )
        .unwrap();
        fs::write(&app, "import \"alias\"\nfn main() -> i64 { alias.value() }").unwrap();
        let out = check().arg(&app).output().unwrap();
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("is not in project"));
    }

    fs::write(nested, "source-rooot = \".\"").unwrap();
    let out = check().arg(&client).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown project key source-rooot"));
}

#[test]
fn dependency_root_diagnostic_distinguishes_exports_from_the_default_entry() {
    let directory = Directory::new();
    let project = directory.write(
        "app/vero.toml",
        "entry = \".\"\n[dependencies]\nreport = \"../lib\"\n",
    );
    let library = directory.write(
        "lib/vero.toml",
        "name = \"example.report\"\nentry = \"code\"\n",
    );
    directory.write(
        "lib/code/api.vro",
        "pub fn print_total() -> Result[void, IoError] { print_int(42) }",
    );
    let unrelated = directory
        .write("unrelated/readme.txt", "")
        .parent()
        .unwrap()
        .to_owned();
    let check = |manifest: &std::path::Path| {
        cli()
            .arg("check")
            .arg("--project")
            .arg(manifest)
            .current_dir(&unrelated)
            .output()
            .unwrap()
    };
    let out = check(&library);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let main = directory.write("app/main.vro", "");
    for code in [
        "import report\nfn main() -> Result[void, IoError] { report.print_total() }",
        "import report.print_total\nfn main() -> Result[void, IoError] { print_total() }",
    ] {
        fs::write(&main, code).unwrap();
        let out = check(&project);
        assert_eq!(out.status.code(), Some(1));
        assert!(out.stdout.is_empty());
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(
            error.contains(
                "main.vro:1:1: N004: dependency report has no selected .vro files in source-root"
            ),
            "{error}"
        );
        assert!(
            error.contains("imports use source-root, not entry"),
            "{error}"
        );
    }

    fs::write(
        &library,
        "name = \"example.report\"\nsource-root = \"code\"\nentry = \".\"\n",
    )
    .unwrap();
    let out = cli()
        .arg("run")
        .arg("--project")
        .arg(&project)
        .current_dir(&unrelated)
        .output()
        .unwrap();
    expect(&out, 0, b"42\n", b"");
}

#[test]
fn local_dependencies_share_nominal_identity_without_exposing_internal_modules() {
    let directory = Directory::new();
    directory.write(
        "app/vero.toml",
        "entry = \"app\"\n[dependencies]\nparser = \"../lib\"\nother = \"../lib\"\n",
    );
    directory.write(
        "lib/vero.toml",
        "name = \"example.parser\"\nsource-root = \"src\"\n[dependencies]\nvalues = \"../values\"\n",
    );
    directory.write("lib/src/api.vro", "import \"internal\"\nimport values\npub struct Row { pub value: i64 }\npub fn parse() -> Row { Row { value: internal.value() } }\npub fn read(row: Row) -> i64 { row.value }\npub fn read_token(token: values.Token) -> i64 { token.value }");
    directory.write("values/vero.toml", "name = \"example.values\"\n");
    directory.write("values/api.vro", "pub struct Token { pub value: i64 }\npub fn token() -> Token { Token { value: 42 } }\npub fn answer() -> i64 { 42 }");
    directory.write(
        "lib/src/internal/implementation.vro",
        "import values\npub fn value() -> i64 { values.answer() }",
    );
    let main = directory.write("app/app/main.vro", "import parser\nimport other as second\nfn main() -> i64 { second.read(parser.parse()) - 42 }");
    let out = cli().arg("run").arg(&main).output().unwrap();
    expect(&out, 0, b"", b"");

    fs::write(&main, "import parser\nfn main() -> i64 { parser.value() }").unwrap();
    let out = cli().arg("check").arg(&main).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown declaration parser.value"));

    fs::write(
        &main,
        "import parser\nimport values\nfn main() -> i64 { 0 }",
    )
    .unwrap();
    let out = cli().arg("check").arg(&main).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown project dependency values"));

    // A direct edge and the parser's transitive edge must agree on Token.
    directory.write(
        "app/vero.toml",
        "[dependencies]\nparser = \"../lib\"\nvalues = \"../values\"\n",
    );
    fs::write(
        &main,
        "import parser\nimport values\nfn main() -> i64 { parser.read_token(values.token()) - 42 }",
    )
    .unwrap();
    expect(&cli().arg("run").arg(&main).output().unwrap(), 0, b"", b"");

    fs::write(
        &main,
        "import \"../../lib/src/internal\"\nfn main() -> i64 { internal.value() }",
    )
    .unwrap();
    let out = cli().arg("check").arg(&main).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("outside source root"));

    directory.write("collision/vero.toml", "name = \"example.parser\"");
    directory.write("collision/value.vro", "pub fn value() -> i64 { 1 }");
    directory.write(
        "app/vero.toml",
        "[dependencies]\nparser = \"../lib\"\nother = \"../collision\"\n",
    );
    fs::write(&main, "import parser\nimport other\nfn main() -> i64 { 0 }").unwrap();
    let out = cli().arg("check").arg(&main).output().unwrap();
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(
        error.contains("project identity example.parser has two declarations"),
        "{error}"
    );
}

#[test]
fn byte_lines_views_outlive_the_cursor_and_preserve_exact_delimiters() {
    let directory = Directory::new();
    let source = r#"
import std.bytes.{equal, lines}
fn main() -> i64 {
    var data = Bytes.new()
    data.push(65).unwrap()
    data.push(13).unwrap()
    data.push(10).unwrap()
    data.push(10).unwrap()
    data.push(66).unwrap()
    let (first, last) = {
        var cursor = lines(data.view())
        var first = None
        for line in mut cursor {
            first = Some(line)
            break
        }
        let blank = cursor.next().unwrap()
        assert(equal(blank, b""))
        var last = None
        for line in mut cursor {
            assert(match last { .None => true, _ => false })
            last = Some(line)
        }
        assert(match cursor.next() { .None => true, _ => false })
        assert(match cursor.next() { .None => true, _ => false })
        (first.unwrap(), last.unwrap())
    }
    assert(equal(first, b"A\r"))
    assert(equal(last, b"B"))
    data.push(67).unwrap()
    var count = 0
    for line in lines(b"\n") {
        assert(equal(line, b""))
        count += 1
    }
    assert(count == 1)
    0
}
"#;
    let binary = directory.build(source, "byte-lines");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
    let grow = "    data.push(67).unwrap()\n";
    for retained in ["first", "last"] {
        let site = format!("    assert(equal({retained},");
        let conflict = source
            .replace(grow, "")
            .replace(&site, &format!("{grow}{site}"));
        let diagnostic = vero::check_source(&conflict)
            .err()
            .expect("line must retain the input loan");
        assert_eq!(diagnostic.code, "B002", "{diagnostic:?}");
        assert_eq!(diagnostic.span.start, conflict.find(grow).unwrap() + 4);
    }
}

#[test]
fn log_summary_counts_levels_and_reports_invalid_lines() {
    let examples = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let project = examples.join("log-summary/vero.toml");
    let directory = Directory::new();
    let map = examples.join("byte-map");
    expect(
        &cli()
            .args(["test", "--project"])
            .arg(map.join("vero.toml"))
            .current_dir(directory.as_ref())
            .output()
            .unwrap(),
        0,
        format!("ok {}\n", map.canonicalize().unwrap().display()).as_bytes(),
        b"",
    );
    let executable = directory.as_ref().join("log-summary");
    expect(
        &cli()
            .args(["build", "--project"])
            .arg(project)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap(),
        0,
        b"",
        b"",
    );
    let run = |input: &str| {
        let path = directory.write("input.log", input);
        Command::new(&executable).arg(path).output().unwrap()
    };
    expect(
        &run("INFO one\nWARN two\nINFO \nERROR no final LF"),
        0,
        b"INFO\t2\nWARN\t1\nERROR\t1\n",
        b"",
    );
    expect(&run(""), 0, b"", b"");
    for record in ["", "WARN", " WARN", "bad message", "IN\tFO message"] {
        expect(
            &run(&format!("INFO one\n{record}\n")),
            2,
            b"",
            b"invalid log record on line 2\n",
        );
    }
    let input = directory.write("stdin.log", "WARN a\nWARN b\n");
    let pipe = Command::new(executable)
        .arg("-")
        .stdin(fs::File::open(input).unwrap())
        .output()
        .unwrap();
    expect(&pipe, 0, b"WARN\t2\n", b"");
}

#[test]
fn log_summary_batches_release_input_and_keep_first_seen_order() {
    let directory = Directory::new();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/log-summary");
    let executable = directory.build_file(&root.join("batch"), "log-summary-batch");
    let tested = cli()
        .args(["test", "--project"])
        .arg(root.join("vero.toml"))
        .current_dir(directory.as_ref())
        .output()
        .unwrap();
    expect(
        &tested,
        0,
        format!(
            "ok {}\n",
            root.join("tests").canonicalize().unwrap().display()
        )
        .as_bytes(),
        b"",
    );
    directory.write("first.log", "WARN one\nINFO two\n");
    directory.write("second.log", "INFO three\nERROR four\nWARN five");
    directory.write("bad.log", "WARN six\ninvalid\n");
    directory.write("new.log", "ZZ new\n");
    let many: String = (0..256)
        .map(|n| {
            format!(
                "{}{} record\n",
                char::from(b'A' + (n / 26) as u8),
                char::from(b'A' + (n % 26) as u8)
            )
        })
        .collect();
    directory.write("many.log", &many);
    directory.write("over-limit.log", "WARN ignored\n".to_owned() + &many);
    let run = |files: &[&str]| {
        Command::new(&executable)
            .current_dir(directory.as_ref())
            .args(files)
            .output()
            .unwrap()
    };
    expect(
        &run(&["first.log", "second.log"]),
        0,
        b"WARN\t2\nINFO\t2\nERROR\t1\n",
        b"",
    );
    expect(
        &run(&["first.log", "bad.log"]),
        2,
        b"",
        b"input 2: invalid log record on line 2\n",
    );
    expect(
        &run(&["many.log", "new.log"]),
        2,
        b"",
        b"input 2: too many distinct levels\n",
    );
    expect(
        &run(&[
            "--skip-rejected",
            "first.log",
            "bad.log",
            "over-limit.log",
            "second.log",
        ]),
        2,
        b"WARN\t2\nINFO\t2\nERROR\t1\n",
        b"input 2: invalid log record on line 2\ninput 3: too many distinct levels\n",
    );
    expect(
        &run(&["--skip-rejected", "first.log", "missing.log", "second.log"]),
        1,
        b"",
        b"IoError.Open\n",
    );
    for files in [&[][..], &["--skip-rejected"][..]] {
        expect(
            &run(files),
            2,
            b"",
            b"usage: log-summary-batch [--skip-rejected] FILE...\n",
        );
    }
}

#[test]
fn csv_report_groups_equivalent_fields_and_rejects_ragged_rows() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/csv-report");
    let directory = Directory::new();
    let executable = directory.as_ref().join("csv-report");
    let tested = cli()
        .arg("test")
        .arg("--project")
        .arg(root.join("vero.toml"))
        .current_dir(directory.as_ref())
        .output()
        .unwrap();
    let summary = root.join("tests/summary").canonicalize().unwrap();
    let output = root.join("tests/output").canonicalize().unwrap();
    expect(
        &tested,
        0,
        format!("ok {}\nok {}\n", summary.display(), output.display()).as_bytes(),
        b"",
    );
    let private = cli()
        .args(["test", "--project"])
        .arg(root.join("summary/vero.toml"))
        .current_dir(directory.as_ref())
        .output()
        .unwrap();
    let summary = root.join("summary").canonicalize().unwrap();
    expect(
        &private,
        0,
        format!("ok {}\n", summary.display()).as_bytes(),
        b"",
    );
    let built = cli()
        .arg("build")
        .arg("--project")
        .arg(root.join("vero.toml"))
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    expect(&built, 0, b"", b"");
    for args in [&[][..], &["-", "team", "amount", "extra"][..]] {
        let output = Command::new(&executable).args(args).output().unwrap();
        expect(
            &output,
            2,
            b"",
            b"usage: csv-report INPUT|- GROUP_COLUMN [SUM_COLUMN]\n",
        );
    }
    let mut child = Command::new(&executable)
        .args(["-", "team", "amount"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::Write as _;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"team,amount\na,2\na,3\n")
        .unwrap();
    expect(
        &child.wait_with_output().unwrap(),
        0,
        b"value,sum\n\"a\",5\n",
        b"",
    );

    let report = |path: &std::path::Path, column: &str| {
        Command::new(&executable)
            .arg(path)
            .arg(column)
            .output()
            .unwrap()
    };
    expect(
        &report(&root.join("sample.csv"), "team"),
        0,
        b"value,count\n\"Red\",2\n\"Blue, Green\",2\n\"A \"\"quoted\"\"\nname\",1\n\"\",1\n",
        b"",
    );
    // Force collisions and repeated resizes, then look up all old IDs in reverse order.
    let mut many = String::from("team\n");
    let mut expected = String::from("value,count\n");
    for id in 0..128 {
        many.push_str(&format!("key-{id}\n"));
        expected.push_str(&format!("\"key-{id}\",2\n"));
    }
    for id in (0..128).rev() {
        many.push_str(&format!("\"key-{id}\"\n"));
    }
    let many = directory.write("many.csv", &many);
    expect(&report(&many, "team"), 0, expected.as_bytes(), b"");

    let sum = |input: &str| {
        let file = directory.write("amounts.csv", input);
        Command::new(&executable)
            .arg(file)
            .args(["team", "amount"])
            .output()
            .unwrap()
    };
    expect(
        &sum("team,amount\na,\"-9223372036854775808\"\nb,+2\na,3\nc,9223372036854775807\n"),
        0,
        b"value,sum\n\"a\",-9223372036854775805\n\"b\",2\n\"c\",9223372036854775807\n",
        b"",
    );
    for invalid in [
        "9223372036854775808",
        "-9223372036854775809",
        "-",
        "",
        " 2",
        "2e3",
    ] {
        expect(
            &sum(&format!("team,amount\na,1\na,{invalid}\n")),
            2,
            b"",
            b"invalid integer on record 3\n",
        );
    }
    expect(
        &sum("team,amount\na,9223372036854775807\na,1\n"),
        2,
        b"",
        b"sum overflow on record 3\n",
    );

    // The whole record is parsed before checking width, and width before parsing the number.
    expect(
        &sum("team,amount\na,-,extra\n"),
        2,
        b"",
        b"wrong number of fields on record 2\n",
    );
    expect(
        &sum("team,amount\na,-,bad\"quote\n"),
        2,
        b"",
        b"unexpected quote at byte 19\n",
    );

    let trailing = directory.write("trailing-empty.csv", "id,team\n1,\n2,");
    expect(&report(&trailing, "team"), 0, b"value,count\n\"\",2\n", b"");
    let invalid_field = directory.write("bad-quote.csv", "team,amount\na\"b,1\n");
    expect(
        &report(&invalid_field, "team"),
        2,
        b"",
        b"unexpected quote at byte 13\n",
    );
    let malformed = directory.write("ragged.csv", "team,region\nRed,west\nBlue\n");
    expect(
        &report(&malformed, "team"),
        2,
        b"",
        b"wrong number of fields on record 3\n",
    );
    let duplicate = directory.write("duplicate.csv", "\"team\",team\n");
    expect(&report(&duplicate, "team"), 2, b"", b"duplicate column\n");
    expect(
        &report(&root.join("sample.csv"), "missing"),
        2,
        b"",
        b"column not found\n",
    );
}

#[test]
fn fallible_list_growth_preserves_contents_and_accepts_affine_items() {
    let directory = Directory::new();
    let source = directory.write(
        "main.vro",
        r#"import std.alloc.{AllocationError, PushError}
fn insert[T](target: mut List[T], item: T) -> Result[void, PushError[T]] {
    target.try_push(item)
}
fn main() -> Result[i64, AllocationError] {
    var values: List[Bytes] = List[_].new()
    var item = Bytes.new()
    item.push(77).unwrap()
    match insert(mut values, item) {
        Ok(()) => {},
        Err(refusal) => { return Err(refusal.error) }
    }
    let maximum: int = 9223372036854775807
    match values.try_reserve(maximum) {
        Err(AllocationError.CapacityOverflow) => {},
        _ => { return Ok(1) }
    }
    values.try_reserve(8)?
    assert(values.len() == 1 and values[0].at(0) == 77)
    Ok(0)
}
"#,
    );
    expect(
        &cli().arg("run").arg(&source).output().unwrap(),
        0,
        b"",
        b"",
    );
}

#[test]
fn byte_equality_compares_contents_of_independent_views() {
    let directory = Directory::new();
    let source = directory.write(
        "main.vro",
        r#"import std.bytes as byte
fn main() -> i64 {
    var data = Bytes.new()
    data.push(0xff).unwrap()
    data.push(0).unwrap()
    data.push(0x41).unwrap()
    let view = data.view()
    assert(byte.equal(view.slice(0, 2), b"\xff\0"))
    assert(not byte.equal(view.slice(0, 2), b"\xffA"))
    assert(not byte.equal(view.slice(0, 2), view))
    assert(byte.equal(view.slice(2, 2), b""))
    0
}
"#,
    );
    expect(&cli().arg("run").arg(source).output().unwrap(), 0, b"", b"");
}

#[test]
fn process_args_exclude_invocation_name_and_preserve_unix_bytes() {
    use std::os::unix::ffi::OsStrExt as _;

    let directory = Directory::new();
    let main = directory.write(
        "main.vro",
        r#"import std.process
fn main() -> Result[i64, IoError] {
    let args = process.args()
    print_int(args.len())?
    assert(match args.get(-1) { .None => { true }, Some(_) => { false } })
    assert(match args.get(args.len()) { .None => { true }, Some(_) => { false } })
    match move args.get(0) {
        Some(value) => { print_view(value.view())? },
        .None => {}
    }
    Ok(0)
}"#,
    );
    let binary = directory.as_ref().join("args-check");
    let built = cli()
        .arg("build")
        .arg(main)
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    expect(&built, 0, b"", b"");
    expect(&Command::new(&binary).output().unwrap(), 0, b"0\n", b"");
    let raw = std::ffi::OsStr::from_bytes(b"\xffname");
    let output = Command::new(&binary)
        .args([raw, std::ffi::OsStr::new("second")])
        .output()
        .unwrap();
    expect(&output, 0, b"2\n\xffname", b"");
}

#[test]
fn bounded_stdin_preserves_bytes_and_does_not_read_past_detection_byte() {
    let directory = Directory::new();
    let main = directory.write(
        "main.vro",
        r#"import std.process
import std.io.read_stdin
fn main() -> Result[i64, IoError] {
    let args = process.args().get(0).ok_or(IoError.Argument)?
    let limit = if args.at(0) == b'0' { 0 } else { 2 }
    match read_stdin(-1) {
        Err(IoError.TooLarge) => {},
        _ => { return Ok(9) }
    }
    match move read_stdin(limit) {
        Ok(data) => {
            print_view(data.view())?
            Ok(0)
        },
        Err(IoError.TooLarge) => {
            let tail = read_stdin(2)?
            print_view(tail.view())?
            Ok(2)
        },
        Err(error) => { Err(error) }
    }
}"#,
    );
    let binary = directory.as_ref().join("stdin-reader");
    let built = cli()
        .arg("build")
        .arg(&main)
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    expect(&built, 0, b"", b"");
    for (limit, input, status, stdout) in [
        ("2", b"\0\xff".as_slice(), 0, b"\0\xff".as_slice()),
        ("2", b"abcde", 2, b"de"),
        ("0", b"", 0, b""),
        ("0", b"x", 2, b""),
    ] {
        let mut child = Command::new(&binary)
            .arg(limit)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        use std::io::Write as _;
        child.stdin.take().unwrap().write_all(input).unwrap();
        expect(&child.wait_with_output().unwrap(), status, stdout, b"");
    }
    let write_only = fs::OpenOptions::new()
        .write(true)
        .open("/dev/null")
        .unwrap();
    let failed = Command::new(binary)
        .arg("2")
        .stdin(write_only)
        .output()
        .unwrap();
    expect(&failed, 1, b"", b"IoError.Read\n");
}

#[test]
fn standard_writers_route_exact_bytes_and_propagate_refusal() {
    let directory = Directory::new();
    let main = directory.write(
        "main.vro",
        r#"import std.io.{stdout, stderr}
fn main() -> i64 {
    var out = stdout()
    var err = stderr()
    assert(match err.write_all(b"") { Ok(()) => { true }, Err(_) => { false } })
    assert(match out.write_all(b"data\0") { Ok(()) => { true }, Err(_) => { false } })
    assert(match out.write_int(9223372036854775807) { Ok(()) => { true }, Err(_) => { false } })
    match err.write_int(-9223372036854775808) {
        Ok(()) => {
            assert(match err.write_all(b"\0warning") { Ok(()) => { true }, Err(_) => { false } })
            0
        },
        Err(IoError.Write) => { 17 },
        Err(_) => { 18 }
    }
}
"#,
    );
    let binary = directory.as_ref().join("writer");
    let built = cli()
        .arg("build")
        .arg(&main)
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    expect(&built, 0, b"", b"");
    expect(
        &Command::new(&binary).output().unwrap(),
        0,
        b"data\x009223372036854775807",
        b"-9223372036854775808\0warning",
    );
    let read_only = fs::File::open("/dev/null").unwrap();
    let failed = Command::new(binary).stderr(read_only).output().unwrap();
    expect(&failed, 17, b"data\x009223372036854775807", b"");
}

#[test]
fn concrete_write_protocol_preserves_bytes_and_associated_errors() {
    let directory = Directory::new();
    let main = directory.write("main.vro", include_str!("fixtures/traits/write/main.vro"));
    let binary = directory.as_ref().join("write");
    let built = cli()
        .arg("build")
        .arg(&main)
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    expect(&built, 0, b"", b"");
    let stdout = b"data\0\xff2\n1\n";
    expect(
        &Command::new(&binary).output().unwrap(),
        0,
        stdout,
        b"\xffwarning\0\n",
    );
    let read_only = fs::File::open("/dev/null").unwrap();
    let failed = Command::new(binary).stderr(read_only).output().unwrap();
    expect(&failed, 17, stdout, b"");
}

#[test]
fn build_cannot_replace_project_manifests() {
    let directory = Directory::new();
    let config = "entry = \"app\"\n[dependencies]\nschedule = \"schedule\"\n";
    let manifest = directory.write("vero.toml", config);
    let dependency_config = "name = \"schedule\"\n";
    let dependency = directory.write("schedule/vero.toml", dependency_config);
    directory.write("schedule/api.vro", "pub fn answer() -> i64 { 0 }");
    directory.write(
        "app/main.vro",
        "import schedule.answer\nfn main() -> i64 { answer() }",
    );
    let alias = directory.as_ref().join("alias.toml");
    std::os::unix::fs::symlink(&dependency, &alias).unwrap();

    for output in [&manifest, &dependency, &alias] {
        let out = cli()
            .env("RUSTC", directory.as_ref().join("no-rustc"))
            .arg("build")
            .arg("--project")
            .arg(&manifest)
            .arg("-o")
            .arg(output)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(error.contains("overwrite a project manifest"), "{error}");
    }
    assert_eq!(fs::read_to_string(manifest).unwrap(), config);
    assert_eq!(fs::read_to_string(dependency).unwrap(), dependency_config);
    assert!(alias.is_symlink());
}

#[test]
fn standalone_standard_member_imports_bind_only_public_selected_names() {
    let directory = Directory::new();
    let source = "import std.{text.{Text as OwnedText, InvalidText}, text as words, alloc.AllocationError,}\nimport words.Text\nfn main() -> i64 { let value: OwnedText = Text.new()\nif value.len() == 0 { 0 } else { 1 } }";
    assert!(vero::check_source(source).is_ok());
    let main = directory.write("main.vro", source);
    expect(&cli().arg("run").arg(&main).output().unwrap(), 0, b"", b"");

    fs::write(
        &main,
        "import std.text.Text\nfn main() -> i64 { text.Text.new().len() }",
    )
    .unwrap();
    let out = cli().arg("check").arg(&main).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown declaration text"));
}

#[test]
fn project_reexports_preserve_canonical_types_and_privacy() {
    let directory = Directory::new();
    directory.write("app/vero.toml", "[dependencies]\napi = \"../lib\"\n");
    directory.write("lib/vero.toml", "name = \"example.lib\"\n");
    let facade = directory.write(
        "lib/facade.vro",
        "pub import .bridge.{Row as Record, new, new,}\n",
    );
    directory.write("lib/bridge/exports.vro", "import \"../impl\" as implementation\npub import implementation.Row\npub import implementation.new\n");
    directory.write("lib/impl/row.vro", "pub struct Row { value: i64 }\nimpl Row { pub fn get(self: ref Row) -> i64 { self.value } }\npub fn new() -> Row { Row { value: 42 } }\nfn hidden() -> i64 { 1 }");
    let main = directory.write(
        "app/main.vro",
        "import api.{Record as Row, new as make}\nfn main() -> i64 { let row: Row = make()\nrow.get() - 42 }",
    );
    expect(&cli().arg("run").arg(&main).output().unwrap(), 0, b"", b"");
    let sibling = directory.write("app/sibling.vro", "fn unrelated() -> i64 { make().get() }");
    let out = cli().arg("check").arg(&main).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown declaration make"));
    fs::remove_file(sibling).unwrap();

    fs::write(
        &main,
        "import api.Record\nfn main() -> i64 { api.new().get() }",
    )
    .unwrap();
    let out = cli().arg("check").arg(&main).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("unknown declaration api"));

    fs::write(&main, "import api\nfn main() -> i64 { api.new().value }").unwrap();
    let out = cli().arg("check").arg(&main).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("private"));

    fs::write(
        &facade,
        "import \"impl\" as implementation\npub import implementation.hidden",
    )
    .unwrap();
    let out = cli().arg("check").arg(&main).output().unwrap();
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("cannot re-export private declaration hidden")
    );

    fs::write(&facade, "import \"bridge\"\npub import bridge.Row\n").unwrap();
    directory.write("lib/bridge/exports.vro", "pub import ..{Row}\n");
    let out = cli().arg("check").arg(&main).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("cyclic re-export"));

    fs::write(&main, "import ..lib.{Row}\nfn main() -> i64 { 0 }").unwrap();
    let out = cli().arg("check").arg(&main).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("outside source root"));
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
#[test]
fn project_selects_only_host_os_sources() {
    let directory = Directory::new();
    let manifest = directory.write("project/vero.toml", "entry = \"app\"\n[source-os]\n\"app/darwin.vro\" = \"macos\"\n\"app/linux.vro\" = \"linux\"\n");
    let main = directory.write(
        "project/app/main.vro",
        "fn main() -> i64 { platform() - 42 }",
    );
    let (active, inactive) = if cfg!(target_os = "macos") {
        ("darwin", "linux")
    } else {
        ("linux", "darwin")
    };
    directory.write(
        &format!("project/app/{active}.vro"),
        "fn platform() -> i64 { 42 }",
    );
    let inactive_file = directory.write(&format!("project/app/{inactive}.vro"), "not valid source");
    let out = cli()
        .args(["check", "--list-sources"])
        .arg(&main)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let listed = String::from_utf8_lossy(&out.stdout);
    assert!(listed.contains(&format!("/{active}.vro")));
    assert!(!listed.contains(&format!("/{inactive}.vro")));
    expect(&cli().arg("run").arg(&main).output().unwrap(), 0, b"", b"");
    let out = cli().arg("check").arg(&inactive_file).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not selected for host OS"));

    fs::remove_file(inactive_file).unwrap();
    let out = cli().arg("check").arg(&main).output().unwrap();
    assert!(!out.status.success());
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(
        error.contains("cannot open source-os file")
            && error.contains(manifest.to_str().unwrap().rsplit('/').next().unwrap()),
        "{error}"
    );
}

#[test]
fn test_list_previews_manifest_selection_without_loading_sources() {
    let directory = Directory::new();
    directory.write(
        "project/vero.toml",
        "source-root = \"src\"\ntests = [\"tests/zeta\", \"tests/alpha\"]",
    );
    let broken = directory.write("project/src/tests/zeta/main.vro", "not valid source");
    directory.write("project/src/tests/alpha/main.vro", "fn main() -> i64 { 7 }");
    let list = |args: &[&str]| {
        cli()
            .current_dir(broken.parent().unwrap())
            .args(["test", "--list"])
            .args(args)
            .output()
            .unwrap()
    };

    expect(&list(&[]), 0, b"tests/zeta\ntests/alpha\n", b"");
    expect(&list(&["--filter", "zeta"]), 0, b"tests/zeta\n", b"");
    let no_match = list(&["--filter", "ZETA"]);
    assert_eq!(no_match.status.code(), Some(1));
    assert!(no_match.stdout.is_empty());
    assert!(String::from_utf8_lossy(&no_match.stderr).contains("no test modules match filter"));

    let conflict = list(&["--keep-going"]);
    assert!(!conflict.status.success());
    assert!(conflict.stdout.is_empty());
    assert!(String::from_utf8_lossy(&conflict.stderr).contains("--keep-going"));

    // Listing validates the full declaration just like running a filtered test.
    fs::remove_dir_all(broken.parent().unwrap().with_file_name("alpha")).unwrap();
    let invalid = list(&["--filter", "zeta"]);
    assert_eq!(invalid.status.code(), Some(1));
    assert!(invalid.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&invalid.stderr).contains("cannot open test target tests/alpha")
    );
}

#[test]
fn declared_test_modules_run_independently_and_report_failure() {
    let directory = Directory::new();
    let manifest = directory.write(
        "project/vero.toml",
        "entry = \"app\"\ntests = [\"tests/passes\", \"tests/fails\", \"tests/broken\", \"tests/last\"]",
    );
    directory.write("project/app/main.vro", "fn main() -> i64 { 0 }");
    directory.write(
        "project/tests/passes/helper.vro",
        "fn private() -> i64 { 0 }",
    );
    let companion = directory.write(
        "project/tests/passes/main.test.vro",
        "import \"../../app\"\nfn main() -> i64 { private() }",
    );
    directory.write("project/app/never.test.vro", "not valid source");
    let out = cli().arg("check").arg(&companion).output().unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("is a test source"));
    directory.write("project/tests/fails/main.vro", "fn main() -> i64 { 7 }");
    directory.write("project/tests/broken/main.vro", "not valid source");
    directory.write("project/tests/last/main.vro", "fn main() -> i64 { 0 }");
    let unselected = directory.write("project/tests/untargeted/main.vro", "not valid source");
    let out = cli()
        .arg("check")
        .arg("--project")
        .arg(&manifest)
        .arg("--list-sources")
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(!String::from_utf8_lossy(&out.stdout).contains("/tests/"));

    use std::os::unix::fs::PermissionsExt;
    let runtime_calls = directory.as_ref().join("runtime-calls");
    let wrapper = directory.write(
        "count-rustc",
        "#!/bin/sh\nset -eu\nprintf '%s\\n' runtime >> \"$RUNTIME_CALLS\"\nexec \"$REAL_RUSTC\" \"$@\"\n",
    );
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700)).unwrap();
    let scratch = directory.as_ref().join("scratch");
    fs::create_dir(&scratch).unwrap();
    let out = cli()
        .current_dir(unselected.parent().unwrap())
        .env(
            "REAL_RUSTC",
            std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()),
        )
        .env("RUSTC", wrapper)
        .env("RUNTIME_CALLS", &runtime_calls)
        .env("TMPDIR", &scratch)
        .arg("test")
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("tests/passes"));
    let diagnostic = String::from_utf8_lossy(&out.stderr);
    assert!(
        diagnostic.contains("tests/fails") && diagnostic.contains('7'),
        "{diagnostic}"
    );
    assert_eq!(fs::read_to_string(runtime_calls).unwrap(), "runtime\n");
    assert!(!diagnostic.contains("tests/broken"), "{diagnostic}");
    assert!(!String::from_utf8_lossy(&out.stdout).contains("tests/last"));

    let kept = cli()
        .arg("test")
        .arg("--project")
        .arg(&manifest)
        .arg("--keep-going")
        .output()
        .unwrap();
    assert_eq!(kept.status.code(), Some(1));
    let stdout = String::from_utf8(kept.stdout).unwrap();
    assert!(
        stdout.contains("tests/passes\n") && stdout.contains("tests/last\n"),
        "{stdout}"
    );
    assert!(
        stdout.ends_with("test modules: 2 passed, 2 failed\n"),
        "{stdout}"
    );
    let stderr = String::from_utf8(kept.stderr).unwrap();
    assert!(
        stderr.contains("tests/fails failed:") && stderr.contains("tests/broken:"),
        "{stderr}"
    );
    let filtered = |filter| {
        cli()
            .arg("test")
            .arg("--project")
            .arg(&manifest)
            .args(["--filter", filter, "--keep-going"])
            .output()
            .unwrap()
    };
    let selected = filtered("ts/last");
    expect(
        &selected,
        0,
        format!(
            "ok {}\ntest modules: 1 passed, 0 failed\n",
            manifest
                .parent()
                .unwrap()
                .join("tests/last")
                .canonicalize()
                .unwrap()
                .display()
        )
        .as_bytes(),
        b"",
    );
    let no_match = filtered("LAST");
    assert_eq!(no_match.status.code(), Some(1));
    assert!(no_match.stdout.is_empty());
    assert!(
        String::from_utf8_lossy(&no_match.stderr).contains("no test modules match filter \"LAST\"")
    );
    assert!(fs::read_dir(scratch).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".vero-")
    }));
}

#[test]
fn project_discovery_rejects_invalid_roots_without_falling_back() {
    let directory = Directory::new();
    let target = directory.write("project/main.vro", "fn main() -> i64 { 0 }");
    directory.write("project/src/lib.vro", "pub fn value() -> i64 { 0 }");
    let foreign = directory.write("foreign/lib.vro", "pub fn value() -> i64 { 0 }");
    let manifest = target.with_file_name("vero.toml");
    let check = || cli().arg("check").arg(&target).output().unwrap();
    assert!(check().status.success());

    for (config, diagnostic) in [
        ("source-root = \"src\"", "outside source root"),
        (
            "source-root = \"../foreign\"",
            "source-root escapes the project directory",
        ),
        (
            "source-root = \"missing\"",
            "cannot open source-root missing",
        ),
        ("source-root = \"\"", "must be a nonempty relative path"),
        ("source-root = false", "must be a relative path string"),
    ] {
        fs::write(&manifest, config).unwrap();
        let out = check();
        assert!(!out.status.success());
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(error.contains(diagnostic), "{error}");
    }

    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(foreign.parent().unwrap(), target.with_file_name("linked"))
            .unwrap();
        fs::write(&manifest, "source-root = \"linked\"").unwrap();
        let out = check();
        assert!(!out.status.success());
        assert!(
            String::from_utf8_lossy(&out.stderr)
                .contains("source-root escapes the project directory")
        );
    }

    fs::remove_file(&manifest).unwrap();
    fs::create_dir(&manifest).unwrap();
    let out = check();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("expected a regular project file"));
}

#[test]
fn directory_graph_canonicalizes_cycle_and_reports_both_duplicate_sites() {
    let directory = Directory::new();
    let anchor = directory.write("root/app/anchor.vro", "# Not the entry declaration.\n");
    let main = directory.write(
        "root/app/run.vro",
        "import \"../parser\" as parser\nimport \"../parser/../parser\" as parser\npub fn seed() -> i64 { 2 }\nfn main() -> i64 { parser.parse() - 2 }",
    );
    directory.write(
        "root/parser/parse.vro",
        "import \"../app\"\npub fn parse() -> i64 { app.seed() }",
    );
    let root = anchor.parent().unwrap().parent().unwrap();
    let output = cli()
        .arg("run")
        .arg("--source-root")
        .arg(root)
        .arg(&anchor)
        .output()
        .unwrap();
    expect(&output, 0, b"", b"");
    assert_eq!(
        vero::compile_project(root, &anchor).unwrap().source_count(),
        7
    );

    fs::write(&anchor, "pub fn seed() -> i64 { 3 }").unwrap();
    let error = vero::compile_project(root, &main)
        .err()
        .expect("accepted duplicate declaration");
    assert!(
        error.contains("N001") && error.contains("previous declaration"),
        "{error}"
    );
    assert!(
        error.contains("anchor.vro:1:") && error.contains("run.vro:3:"),
        "{error}"
    );

    directory.write("root/other/lib.vro", "pub fn parse() -> i64 { 0 }");
    fs::write(
        &main,
        "import \"../parser\" as parser\nimport \"../other\" as parser\nfn main() -> i64 { 0 }",
    )
    .unwrap();
    let error = vero::compile_project(root, &main)
        .err()
        .expect("accepted two different modules under one alias");
    assert!(error.contains("duplicate import alias parser"), "{error}");
}

#[test]
fn file_graph_resolves_public_symbols_deduplicates_and_rejects_invalid_edges() {
    let directory = Directory::new();
    directory.write("shared.vro", "pub fn value() -> i64 { 4 }");
    directory.write(
        "left.vro",
        "import \"shared.vro\"\npub fn value() -> i64 { shared.value() }",
    );
    directory.write(
        "right.vro",
        "import \"./shared.vro\"\npub fn value() -> i64 { shared.value() }",
    );
    let main = directory.write("main.vro", "import \"left.vro\"\nimport \"right.vro\"\nfn main() -> i64 { left.value() + right.value() }");
    assert_eq!(vero::compile(&main).unwrap().source_count(), 8);
    fs::write(
        &main,
        "import \"shared.vro\"\nimport \"./shared.vro\"\nfn main() -> i64 { 0 }",
    )
    .unwrap();
    let error = vero::compile(&main).err().expect("invalid graph accepted");
    assert!(error.contains("duplicate import alias"), "{error}");
    fs::create_dir(main.parent().unwrap().join("library")).unwrap();
    directory.write("library/lib.vro", "pub fn value() -> i64 { 4 }");
    fs::write(
        &main,
        "import \"library\"\nfn main() -> i64 { library.value() }",
    )
    .unwrap();
    let error = vero::compile(&main)
        .err()
        .expect("directory import accepted");
    assert!(
        error.contains("directory import requires --source-root"),
        "{error}"
    );
    assert!(error.contains("import a .vro file explicitly"), "{error}");
    fs::write(
        &main,
        "import \"library/lib.vro\" as library\nfn main() -> i64 { library.value() }",
    )
    .unwrap();
    assert!(vero::compile(&main).is_ok());

    directory.write("IoError.vro", "pub fn value() -> i64 { 4 }");
    fs::write(&main, "import \"IoError.vro\"\nfn main() -> i64 { 0 }").unwrap();
    assert!(
        vero::compile(&main)
            .err()
            .unwrap()
            .contains("reserved builtin name")
    );
    directory.write("types.vro", "pub fn exported() -> i64 { 4 }");
    for source in [
        "import \"types.vro\"\nstruct R { invalid: types.exported }\nfn main() -> i64 { 0 }",
        "import \"types.vro\"\nfn invalid(x: types.exported) -> i64 { 0 }\nfn main() -> i64 { 0 }",
    ] {
        fs::write(&main, source).unwrap();
        let error = vero::compile(&main).err().unwrap();
        assert!(
            error.contains("T001") && error.contains("function is not a type"),
            "{error}"
        );
    }
    directory.write("private.vro", "fn value() -> i64 { 4 }");
    fs::write(
        &main,
        "import \"private.vro\"\nfn main() -> i64 { private.value() }",
    )
    .unwrap();
    assert!(vero::compile(&main).err().unwrap().contains("N003"));

    directory.write(
        "worker-file.vro",
        "import \"main.vro\" as root\npub fn value()->i64{root.finish()}",
    );
    fs::write(&main, "import \"worker-file.vro\" as worker\npub fn finish()->i64{4}\nfn main()->i64{worker.value()}").unwrap();
    assert_eq!(vero::compile(&main).unwrap().source_count(), 6);
    let binary = directory.build_file(&main, "cycle");
    expect(&Command::new(binary).output().unwrap(), 4, b"", b"");
    for source in [
        "import \"worker-file.vro\" as i64\nfn main()->i64{0}",
        "import \"if.vro\"\nfn main()->i64{0}",
        "import \"worker-file.vro\" as worker\nimport \"worker-file.vro\" as worker\nfn main()->i64{0}",
    ] {
        fs::write(&main, source).unwrap();
        assert!(vero::compile(&main).err().unwrap().contains("N004"));
    }
}

#[test]
fn module_privacy_preserves_opaque_records_and_checks_external_access() {
    let directory = Directory::new();
    directory.write(
        "vault.vro",
        include_str!(
            "fixtures/native/module_privacy_preserves_opaque_records_and_checks_external_access.vro"
        ),
    );
    let main = directory.write("main.vro", include_str!("fixtures/native/module_privacy_preserves_opaque_records_and_checks_external_access-2.vro"));
    let checked = cli().arg("check").arg(&main).output().unwrap();
    expect(&checked, 0, b"checked 6 source file(s)\n", b"");
    let binary = directory.build_file(&main, "privacy");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"3\n7\n7\n9\n3\n",
        b"",
    );
    for body in [
        "let token=vault.make(1);token.secret.value",
        "var token=vault.make(1);token.secret.value=2;0",
        "let token=vault.make(1);let p=ref token;p.secret.value",
        "var token=vault.make(1);let p=mut token;p.secret.value=2;0",
        "vault.Token{count:3};0",
        "let vault.Token{count,secret:_}=vault.make(1);count",
        "let vault.Token{count}=vault.make(1);count",
    ] {
        fs::write(
            &main,
            format!("import \"vault.vro\"\nfn main()->i64{{{body}}}"),
        )
        .unwrap();
        let error = vero::compile(&main).err().expect("private field accepted");
        assert!(
            error.contains("N003") && error.contains("is private"),
            "{error}"
        );
    }
}

#[test]
fn shared_result_components_execute_acquisition_projection_and_propagation() {
    let directory = Directory::new();
    let source = directory.write("shared-result.vro", include_str!("fixtures/native/shared_result_components_execute_acquisition_projection_and_propagation.vro"));
    let binary = directory.build_file(&source, "shared-result");
    expect(
        &Command::new(&binary).output().unwrap(),
        0,
        b"A\nerror\nshort\npropagated\n7\naffine\nstored\nnested\n2\n",
        b"",
    );
}

#[test]
fn matching_modes_execute_payload_authority_and_cleanup() {
    let directory = Directory::new();
    let source = directory.write(
        "matching.vro",
        include_str!("fixtures/native/matching_modes_execute_payload_authority_and_cleanup.vro"),
    );
    let binary = directory.build_file(&source, "matching");
    expect(
        &Command::new(&binary).output().unwrap(),
        0,
        b"1\n1\n2\nAB\n1\n9\nAB\n2\n1\n1\n1\n",
        b"",
    );
}

#[test]
fn exclusive_slots_execute_replacement_suspension_and_loop_transport() {
    let directory = Directory::new();
    // The executable API instead lends a child of a caller-local parent, so the
    // parent resumes only after that child ends; both original uses still run.
    let source = directory.write(
        "exclusive-slots.vro",
        include_str!(
            "fixtures/native/exclusive_slots_execute_replacement_suspension_and_loop_transport.vro"
        ),
    );
    let binary = directory.build_file(&source, "exclusive-slots");
    expect(
        &Command::new(&binary).output().unwrap(),
        0,
        b"12\n13\n50\n63\n40\n41\n60\n61\n10\n10\nABA\n7\n9\n",
        b"",
    );
}

#[test]
fn shared_list_components_execute_growth_transfer_and_nested_cleanup() {
    let directory = Directory::new();
    let source = directory.write(
        "shared-lists.vro",
        include_str!(
            "fixtures/native/shared_list_components_execute_growth_transfer_and_nested_cleanup.vro"
        ),
    );
    let binary = directory.build_file(&source, "shared-lists");
    expect(
        &Command::new(&binary).output().unwrap(),
        0,
        b"A\nsecond\nA\n7\nwrapped\nA\n9\n",
        b"",
    );
}

#[test]
fn referenced_shared_contents_execute_alias_updates_forwarding_and_cleanup() {
    let directory = Directory::new();
    let source = directory.write(
        "aliased.vro",
        include_str!("fixtures/native/referenced_shared_contents_execute_alias_updates_forwarding_and_cleanup.vro"),
    );
    let binary = directory.build_file(&source, "aliased");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"ABBBEDFGHI9\nJLMNOPQBRSTUVW",
        b"",
    );
}

#[test]
fn nominal_borrowed_components_execute_construction_replacement_and_nested_cleanup() {
    let directory = Directory::new();
    let source = directory.write(
        "nominal.vro",
        include_str!("fixtures/native/nominal_borrowed_components_execute_construction_replacement_and_nested_cleanup.vro"),
    );
    let binary = directory.build_file(&source, "nominal");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"alphabetagammaB17\n9\nlistowned1\n0\n",
        b"",
    );
}
