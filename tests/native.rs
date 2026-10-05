use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(0);
struct Directory(PathBuf);
impl Directory {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "kero-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn write(&self, name: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }
    fn build(&self, source: &Path, name: &str) -> PathBuf {
        let binary = self.0.join(name);
        let output = cli()
            .arg("build")
            .arg(source)
            .arg("-o")
            .arg(&binary)
            .output()
            .unwrap();
        expect(&output, 0, b"", b"");
        binary
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_kero"))
}
fn expect(output: &Output, status: i32, stdout: &[u8], stderr: &[u8]) {
    assert_eq!(output.status.code(), Some(status), "{output:?}");
    assert_eq!(output.stdout, stdout, "{output:?}");
    assert_eq!(output.stderr, stderr, "{output:?}");
}

#[test]
fn owned_record_parser_cli_handles_real_files_and_typed_failures() {
    let directory = Directory::new();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/records/main.kero");
    let checked = cli().arg("check").arg(&source).output().unwrap();
    expect(&checked, 0, b"checked 2 source file(s)\n", b"");
    let binary = directory.build(&source, "records");
    for (name, input, status, expected) in [
        (
            "valid",
            b"name=Kero\nmode=cpu\nlimit=1024\n".as_slice(),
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
    expect(&output, 1, b"", b"TooLarge\n");
    let output = Command::new(&binary)
        .arg(directory.0.join("absent"))
        .output()
        .unwrap();
    expect(&output, 1, b"", b"Open\n");
    let output = Command::new(&binary).arg(&directory.0).output().unwrap();
    expect(&output, 1, b"", b"Read\n");
    expect(
        &Command::new(&binary).output().unwrap(),
        1,
        b"",
        b"Argument\n",
    );
    let valid = directory.write("cli-input", b"one=1\n");
    let output = Command::new(&binary)
        .arg(&valid)
        .stdout(fs::File::open(&valid).unwrap())
        .output()
        .unwrap();
    expect(&output, 1, b"", b"Write\n");
    for (path, status, stdout) in [
        (valid, 0, b"1\none\n".as_slice()),
        (
            directory.0.join("empty-key"),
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

#[test]
fn native_evaluation_and_affine_transfers_preserve_checked_meaning() {
    let directory = Directory::new();
    let source = directory.write(
        "main.kero",
        r#"
struct Pair { left: I64, right: I64 }
fn bump(mut n: I64) -> I64 { n = n + 1
n }
fn combine(a: I64, b: I64) -> I64 { a * 10 + b }
fn both(mut a: I64, mut b: I64) -> I64 { a = a + 1
b = b + 1
a + b }
fn owned(move input: Bytes) -> Bytes { input }
fn taken(move input: View) -> I64 { input.len() }
fn success(move input: Bytes) -> Result[Bytes, IoError] { Ok(move input) }
fn forward(move input: Bytes) -> Result[Bytes, IoError] {
    let output = success(move input)?
    Ok(move output)
}
fn main() -> Result[I64, IoError] {
    var count = 0
    print_i64(combine(bump(count), bump(count)))?
    if false && bump(count) > 0 { return Ok(99) }
    if true || bump(count) > 0 {} else { return Ok(99) }
    print_i64(count)?
    let arranged = Pair { right: bump(count), left: bump(count) }
    print_i64(combine(arranged.left, arranged.right))?
    print_i64("é".len())?
    var pair = Pair { left: 1, right: 2 }
    print_i64(both(pair.left, pair.right))?
    var input = bytes()
    input.push(0)
    input.set(0, 65)
    let data = owned(move input)
    print_i64(taken(data.view()))?
    match forward(move data) {
        Ok(output) => { print_view(output.view())?
print_view("\n")? },
        Err(error) => { return Err(error) }
    }
    let initial = bytes()
    var storage = bytes()
    var view = initial.view()
    var i = 0
    while i < 2 {
        let n = view.len()
        view = initial.view()
        storage.push(1)
        view = storage.view()
        i = i + 1
    }
    print_i64(view.len())?
    Ok(0)
}
"#,
    );
    let binary = directory.build(&source, "evaluation");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"12\n2\n43\n2\n5\n1\nA\n2\n",
        b"",
    );
}

#[cfg(unix)]
#[test]
fn cli_forwards_non_utf8_program_arguments_without_parsing_them() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    let directory = Directory::new();
    let source = directory.write("main.kero", "fn main() -> Result[I64, IoError] { let data = argument(1)?\nprint_view(data.view())?\nOk(0) }");
    let argument = OsString::from_vec(b"-\xff".to_vec());
    let binary = directory.build(&source, "arguments");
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
fn optimized_native_numeric_and_bounds_failures_are_defined_traps() {
    let directory = Directory::new();
    for (name, body) in [
        ("add", "9223372036854775807 + 1"),
        ("sub", "-9223372036854775808 - 1"),
        ("mul", "9223372036854775807 * 2"),
        ("div", "1 / 0"),
        ("rem", "-9223372036854775808 % -1"),
        ("neg", "let n = -9223372036854775808\n-n"),
        ("negative-index", "\"x\".at(-1)"),
        ("bounds", "\"x\".at(1)"),
        ("slice", "let v = \"x\".slice(1, 0)\nv.len()"),
        ("byte", "var b = bytes()\nb.push(256)\n0"),
        ("set", "var b = bytes()\nb.set(0, 1)\n0"),
        ("status", "256"),
    ] {
        let source = directory.write("trap.kero", format!("fn main() -> I64 {{ {body} }}"));
        let binary = directory.build(&source, name);
        let output = Command::new(binary).output().unwrap();
        assert_eq!(output.status.code(), Some(70), "{name}: {output:?}");
        assert!(output.stdout.is_empty(), "{name}: {output:?}");
        assert!(
            output.stderr.starts_with(b"kero trap: "),
            "{name}: {output:?}"
        );
    }
}

#[test]
fn checking_is_toolchain_independent_and_failed_builds_preserve_artifacts() {
    let directory = Directory::new();
    let source = directory.write("main.kero", "fn main() -> I64 { 0 }");
    let binary = directory.build(&source, "existing");
    let missing_toolchain = directory.0.join("no-rustc");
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
        "fn main() -> I64 { 0 }"
    );
    let output = cli()
        .env("RUSTC", &missing_toolchain)
        .arg("check")
        .arg(&source)
        .output()
        .unwrap();
    expect(&output, 0, b"checked 1 source file(s)\n", b"");
    for invalid in [false, true] {
        fs::write(
            &source,
            if invalid {
                "fn main() -> I64 { missing() }"
            } else {
                "fn main() -> I64 { 7 }"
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
                "cannot invoke native Rust toolchain"
            }),
            "{error}"
        );
        expect(&Command::new(&binary).output().unwrap(), 0, b"", b"");
    }
    assert!(!fs::read_dir(&directory.0).unwrap().any(|entry| {
        entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".kero-")
    }));
}

#[test]
fn file_graph_resolves_public_symbols_deduplicates_and_rejects_invalid_edges() {
    let directory = Directory::new();
    directory.write("shared.kero", "pub fn value() -> I64 { 4 }");
    directory.write(
        "left.kero",
        "import \"shared.kero\"\npub fn value() -> I64 { shared.value() }",
    );
    directory.write(
        "right.kero",
        "import \"./shared.kero\"\npub fn value() -> I64 { shared.value() }",
    );
    let main = directory.write("main.kero", "import \"left.kero\"\nimport \"right.kero\"\nfn main() -> I64 { left.value() + right.value() }");
    assert_eq!(kero::compile(&main).unwrap().source_count(), 4);
    for (main_source, expected) in [
        (
            "import \"shared.kero\"\nimport \"./shared.kero\"\nfn main() -> I64 { 0 }",
            "duplicate import alias",
        ),
        (
            "import \"main.kero\"\nfn main() -> I64 { 0 }",
            "cyclic file imports",
        ),
    ] {
        fs::write(&main, main_source).unwrap();
        let error = kero::compile(&main).err().expect("invalid graph accepted");
        assert!(error.contains(expected), "{error}");
    }
    directory.write("private.kero", "fn value() -> I64 { 4 }");
    fs::write(
        &main,
        "import \"private.kero\"\nfn main() -> I64 { private.value() }",
    )
    .unwrap();
    assert!(kero::compile(&main).err().unwrap().contains("N003"));
}
