use std::fmt::Write;
use std::fs;
use std::process::{Command, Output};
use vero::util::TempDir;

fn project(source: &str) -> TempDir {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(dir.path().join("main.vro"), source).unwrap();
    dir
}

fn vero(dir: &TempDir, action: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(dir.path())
        .args([action, "main.vro"])
        .output()
        .unwrap()
}

fn run(dir: &TempDir) -> Vec<u8> {
    let out = vero(dir, "run");
    assert!(out.status.success(), "{out:?}");
    out.stdout
}

#[test]
fn custom_readers_short_reads_refusal_and_bounded_lines() {
    let dir = project(
        r#"
import std.io.{Read, read_exact}
import std.buffer.Reader
import .input.{Source, Fault}

fn main() {
    var src = Source { at: 0, stop: 4 }
    var empty: Array[u8, 0] = []
    assert(read_exact(mut src, mut empty).is_ok() and src.at == 0)
    var buf: Array[u8, 5] = [99; 5]
    let Err(.Read(.Stop)) = read_exact(mut src, mut buf) else { assert(false); return }
    assert(src.at == 4 and buf[..] == b"abc\nc")
    let Err(.UnexpectedEof) = read_exact(mut src, mut buf) else { assert(false); return }
    assert(buf[..3] == b"d\ne")
    for cap in [0, 1, 3, 8] {
        for raw in [false, true] {
            var interrupted = Reader.new(Source { at: 0, stop: 2 }, cap)?
            var dst: Array[u8, 4] = [33; 4]
            assert(interrupted.read_line(mut dst)? == 2 and dst[..] == b"ab!!")
            assert(interrupted.read(mut empty)? == 0 and interrupted.read_line(mut empty)? == 0)
            if raw {
                let Err(.Stop) = interrupted.read(mut dst) else { assert(false); return }
            } else {
                let Err(.Stop) = interrupted.read_line(mut dst) else { assert(false); return }
            }
            assert(dst[..] == b"ab!!")
            assert(interrupted.read_line(mut dst)? == 2 and dst[..] == b"c\n!!")
        }
        var line = Reader.new(Source { at: 0, stop: 2 }, cap)?
        var saved: Array[u8, 5] = [33; 5]
        let used = line.read_line(mut saved)?
        assert(used == 2 and saved[..] == b"ab!!!")
        assert(read_exact(mut line, mut empty).is_ok())
        let Err(.Read(.Stop)) = read_exact(mut line, mut saved) else { assert(false); return }
        assert(saved[..] == b"ab!!!")
        assert(line.read_line(mut saved[used..])? == 2 and saved[..] == b"abc\n!")

        var r = Reader.new(Source { at: 0, stop: -1 }, cap)?
        assert(r.read_line(mut empty)? == 0 and r.read(mut empty)? == 0)
        var pair: Array[u8, 2] = [0; 2]
        assert(r.read_line(mut pair)? == 2 and pair[..] == b"ab")
        assert(r.read_line(mut buf)? == 2 and buf[..2] == b"c\n")
        assert(read_exact(mut r, mut pair).is_ok() and pair[..] == b"d\n")
        assert(r.read_line(mut buf)? == 1 and buf[0] == b'e')
        assert(r.read_line(mut buf)? == 0 and r.read(mut buf)? == 0)
        let inner = (take r).into_inner()
        assert(inner.at == 7)
    }
    var window = Reader.new(Source { at: 0, stop: 2 }, 8)?
    assert(window.fill()? == b"ab")
    window.consume(0)
    assert(window.fill()? == b"ab")
    window.consume(1)
    assert(window.fill()? == b"b")
    assert(window.read_line(mut buf)? == 1 and buf[0] == b'b')
    let Err(.Stop) = window.fill() else { assert(false); return }
    assert(window.fill()? == b"c\n")
    window.consume(2)
    assert(window.fill()? == b"d\n")
    assert(window.read(mut buf)? == 2 and buf[..2] == b"d\n")
    assert(window.fill()? == b"e")
    window.consume(1)
    assert(window.fill()?.is_empty())
    let Err((_, back)) = Reader.new_recover(Source { at: 2, stop: -1 }, int.max) else { assert(false); return }
    assert(back.at == 2)
}
"#,
    );
    fs::create_dir_all(dir.path().join("app/input")).unwrap();
    fs::rename(dir.path().join("main.vro"), dir.path().join("app/main.vro")).unwrap();
    fs::write(
        dir.path().join("vero.toml"),
        "[package]\nname = 'source-test'\nroot = '.'\nentry = 'app'\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("app/input/lib.vro"),
        r#"
import std.io.Read
@derive(Debug)
pub enum Fault { Stop }
pub struct Source { pub at: int, pub stop: int }
impl Read for Source {
    type Error = Fault
    fn read(mut self, mut buf: [u8]) -> int ! Fault {
        if self.at == self.stop { self.stop = -1; fail .Stop }
        let data = b"abc\nd\ne"
        let n = min(2, min(data.len() - self.at, buf.len()))
        for i in 0..n { buf[i] = data[self.at + i] }
        self.at += n
        return n
    }
}
"#,
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(dir.path())
        .arg("run")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
}

#[test]
fn buffered_views_exclude_mutation_and_check_consumption() {
    for (cap, action, rejects) in [
        (0, "drop(input.fill()?)", false),
        (2, "input.consume(-1)", false),
        (2, "input.consume(1)", false),
        (
            2,
            "let bytes = input.fill()?; input.consume(0); assert(bytes.is_empty())",
            true,
        ),
    ] {
        let dir = project(&format!(
            r#"
import std.buffer.Reader
import std.io.stdin
fn main() {{
    var input = Reader.new(stdin(), {cap})?
    {action}
}}
"#
        ));
        let out = vero(&dir, if rejects { "check" } else { "run" });
        let err = String::from_utf8_lossy(&out.stderr);
        let reason = if rejects { "loan" } else { "assertion failed" };
        assert!(!out.status.success() && err.contains(reason), "{err}");
    }
}

#[test]
fn deferred_read_errors_have_one_owner() {
    let dir = project(
        r#"
import std.buffer.Reader
import std.io.Read
import std.sync.{Arc, Mutex}
struct Fault { id: int, log: Arc[Mutex[TextBuilder]] }
impl Drop for Fault {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(g) = m.try_lock() {
                var guard = take g
                with mut out = guard.access() { print(self.id, to: mut out) catch _ => assert(false) }
            }
        }
    }
}
struct Source { id: int, first: bool, log: Arc[Mutex[TextBuilder]] }
impl Read for Source {
    type Error = Fault
    fn read(mut self, mut buf: [u8]) -> int ! Fault {
        if not self.first { fail Fault { id: self.id, log: self.log.share() } }
        self.first = false
        buf[0] = b'x'
        return 1
    }
}
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => trap()
    for id in 1..4 {
        var input = Reader.new(Source { id, first: true, log: log.share() }, 1)?
        var buf: Array[u8, 2] = [0; 2]
        let Ok(1) = input.read_line(mut buf) else { assert(false); return }
        assert(buf[0] == b'x')
        if id == 1 {
            let Err(error) = input.read(mut buf) else { assert(false); return }
            assert(error.id == id)
            drop(take error)
        } else if id == 2 {
            let source = (take input).into_inner()
            assert(not source.first)
        }
        # The third reader goes out of scope with its fault still pending.
    }
    with m = log.inspect() {
        if let Some(g) = m.try_lock() {
            var guard = take g
            with out = guard.inspect() { print(out.str(), end: "") catch _ => assert(false) }
        }
    }
}
"#,
    );
    assert_eq!(run(&dir), b"1\n2\n3\n");
}

#[test]
fn stdin_and_tcp_are_generic_readers_and_report_eof() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    fs::create_dir_all(dir.path().join("src/wire")).unwrap();
    fs::write(
        dir.path().join("vero.toml"),
        "[package]\nname = 'framed'\nentry = 'src'\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/wire/lib.vro"),
        r#"
pub import std.io.{Read, ReadExactError, read_exact}

pub fn frame[R: Read](mut input: R) -> Array[u8, 2] ! ReadExactError[R.Error] {
    var bytes: Array[u8, 2] = [0; 2]
    read_exact(mut input, mut bytes)?
    return bytes
}
"#,
    )
    .unwrap();
    fs::write(
        dir.path().join("src/main.vro"),
        r#"
import .wire
import .wire.frame
import std.buffer.Reader
import std.io.*
import std.net.{SocketAddr, TcpListener, TcpStream}

struct Broken {}
impl Read for Broken {
    type Error = IoError
    fn read(mut self, mut buf: [u8]) -> int ! IoError { fail .UnexpectedEof }
}

fn main() {
    var input = stdin()
    assert(frame(mut input)?[..] == b"hi")
    var buffered = Reader.new(take input, 5)?
    assert(frame(mut buffered)?[..] == b"ok")
    let Err(.UnexpectedEof) = frame(mut buffered) else { assert(false); return }
    var tail: Array[u8, 1] = [0]
    assert(buffered.read(mut tail)? == 0)

    # A source error is not a short frame, even when it has the same name.
    var broken = Broken {}
    let Err(.Read(.UnexpectedEof)) = wire.read_exact(mut broken, mut tail) else { assert(false); return }

    let server = TcpListener.bind(SocketAddr.v4(127, 0, 0, 1, 0))?
    var client = TcpStream.connect(server.local_addr()?)?
    let (peer, _) = server.accept()?
    var stream = take peer
    client.write_all(b"xyz")?
    client.close()?
    assert(frame(mut stream)?[..] == b"xy")
    let Err(.UnexpectedEof) = frame(mut stream) else { assert(false); return }
}
"#,
    )
    .unwrap();
    let input = dir.path().join("in");
    fs::write(&input, b"hiok!").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(dir.path())
        .arg("run")
        .stdin(fs::File::open(input).unwrap())
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
}

#[test]
fn buffering_tcp_directions_keeps_the_loan_through_recovery() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("src/port")).unwrap();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname='adapters'\nentry='src'\n",
    )
    .unwrap();
    let port = r#"import std.io.Read
import std.buffer.{Reader, Writer}
import std.net.{TcpStream, TcpReader, TcpWriter}

pub struct Parser[R: Read] { input: Reader[R] }
pub fn store[R: Read](take r: R) -> Parser[R] {
    return Parser { input: Reader.new(take r, 4) catch _ => trap() }
}
pub fn split(mut s: TcpStream) -> (Reader[TcpReader], Writer[TcpWriter]) from s {
    let (input, output) = mut s.split()
    let r = Reader.new(take input, 4) catch _ => trap()
    let w = Writer.new(take output, 4) catch _ => trap()
    return (take r, take w)
}
pub fn unwrap[R: Read](take r: Reader[R]) -> R from value r {
    return (take r).into_inner()
}
pub fn switch[R: Read](mut input: Reader[R] <= value next, take next: Reader[R]) -> ! int {
    input = take next
    fail 1
}
"#;
    let main = r#"import .port.{store, split, unwrap, switch}
import std.io.{Read, Write, stdin, IoError}
import std.net.{TcpStream, TcpListener, SocketAddr}
import std.buffer.Reader

fn main() -> ! IoError {
    let _ = store(stdin())
    let listener = TcpListener.bind(SocketAddr.v4(127, 0, 0, 1, 0))?
    var client = TcpStream.connect(listener.local_addr()?)?
    var (server, _) = listener.accept()?
    var client2 = TcpStream.connect(listener.local_addr()?)?
    var (other, _) = listener.accept()?
    let (next, _) = split(mut other)
    var (r, w) = split(mut server)
    var output = take w
    output.write_all(b"b")?
    let _ = (take output).into_inner() catch _ => trap()
    var byte = [0u8; 1]
    assert(client.read(mut byte)? == 1 and byte[0] == b'b')
    let Err(1) = switch(mut r, take next) else { trap() }
    client2.write_all(b"a")?
    let input = unwrap(take r)
    let Err((_, back)) = Reader.new_recover(take input, int.max) else { trap() }
    var source = take back
    assert(source.read(mut byte)? == 1 and byte[0] == b'a')
    other.close()?
    server.close()?
}
"#;
    let module = root.join("src/port/lib.vro");
    fs::write(&module, port).unwrap();
    let path = root.join("src/main.vro");
    fs::write(&path, main).unwrap();
    for opt in ["0", "2"] {
        let out = Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(root)
            .args(["run", "--opt", opt])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
    }
    for (before, line, code) in [
        ("var output", "server.close()?", "V1004"),
        ("let input", "other.close()?", "V1004"),
        ("let Err((", "other.close()?", "V1004"),
        ("var source", "other.close()?", "V1004"),
        ("let input", "let _ = store(take r)", "V1010"),
    ] {
        fs::write(
            &path,
            main.replace(before, &format!("{line}\n    {before}")),
        )
        .unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(root)
            .arg("check")
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && err.contains(code) && err.contains(line),
            "{err}"
        );
    }
    fs::write(&path, main).unwrap();
    fs::write(&module, port.replace(" <= value next", "")).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(root)
        .arg("check")
        .output()
        .unwrap();
    assert!(
        !out.status.success() && String::from_utf8_lossy(&out.stderr).contains("V1005"),
        "{out:?}"
    );
}

#[test]
fn invalid_reader_progress_traps_before_advancing_the_buffer() {
    for count in [-1, 3] {
        let source = format!(
            r#"
import std.io.{{Read, read_exact}}
struct Bad {{}}
impl Read for Bad {{
    type Error = int
    fn read(mut self, mut buf: [u8]) -> int ! int {{ return {count} }}
}}
fn main() {{
    var bad = Bad {{}}
    var buf: Array[u8, 2] = [0; 2]
    let _ = read_exact(mut bad, mut buf)
}}
"#
        );
        let out = vero(&project(&source), "run");
        assert!(
            !out.status.success()
                && String::from_utf8_lossy(&out.stderr).contains("assertion failed"),
            "{out:?}"
        );
    }
}

#[test]
fn files_seek_and_report_specific_errors_without_clobbering() {
    let dir = project(
        r#"
import std.fs.{File, SeekFrom, file_size}
import std.io.{IoError, Read, Write, read_exact}
import std.buffer.Reader
fn main() -> ! IoError {
    let Err(.NotFound) = File.open("data") else { assert(false); return }
    let Err(.NotFound) = file_size("data") else { assert(false); return }
    var out = File.create_new("data")?
    out.write_all(b"abc\ndef")?
    assert(out.seek(.Start(1))? == 1)
    out.write_all(b"B")?
    out.close()?
    let Err(.InvalidInput) = out.seek(.Current(0)) else { assert(false); return }
    let Err(.AlreadyExists) = File.create_new("data") else { assert(false); return }
    var f = File.open("data")?
    let Err(.InvalidInput) = f.seek(.Start(-1)) else { assert(false); return }
    var pair: Array[u8, 2] = [0; 2]
    assert(read_exact(mut f, mut pair).is_ok() and pair[..] == b"aB")
    assert(f.seek(SeekFrom.Current(-1))? == 1)
    assert(read_exact(mut f, mut pair).is_ok() and pair[..] == b"Bc")
    assert(f.seek(.End(-1))? == 6)
    let Err(.UnexpectedEof) = read_exact(mut f, mut pair) else { assert(false); return }
    assert(pair[..] == b"fc" and f.seek(.Start(0))? == 0)
    var buffered = Reader.new(take f, 16) catch _ => fail .Allocation
    var line: Array[u8, 8] = [0; 8]
    assert(buffered.read_line(mut line)? == 4 and line[..4] == b"aBc\n")
    assert(buffered.read(mut pair)? == 2 and pair[..] == b"de")
    var inner = (take buffered).into_inner()
    assert(inner.seek(.Current(0))? == 7)
}
"#,
    );
    run(&dir);
    assert_eq!(fs::read(dir.path().join("data")).unwrap(), b"aBc\ndef");
}

#[test]
fn process_configuration_survives_full_duplex_capture_stream_and_status() {
    let dir = project(
        r#"
import std.io.IoError
import std.process.Command
fn main() -> ! IoError {
    var cmd = Command.new("/bin/sh", [])?
    cmd.set_working_dir("child")?
    cmd.set_env("BREADTH", "old")?
    cmd.set_env(key: "BREADTH", value: "a b")?
    cmd.add_arg("-c")?
    cmd.add_arg("test -f marker && printf '%s:' \"$BREADTH\"; cat; exit 17")?
    var input: Array[u8, 3] = [65, 0, 255]
    cmd.set_stdin(input)?
    input[0] = 0
    let out = cmd.capture()?
    assert(out.status == 17 and out.stdout[..] == b"a b:A\0\xff")
    let status: i32 = cmd.run()?
    assert(status == out.status)
    var visited = false
    let streamed = cmd.stream(|channel, chunk| {
        if not visited {
            let replay = cmd.capture()?
            assert(replay.stdout[..] == out.stdout[..])
            visited = true
        }
        return Ok(.More)
    })?
    assert(visited and streamed == Some(status))
    cmd.set_stdin(b"")?
    let empty = cmd.capture()?
    assert(empty.stdout[..] == b"a b:")
    var big = Command.new("/bin/sh", ["-c", "dd if=/dev/zero bs=4096 count=64 2>/dev/null; cat"])?
    let bytes = Bytes.filled(262144, 123) catch _ => fail .Allocation
    big.set_stdin(bytes[..])?
    let captured = big.capture()?
    assert(captured.stdout.len() == 524288 and captured.stdout[262144..] == bytes[..])
    var count = 0
    let code = big.stream(|channel, chunk| { count += chunk.len(); return Ok(.More) })?
    assert(code == Some(0) and count == 524288)
    var closed = Command.new("/bin/sh", ["-c", "exec 0<&-; exit 0"])?
    closed.set_stdin(bytes[..])?
    let Err(.BrokenPipe) = closed.capture() else { assert(false); return }
    var blocked = Command.new("/bin/sleep", ["5"])?
    blocked.set_stdin(bytes[..])?
    let Err(.Timeout) = blocked.run(timeout_ms: 100) else { assert(false); return }
    let Err(.InvalidInput) = cmd.set_env("A=B", "x") else { trap() }
    let Err(.Argument) = cmd.set_env("BREADTH", "bad\0value") else { trap() }
    let Err(.InvalidPath) = cmd.set_working_dir("a\0b") else { trap() }
    assert(cmd.capture()?.stdout[..] == b"a b:")
}
"#,
    );
    fs::create_dir(dir.path().join("child")).unwrap();
    fs::write(dir.path().join("child/marker"), b"").unwrap();
    assert_eq!(run(&dir), b"a b:A\0\xff");
}

#[test]
fn wall_clock_paths_and_unicode_text() {
    let dir = project(
        r#"
import std.time.{SystemTime, Duration}
import std.path
import std.text
fn main() {
    let clock = SystemTime.now()
    assert(clock.unix_secs() == clock.unix_nanos() / 1000000000)
    print(clock.unix_secs()) catch _ => assert(false)
    let d = Duration.ns(2999999999)
    assert(d.as_secs() == 2 and d.as_us() == 2999999 and d.as_ms() == 2999)
    assert(Duration.ns(u64.max).as_us() == 18446744073709551)
    assert(path.is_absolute("/a") and not path.is_absolute("") and not path.is_absolute("a"))
    for p in [("", "."), ("/..//a/./../", "/"), ("x/..", "."), ("../../a/b/../..", "../.."), ("é//.//../猫/foo/", "猫/foo"), ("a/../../b", "../b")] {
        let normalized = path.clean(p.0)?
        assert(normalized.str() == p.1 and path.clean(normalized)?.str() == p.1)
    }
    assert(path.with_extension("a/.profile", "txt")?.str() == "a/.profile.txt")
    assert(path.with_extension("é/foo.tar.gz/", "z")?.str() == "é/foo.tar.z/")
    assert(path.with_extension("a.b", "")?.str() == "a" and path.with_extension("..", "c")?.str() == "..")
    var rest = "Aé猫🌍\0"
    for code in [65u32, 233, 29483, 127757, 0] { assert(rest.next_char() == Some(code)) }
    assert(rest.is_empty() and rest.next_char() == None)
    let sep = text("·")?
    let joined = text.join(["a", "", "é"], sep.str())?
    assert(joined.str() == "a··é")
    let none: Array[Str, 0] = []
    assert(text.join(none, "x")?.is_empty())
    assert(text(i64.min)?.str() == "-9223372036854775808")
    assert(text(u64.max)?.str() == "18446744073709551615")
    assert(text(1.25f32)?.str() == "1.25" and text((-2.5f64))?.str() == "-2.5")
}
"#,
    );
    let before = std::time::SystemTime::now();
    let output = run(&dir);
    let secs: u64 = std::str::from_utf8(&output)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    let epoch = std::time::UNIX_EPOCH;
    assert!(
        (before.duration_since(epoch).unwrap().as_secs()..=epoch.elapsed().unwrap().as_secs())
            .contains(&secs),
        "{secs}, before={before:?}, now={:?}",
        std::time::SystemTime::now()
    );
}

#[test]
fn streaming_json_is_valid_on_both_sinks_and_rejects_bad_state() {
    let dir = project(
        r#"
import std.json
import std.buffer
import std.fs.File
fn emit[S: TextSink](mut sink: S) -> ! json.WriteError[S.Error] {
    var w = json.Writer.new(mut sink)
    w.begin_object()?
    let Err(.State) = w.null() else { assert(false); fail .State }
    w.key("a\"\n")?
    let Err(.State) = w.end_object() else { assert(false); fail .State }
    w.begin_array()?
    w.null()?
    w.boolean(false)?
    w.integer(-42)?
    let Err(.NonFinite) = w.float(f64.from_bits(0x7ff0000000000000)) else { assert(false); fail .State }
    w.float(1.25)?
    w.str("é\0\t\\")?
    w.begin_object()?
    w.end_object()?
    w.end_array()?
    w.key("b")?
    w.begin_array()?
    w.end_array()?
    w.end_object()?
    let Err(.State) = w.null() else { assert(false); fail .State }
    (take w).finish()?
}
struct Limited { n: int }
impl TextSink for Limited {
    type Error = int
    fn write_str(mut self, text: Str) -> ! int {
        if self.n > 0 { fail self.n }
        self.n += text.len()
    }
}
fn main() {
    var builder = TextBuilder.new()
    let Ok(()) = emit(mut builder) else { assert(false); return }
    let text = (take builder).finish()
    # Rendering borrows the temporary; parsing still needs the original owner.
    print(f"{text}") catch _ => assert(false)
    let Ok(doc) = json.parse(text) else { assert(false); return }
    let Some(m) = doc.root().members() else { assert(false); return }
    var members = take m
    let Some((key, array)) = members.next() else { assert(false); return }
    let Ok(Some(name)) = key.decode_string() else { assert(false); return }
    assert(name.str() == "a\"\n" and array.kind() == .Array)
    let Ok(file) = File.create("out.json") else { assert(false); return }
    var out = buffer.Writer.new(take file, 3)?
    let Ok(()) = emit(mut out) else { assert(false); return }
    assert((take out).into_inner().is_ok())
    var limited = Limited { n: 0 }
    var w = json.Writer.new(mut limited)
    let Err(.Sink(1)) = w.str("hello") else { assert(false); return }
    let Err(.State) = w.null() else { assert(false); return }
    drop(take w)
    assert(limited.n == 1)
    var deep_buf = TextBuilder.new()
    var deep = json.Writer.new(mut deep_buf)
    for _ in 0..64 { assert(deep.begin_array().is_ok()) }
    let Err(.Depth) = deep.begin_array() else { assert(false); return }
    let Err(.State) = (take deep).finish() else { assert(false); return }
}
"#,
    );
    let output = run(&dir);
    let bytes = fs::read(dir.path().join("out.json")).unwrap();
    assert_eq!(output.strip_suffix(b"\n").unwrap(), bytes);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
        serde_json::json!({"a\"\n": [null, false, -42, 1.25, "é\0\t\\", {}], "b": []})
    );
}

#[test]
fn integer_bit_methods_cover_native_and_fixed_widths() {
    let mut src = String::from(
        "portable fn rot(x: i8) -> i8 { return x.rotate_right(-1) }\nfn main() {\nassert(rot(-128) == 1)\n",
    );
    for ty in [
        "int", "uint", "i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64",
    ] {
        let bits = ty[1..].parse::<u32>().unwrap_or(usize::BITS);
        let swapped = 5u64 << (bits - 8);
        writeln!(
            src,
            r#"
    {{
    let x: {ty} = 5
    let zero: {ty} = 0
    assert(x.count_ones() == 2)
    assert(x.leading_zeros() == {bits} - 3 and x.trailing_zeros() == 0)
    assert(zero.leading_zeros() == {bits} and zero.trailing_zeros() == {bits})
    assert(x.rotate_left({bits}) == x and x.rotate_right(0) == x)
    assert(x.rotate_right(3).rotate_left(3) == x and x.rotate_left(1) == 10)
    assert(x.swap_bytes() == {swapped} and x.swap_bytes().swap_bytes() == x)
    assert(text(x)?.str() == "5")
    }}"#
        )
        .unwrap();
        if ty.starts_with('i') {
            writeln!(src, "assert({ty}.min.rotate_left(1) == 1 and {ty}.min.leading_zeros() == 0 and {ty}.min.trailing_zeros() == {bits} - 1)").unwrap();
        }
    }
    src.push_str("}\n");
    run(&project(&src));
}

#[test]
fn span_groups_borrow_affine_items_stop_early_and_keep_the_owner_live() {
    let dir = project(
        r#"
fn count[T](xs: [T]) -> int {
    var n = 0
    for part in xs.chunks(2) { n += part.len() }
    return n
}
fn main() {
    let data = [1, 2, 3, 4, 5]
    let xs = data[..]
    let pairs = xs.windows(2)
    var i = 0
    for pair in take pairs {
        assert(pair.len() == 2 and pair[0] == i + 1 and pair[1] == i + 2)
        i += 1
    }
    assert(i == 4)
    var total = 0
    for pair in xs.windows(2) { total += pair[0] }
    assert(total == 10)
    var sizes = 0
    for part in xs.chunks(2) { sizes = sizes * 10 + part.len() }
    assert(sizes == 221)
    var covered = 0
    for part in xs.chunks(int.max) { covered += part.len() }
    assert(covered == 5)
    for _ in xs.windows(int.max) { assert(false) }
    for _ in xs[..0].chunks(1) { assert(false) }
    var words = List.[Text].new()
    words.push(text("one")?)?
    words.push(text("two")?)?
    words.push(text("three")?)?
    assert(count(words[..]) == 3)
    for group in words[..].windows(2) { assert(group[0].str() == "one"); break }
}
"#,
    );
    run(&dir);
    for method in ["chunks", "windows"] {
        let src = format!(
            "fn main() {{\n var xs = List.from([1, 2])?\n let groups = xs[..].{method}(1)\n xs.clear()\n for x in take groups {{ print(x[0]) catch _ => assert(false) }}\n}}"
        );
        let rejection = vero(&project(&src), "check");
        assert!(!rejection.status.success());
        let reason = String::from_utf8_lossy(&rejection.stderr);
        assert!(
            reason.contains("live loan") && reason.contains("xs.clear()"),
            "{reason}"
        );
        let src = format!("fn main() {{ let x = [1]; let _ = x[..].{method}(0) }}");
        let trap = vero(&project(&src), "run");
        assert!(
            !trap.status.success()
                && String::from_utf8_lossy(&trap.stderr)
                    .contains("span group size must be positive"),
            "{trap:?}"
        );
    }
}
