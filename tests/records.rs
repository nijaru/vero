mod support;

use std::{fs, path::Path, process::Command};
use support::{Directory, expect};

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_vero"))
}

#[test]
fn owned_record_parser_cli_handles_real_files_and_typed_failures() {
    let directory = Directory::new();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/records/main.vro");
    let checked = cli().arg("check").arg(&source).output().unwrap();
    expect(&checked, 0, b"checked 4 source file(s)\n", b"");
    let binary = directory.build_file(&source, "records");
    for (name, input, status, expected) in [
        (
            "valid",
            b"name=Vero\nmode=cpu\nlimit=1024\n".as_slice(),
            0,
            b"3\nname\nmode\nlimit\n".as_slice(),
        ),
        ("empty", b"".as_slice(), 0, b"0\n".as_slice()),
        (
            "value",
            b"k=\nx=a=b\n".as_slice(),
            0,
            b"2\nk\nx\n".as_slice(),
        ),
        (
            "equals",
            b"key\n".as_slice(),
            2,
            b"missing equals at 0\n".as_slice(),
        ),
        (
            "empty-key",
            b"=value\n".as_slice(),
            2,
            b"invalid byte at 0\n".as_slice(),
        ),
        (
            "truncated",
            b"k=v".as_slice(),
            2,
            b"missing newline at 3\n".as_slice(),
        ),
        (
            "raw-byte",
            b"k=\xff\n".as_slice(),
            2,
            b"invalid byte at 2\n".as_slice(),
        ),
    ] {
        let path = directory.write(name, input);
        let output = Command::new(&binary).arg(path).output().unwrap();
        expect(&output, status, expected, b"");
    }
    let mut exact_limit = vec![b'x'; 1048576];
    exact_limit[..2].copy_from_slice(b"k=");
    *exact_limit.last_mut().unwrap() = b'\n';
    let path = directory.write("exact-limit", exact_limit);
    expect(
        &Command::new(&binary).arg(path).output().unwrap(),
        0,
        b"1\nk\n",
        b"",
    );
    let oversize = directory.write("oversize", vec![b'x'; 1048577]);
    let output = Command::new(&binary).arg(oversize).output().unwrap();
    expect(&output, 1, b"", b"IoError.TooLarge\n");
    let output = Command::new(&binary)
        .arg(directory.as_ref().join("absent"))
        .output()
        .unwrap();
    expect(&output, 1, b"", b"IoError.Open\n");
    let output = Command::new(&binary)
        .arg(directory.as_ref())
        .output()
        .unwrap();
    expect(&output, 1, b"", b"IoError.Read\n");
    expect(
        &Command::new(&binary).output().unwrap(),
        1,
        b"",
        b"IoError.Argument\n",
    );
    let valid = directory.write("cli-input", b"one=1\n");
    let output = Command::new(&binary)
        .arg(&valid)
        .stdout(fs::File::open(&valid).unwrap())
        .output()
        .unwrap();
    expect(&output, 1, b"", b"IoError.Write\n");
    // A socket with no reader produces SIGPIPE unless native main establishes
    // the runtime policy; it must remain a typed Write failure, not a signal.
    let (reader, writer) = std::os::unix::net::UnixStream::pair().unwrap();
    drop(reader);
    let output = Command::new(&binary)
        .arg(&valid)
        .stdout(std::os::fd::OwnedFd::from(writer))
        .output()
        .unwrap();
    expect(&output, 1, b"", b"IoError.Write\n");
    for (path, status, stdout) in [
        (valid, 0, b"1\none\n".as_slice()),
        (
            directory.as_ref().join("empty-key"),
            2,
            b"invalid byte at 0\n".as_slice(),
        ),
    ] {
        let output = cli()
            .arg("run")
            .arg(&source)
            .arg("--")
            .arg(path)
            .output()
            .unwrap();
        expect(&output, status, stdout, b"");
    }
}

fn records_module(directory: &Directory) {
    directory.write("rows.vro", include_str!("../examples/records/rows.vro"));
}

#[test]
fn borrowed_queries_compose_with_generic_storage_and_owner_recovery() {
    let directory = Directory::new();
    records_module(&directory);
    let program = r#"
import "rows.vro"

fn append(buffer: &mut Bytes, part: ByteView) -> Unit {
    var cursor = 0
    while cursor < part.len() {
        buffer.push(part.at(cursor))
        cursor = cursor + 1
    }
}

fn main() -> Result[I64, IoError] {
    let input = read_file(argument(1)?.view(), 1048576)?
    let index = match move rows.parse(input) {
        Ok(index) => { index },
        Err(error) => { return Ok(2) }
    }
    var entries: List[rows.Entry[ByteView]] = list()
    var row = 0
    while row < index.count() {
        entries.push(index.entry(row))
        row = row + 1
    }
    let found = {
        var key = bytes()
        append(&mut key, b"mode")
        index.find(key.view())
    }
    match found {
        rows.Lookup.Found(entry) => { print_view(entry.value)? },
        rows.Lookup.Missing => { return Ok(3) }
    }
    print_view(b"\n")?
    # Prepare the copy before borrowing entries for push.
    let first = entries.at(0)
    entries.push(first)
    row = 0
    while row < entries.len() {
        let entry = entries.at(row)
        print_view(entry.key)?
        print_view(b"=")?
        print_view(entry.value)?
        print_view(b"\n")?
        row = row + 1
    }
    var recovered = index.into_bytes()
    append(&mut recovered, b"extra=yes\n")
    match move rows.parse(recovered) {
        Ok(updated) => { print_u64(updated.count())? },
        Err(error) => { return Ok(2) }
    }
    Ok(0)
}
"#;
    let binary = directory.build(program, "composition");
    let input = directory.write("input", b"name=Vero\nmode=cpu\nlimit=1024\n");
    expect(
        &Command::new(binary).arg(input).output().unwrap(),
        0,
        b"cpu\nname=Vero\nmode=cpu\nlimit=1024\nname=Vero\n4\n",
        b"",
    );
}

#[test]
fn record_views_cannot_outlive_or_be_used_after_consuming_the_index() {
    let directory = Directory::new();
    records_module(&directory);
    for (name, body, code) in [
        (
            "retained-view",
            "let entry = index.entry(0)\nlet recovered = index.into_bytes()\nprint_view(entry.value)?\nOk(0)",
            "B002",
        ),
        (
            "retained-collection",
            "var entries: List[rows.Entry[ByteView]] = list()\nentries.push(index.entry(0))\nlet recovered = index.into_bytes()\nprint_view(entries.at(0).value)?\nOk(0)",
            "B002",
        ),
        (
            "moved-index",
            "let recovered = index.into_bytes()\nprint_u64(index.count())?\nOk(0)",
            "B001",
        ),
    ] {
        let source = format!(
            "import \"rows.vro\"\nfn main()->Result[I64,IoError]{{\n\
             let input=read_file(argument(1)?.view(),1048576)?\n\
             let index=match move rows.parse(input){{Ok(index)=>{{index}},Err(error)=>{{return Ok(2)}}}}\n\
             {body}\n}}"
        );
        let file = directory.write(&format!("{name}.vro"), source);
        let error = vero::compile(&file)
            .err()
            .unwrap_or_else(|| panic!("accepted {name}"));
        assert!(error.contains(&format!(": {code}:")), "{error}");
    }
    let escape = directory.write(
        "escape.vro",
        r#"
import "rows.vro"
fn escaped() -> ByteView['static] {
    var input = bytes()
    input.push(107)
    input.push(61)
    input.push(118)
    input.push(10)
    match move rows.parse(input) {
        Ok(index) => { index.entry(0).value },
        Err(error) => { b"" }
    }
}
fn main() -> I64 { 0 }
"#,
    );
    let error = vero::compile(&escape).err().expect("local index escaped");
    assert!(error.contains(": B003:"), "{error}");
}

// Current one-phase call access requires staging a Copy entry. This is evidence
// of annotation-free composition friction, not a reason to preserve it if the
// argument-access contract is deliberately improved.
#[test]
fn copying_a_stored_entry_into_the_same_list_requires_staging() {
    let directory = Directory::new();
    records_module(&directory);
    let direct = directory.write(
        "direct.vro",
        r#"
import "rows.vro"
fn main() -> I64 {
    var entries: List[rows.Entry[ByteView]] = list()
    entries.push(rows.Entry { key: b"k", value: b"v" })
    entries.push(entries.at(0))
    0
}
"#,
    );
    let error = vero::compile(&direct)
        .err()
        .expect("direct read overlaps the active mutable receiver");
    assert!(error.contains(": B002:"), "{error}");
}

type ReferenceRows<'a> = Vec<(&'a [u8], &'a [u8])>;

// Specify the input grammar independently, using line/field splitting rather
// than the Vero parser's cursor/has-equals state machine.
fn reference_records(input: &[u8]) -> Result<ReferenceRows<'_>, (&'static str, usize)> {
    let mut rows = Vec::new();
    let mut start = 0;
    for record in input.split_inclusive(|&byte| byte == b'\n') {
        let complete = record.ends_with(b"\n");
        let line = if complete {
            &record[..record.len() - 1]
        } else {
            record
        };
        let equals = line.iter().position(|&byte| byte == b'=');
        let key = &line[..equals.unwrap_or(line.len())];
        if let Some(bad) = key
            .iter()
            .position(|byte| !byte.is_ascii_alphanumeric() && *byte != b'_')
        {
            return Err(("invalid byte", start + bad));
        }
        if let Some(equals) = equals {
            if key.is_empty() {
                return Err(("invalid byte", start));
            }
            let value = &line[equals + 1..];
            if let Some(bad) = value.iter().position(|byte| !(32..=126).contains(byte)) {
                return Err(("invalid byte", start + equals + 1 + bad));
            }
            if !complete {
                return Err(("missing newline", input.len()));
            }
            rows.push((key, value));
        } else if complete {
            return Err(("missing equals", start));
        } else {
            return Err(("missing newline", input.len()));
        }
        start += record.len();
    }
    Ok(rows)
}

#[test]
fn query_cli_agrees_with_independent_input_and_lookup_contracts() {
    let directory = Directory::new();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/records/query.vro");
    let binary = directory.build_file(&source, "query");
    let mut corpus = vec![
        b"".to_vec(),
        b"k=\nk=a=b\nK=upper\n".to_vec(),
        b"k=a=b\nk=second\n".to_vec(),
        b"k=v\nmissing=x\n".to_vec(),
        b"key\n".to_vec(),
        b"=value\n".to_vec(),
        b"k=v".to_vec(),
        b"k=v\nbad".to_vec(),
        b"k=v\n\n".to_vec(),
        b"k=v\n=empty\n".to_vec(),
        b"k=v\nbad-key=x\n".to_vec(),
        b"k=v\nbad=\0\n".to_vec(),
        b"k=\r\n".to_vec(),
        b"k=\xff\n".to_vec(),
        b"k=\0".to_vec(),
    ];
    for count in [1, 16, 64] {
        let mut input = Vec::new();
        for row in 0..count {
            input.extend_from_slice(format!("k{row}=").as_bytes());
            if row % 5 != 0 {
                input.extend_from_slice(format!("value {row}=tail").as_bytes());
            }
            input.push(b'\n');
        }
        corpus.push(input);
    }
    for (case, input) in corpus.iter().enumerate() {
        let path = directory.write(&format!("input-{case}"), input);
        match reference_records(input) {
            Ok(rows) => {
                for key in ["k", "K", "k0", "k15", "k63", "missing", "kk"] {
                    let found = rows
                        .iter()
                        .find(|(candidate, _)| *candidate == key.as_bytes());
                    let mut expected = Vec::new();
                    let status = if let Some((_, value)) = found {
                        expected.extend_from_slice(value);
                        expected.push(b'\n');
                        0
                    } else {
                        3
                    };
                    expect(
                        &Command::new(&binary).arg(&path).arg(key).output().unwrap(),
                        status,
                        &expected,
                        b"",
                    );
                }
            }
            Err((reason, offset)) => expect(
                &Command::new(&binary).arg(&path).arg("k").output().unwrap(),
                2,
                format!("{reason} at {offset}\n").as_bytes(),
                b"",
            ),
        }
    }
    let valid = directory.write("valid", b"k=v\n");
    expect(
        &Command::new(&binary).arg(&valid).output().unwrap(),
        1,
        b"",
        b"IoError.Argument\n",
    );
    let output = cli()
        .arg("run")
        .arg(source)
        .arg("--")
        .arg(valid)
        .arg("k")
        .output()
        .unwrap();
    expect(&output, 0, b"v\n", b"");
}
