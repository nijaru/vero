use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use vero::util::TempDir;

fn cli(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_vero"));
    cmd.current_dir(root);
    cmd
}

fn success(out: Output) -> Output {
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout),
    );
    out
}

#[test]
fn standard_streams_share_the_process_descriptors_without_owning_them() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(root.join("input"), b"!first\r\nsecond\n").unwrap();
    fs::write(
        root.join("main.vro"),
        r#"
import std.io.{stdin, stdout, stderr, Stdin, Stdout, Stderr, IoError, Output, Write}

fn finish[W: Output](mut out: W) -> ! W.Error { out.flush()? }

fn main() -> ! IoError {
    var input: Stdin = stdin()
    var empty: Array[u8, 0] = []
    assert(input.read(mut empty)? == 0)
    var one: Array[u8, 1] = [0]
    assert(input.read(mut one)? == 1 and one[0] == b'!')
    drop(take input)
    var lines = stdin().lines()
    let Some(Ok("first\r")) = lines.next() else { assert(false); return }
    var output: Stdout = stdout()
    for step in mut lines { let line = step?; print(line, to: mut output)? }
    drop(take lines)
    var rest = stdin()
    assert(rest.read(mut one)? == 0 and one[0] == b'!')
    output.write_all("stdout\n".bytes())?
    finish(mut output)?
    drop(take output)
    print("still open") catch _ => assert(false)
    var error: Stderr = stderr()
    error.write_str("stderr\n")?
    finish(mut error)?
    drop(take error)
    var again = stderr()
    again.write_all("still open\n".bytes())?
}
"#,
    )
    .unwrap();
    success(cli(root).args(["check", "main.vro"]).output().unwrap());
    success(
        cli(root)
            .args(["build", "main.vro", "-o", "app"])
            .output()
            .unwrap(),
    );
    let out = success(
        Command::new(root.join("app"))
            .stdin(fs::File::open(root.join("input")).unwrap())
            .output()
            .unwrap(),
    );
    assert_eq!(out.stdout, b"second\nstdout\nstill open\n");
    assert_eq!(out.stderr, b"stderr\nstill open\n");
}

#[test]
fn stream_writes_propagate_closed_pipes() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("main.vro"),
        r#"
import std.buffer
import std.io.{stdout, stderr, Output, Write}
fn main() {
    let Err(.Refused) = buffer.stdout(int.max) else { assert(false); return }
    var buffered = buffer.stdout()?
    buffered.write_str("pending")?
    let Err(.Write) = buffered.flush() else { assert(false); return }
    buffered.flush()?
    var out = stdout()
    var err = stderr()
    let Err(.Write) = out.write_all("out".bytes()) else { assert(false); return }
    let Err(.Write) = err.write_all("err".bytes()) else { assert(false); return }
    let Err(.Write) = print("default") else { assert(false); return }
    let Err(.Write) = out.write_str("out") else { assert(false); return }
    let Err(.Write) = print("err", to: mut err) else { assert(false); return }
}
"#,
    )
    .unwrap();
    success(
        cli(root)
            .args(["build", "main.vro", "-o", "app"])
            .output()
            .unwrap(),
    );
    let (out_read, out_write) = std::io::pipe().unwrap();
    let (err_read, err_write) = std::io::pipe().unwrap();
    drop((out_read, err_read));
    success(
        Command::new(root.join("app"))
            .stdout(out_write)
            .stderr(err_write)
            .output()
            .unwrap(),
    );
}

#[test]
fn line_limits_bound_read_ahead_and_preserve_cr() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(root.join("input"), b"\na\r\nbc\n\xffonger\r\n\r\nrest\r").unwrap();
    fs::write(root.join("tail"), b"tail").unwrap();
    fs::write(
        root.join("main.vro"),
        r#"
import std.fs.File
import std.io.{stdin, stdout, IoError, Output, Write}

struct Config { limit: uint? }
fn index(mut checked: int) -> int { checked += 1; return 0 }

fn main() -> ! IoError {
    var seen = false
    for step in stdin().lines(limit: 0) { let line = step?
        assert(line.is_empty())
        seen = true
        break
    }
    assert(seen)
    var lines = stdin().lines(2)
    let Some(Ok("a\r")) = lines.next() else { assert(false); return }
    let Some(Ok("bc")) = lines.next() else { assert(false); return }
    let Some(Err(.TooLarge)) = lines.next() else { assert(false); return }
    assert(lines.next() == None)
    drop(take lines)
    var next: Array[u8, 1] = [0]
    var input = stdin()
    assert(input.read(mut next)? == 1 and next[0] == b'g')
    var normalized = (take input).lines(crlf: true)
    let Some(Ok("er")) = normalized.next() else { assert(false); return }
    let Some(Ok("")) = normalized.next() else { assert(false); return }
    let Some(Ok("rest\r")) = normalized.next() else { assert(false); return }
    assert(normalized.next() == None)

    var raw = File.open("input")?
    var limited = raw.lines(limit: 1, crlf: true)
    let Some(Ok("")) = limited.next() else { assert(false); return }
    let Some(Err(.TooLarge)) = limited.next() else { assert(false); return }

    var file = File.open("tail")?
    let configured = Config { limit: 4 }
    var tail = file.lines(limit: configured.limit)
    let Some(Ok("tail")) = tail.next() else { assert(false); return }
    assert(tail.next() == None)

    var checked = 0
    var output = [stdout()]
    output[index(mut checked)].write_all("ok".bytes())?
    output[index(mut checked)].flush()?
    assert(checked == 2)
}
"#,
    )
    .unwrap();
    success(
        cli(root)
            .args(["build", "main.vro", "-o", "app"])
            .output()
            .unwrap(),
    );
    let out = success(
        Command::new(root.join("app"))
            .current_dir(root)
            .stdin(fs::File::open(root.join("input")).unwrap())
            .output()
            .unwrap(),
    );
    assert_eq!(out.stdout, b"ok");
}

#[test]
fn malformed_lines_are_consumed_without_losing_the_valid_prefix_or_suffix() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    // The first multibyte scalar crosses the native cursor's 4096-byte refill.
    let mut data = vec![b'a'; 4095];
    data.extend_from_slice("é\n".as_bytes());
    // A valid refill must not authorize the bytes that replace it.
    let mut refill = vec![b'x'; 4095];
    refill.extend_from_slice(b"\n\xff\nok\n");
    fs::write(root.join("refill"), refill).unwrap();
    data.extend_from_slice(b"\xff\n\xfe\nsuffix\r\n\xc3");
    fs::write(root.join("input"), data).unwrap();
    fs::write(
        root.join("main.vro"),
        r#"
import std.fs.{File, read_bytes}
import std.fs
import std.io.{IoError, stdin}

fn consume[S: Cursor[Result[Str, IoError]]](mut cursor: S, visit: (Str) -> void) -> ! IoError {
    for step in mut cursor { let line = step?; visit(line) }
}

fn exercise[S: Cursor[Result[Str, IoError]]](mut cursor: S) -> ! IoError {
    var visits = 0
    let first = consume(mut cursor, |line| {
        visits += 1
        assert(line.len() == 4097 and line.ends_with("é"))
    })
    let Err(.InvalidUtf8) = first else { assert(false); return }
    assert(visits == 1)

    let Some(Err(.InvalidUtf8)) = cursor.next() else { assert(false); return }
    let second = consume(mut cursor, |line| {
        visits += 1
        assert(line == "suffix\r")
    })
    let Err(.InvalidUtf8) = second else { assert(false); return }
    assert(visits == 2)
    assert(cursor.next() == None)
}

fn main() -> ! IoError {
    let Err(.InvalidUtf8) = fs.read("input") else { assert(false); return }
    assert(read_bytes("input")?.len() > 4097)
    var refill = File.open("refill")?
    {
        var lines = refill.lines()
        let Some(Ok(long)) = lines.next() else { assert(false); return }
        assert(long.len() == 4095)
        let Some(Err(.InvalidUtf8)) = lines.next() else { assert(false); return }
        let Some(Ok("ok")) = lines.next() else { assert(false); return }
    }
    refill.close()?
    var file = File.open("input")?
    {
        var cursor = file.lines()
        exercise(mut cursor)?
    }
    file.close()?
    var closed = file.lines(limit: None)
    let Some(Err(.Read)) = closed.next() else { assert(false); return }

    var cursor = stdin().lines()
    exercise(mut cursor)?
}
"#,
    )
    .unwrap();
    success(
        cli(root)
            .args(["build", "main.vro", "-o", "app"])
            .output()
            .unwrap(),
    );
    success(
        Command::new(root.join("app"))
            .current_dir(root)
            .stdin(fs::File::open(root.join("input")).unwrap())
            .output()
            .unwrap(),
    );
}

#[test]
fn max_by_ranks_once_keeps_the_first_tie_and_resumes_after_bad_text() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("input"),
        b"WARN old\n\xff\nINFO longest\nWARN x\nWARN y",
    )
    .unwrap();
    fs::write(
        root.join("main.vro"),
        r#"
import std.io.{stdin, IoError}
import std.query.{max_by, QueryError}

struct Single { done: bool }
impl Cursor[Result[Str, IoError]] for Single {
    fn next(mut self) -> Result[Str, IoError]? from self {
        if self.done { return None }
        self.done = true
        return Some(Ok(""))
    }
}

fn main() -> ! QueryError {
    var single = Single { done: false }
    let Some(empty) = max_by(mut single, |_| -1)? else { assert(false); return }
    assert(empty.is_empty())
    assert(max_by(mut single, |_| 0)?.is_none())

    var lines = stdin().lines()
    let Err(.Read(.InvalidUtf8)) = max_by(mut lines, |s| s.len()) else { assert(false); return }
    var ranked = 0
    var tested = 0
    let winner = max_by(mut lines, |s| { ranked += 1; return s.len() }, where: |s| {
        tested += 1
        return s.starts_with("WARN ")
    })?
    assert(tested == 3 and ranked == 2)
    drop(take lines)
    if let Some(line) = winner { print(line.str()) catch _ => assert(false) }
}
"#,
    )
    .unwrap();
    let out = success(
        cli(root)
            .args(["run", "main.vro"])
            .stdin(fs::File::open(root.join("input")).unwrap())
            .output()
            .unwrap(),
    );
    assert_eq!(out.stdout, b"WARN x\n");
}

#[cfg(unix)]
#[test]
fn interrupted_record_is_not_a_final_line() {
    use std::io::Write;
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;

    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("main.vro"),
        r#"import std.io.stdin
import std.query.max_by
fn main() {
    var lines = stdin().lines()
    var visits = 0
    let Err(.Read(.Read)) = max_by(mut lines, |s| {
        visits += 1
        assert(s == "ok")
        return s.len()
    }) else { assert(false); return }
    assert(visits == 1)
    assert(lines.next() == None)
}
"#,
    )
    .unwrap();
    success(
        cli(root)
            .args(["build", "main.vro", "-o", "app"])
            .output()
            .unwrap(),
    );
    // Keep the peer open: after the prefix the refill fails with EAGAIN,
    // rather than returning zero and completing an unterminated record.
    let (input, mut peer) = UnixStream::pair().unwrap();
    input.set_nonblocking(true).unwrap();
    peer.write_all(b"ok\npartial").unwrap();
    success(
        Command::new(root.join("app"))
            .stdin(OwnedFd::from(input))
            .output()
            .unwrap(),
    );
}

fn warning_package() -> TempDir {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("src/policy")).unwrap();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'warnings'\nentry = 'src'\n",
    )
    .unwrap();
    dir
}

fn build_warning_command(root: &Path) -> impl Fn(&[u8]) -> Output + '_ {
    success(cli(root).args(["build", "-o", "app"]).output().unwrap());
    move |input: &[u8]| {
        fs::write(root.join("input"), input).unwrap();
        Command::new(root.join("app"))
            .stdin(fs::File::open(root.join("input")).unwrap())
            .output()
            .unwrap()
    }
}

#[test]
fn imported_warning_policy_skips_only_consumed_records() {
    let dir = warning_package();
    let root = dir.path();
    // The policy needs the standard cursor's progress guarantee. Retrying
    // max_by after an error would lose the winner from the previous prefix.
    fs::write(
        root.join("src/policy/lib.vro"),
        r#"import std.io.Stdin
import std.query.QueryError

pub fn best(take input: Stdin) -> Text? ! QueryError {
    var lines = (take input).lines(limit: 16)
    var winner: Text? = None
    var longest = 0
    for {
        let Some(step) = lines.next() else { break }
        let line = step catch e => {
            if let .InvalidUtf8 = e {
                continue
            }
            fail .Read(take e)
        }
        if line.starts_with("WARN ") and line.len() > longest {
            longest = line.len()
            winner = Some(text(line) catch e => fail .Save(take e))
        }
    }
    return take winner
}
"#,
    )
    .unwrap();
    fs::write(
        root.join("src/main.vro"),
        r#"import std.io.stdin
import .policy.best
fn main() {
    if let Some(line) = best(stdin())? { print(line.str())? }
}
"#,
    )
    .unwrap();
    let run = build_warning_command(root);
    for (input, expected) in [
        (&b"WARN first\n\xff\nWARN other\n"[..], "WARN first\n"),
        (b"WARN x\n\xff\n\xff\nWARN longer", "WARN longer\n"),
        (b"INFO x\n\xff", ""),
    ] {
        assert_eq!(success(run(input)).stdout, expected.as_bytes());
    }
    let out = run(b"WARN first\n\xff1234567890123456\nWARN longer\n");
    assert!(!out.status.success() && out.stdout.is_empty(), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("TooLarge"),
        "{out:?}"
    );
}

#[test]
fn line_projection_failure_is_a_match_not_a_read_failure() {
    let dir = warning_package();
    let root = dir.path();
    fs::write(
        root.join("src/policy/lib.vro"),
        r#"import std.io.IoError

fn message(item: Str) -> Str from value item { return item.slice(2..) }

pub fn warnings[E](mut lines: some Cursor[Result[Str, IoError]], project: (Str) -> Option[Result[Text, E]]) -> Option[Result[Text, E]] ! IoError {
    for item in mut lines {
        let line = item?
        if line.starts_with("W ") {
            if let Some(value) = project(message(line)) { return Some(take value) }
        }
    }
    return None
}
"#,
    )
    .unwrap();
    let source = r#"import std.io.stdin
import .policy.warnings

fn project(line: Str) -> Option[Result[Text, int]] {
    if line == "skip" { return None }
    if line == "bad" { return Some(Err(line.len())) }
    return Some(Ok(text(line) catch _ => trap()))
}
fn main() {
    var input = stdin().lines()
    let Some(Err(3)) = warnings(mut input, project)? else { assert(false); return }
    let Some(Ok(saved)) = warnings(mut input, project)? else { assert(false); return }
    let Err(.InvalidUtf8) = warnings(mut input, project) else { assert(false); return }
    let Some(Ok("last")) = input.next() else { assert(false); return }
    assert(warnings(mut input, project)?.is_none())
    drop(take input)
    assert(saved.str() == "keep")
}
"#;
    fs::write(root.join("src/main.vro"), source).unwrap();
    success(build_warning_command(root)(
        b"info\nW skip\nW bad\nW keep\n\xff\nlast",
    ));

    // The error payload must be independent of the visit too.
    let bad = source
        .replace("Text, int", "Text, Str")
        .replace("Err(line.len())", "Err(line)")
        .replace("Err(3)", "Err(_)");
    fs::write(root.join("src/main.vro"), &bad).unwrap();
    let out = cli(root)
        .args(["check", "--message-format", "json"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "V1010", "{error}");
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("return backing dependency"),
        "{error}"
    );
    assert_eq!(
        error["primary"]["byte_start"],
        bad.find("project)?").unwrap(),
        "{error}"
    );
}

#[test]
fn line_search_lends_the_match_until_the_next_pull() {
    let dir = warning_package();
    let root = dir.path();
    let policy = r#"import std.io.IoError

pub fn warning(mut lines: some Cursor[Result[Str, IoError]], prefix: Str) -> Str? ! IoError from lines {
    for let Some(item) = lines.next() {
        let line = item?
        if line.starts_with(prefix) { return Some(line) }
    }
    return None
}
"#;
    let main = r#"import std.io.stdin
import .policy.warning

fn main() {
    var lines = stdin().lines()
    let Some(line) = warning(mut lines, "WARN ")? else { return }
    let first = text(line)?
    let Some(second) = warning(mut lines, "WARN ")? else { return }
    print(first.str())?
    print(second)?
    let Some(Err(.InvalidUtf8)) = lines.next() else { assert(false); return }
    let Some(Ok("tail")) = lines.next() else { assert(false); return }
    assert(lines.next() == None)
}
"#;
    fs::write(root.join("src/policy/lib.vro"), policy).unwrap();
    fs::write(root.join("src/main.vro"), main).unwrap();
    let run = build_warning_command(root);
    for gap in [String::new(), format!("INFO {}\n", "a".repeat(131072))] {
        let mut input = format!("INFO skip\nWARN first\n{gap}WARN second\n").into_bytes();
        input.extend_from_slice(b"\xff\ntail");
        assert_eq!(success(run(&input)).stdout, b"WARN first\nWARN second\n");
    }
    assert!(success(run(b"WARN only\nINFO last")).stdout.is_empty());

    // A temporary cursor lives through the comparison, not the next statement.
    let immediate = r#"import std.io.stdin
fn main() {
    assert(stdin().lines().next() == Some(Ok("abc")))
}
"#;
    fs::write(root.join("src/main.vro"), immediate).unwrap();
    success(build_warning_command(root)(b"abc\n"));

    let temporary = immediate.replace(
        "assert(stdin().lines().next() == Some(Ok(\"abc\")))",
        "let result = stdin().lines().next(); assert(result == Some(Ok(\"abc\")))",
    );
    let retained = main
        .replace("text(line)?", "line")
        .replace("first.str()", "first");
    let escaped = policy
        .replace(
            "    for let Some(item) = lines.next()",
            "    var saved = \"\"\n    for item in mut lines",
        )
        .replace("return Some(line)", "saved = line; break")
        .replace("return None", "return Some(saved)");
    for (caller, provider, code, offset) in [
        (
            retained.as_str(),
            policy,
            "V1004",
            retained.rfind("lines, \"WARN ").unwrap(),
        ),
        (
            main,
            escaped.as_str(),
            "V1004",
            escaped.rfind("lines {").unwrap(),
        ),
        (
            temporary.as_str(),
            policy,
            "V1005",
            temporary.find("result =").unwrap(),
        ),
    ] {
        fs::write(root.join("src/main.vro"), caller).unwrap();
        fs::write(root.join("src/policy/lib.vro"), provider).unwrap();
        let out = cli(root)
            .args(["check", "--message-format", "json"])
            .output()
            .unwrap();
        assert!(!out.status.success(), "accepted {caller} with {provider}");
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], code, "{error}");
        assert_eq!(error["primary"]["byte_start"], offset, "{error}");
    }
}

#[test]
fn warning_selection_survives_policy_extraction() {
    let dir = warning_package();
    let root = dir.path();
    let policy = r#"import std.io.IoError
import std.query.{max_by, QueryError}
pub fn best(mut lines: some Cursor[Result[Str, IoError]], prefix: Str = "WARN ") -> Text? ! QueryError {
    return max_by(mut lines, |s| s.len(), where: |s| s.starts_with(prefix))?
}
"#;
    fs::write(root.join("src/policy/lib.vro"), policy).unwrap();
    let inline = r#"import std.io.stdin
import std.query.max_by
fn main() {
    var lines = stdin().lines()
    let winner = max_by(mut lines, |s| s.len(), where: |s| s.starts_with("WARN "))?
    if let Some(line) = winner { print(line.str())? }
}
"#;
    let imported = inline.replace("std.query.max_by", ".policy.best").replace(
        r#"max_by(mut lines, |s| s.len(), where: |s| s.starts_with("WARN "))"#,
        "best(mut lines)",
    );
    for source in [inline, &imported] {
        fs::write(root.join("src/main.vro"), source).unwrap();
        let run = build_warning_command(root);
        for (input, expected) in [
            ("", ""),
            ("INFO longest\n", ""),
            ("WARN x\nWARN y\nINFO longest\n", "WARN x\n"),
            ("WARN x\nWARN last", "WARN last\n"),
        ] {
            let out = success(run(input.as_bytes()));
            assert_eq!(out.stdout, expected.as_bytes());
            assert!(out.stderr.is_empty());
        }
        let refill = format!("WARN original\nINFO {}\nWARN x\n", "a".repeat(131072));
        assert_eq!(success(run(refill.as_bytes())).stdout, b"WARN original\n");
        let out = run(b"WARN prefix\n\xff\nWARN suffix\n");
        assert!(!out.status.success() && out.stdout.is_empty(), "{out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("InvalidUtf8"),
            "{out:?}"
        );
    }

    let bad = policy.replace(
        "    return max_by(mut lines, |s| s.len()",
        r#"    var saved = ""
    return max_by(mut lines, |s| { saved = s; return s.len() }"#,
    );
    fs::write(root.join("src/policy/lib.vro"), &bad).unwrap();
    let out = cli(root)
        .args(["check", "--message-format", "json"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["code"], "V1005", "{error}");
    assert_eq!(
        error["primary"]["byte_start"],
        bad.find("saved = s").unwrap(),
        "{error}"
    );
    assert!(
        error["related"]
            .as_array()
            .unwrap()
            .iter()
            .any(|site| site["label"]
                .as_str()
                .unwrap()
                .contains("callback parameter 's'")),
        "{error}"
    );
}

#[test]
fn stdin_cursor_consumes_the_handle() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(
        dir.path().join("bad.vro"),
        r#"
import std.io.{stdin, IoError}
fn main() -> ! IoError {
    var input = stdin()
    var lines = (take input).lines()
    var one: Array[u8, 1] = [0]
    let _ = input.read(mut one)?
    for step in mut lines { let _ = step?}
}
"#,
    )
    .unwrap();
    let out = cli(dir.path()).args(["check", "bad.vro"]).output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && err.contains("input.read(mut one)") && err.contains("moved"),
        "{err}"
    );
}

#[test]
fn integer_bytes_and_unaligned_reads_are_host_independent() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("bytes.vro"),
        r#"
fn exercise() -> ! SliceError {
    let bytes = "_abcdefgh".bytes()
    let pair: Array[u8, 2] = 0x6162u16.to_be_bytes()
    assert(pair[..] == b"ab")
    let word = (-2i32).to_le_bytes()
    assert(word[..] == b"\xfe\xff\xff\xff")
    let signed = i16.min.to_be_bytes()
    assert(signed[..] == b"\x80\x00")
    let single = (-1i8).to_le_bytes()
    assert(single[0] == 255)
    let wide = bytes.read_be.[u64](1)?.to_le_bytes()
    assert(wide[..] == b"hgfedcba")
    let full = u64.max.to_be_bytes()
    assert(full[..].read_be.[u64](0)? == u64.max)
    let native = int.min.to_le_bytes()
    assert(native.len() == 8 and native[7] == 128)
    assert(bytes.read_be.[u16](1)? == 0x6162)
    assert(bytes.read_le.[u16](1)? == 0x6261)
    assert(bytes.read_be.[u32](1)? == 0x61626364)
    assert(bytes.read_le.[u32](1)? == 0x64636261)
    assert(bytes.read_be.[u64](1)? == 0x6162636465666768)
    assert(bytes.read_le.[u64](1)? == 0x6867666564636261)
    assert(bytes.read_be.[u16](7)? == 0x6768 and bytes.read_le.[u32](5)? == 0x68676665)
    let neg_word = (-2i32).to_le_bytes()
    assert(neg_word[..].read_le.[i32](0)? == -2i32)
    let neg_wide = (-42i64).to_be_bytes()
    assert(neg_wide[..].read_be.[i64](0)? == -42i64)
    let f32_bytes = 1.5f32.to_bits().to_le_bytes()
    assert(f32_bytes[..].read_le.[f32](0)? == 1.5f32)
    let f64_bytes = (-3.25f64).to_bits().to_be_bytes()
    assert(f64_bytes[..].read_be.[f64](0)? == -3.25f64)
    let Err(_) = bytes.read_be.[u16](-1) else { assert(false); return }
    let Err(_) = bytes.read_le.[u16](int.min) else { assert(false); return }
    let Err(_) = bytes.read_be.[u32](int.max) else { assert(false); return }
    let Err(_) = bytes.read_le.[u32](6) else { assert(false); return }
    let Err(_) = bytes.read_be.[u64](2) else { assert(false); return }
    let Err(_) = "".bytes().read_le.[u64](0) else { assert(false); return }
}
fn main() -> ! SliceError { exercise()? }
test "all byte orders and widths" -> ! SliceError { exercise()? }
"#,
    )
    .unwrap();
    for route in ["check", "run", "test"] {
        success(cli(root).args([route, "bytes.vro"]).output().unwrap());
    }
    fs::write(
        root.join("bounds.vro"),
        "test \"bad endian offset\" { let _ = \"a\".bytes().read_be.[u64](int.max).or_trap() }\n",
    )
    .unwrap();
    let out = cli(root).args(["test", "bounds.vro"]).output().unwrap();
    let report = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.status.code(), Some(1), "{report}");
    assert!(report.contains("explicit trap"), "{report}");
}

#[test]
fn copied_list_values_keep_both_inputs_after_partial_failure() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("src/port")).unwrap();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = \"rows\"\nentry = \"src\"\n",
    )
    .unwrap();
    let lib = root.join("src/port/lib.vro");
    let main = root.join("src/main.vro");
    let helper = r#"pub fn append(mut rows: List[Str] <= data, data: [u8]) -> ! int {
    var lines = Str.try_from_bytes(data) catch _ => fail 1
    for let Some(line) = lines.next_line() {
        let (_, value) = line.split_once("\t") ?? fail 2
        rows.push(value) catch _ => fail 3
    }
}
pub fn at(rows: List[Str], index: int) -> Str from value rows[*] { return rows[index] }
"#;
    let caller = r#"import port
fn main() {
    let base = text("k\tone\nk\ttwo\n")?
    let delta = text("k\tthree\nmalformed\n")?
    var rows = List.[Str].new()
    let Ok(_) = port.append(mut rows, base.str().bytes()) else { trap() }
    let Err(2) = port.append(mut rows, delta.str().bytes()) else { trap() }
    let a = port.at(rows, 0)
    let b = port.at(rows, 1)
    let c = port.at(rows, 2)
    drop(take rows)
    assert(a == "one" and b == "two" and c == "three")
}
"#;
    fs::write(&lib, helper).unwrap();
    fs::write(&main, caller).unwrap();
    success(cli(root).args(["run", "--opt", "2"]).output().unwrap());

    let reject = |code: &str, site: &str| {
        for args in [&["check"][..], &["check", "--no-cache"]] {
            let out = cli(root).args(args).output().unwrap();
            let err = String::from_utf8_lossy(&out.stderr);
            assert!(
                !out.status.success() && err.contains(code) && err.contains(site),
                "{err}"
            );
        }
    };
    for owner in ["base", "delta"] {
        let drop = format!("drop(take {owner})");
        fs::write(
            &main,
            caller.replace("    assert", &format!("    {drop}\n    assert")),
        )
        .unwrap();
        reject("V1004", &drop);
    }
    fs::write(&main, caller).unwrap();
    fs::write(&lib, helper.replace(" <= data", "")).unwrap();
    reject("V1005", "rows.push(value)");
    fs::write(&lib, helper).unwrap();
    success(cli(root).arg("check").output().unwrap());
}

#[test]
fn sized_lists_initialize_once_preserve_owners_and_recover_on_refusal() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("src/buffers")).unwrap();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = \"sizes\"\nroot = \"src\"\nentry = \"src\"\n",
    )
    .unwrap();
    fs::write(
        root.join("src/buffers/lib.vro"),
        r#"
pub fn repeated[T: Copy](n: int, value: T) -> List[T] ! AllocationError from value value { return List.[T].filled(n, value)? }
pub fn add[T: Copy](mut xs: List[T] <= value items[*], items: [T]) -> ! AllocationError {
    xs.extend(items)?
}
pub fn grow[T](mut xs: List[T], n: int) -> ! AllocationError { xs.reserve(n)? }
"#,
    )
    .unwrap();
    let main = root.join("src/main.vro");
    fs::write(
        &main,
        r#"
import .buffers.{repeated, grow, add}
import std.sync.{Arc, Mutex}
struct Item { id: int, log: Arc[Mutex[TextBuilder]] }
impl Drop for Item {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(lk) = m.try_lock() {
                var guard = take lk
                with mut out = guard.access() { print(self.id, to: mut out) catch _ => assert(false) }
            }
        }
    }
}
fn tick(mut calls: int) -> int { calls += 1; return calls }
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => { assert(false); return }
    {
        var calls = 0
        var xs = List.filled(0, tick(mut calls))?
        xs.reserve(0)?
        assert(xs.is_empty() and calls == 1)
        xs.resize(6, tick(mut calls))?
        xs[3] = 99
        assert(xs.len() == 6 and xs[2] == 2 and xs[4] == 2)
        xs.resize(4, tick(mut calls))?
        let Ok(()) = xs.resize(8, tick(mut calls)) else { assert(false); return }
        assert(calls == 4 and xs[3] == 99 and xs[4] == 4 and xs[7] == 4)
        let Err(.Refused) = xs.resize(int.max, 0) else { assert(false); return }
        assert(xs.len() == 8 and xs[3] == 99)
        let Err(.Refused) = grow(mut xs, int.max) else { assert(false); return }
        assert(xs.len() == 8 and xs[7] == 4)
        let ys = repeated(9, -1)?
        assert(ys[0] == -1 and ys[8] == -1)
        var tail = [6, 7, 8]
        let Ok(()) = add(mut xs, tail[1..]) else { assert(false); return }
        tail[1] = 0
        assert(xs.len() == 10 and xs[7] == 4 and xs[8] == 7 and xs[9] == 8)
        xs.extend(ys)?
        assert(xs.len() == 19 and xs[10] == -1 and ys.len() == 9)
        var bytes = Bytes.new()
        bytes.extend_reserved(b"")
        assert(bytes.capacity() == 0)
        bytes.extend(b"a\x00b")?
        assert(bytes[..] == b"a\x00b")
        let Ok(zs) = List.[int].filled(3, 5) else { assert(false); return }
        assert(zs.len() == 3 and zs[2] == 5)
        let Err(.Refused) = List.[int].filled(int.max, 5) else { assert(false); return }
        let Err(.Refused) = List.[int].with_capacity(int.max) else { assert(false); return }
        let Ok(empty) = List.[Item].with_capacity(0) else { assert(false); return }
        assert(empty.is_empty())
        var items = List.[Item].with_capacity(1)?
        assert(items.is_empty())
        items.push(Item { id: 1, log: log.share() })?
        items.reserve(20)?
        items.push(Item { id: 2, log: log.share() })?
        let Err(.Refused) = items.reserve(int.max) else { assert(false); return }
        assert(items[0].id == 1 and items[1].id == 2)
    }
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with out = guard.inspect() { print(out.str(), end: "") catch _ => assert(false) }
        }
    }
}
"#,
    )
    .unwrap();
    let out = success(cli(root).arg("run").output().unwrap());
    assert_eq!(out.stdout, b"2\n1\n");
    for (body, reason) in [
        ("let xs = List.[Text].filled(2, text(\"owner\")?)", "Copy"),
        (
            "var xs = List.[Text].new(); xs.resize(2, text(\"owner\")?)",
            "Copy",
        ),
        (
            "var xs = List.[Text].new(); let ys = List.[Text].new(); xs.extend(ys)",
            "Copy",
        ),
        (
            "var xs = List.[Text].new(); let ys = List.[Text].new(); xs.extend_reserved(ys)",
            "Copy",
        ),
        (
            "var xs = Bytes.new(); xs.extend(b\"x\")",
            "Result must be used",
        ),
        ("var xs = Bytes.new(); xs.extend_reserved(xs[..])", "V1004"),
        (
            "var xs = List.[int].new(); xs.reserve(1)",
            "Result must be used",
        ),
        (
            "var xs = List.from([1])?; let saved = xs[..]; xs.extend(saved)?",
            "V1004",
        ),
        (
            "var xs = List.from([1])?; let saved = xs[..]; xs.reserve(10)?; print(saved[0]) catch _ => assert(false)",
            "V1004",
        ),
    ] {
        fs::write(&main, format!("fn main() {{ {body} }}\n")).unwrap();
        let out = cli(root).arg("check").output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && err.contains(reason), "{err}");
    }
}

#[test]
fn list_mutators_transfer_and_destroy_only_the_owned_elements() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("lists.vro"),
        r#"
import std.sync.{Arc, Mutex}
struct Item { id: int, label: Text, log: Arc[Mutex[TextBuilder]] }
impl Drop for Item {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(lk) = m.try_lock() {
                var guard = take lk
                with mut out = guard.access() { print(self.id, end: ",", to: mut out) catch _ => assert(false) }
            }
        }
    }
}
fn item(log: Arc[Mutex[TextBuilder]], id: int) -> Item ! AllocationError {
    return Item { id, label: text(f"item:{id}")?, log: log.share() }
}

fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => { assert(false); return }
    {
        var left = List.[Item].new()
        left.push(item(log, 1)?)?
        left.push(item(log, 2)?)?
        left.push(item(log, 3)?)?
        var right = List.[Item].new()
        right.push(item(log, 4)?)?
        right.push(item(log, 5)?)?
        right.push(item(log, 6)?)?
        left.append(mut right)?
        assert(right.len() == 0 and left.len() == 6 and left[3].id == 4)
        left.append(mut right)?
        right.push(item(log, 7)?)?
        right.clear()
        right.clear()
        let removed = left.swap_remove(1)
        assert(left.len() == 5 and left[1].label.str() == "item:6")
        assert(removed.label.str() == "item:2")
        drop(take removed)
        left.truncate(new_len: 3)
        left.truncate(99)
        assert(left.len() == 3 and left[2].id == 3)
        left.clear()
        assert(left.len() == 0)
        left.push(item(log, 8)?)?
        let only = left.swap_remove(0)
        assert(only.id == 8 and left.len() == 0)
    }
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with out = guard.inspect() { print(out.str(), end: "") catch _ => assert(false) }
        }
    }
}
"#,
    )
    .unwrap();
    let out = success(cli(root).args(["run", "lists.vro"]).output().unwrap());
    assert_eq!(out.stdout, b"7,2,5,4,3,6,1,8,");

    fs::write(
        root.join("bad.vro"),
        "fn main() { var list = List.from([1])?; list.append(mut list)? }\n",
    )
    .unwrap();
    let bad = cli(root).args(["check", "bad.vro"]).output().unwrap();
    let err = String::from_utf8_lossy(&bad.stderr);
    assert!(
        !bad.status.success() && err.contains("list.append(mut list)") && err.contains("loan"),
        "{err}"
    );

    fs::write(
        root.join("trap.vro"),
        r#"
test "negative length" -> ! AllocationError { var list = List.from([1])?; list.truncate(int.min) }
test "negative reserve" -> ! AllocationError { var list = List.from([1])?; let _ = list.reserve(-1) }
test "exceed reservation" { var bytes = Bytes.new(); bytes.extend_reserved(b"x") }
test "invalid removal" -> ! AllocationError { var list = List.from([1])?; let end = list.len(); let _ = list.swap_remove(end) }
"#,
    )
    .unwrap();
    let out = cli(root).args(["test", "trap.vro"]).output().unwrap();
    let report = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.status.code(), Some(1), "{report}");
    assert!(
        report.contains("negative List truncation length")
            && report.contains("negative List size")
            && report.contains("List extension exceeds capacity")
            && report.contains("List removal index out of bounds"),
        "{report}"
    );
}

#[test]
fn swap_remove_moves_owned_table_fields_out_and_reuses_the_slot() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(
        dir.path().join("table.vro"),
        r#"
import std.collections.Table
import std.sync.{Arc, Mutex}

struct Marker { id: int, log: Arc[Mutex[TextBuilder]] }
impl Drop for Marker {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(lk) = m.try_lock() {
                var guard = take lk
                with mut out = guard.access() { print(self.id, end: ",", to: mut out) catch _ => assert(false) }
            }
        }
    }
}
struct Row { name: Text, value: Text, marker: Marker }
fn row(log: Arc[Mutex[TextBuilder]], id: int, name: Str) -> Row ! AllocationError {
    return Row { name: text(name)?, value: text(f"value:{name}")?, marker: Marker { id, log: log.share() } }
}
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => { assert(false); return }
    {
        var rows = Table.[Row].new()
        rows.push(row(log, 1, "first")?)?
        rows.push(row(log, 2, "middle")?)?
        rows.push(row(log, 3, "last")?)?
        let removed = rows.swap_remove(index: 1)
        assert(rows.len() == 2 and rows.name[1].str() == "last")
        let last = rows.swap_remove(1)
        assert(last.name.str() == "last" and last.value.str() == "value:last")
        drop(take last)
        rows.push(row(log, 4, "replacement")?)?
        drop(take rows)
        assert(removed.name.str() == "middle" and removed.value.str() == "value:middle")
    }
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with out = guard.inspect() { print(out.str(), end: "") catch _ => assert(false) }
        }
    }
}
"#,
    )
    .unwrap();
    let out = success(cli(dir.path()).args(["run", "table.vro"]).output().unwrap());
    assert_eq!(out.stdout, b"3,4,1,2,");
}

#[test]
fn socket_refusal_keeps_the_listener_and_close_invalidates_the_handle() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(
        dir.path().join("net.vro"),
        r#"
import std.net.{SocketAddr, TcpListener, UdpSocket}
import std.io.IoError

fn main() -> ! IoError {
    let addr = SocketAddr.v4(127, 0, 0, 1, 0)
    var listener = TcpListener.bind(addr)?
    let actual = listener.local_addr()?
    assert(actual.port() != 0)
    let Err(.Open) = TcpListener.bind(actual) else { assert(false); return }
    assert(listener.local_addr()? == actual)
    listener.close()?
    listener.close()?
    let Err(.Open) = listener.accept() else { assert(false); return }
    let Err(.Read) = listener.local_addr() else { assert(false); return }
    var receiver = UdpSocket.bind(addr)?
    let sender = UdpSocket.bind(addr)?
    assert(sender.send_to("abcd".bytes(), receiver.local_addr()?)? == 4)
    var buf: Array[u8, 2] = [0; 2]
    let (n, peer) = receiver.recv_from(mut buf)?
    assert(n == 2 and peer == sender.local_addr()? and buf == [b'a', b'b'])
}
"#,
    )
    .unwrap();
    success(cli(dir.path()).args(["run", "net.vro"]).output().unwrap());
}

mod hosted {
    use serde_json::Value;
    use std::ffi::OsStr;
    use std::fs;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::symlink;
    use std::path::Path;
    use std::process::{Command, Output};
    use vero::util::TempDir;

    fn hosted_cli(root: &Path, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_vero"));
        cmd.current_dir(root).args(args);
        cmd
    }

    fn hosted_success(mut cmd: Command) -> String {
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "{cmd:?}\n{}\n{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn hosted_project(main: &str) -> TempDir {
        let dir = TempDir::new(&std::env::temp_dir()).unwrap();
        let root = dir.path();
        fs::write(
            root.join("vero.toml"),
            "[package]\nname = 'hosted'\nroot = '.'\nentry = 'app'\n",
        )
        .unwrap();
        fs::create_dir_all(root.join("app/paths")).unwrap();
        fs::write(
            root.join("app/paths/lib.vro"),
            r#"
    pub import std.path.{parent, file_name, extension, stem}
    pub fn final_part(p: Str) -> Option[Str] from p { return file_name(p) }
    "#,
        )
        .unwrap();
        fs::write(root.join("app/main.vro"), main).unwrap();
        dir
    }

    #[test]
    fn hosted_filesystem_and_path_round_trip() {
        let dir = hosted_project(
            r#"
    import .input.load
    import .paths.{parent, file_name, extension, stem, final_part}
    import std.fs
    import std.io.IoError
    import std.path.{join, is_absolute}

    fn verify_paths() -> ! AllocationError {
        assert(join(base: "a//", part: "b/../c")?.str() == "a//b/../c")
        assert(join("a", "/b//")?.str() == "/b//")
        assert(join("", "a")?.str() == "a" and join("a", "")?.str() == "a")
        assert(join("", "")?.is_empty() and join("a", "b")?.str() == "a/b")
        assert(is_absolute("//a") and not is_absolute("C:/a") and not is_absolute(""))
        let Some(root) = parent("///a/") else { assert(false); return }
        let Some(dir) = parent("中//é///base.tar.gz//") else { assert(false); return }
        assert(root == "/" and dir == "中//é")
        let None = parent("sole") else { assert(false); return }
        let None = parent("///") else { assert(false); return }
        let None = file_name("/") else { assert(false); return }
        let None = stem("") else { assert(false); return }
        let None = extension("p/..") else { assert(false); return }
        let None = extension("p/.hidden") else { assert(false); return }
        let Some(dot) = stem("p/..///") else { assert(false); return }
        let Some(hidden) = stem("p/.hidden") else { assert(false); return }
        let Some(empty) = extension("p/trailing.") else { assert(false); return }
        let Some(ext) = extension("p/.hidden.tar///") else { assert(false); return }
        assert(dot == ".." and hidden == ".hidden" and empty.is_empty() and ext == "tar")
        var owner = join("é", "中.tar.gz///")?
        let Some(name) = final_part(owner) else { assert(false); return }
        let Some(prefix) = stem(name) else { assert(false); return }
        assert(prefix == "中.tar")
        owner = join("after", "last-use")?
        assert(owner.str() == "after/last-use")
    }

    fn files() -> void ! IoError {
        fs.create_dir("tree")?
        fs.create_dir("tree/nested/sub", parents: true)?
        fs.create_dir("tree/nested/sub", parents: true)?
        let Err(.AlreadyExists) = fs.create_dir("tree") else { assert(false); return }
        let Err(.Write) = fs.remove_dir("tree") else { assert(false); return }
        assert(fs.exists("tree/nested") and fs.is_dir("tree/nested") and not fs.is_file("tree/nested"))
        # Both APIs treat this path the same regardless of its name.
        fs.write_bytes(path: "tree/nested/bytes", data: b"\xff\0")?
        let raw = fs.read_bytes("tree/nested/bytes", max_bytes: 2)?
        assert(raw.len() == 2 and raw[0] == 255 and raw[1] == 0)
        let Err(.InvalidUtf8) = fs.read("tree/nested/bytes") else { assert(false); return }
        let Err(.TooLarge) = fs.read_bytes("tree/nested/bytes", 1) else { assert(false); return }
        let Err(.InvalidPath) = fs.write("\0", "ignored") else { assert(false); return }
        let Err(.NotFound) = fs.write_bytes("no-parent/f", b"") else { assert(false); return }
        fs.write(path: "tree/nested/bytes", text: "\u{FEFF}é\r\n")?
        let exact = fs.read("tree/nested/bytes")?
        assert(exact.str() == "\u{FEFF}é\r\n")
        let encoded = fs.read_bytes("tree/nested/bytes")?
        assert(encoded.len() == 7 and encoded[0] == 239 and encoded[5] == 13 and encoded[6] == 10)
        fs.write("tree/nested/bytes", "é")?
        let size = fs.file_size("tree/nested/bytes")?
        assert(size == 2)
        let Err(.Read) = fs.file_size("tree/nested") else { assert(false); return }
        let Err(.InvalidPath) = fs.rename("tree/nested/bytes", "") else { assert(false); return }
        fs.rename(from: "tree/nested/bytes", to: "tree/nested/名")?
        assert(not fs.exists("tree/nested/bytes") and fs.is_file("tree/nested/名"))
        let text = fs.read("tree/nested/名", 2)?
        let current = load("tree/nested/名")?
        assert(text.str() == "é" and current.str() == "é")
        {
            var f: fs.File = fs.File.open("tree/nested/名")?
            f.close()?
        }
        let named_bytes = fs.read_bytes("tree/nested/名")?
        assert(named_bytes.len() == 2)
        let Err(.Argument) = fs.read_dir("missing", -1) else { assert(false); return }
        let Err(.TooLarge) = fs.read_dir("tree/nested", max_entries: 1) else { assert(false); return }
        let items = fs.read_dir("tree/nested", max_entries: 2)?
        var found = 0
        for name in items {
            if name.str() == "名" { found += 1 }
            if name.str() == "sub" { found += 2 }
        }
        assert(items.len() == 2 and found == 3)
        fs.remove_file("tree/nested/名")?
        let Err(.TooLarge) = fs.read_dir("tree/nested", 0) else { assert(false); return }
        let empty = fs.read_dir("tree/nested/sub", 0)?
        assert(empty.is_empty())
        let default_limit = fs.read_dir("tree/nested/sub")?
        assert(default_limit.is_empty())
        fs.remove_dir("tree/nested/sub")?
        fs.remove_dir("tree/nested")?
        fs.remove_dir("tree")?
        assert(not fs.exists("tree") and not fs.exists("") and not fs.is_dir("bad\0"))
        assert(fs.is_file("link") and not fs.exists("dangling"))
        let linked = fs.file_size("link")?
        assert(linked == 3)
        let Err(.NotFound) = fs.read_dir("missing") else { assert(false); return }
    }

    fn main() -> void ! IoError { verify_paths() catch _ => fail .Allocation; files()? }
    test "filesystem round trip" -> ! IoError { verify_paths() catch _ => fail .Allocation; files()? }
    "#,
        );
        let root = dir.path();
        fs::create_dir(root.join("app/input")).unwrap();
        fs::write(
            root.join("app/input/lib.vro"),
            "import std.fs\nimport std.io.IoError\npub fn load(path: Str) -> Text ! IoError { return fs.read(path)? }\n",
        )
        .unwrap();
        fs::write(root.join("target-file"), "abc").unwrap();
        symlink("target-file", root.join("link")).unwrap();
        symlink("missing", root.join("dangling")).unwrap();
        for route in ["fmt", "check", "build", "run", "test"] {
            hosted_success(hosted_cli(root, &[route, "--manifest", "vero.toml"]));
        }
        assert!(!root.join("tree").exists());
        let api = hosted_success(hosted_cli(
            root,
            &["inspect", "app/paths", "--api", "--manifest", "vero.toml"],
        ));
        let api: Value = serde_json::from_str(&api).unwrap();
        let decls = api["declarations"].as_array().unwrap();
        for name in ["parent", "file_name", "extension", "stem", "final_part"] {
            let decl = decls.iter().find(|d| d["name"] == name).unwrap();
            assert!(
                decl["signature"].as_str().unwrap().ends_with(" from p"),
                "{decl}"
            );
        }
    }

    // Linux filesystems permit non-UTF-8 names. Darwin's default APFS does not.
    #[cfg(target_os = "linux")]
    #[test]
    fn hosted_read_dir_rejects_invalid_utf8_without_publishing_names() {
        let dir = TempDir::new(&std::env::temp_dir()).unwrap();
        let root = dir.path();
        fs::create_dir(root.join("entries")).unwrap();
        fs::write(root.join("entries/valid"), "").unwrap();
        fs::write(root.join("entries").join(OsStr::from_bytes(b"bad\xff")), "").unwrap();
        fs::write(
            root.join("main.vro"),
            r#"
    import std.fs.read_dir
    fn main() {
        for _ in 0..16 {
            let Err(.InvalidUtf8) = read_dir("entries") else { assert(false); return }
        }
    }
    "#,
        )
        .unwrap();
        hosted_success(hosted_cli(root, &["run", "main.vro"]));
    }

    #[test]
    fn hosted_path_components_keep_the_backing_loan() {
        let dir = hosted_project("");
        let root = dir.path();
        for (source, site, cause) in [
            (
                r#"
    fn bad() {
        var owner = text("a/b") catch _ => trap()
        let Some(name) = final_part(owner) else { return }
        owner = text("moved") catch _ => trap()
        print(name) catch _ => assert(false)
    }
    "#,
                "owner = text(\"moved\") catch _ => trap()",
                "loan",
            ),
            (
                r#"
    fn bad() -> Option[Str] {
        let local = text("a/b") catch _ => trap()
        return final_part(local)
    }
    "#,
                "final_part(local)",
                "view",
            ),
        ] {
            let source = format!("import .paths.final_part\n{source}");
            let line = source.lines().position(|l| l.contains(site)).unwrap() + 1;
            fs::write(root.join("app/main.vro"), source).unwrap();
            hosted_reject(
                hosted_cli(
                    root,
                    &[
                        "check",
                        "--manifest",
                        "vero.toml",
                        "--message-format",
                        "json",
                    ],
                )
                .output()
                .unwrap(),
                line,
                cause,
            );
        }
    }

    fn hosted_reject(out: Output, line: usize, cause: &str) {
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success()
                && stderr.lines().any(|record| {
                    let d: Value = serde_json::from_str(record).unwrap();
                    d["class"] == "invalid_source"
                        && d["primary"]["line"] == line
                        && d["message"].as_str().unwrap().contains(cause)
                }),
            "expected {cause:?} at {line}: {stderr}"
        );
    }

    #[test]
    fn hosted_env_and_child_process_binary_output() {
        let dir = TempDir::new(&std::env::temp_dir()).unwrap();
        let root = dir.path();
        fs::write(
            root.join("main.vro"),
            r#"
    import std.env
    import std.env.get_var
    import std.io.IoError
    import std.process.{Command, ProcessOutput}

    fn verify_env() -> void ! IoError {
        let Some(cwd) = env.get_var("VERO_HOSTED_CWD")? else { assert(false); return }
        let here = env.current_dir()?
        assert(here == cwd)
        let Some(value) = get_var("VERO_HOSTED_VALUE")? else { assert(false); return }
        assert(value.str() == "東京")
        let Some(empty) = env.get_var("VERO_HOSTED_EMPTY")? else { assert(false); return }
        assert(empty.is_empty())
        let None = env.get_var("VERO_HOSTED_MISSING")? else { assert(false); return }
        let Err(.InvalidUtf8) = env.get_var("VERO_HOSTED_BINARY") else { assert(false); return }
        let Err(.InvalidInput) = env.get_var("bad=name") else { assert(false); return }
        let Err(.InvalidInput) = env.get_var("bad\0name") else { assert(false); return }
        let Err(.InvalidInput) = env.get_var("") else { trap() }
        let tmp = env.temp_dir()?
        assert(tmp.str() == here.str())
    }

    fn add_args(mut cmd: Command) -> ! IoError {
        let flag = text("-c") catch _ => trap()
        cmd.add_arg(arg: flag)?
        let script = text("if read x; then exit 90; fi; head -c 131072 /dev/zero; head -c 131072 /dev/zero >&2; printf '\\377'; printf '\\376' >&2; exit 23") catch _ => trap()
        cmd.add_arg(script)?
    }

    fn verify_child() -> void ! IoError {
        let program = text("/bin/sh") catch _ => trap()
        var cmd = Command.new(program, [])?
        drop(take program)
        add_args(mut cmd)?
        for _ in 0..2 {
            let result: ProcessOutput = cmd.capture()?
            assert(result.status == 23 and not result.success())
            assert(result.stdout.len() == 131073 and result.stderr.len() == 131073)
            assert(result.stdout[0] == 0 and result.stdout[131072] == 255)
            assert(result.stderr[0] == 0 and result.stderr[131072] == 254)
        }
        drop(take cmd)
        var printf = Command.new("/usr/bin/printf", ["%s", "a b; $PWD"])?
        let literal = printf.capture()?
        let out = Str.try_from_bytes(literal.stdout) catch _ => ""
        assert(literal.success() and out == "a b; $PWD" and literal.stderr.is_empty())
        let signalled = Command.new("/bin/sh", ["-c", "kill -TERM $$"])?
        let signal = signalled.capture()?
        assert(signal.status == 143 and not signal.success())
        # Use a controlled lookup miss. Under Rosetta an absent absolute
        # path can start the emulator, which itself exits with status 127.
        var absent = Command.new("no-such-executable-for-vero", [])?
        absent.set_env("PATH", ".")?
        let Err(.Open) = absent.capture() else { assert(false); return }
        let started = Command.new("/bin/sh", ["-c", "exit 127"])?
        let result = started.capture()?
        assert(result.status == 127 and not result.success())
        let Err(.InvalidPath) = Command.new("/bin/sh\0", []) else { trap() }
        let Err(.InvalidPath) = Command.new("", []) else { trap() }
        let Err(.Argument) = Command.new("/bin/sh", ["-c", "nul\0"]) else { trap() }
        let Err(.Argument) = printf.add_arg("nul\0") else { trap() }
        printf.add_arg("ok")?
        assert(printf.capture()?.stdout[..] == b"a b; $PWDok")
    }

    fn main() -> void ! IoError { verify_env()?; verify_child()? }
    "#,
        )
        .unwrap();
        let cwd = fs::canonicalize(root).unwrap();
        hosted_success(hosted_cli(root, &["check", "main.vro"]));
        let mut run = hosted_cli(root, &["run", "main.vro"]);
        run.env("VERO_HOSTED_CWD", &cwd)
            .env("TMPDIR", &cwd)
            .env("VERO_HOSTED_VALUE", "東京")
            .env("VERO_HOSTED_EMPTY", "")
            .env("VERO_HOSTED_BINARY", OsStr::from_bytes(b"\xff"))
            .env_remove("VERO_HOSTED_MISSING");
        hosted_success(run);
    }

    #[test]
    fn hosted_command_output_bounds_and_reuse() {
        let dir = TempDir::new(&std::env::temp_dir()).unwrap();
        let root = dir.path();
        fs::write(
            root.join("main.vro"),
            r#"
    import std.fs.exists
    import std.io.IoError
    import std.process.Command

    fn main() -> void ! IoError {
        let cmd = Command.new("/bin/sh", ["-c", ": > spawned; printf ab; printf cd >&2"])?
        let Err(.Argument) = cmd.capture(max_bytes: -1) else { assert(false); return }
        let Err(.Argument) = cmd.capture(timeout_ms: -1) else { assert(false); return }
        let Err(.Timeout) = cmd.capture(timeout_ms: 0) else { assert(false); return }
        assert(not exists("spawned"))
        let Err(.TooLarge) = cmd.capture(3) else { assert(false); return }
        let both = cmd.capture(max_bytes: 4, timeout_ms: 5000)?
        assert(both.stdout.len() == 2 and both.stderr.len() == 2 and both.success())

        let out = Command.new("/usr/bin/printf", ["x"])?
        let Err(.TooLarge) = out.capture(0) else { assert(false); return }
        let err = Command.new("/bin/sh", ["-c", "printf x >&2"])?
        let Err(.TooLarge) = err.capture(0) else { assert(false); return }
        let empty = Command.new("/usr/bin/true", [])?
        let result = empty.capture(0)?
        assert(result.stdout.is_empty() and result.stderr.is_empty() and result.success())
    }
    "#,
        )
        .unwrap();
        hosted_success(hosted_cli(root, &["run", "main.vro"]));
    }

    #[test]
    fn hosted_command_output_deadline_covers_wait_and_inherited_pipes() {
        let dir = TempDir::new(&std::env::temp_dir()).unwrap();
        let root = dir.path();
        fs::write(
            root.join("main.vro"),
            r#"
    import std.fs.exists
    import std.io.IoError
    import std.process.Command

    fn main() -> void ! IoError {
        let direct = Command.new("/bin/sh", ["-c", "echo $$ > direct.pid; exec sleep 15 >&- 2>&-"])?
        let Err(.Timeout) = direct.capture(timeout_ms: 750) else { assert(false); return }
        assert(exists("direct.pid"))
        let probe = Command.new("/bin/sh", ["-c", "read pid < direct.pid && ! kill -0 \"$pid\" 2>/dev/null"])?
        let gone = probe.capture()?
        assert(gone.success())

        let parent = Command.new("/bin/sh", ["-c", "(i=0; while [ ! -f release ] && [ \"$i\" -lt 300 ]; do i=$((i+1)); sleep 0.05; done; : > descendant.done) & : > parent.started; exit 0"])?
        let Err(.Timeout) = parent.capture(timeout_ms: 750) else { assert(false); return }
        assert(exists("parent.started") and not exists("descendant.done"))
    }
    "#,
        )
        .unwrap();
        hosted_success(hosted_cli(root, &["build", "main.vro", "-o", "native"]));
        let start = std::time::Instant::now();
        let out = Command::new(root.join("native"))
            .current_dir(root)
            .output()
            .unwrap();
        let elapsed = start.elapsed();
        // Release the background process before asserting success (the loop
        // also has a finite lifetime if the test or runtime fails).
        if root.join("parent.started").exists() {
            fs::write(root.join("release"), "").unwrap();
            let start = std::time::Instant::now();
            while !root.join("descendant.done").exists() {
                assert!(start.elapsed() < std::time::Duration::from_secs(3));
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        assert!(out.status.success(), "{out:?}");
        // Allow scheduler contention without accepting a natural child exit.
        assert!(elapsed < std::time::Duration::from_secs(10), "{elapsed:?}");
    }

    #[test]
    fn hosted_exit_is_never_and_does_not_unwind() {
        let dir = TempDir::new(&std::env::temp_dir()).unwrap();
        let root = dir.path();
        fs::write(
            root.join("main.vro"),
            r#"
    import std.process.exit
    fn stop() -> i64 { return exit(code: 47) }
    fn main() -> i64 {
        defer print("must not run") catch _ => assert(false)
        print("before exit") catch _ => assert(false)
        return stop()
    }
    "#,
        )
        .unwrap();
        hosted_success(hosted_cli(root, &["check", "main.vro"]));
        let out = hosted_cli(root, &["run", "main.vro"]).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(47),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(out.stdout, b"before exit\n");
    }
}

mod math {
    use serde_json::Value;
    use std::fs;
    use std::path::Path;
    use std::process::{Command, Output};
    use vero::util::TempDir;

    fn math_cli(root: &Path, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(root)
            .args(args)
            .output()
            .unwrap()
    }

    fn math_ok(output: Output) -> String {
        assert!(
            output.status.success(),
            "stdout: {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
        String::from_utf8(output.stdout).unwrap()
    }

    #[test]
    fn math_constants_overloads_and_native_ieee_cases() {
        let dir = TempDir::new(&std::env::temp_dir()).unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("src/api")).unwrap();
        fs::write(
            root.join("vero.toml"),
            "[package]\nname = \"math-suite\"\nentry = \"src\"\n",
        )
        .unwrap();
        fs::write(
            root.join("src/api/lib.vro"),
            "pub import std.math.{PI as circle_pi, sqrt as root_of, is_finite as finite}\n",
        )
        .unwrap();
        let source = r#"
    import std.math as m
    import std.math.{TAU, E, clamp as bounded}
    import std.env.args
    import .api.{circle_pi, root_of, finite}

    const LOCAL_PI: f64 = circle_pi
    const TURN: f64 = TAU
    const DOUBLED = LOCAL_PI + m.PI

    fn next(mut step: int, expected: int, value: f64) -> f64 {
        assert(step == expected)
        step += 1
        return value
    }

    fn main() {
        assert(LOCAL_PI.to_bits() == 0x4009_21fb_5444_2d18)
        assert(E.to_bits() == 0x4005_bf0a_8b14_5769)
        assert(TURN.to_bits() == 0x4019_21fb_5444_2d18 and TURN == DOUBLED)
        let square_root: f32 = root_of(4.0)
        assert(square_root == 2.0f32)
        assert(finite(root_of(81.0)) and root_of(81.0) == 9.0)
        assert(bounded(0, 1, 2i16) == 1i16)
        assert(m.min(1.5, 2.5f32) == 1.5f32)
        assert((i32.min + 1).abs() == i32.max)
        assert(m.abs(-12i8) == 12i8 and m.abs(-16) == 16)
        assert(u64.max.abs() == u64.max)
        assert((99u64).clamp(11, 41) == 41u64)
        assert(bounded(9i16, 1, 10) == 9i16)
        assert((-5i64).clamp(0, 4) == 0i64 and 3.clamp(2, 2) == 2)
        var step = 0
        assert(m.clamp(next(mut step, 0, 4.0), next(mut step, 1, 2.0), next(mut step, 2, 3.0)) == 3.0)
        assert(next(mut step, 3, 1.5).clamp(next(mut step, 4, 1.0), next(mut step, 5, 2.0)) == 1.5)
        let n = args().len()
        assert(n == 1 and step == 6)
        verify_f32(n.round_to.[f32]())
        verify_f64(n.round_to.[f64]())
    }
    "#;
        let checks = r#"
    fn verify_FLOAT(unit: FLOAT) {
        let z = unit - 1.0
        let nz = -z
        let inf = unit / z
        let nan = z / z
        let sub = FLOAT.from_bits(1)
        assert(nan.is_nan() and m.is_nan(nan) and not nan.is_finite() and not nan.is_infinite())
        assert(inf.is_infinite() and m.is_infinite(-inf) and not inf.is_finite() and not inf.is_nan())
        assert(m.is_finite(z) and nz.is_finite() and sub.is_finite() and not sub.is_nan())
        assert(m.abs(-unit) == unit and (-inf).abs() == inf and nz.abs().to_bits() == 0)
        assert((-sub).abs().to_bits() == 1)
        assert(m.sqrt(unit * 9.0) == 3.0 and inf.sqrt() == inf and (-unit).sqrt().is_nan())
        assert(nz.sqrt().to_bits() == nz.to_bits())
        assert((unit + 0.25).floor() == 1.0 and m.floor(-unit - 0.25) == -2.0)
        assert((unit + 0.25).ceil() == 2.0 and m.ceil(-unit - 0.25) == -1.0)
        assert((-unit - 0.75).trunc() == -1.0 and m.trunc(inf) == inf)
        assert((-unit * 0.25).ceil().to_bits() == nz.to_bits())
        assert((-unit * 0.25).trunc().to_bits() == nz.to_bits())
        assert(m.floor(nz).to_bits() == nz.to_bits())
        assert(m.round(2.5 * unit) == 2.0 and (unit + 0.5).round() == 2.0)
        assert((-unit - 1.5).round() == -2.0 and (-unit - 2.5).round() == -4.0)
        assert((-unit * 0.5).round().to_bits() == nz.to_bits() and (0.75 * unit).round() == 1.0)
        assert(LIMIT_MINUS_HALF.round() == LIMIT and m.round(LIMIT + 1.0) == LIMIT + 1.0)
        assert(nan.round().is_nan() and (-inf).round() == -inf)
        assert(unit.min(inf) == 1.0 and m.max(unit, -inf) == 1.0)
        assert(m.min(nan, unit).is_nan() and unit.min(nan).is_nan())
        assert(m.max(unit, nan).is_nan() and nan.max(unit).is_nan())
        assert(m.min(z, nz).to_bits() == nz.to_bits() and nz.min(z).to_bits() == nz.to_bits())
        assert(m.max(z, nz).to_bits() == 0 and nz.max(z).to_bits() == 0)
        assert(m.clamp(-inf, -1.0, 1.0) == -1.0 and inf.clamp(-1.0, 1.0) == 1.0)
        assert((unit * 2.0).clamp(4.0, 4.0) == 4.0 and unit.clamp(-inf, inf) == 1.0)
        assert(m.clamp(nan, 1.0, 1.0).is_nan() and nz.clamp(z, 1.0).to_bits() == nz.to_bits())
        assert((m.sin(unit * 0.5) - 0.4794255386).abs() < 0.000001)
        assert((unit.cos() - 0.5403023059).abs() < 0.000001)
        assert(((unit * 0.25).tan() - 0.2553419212).abs() < 0.000001)
        assert(inf.sin().is_nan() and m.cos(-inf).is_nan() and inf.tan().is_nan())
        assert(m.sin(nz).to_bits() == nz.to_bits() and m.tan(nz).to_bits() == nz.to_bits())
        assert((m.atan2(unit, -unit) - 2.3561944902).abs() < 0.000001)
        assert((nz.atan2(-unit) + 3.1415926536).abs() < 0.000001)
        assert((m.exp(unit) - 2.7182818285).abs() < 0.000001 and (-inf).exp() == 0.0)
        assert((m.ln(unit * 2.0) - 0.6931471806).abs() < 0.000001)
        assert((unit * 8.0).log2() == 3.0 and m.log10(unit * 100.0) == 2.0)
        assert(z.ln() == -inf and (-unit).log2().is_nan() and inf.log10() == inf)
        assert(m.pow(2.0 * unit, 3.0) == 8.0 and (-unit * 2.0).pow(3.0) == -8.0)
        assert(m.pow(-unit, 0.5).is_nan() and nan.pow(0.0) == unit)
    }
    "#;
        let mut source = source.to_owned();
        for (width, limit, midpoint) in [
            ("f32", "8388608.0f32", "8388607.5f32"),
            ("f64", "4503599627370496.0f64", "4503599627370495.5f64"),
        ] {
            source.push_str(
                &checks
                    .replace("FLOAT", width)
                    .replace("LIMIT_MINUS_HALF", midpoint)
                    .replace("LIMIT", limit),
            );
        }
        fs::write(root.join("src/main.vro"), source).unwrap();
        math_ok(math_cli(root, &["fmt", "src"]));
        math_ok(math_cli(root, &["fmt", "src", "--check"]));
        math_ok(math_cli(root, &["check", "--manifest", "vero.toml"]));
        let api = math_ok(math_cli(root, &["inspect", "src/api", "--api"]));
        assert!(api.contains("pub const circle_pi: f64"), "{api}");
        assert!(api.contains("pub fn root_of(x: f32) -> f32"), "{api}");
        assert!(api.contains("pub fn root_of(x: f64) -> f64"), "{api}");
        assert!(api.contains("pub fn finite(x: f64) -> bool"), "{api}");
        math_ok(math_cli(root, &["run", "--", "unit"]));
        math_ok(math_cli(root, &["build", "-o", "math-native"]));
        math_ok(
            Command::new(root.join("math-native"))
                .current_dir(root)
                .arg("unit")
                .output()
                .unwrap(),
        );
    }

    #[test]
    fn math_checks_exact_scalar_types_and_arity() {
        let dir = TempDir::new(&std::env::temp_dir()).unwrap();
        let root = dir.path();
        for (body, message, site) in [
            (
                "fn main() { let _ = m.sqrt(4) }",
                "requires f32 or f64",
                "4",
            ),
            (
                "fn main() { let _ = m.abs(true) }",
                "requires integer, f32 or f64",
                "true",
            ),
            (
                "fn main() { let _ = m.min(1.0f32, 2.0f64) }",
                "expected f32",
                "2.0f64",
            ),
            (
                "fn main() { let _ = m.clamp(1u64, 1u64, 2i64) }",
                "expected u64",
                "2i64",
            ),
            (
                "fn main() { let _ = m.clamp(1.0, 2.0) }",
                "requires 3 operands",
                "m.clamp(1.0, 2.0)",
            ),
            (
                "fn main() { let _ = (1.0).atan2() }",
                "requires 2 operands",
                "(1.0).atan2()",
            ),
            (
                "fn main() { let _ = m.sin.[f32](1.0) }",
                "do not take type arguments",
                "m.sin.[f32](1.0)",
            ),
            (
                "fn main() { let _ = m.sin(angle: 1.0) }",
                "unknown parameter label angle",
                "1.0",
            ),
            ("const X = m.log2(2.0)", "not const fn calls", "m.log2(2.0)"),
            (
                "fn root[T](x: T) -> T { return m.sqrt(x) }\nfn main() { let _ = root.[f32](4.0) }",
                "requires f32 or f64",
                "x",
            ),
            (
                "portable fn f(x: f64) -> f64 { return x.sin() }",
                "not a checked nontrapping portable operation",
                "x.sin()",
            ),
        ] {
            let source = format!("import std.math as m\n{body}\n");
            fs::write(root.join("bad.vro"), &source).unwrap();
            let out = math_cli(root, &["check", "bad.vro", "--message-format", "json"]);
            assert!(!out.status.success(), "unexpected success for {body}");
            let stderr = String::from_utf8(out.stderr).unwrap();
            let diag: Value = serde_json::from_str(stderr.trim()).unwrap();
            assert_eq!(diag["class"], "invalid_source", "{stderr}");
            assert!(
                diag["message"].as_str().unwrap().contains(message),
                "{stderr}"
            );
            let start = diag["primary"]["byte_start"].as_u64().unwrap() as usize;
            let end = diag["primary"]["byte_end"].as_u64().unwrap() as usize;
            assert_eq!(&source[start..end], site, "{stderr}");
        }
    }

    #[test]
    fn math_checked_bounds_and_signed_abs_trap() {
        let dir = TempDir::new(&std::env::temp_dir()).unwrap();
        let root = dir.path();
        fs::write(
            root.join("bounds.vro"),
            r#"
    import std.math.{abs, clamp}
    test "signed min" { let _ = abs(i8.min) }
    test "signed min 64" { let _ = i64.min.abs() }
    test "integer inverted bounds" { let _ = (0u32).clamp(2, 1) }
    test "float inverted bounds" { let _ = clamp(0.0, 2.0, 1.0) }
    test "nan lower bound even when value is nan" {
        let nan = f64.from_bits(0x7ff8_0000_0000_0000)
        let _ = nan.clamp(nan, 1.0)
    }
    test "nan upper bound" {
        let _ = clamp(1.0f32, 0.0, f32.from_bits(0x7fc0_0000))
    }
    test "valid equal bounds" { assert(clamp(0.0, 2.0, 2.0) == 2.0) }
    "#,
        )
        .unwrap();
        let out = math_cli(root, &["test", "bounds.vro", "--message-format", "json"]);
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert_eq!(
            out.status.code(),
            Some(1),
            "{stdout}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let mut count = 0;
        for event in stdout
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
        {
            if event["event"] == "summary" {
                assert_eq!(event["passed"], 1);
                assert_eq!(event["trapped"], 6);
                count += 1;
            } else {
                let id: Vec<String> = serde_json::from_str(event["id"].as_str().unwrap()).unwrap();
                if id[2] == "valid equal bounds" {
                    assert_eq!(event["status"], "pass");
                } else {
                    assert_eq!(event["status"], "trap");
                    let expected = if id[2].starts_with("signed min") {
                        "integer overflow"
                    } else {
                        "invalid clamp bounds"
                    };
                    assert!(
                        event["error"].as_str().unwrap().contains(expected),
                        "{event}"
                    );
                }
                count += 1;
            }
        }
        assert_eq!(count, 8);
    }
}

#[test]
fn span_u8_byte_search_and_available_parallelism() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let source = dir.path().join("main.vro");
    fs::write(
        &source,
        r#"import std.sync.available_parallelism

fn drop_header(data: [u8]) -> view [u8]? from data {
    return data.strip_prefix(b"\xff\xfe:")
}

fn main() {
    let raw: Array[u8, 12] = [255, 254, b':', b'a', b'b', 0, b'a', b'b', b'c', b'\n', 255, 0]
    let bytes = raw[..]
    assert(bytes.starts_with(b"\xff\xfe:"))
    assert(not bytes.starts_with(b"abc"))
    assert(bytes.ends_with(b"\n\xff\0"))
    assert(not bytes.ends_with(b"abc"))
    assert(bytes.find(b"ab") == Some(3))
    assert(bytes.find(b"ab", reverse: true) == Some(6))
    assert(bytes.find(b"\0") == Some(5))
    assert(bytes.find(b"\0", reverse: true) == Some(11))
    assert(bytes.find(b"") == Some(0))
    assert(bytes.find(b"", reverse: true) == Some(12))
    assert(bytes.find(b"xyz") == None)
    assert(bytes.count(0) == 2 and bytes.count(255) == 2)
    let repeated: Array[u8, 66] = [255; 66]
    for n in 0..66 {
        let part = repeated[1..n + 1]
        assert(part.count(255) == n and part.count(0) == 0)
    }
    let mixed = b"0123456789abcde\0\0abcde0123456789\0"
    assert(mixed.count(0) == 3 and mixed.count(b'a') == 2)
    let Some(body) = drop_header(bytes) else { assert(false); return }
    assert(body.len() == 9)
    assert(body.starts_with(b"ab\0"))
    let Some(trimmed) = body.strip_suffix(b"\xff\0") else { assert(false); return }
    assert(trimmed.ends_with(b"abc\n"))
    assert(available_parallelism() >= 1)
}
"#,
    )
    .unwrap();
    let out = cli(dir.path()).args(["run", "main.vro"]).output().unwrap();
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
