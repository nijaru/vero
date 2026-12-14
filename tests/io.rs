use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use vero::util::TempDir;

fn vero(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(root)
        .args(args)
        .output()
        .unwrap()
}

fn success(out: Output) {
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
}

const IMPORTS: &str = "import std.io.{File, IoError, Output}\n";

#[test]
fn file_io_and_cleanup() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(root.join("output.txt"), "This must be truncated.").unwrap();
    fs::write(root.join("bad.log"), b"ok\n\xff\n").unwrap();
    fs::write(root.join("main.vro"), format!("{IMPORTS}{FILES}")).unwrap();
    success(vero(root, &["check", "main.vro"]));
    success(vero(root, &["build", "main.vro", "-o", "app"]));
    // A leaked File (ordinary cleanup or early `?`) exhausts this fd budget.
    success(
        Command::new("/bin/sh")
            .current_dir(root)
            .args(["-c", "ulimit -n 64 && exec ./app"])
            .output()
            .unwrap(),
    );
    assert_eq!(fs::read(root.join("output.txt")).unwrap(), b"abc");
}

#[test]
fn independent_append_handles_follow_eof_and_preserve_accepted_bytes() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let log = root.join("log");
    fs::write(&log, b"\xff\x00").unwrap();
    fs::hard_link(&log, root.join("alias")).unwrap();
    fs::write(
        root.join("append.vro"),
        r#"
import std.fs.File
import std.io.{IoError, Output}
fn main() -> ! IoError {
    let Err(.InvalidPath) = File.open_append("") else { assert(false); return }
    let Err(.InvalidPath) = File.open_append("log\0suffix") else { assert(false); return }
    let Err(.Open) = File.open_append(".") else { assert(false); return }
    var a = File.open_append("log")?
    var b = File.open_append(path: "alias")?
    a.write_all(b"A")?
    b.write_all(b"B")?
    a.write_all(b"C")?
    a.flush()?
    var buf: Array[u8, 1] = [0]
    let Err(.Read) = a.read_into(mut buf) else { assert(false); return }
    a.close()?
    let Err(.Write) = a.write_all(b"D") else { assert(false); return }
    let large: Array[u8, 4096] = [b'x'; 4096]
    let Err(.Write) = b.write_all(large.span()) else { assert(false); return }
    b.close()?
}
"#,
    )
    .unwrap();
    success(vero(root, &["build", "append.vro", "-o", "append"]));
    // A POSIX regular-file write fills the remaining space below RLIMIT_FSIZE;
    // the next write fails. Ignore SIGXFSZ only in this child so Vero sees the error.
    success(
        Command::new("/bin/sh")
            .current_dir(root)
            .args(["-c", "trap '' XFSZ; ulimit -f 1 || exit; exec ./append"])
            .output()
            .unwrap(),
    );
    let bytes = fs::read(&log).unwrap();
    let suffix = bytes
        .strip_prefix(b"\xff\x00ABC")
        .expect("append overwrote earlier bytes");
    assert!(!suffix.is_empty() && suffix.len() < 4096 && suffix.iter().all(|b| *b == b'x'));
    assert_eq!(bytes, fs::read(root.join("alias")).unwrap());
}

#[test]
fn file_sync_reports_host_refusal_without_consuming_the_handle() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("sync.vro"),
        r#"
import std.fs.File
import std.io.{IoError, Output}
fn main() -> ! IoError {
    var file = File.create("data")?
    file.write_all(b"first")?
    file.sync_all()?
    file.write_all(b"second")?
    file.close()?
    let Err(.Sync) = file.sync_all() else { assert(false); return }

    var input = File.open("data")?
    let Err(.Sync) = input.sync_all() else { assert(false); return }
    var buf: Array[u8, 1] = [0]
    assert(input.read_into(mut buf)? == 1 and buf[0] == b'f')

    var sink = File.open_append("/dev/fd/1")?
    sink.write_all(b"PQ")?
    sink.flush()?
    let Err(.Sync) = sink.sync_all() else { assert(false); return }
    sink.write_all(b"RS")?
    sink.close()?
}
"#,
    )
    .unwrap();
    success(vero(root, &["build", "sync.vro", "-o", "sync"]));
    // Capture stdout in an anonymous pipe: writes succeed but fsync fails.
    let out = Command::new(root.join("sync"))
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.stdout, b"PQRS");
    assert_eq!(fs::read(root.join("data")).unwrap(), b"firstsecond");
}

const FILES: &str = r#"
fn flush_output[S: Output](mut sink: S) -> ! S.Error {
    sink.flush()?
}

fn read_bad() -> ! IoError {
    var file = File.open("bad.log")?
    for line in mut file.lines() { assert(line == "ok") }?
    assert(false)
}

fn main() -> ! IoError {
    var file = File.create("output.txt")?
    var buf: Array[u8, 2] = [0, 99]
    let .Err(.Read) = file.read_into(mut buf) else { assert(false); return }
    file.write_all("abc".bytes())?
    flush_output(mut file)?
    file.close()?
    file.close()?
    let .Err(.Write) = file.write_all("!".bytes()) else { assert(false); return }
    let .Err(.Write) = file.flush() else { assert(false); return }
    let .Err(.Read) = file.read_into(mut buf) else { assert(false); return }
    let .Err(.Read) = (for _ in mut file.lines() { assert(false) }) else { assert(false); return }

    var input = File.open("output.txt")?
    drop(take file)  # Must not close input even if the OS reused the descriptor.
    var empty: Array[u8, 0] = []
    assert(input.read_into(mut empty)? == 0)
    let .Err(.Write) = input.write_all("!".bytes()) else { assert(false); return }
    let .Err(.Write) = input.flush() else { assert(false); return }
    assert(input.read_into(mut buf)? == 2 and buf[0] == b'a' and buf[1] == b'b')
    assert(input.read_into(mut buf)? == 1 and buf[0] == b'c' and buf[1] == b'b')
    assert(input.read_into(mut buf)? == 0)

    let .Err(.NotFound) = File.open("does-not-exist") else { assert(false); return }
    let .Err(.InvalidPath) = File.open("output.txt\0ignored") else { assert(false); return }
    for _ in 0..128 {
        var scoped = File.open("output.txt")?
        assert(scoped.read_into(mut buf)? == 2)
        let .Err(.InvalidUtf8) = read_bad() else { assert(false); return }
    }
}
"#;

const SPECIMEN: &str = include_str!("../docs/specimens/streaming-processor/processor/lib.vro");

// Keep the exact specimen helper in its own module. Regions and hosted tasks
// in the surrounding specimen are not part of this qualification slice.
fn measure(remaining: bool, escapes: bool) -> String {
    let measure = SPECIMEN.split_once("pub fn measure").unwrap().1;
    let mut source = format!(
        "import std.collections.EachStream\nimport std.io.IoError\npub fn measure{measure}"
    );
    if remaining {
        source = source.replace(
            "    assert(retained.is_empty())",
            "    for _ in mut lines { assert(false) }?\n    assert(retained.is_empty())",
        );
    }
    if escapes {
        source = source.replace(
            "            first = line.len()",
            "            retained = line\n            first = line.len()",
        );
    }
    source
}

#[test]
fn file_lines_cross_module_gate_and_refill() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'io_gate'\nroot = '.'\nentry = 'app'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("app/processor")).unwrap();
    fs::write(root.join("app/processor/lib.vro"), measure(true, false)).unwrap();
    fs::write(root.join("app/main.vro"), format!("{IMPORTS}{LINES}")).unwrap();
    fs::write(root.join("stream.log"), b"x\nfour\ny\nseven\n").unwrap();
    // Split a UTF-8 codepoint across the first refill boundary, and cover both
    // CRLF and a last line with a bare CR that must not be stripped.
    let text = format!("{}é{}\r\n\r\nlast\r", "a".repeat(4095), "z".repeat(4903));
    fs::write(root.join("long.log"), text).unwrap();
    fs::write(root.join("bad.log"), b"ok\n\xff\n").unwrap();
    success(vero(root, &["check"]));
    success(vero(root, &["run"]));
    success(vero(root, &["test"]));
    success(vero(
        root,
        &["inspect", "app/processor", "--decl", "measure", "--json"],
    ));
    fs::write(root.join("app/processor/lib.vro"), measure(true, true)).unwrap();
    reject(
        root,
        &["check"],
        "retained = line",
        "cannot retain a view of 'line' in 'retained' after the callback returns",
    );
}

const LINES: &str = r#"
import .processor.measure
fn exercise() -> ! IoError {
    var file = File.open("stream.log")?
    var lines = file.lines()
    assert(measure(mut lines, 4)? == 9)
    drop(take lines)
    file.close()?

    var resume = File.open("stream.log")?
    var remainder = resume.lines()
    assert(remainder.find(|line| line == "four", |_| {})?)
    let Some(next_is_y) = remainder.find_map(|line| Some(line == "y"))? else { assert(false); return }
    assert(next_is_y)
    drop(take remainder)  # seven was read ahead and is discarded.
    var buf: Array[u8, 1] = [0]
    assert(resume.read_into(mut buf)? == 0)

    var long = File.open("long.log")?
    var long_lines = long.lines()
    var visits = 0
    for line in mut long_lines {
        if visits == 0 { assert(line.len() == 9000) }
        if visits == 1 { assert(line.is_empty()) }
        if visits == 2 { assert(line == "last\r") }
        visits += 1
    }?
    assert(visits == 3)
    for _ in mut long_lines { assert(false) }?

    var bad = File.open("bad.log")?
    var bad_lines = bad.lines()
    assert(bad_lines.find(|line| line == "ok", |_| {})?)
    let .Err(.InvalidUtf8) = bad_lines.find_map(|line| Some(line.len())) else { assert(false); return }
}
fn main() -> ! IoError { exercise()? }
test "file lines" -> ! IoError { exercise()? }
"#;

fn reject(root: &Path, args: &[&str], site: &str, message: &str) {
    let out = vero(root, args);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && stderr.contains(site) && stderr.contains(message),
        "{stderr}"
    );
}

#[test]
fn buffered_writer_forwards_errors_and_requires_an_independent_sink() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let source = root.join("main.vro");
    fs::write(&source, include_str!("fixtures/buffered_writer.vro")).unwrap();
    success(vero(root, &["test", "main.vro"]));
    fs::write(
        &source,
        r#"
import std.buffer.Writer
import std.io.Write
view struct Borrowed { data: Str }
impl Write for Borrowed {
    type Error = int
    fn write_all(mut self, input: Span[u8]) -> ! int {}
}
fn main() { let out = Writer.with_capacity(Borrowed { data: "test" }, 4) }
"#,
    )
    .unwrap();
    reject(
        root,
        &["check", "main.vro"],
        "Writer.with_capacity",
        "Storable",
    );
}

#[test]
fn file_cursor_loans_and_affine_file() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    for (body, site, diagnostic) in [
        (
            r#"
            var lines = file.lines()
            file.close()?
            for _ in mut lines {}?
        "#,
            "file.close()",
            "loan",
        ),
        (
            r#"
            var lines = file.lines()
            var buf: Array[u8, 2] = [0; 2]
            let _ = file.read_into(mut buf)?
            for _ in mut lines {}?
        "#,
            "file.read_into(mut buf)",
            "loan",
        ),
        (
            r#"
            var retained = ""
            for line in mut file.lines() { retained = line }?
            assert(retained.is_empty())
        "#,
            "retained = line",
            "cannot retain a view of 'line' in 'retained'",
        ),
        (
            r#"
            let moved = file
            file.close()?
            drop(take moved)
        "#,
            "file.close()",
            "moved",
        ),
        (
            r#"
            let _ = file.clone()
        "#,
            "file.clone()",
            "unknown method clone",
        ),
    ] {
        let source = format!(
            "{IMPORTS}\nfn main() -> ! IoError {{\n var file = File.open(\"stream.log\")?\n{body}\n}}"
        );
        fs::write(root.join("bad.vro"), source).unwrap();
        reject(root, &["check", "bad.vro"], site, diagnostic);
    }
}

const PROGRESS: &str = r#"
import std.io.{ProgressWrite, ProgressError, write_all_progress}

@derive(Debug)
enum SinkError { Interrupted(int) }
struct Sink { mode: int, calls: int }
impl ProgressWrite for Sink {
    type Error = SinkError
    fn write_some(mut self, input: Span[u8]) -> (int, Result[void, SinkError]) {
        self.calls += 1
        if self.calls == 1 {
            assert(input.len() == 4 and input[0] == b'D' and input[1] == b'O')
            return (2, Ok(()))
        }
        assert(self.calls == 2 and input.len() == 2 and input[0] == b'N' and input[1] == b'E')
        if self.mode == 1 { return (0, Ok(())) }
        if self.mode == 2 { return (1, Err(.Interrupted(7))) }
        if self.mode == 3 { return (2, Err(.Interrupted(7))) }
        (2, Ok(()))
    }
}

fn exercise() -> ! (ProgressError[SinkError], int) {
    let data = "DONE".bytes()
    var sink = Sink { mode: 0, calls: 0 }
    assert(write_all_progress(mut sink, "".bytes())? == 0 and sink.calls == 0)
    assert(write_all_progress(mut sink, data)? == 4 and sink.calls == 2)
    var stall = Sink { mode: 1, calls: 0 }
    let .Err((.NoProgress, 2)) = write_all_progress(mut stall, data) else { assert(false); return }
    assert(stall.calls == 2)
    var partial = Sink { mode: 2, calls: 0 }
    let .Err((.Write(.Interrupted(7)), 3)) = write_all_progress(mut partial, data) else { assert(false); return }
    assert(partial.calls == 2)
    var full = Sink { mode: 3, calls: 0 }
    let .Err((.Write(.Interrupted(7)), 4)) = write_all_progress(mut full, data) else { assert(false); return }
    assert(full.calls == 2)
}
fn main() -> ! (ProgressError[SinkError], int) { exercise()? }
test "progress" -> ! (ProgressError[SinkError], int) { exercise()? }
"#;

#[test]
fn exact_write_progress_and_invalid_counts() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(root.join("progress.vro"), PROGRESS).unwrap();
    success(vero(root, &["run", "progress.vro"]));
    success(vero(root, &["test", "progress.vro"]));
    fs::write(
        root.join("borrowed_error.vro"),
        r#"
        import std.io.ProgressWrite
        struct Sink {}
        impl ProgressWrite for Sink {
            type Error = Str
            fn write_some(mut self, input) { (0, Err("borrowed")) }
        }
    "#,
    )
    .unwrap();
    reject(
        root,
        &["check", "borrowed_error.vro"],
        "type Error = Str",
        "independent storage-eligible",
    );

    let bad = r#"
        import std.io.{IoError, ProgressWrite, write_all_progress}
        struct Sink {}
        impl ProgressWrite for Sink {
            type Error = IoError
            fn write_some(mut self, input) { (%COUNT%, %RESULT%) }
        }
        fn main() {
            var sink = Sink {}
            let _ = write_all_progress(mut sink, "X".bytes())
        }
    "#;
    for (count, outcome) in [("-1", "Ok(())"), ("2", "Err(.Write)")] {
        fs::write(
            root.join("count.vro"),
            bad.replace("%COUNT%", count).replace("%RESULT%", outcome),
        )
        .unwrap();
        success(vero(root, &["check", "count.vro"]));
        let out = vero(root, &["run", "count.vro"]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && stderr.contains("assertion failed"),
            "{stderr}"
        );
    }
}
