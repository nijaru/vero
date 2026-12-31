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

fn success(out: Output) -> Vec<u8> {
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    out.stdout
}

#[test]
fn next_line_retains_backing_not_the_cursor_across_modules() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("src/scan")).unwrap();
    fs::write(
        root.join("vero.toml"),
        r#"[package]
name = "scan"
root = "src"
entry = "src"
"#,
    )
    .unwrap();
    fs::write(
        root.join("src/scan/lib.vro"),
        r#"pub fn line(mut rest: Str) -> Str? from value rest {
    return rest.next_line()
}
pub fn raw(mut rest: view [u8]) -> view [u8]? from value rest {
    return rest.next_line(crlf: true)
}
"#,
    )
    .unwrap();
    let main = root.join("src/main.vro");
    let source = r#"import .scan.{line, raw}
import std.text.Text
fn compare(input: Str, crlf: bool = false) {
    var rest = input
    var data = input.bytes()
    for expected in input.lines(crlf: crlf) {
        let Some(actual) = rest.next_line(crlf: crlf) else { assert(false); return }
        assert(actual == expected)
    }
    for expected in input.bytes().lines(crlf: crlf) {
        let Some(actual) = data.next_line(crlf: crlf) else { assert(false); return }
        assert(actual.len() == expected.len())
        for i in 0..expected.len() { assert(actual[i] == expected[i]) }
    }
    let None = rest.next_line() else { assert(false); return }
    let None = data.next_line() else { assert(false); return }
}

fn main() {
    compare("")
    compare("\n")
    compare("\r\n\n")
    compare("a\rb\rc")
    compare("a\r\r\nb\n")
    compare("a\r\r\nb\n\r\nlast\r", crlf: true)
    compare("é\nlast\r")
    var original = "x\r\n"
    assert(line(mut original) == Some("x\r"))
    var seen = 0
    for part in "x\r\n".lines() { assert(part == "x\r"); seen += 1 }
    for part in "x\r\n".bytes().lines() { assert(part.len() == 2); seen += 1 }
    for part in "x\r\r\n".lines(crlf: true) { assert(part == "x\r"); seen += 1 }
    assert(seen == 3)
    var owner = text("one\ntwo\r\nthree\r")?
    var rest = owner.str()
    let first = line(mut rest) ?? ""
    let second = rest.next_line(crlf: true) ?? ""
    assert(second == "two" and rest == "three\r")
    assert(first == "one")
    var bytes: Array[u8, 4] = [255, 13, 10, 1]
    var data = bytes[..]
    let a = raw(mut data) ?? "".bytes()
    let b = data.next_line() ?? "".bytes()
    assert(b[0] == 1 and data.is_empty())
    assert(a.len() == 1 and a[0] == 255)
}
"#;
    fs::write(&main, source).unwrap();
    success(vero(root, &["run"]));

    // Only the first line returned through the module boundary is still live.
    for (use_site, mutation) in [
        ("assert(first", r#"owner = text("")?"#),
        ("assert(a.len", "bytes[0] = 0"),
    ] {
        fs::write(
            &main,
            source.replace(use_site, &format!("{mutation}\n    {use_site}")),
        )
        .unwrap();
        let out = vero(root, &["check"]);
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && error.contains("V1004") && error.contains(mutation),
            "{error}"
        );
    }
}

#[test]
fn log_aggregator_and_storage_specimens() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let specimens = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/specimens");
    fs::write(root.join("north.log"), "I boot\nE timeout\nI retry\n").unwrap();
    fs::write(root.join("south.log"), "E refused\nI ready\n").unwrap();
    let manifest = specimens.join("log-aggregator/vero.toml");
    let manifest = manifest.to_str().unwrap();
    success(vero(root, &["check", "--manifest", manifest]));
    assert_eq!(
        success(vero(root, &["run", "--manifest", manifest])),
        b"I 3\nE 2\n"
    );
    success(vero(root, &["build", "--manifest", manifest, "-o", "log"]));
    let launch = || {
        Command::new(root.join("log"))
            .current_dir(root)
            .output()
            .unwrap()
    };
    assert_eq!(success(launch()), b"I 3\nE 2\n");
    fs::write(root.join("south.log"), b"I ready\n\xff\n").unwrap();
    let bad = launch();
    assert!(!bad.status.success());
    assert!(bad.stdout.is_empty());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("File(InvalidUtf8)"));
    let storage = specimens.join("kv-server/storage/vero.toml");
    let output = success(vero(
        root,
        &["test", "--manifest", storage.to_str().unwrap()],
    ));
    let output = String::from_utf8_lossy(&output);
    assert!(output.contains("codec_frame_roundtrip") && output.contains("memory_store_roundtrip"));
}

#[test]
fn print_reports_closed_stdout_instead_of_receiving_sigpipe() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("main.vro"),
        r#"
fn main() {
    let Err(.Write) = print("closed pipe") else { assert(false); return }
}
"#,
    )
    .unwrap();
    success(vero(root, &["build", "main.vro", "-o", "printer"]));
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let out = Command::new(root.join("printer"))
        .stdout(writer)
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
}

#[test]
fn text_bytes_and_real_args() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(root.join("text.txt"), "Zürich").unwrap();
    fs::write(
        root.join("main.vro"),
        r#"
import std.env.args
import std.fs.read_bytes
import std.text.{Bytes, Text, Str, ParseIntError}

fn retain[T: Clone](value: T) -> T { return value.clone() }

fn verify_parse() {
    let Ok(n) = i64.parse("-9223372036854775808") else { assert(false); return }
    assert(n == i64.min)
    let Ok(parsed_u64) = u64.parse("+18446744073709551615") else { assert(false); return }
    assert(parsed_u64 == u64.max)
    let Ok(parsed_i8) = i8.parse("-80", radix: 16) else { assert(false); return }
    assert(parsed_i8 == i8.min)
    let Err(.Overflow) = i8.parse("128") else { assert(false); return }
    let Err(.Empty) = int.parse("") else { assert(false); return }
    let Err(.InvalidDigit) = int.parse("+") else { assert(false); return }
    let Err(.InvalidDigit) = int.parse(" 1") else { assert(false); return }
    let Err(.InvalidDigit) = int.parse("8888888888888888888888z") else { assert(false); return }
    let Err(.InvalidDigit) = u16.parse("-0") else { assert(false); return }
}

fn verify_file() -> ! AllocationError {
    let Err(.InvalidPath) = read_bytes("", 0) else { assert(false); return }
    let Err(.InvalidPath) = read_bytes("text.txt\0", 0) else { assert(false); return }
    let Err(.Argument) = read_bytes("missing", -1) else { assert(false); return }
    let Err(.NotFound) = read_bytes("missing", 0) else { assert(false); return }
    for _ in 0..90 {
        let Err(.TooLarge) = read_bytes("text.txt", 6) else { assert(false); return }
        let Ok(bytes) = read_bytes("text.txt", 7) else { assert(false); return }
        let Ok(s) = Str.try_from_bytes(bytes) else { assert(false); return }
        assert(s == "Zürich")
    }
    var bytes: Bytes = Bytes.new()
    bytes.push(255)?
    assert(bytes.len() == 1 and bytes[0] == 255 and bytes.contains(255))
    let Err(_) = Str.try_from_bytes(bytes[..]) else { assert(false); return }
}

fn main() {
    verify_parse()
    verify_file()?
    assert("\u{2003} xx \u{00A0}".trim() == "xx")
    assert("\r\tx \n".trim(ascii: true) == "x")
    assert("abc".starts_with("a") and "abc".ends_with("bc") and "abc".contains("b"))
    let Some(s) = "abc".strip_prefix("a") else { assert(false); return }
    assert(s == "bc")
    let Some(head) = "abc".strip_suffix("bc") else { assert(false); return }
    assert(head == "a")
    let Some((prefix, suffix)) = "abc".split_once("") else { assert(false); return }
    assert(prefix == "" and suffix == "abc")
    let Some((before, after)) = "abc".bytes().split_once(b'b') else { assert(false); return }
    assert(before.len() == 1 and before[0] == b'a' and after.len() == 1 and after[0] == b'c')
    var count = 0
    for part in "a,,c,".split(",") { count += 1; print(part, end: "|") catch _ => assert(false) }
    assert(count == 4)
    for line in "é\r\nok\n".bytes().lines(crlf: true) { assert(line.len() == 2); count += 1 }
    for line in "\nend\r".lines() { count += 1; assert(line == "" or line == "end\r") }
    for part in "0x1x".bytes().split(b'x') { assert(part.len() <= 1); count += 1 }
    assert(count == 11)
    var b = TextBuilder.with_capacity(64)?
    b.append("café")?
    let Ok(()) = b.append("!") else { assert(false); return }
    assert(b.str() == "café!")
    let Ok(saved) = text(b.str()) else { assert(false); return }
    let Ok(empty) = text("") else { assert(false); return }
    assert(saved.str() == "café!" and empty.is_empty())
    let frozen = (take b).finish()
    var compact = frozen.clone()
    let third = retain(frozen)
    assert(compact == third and compact.len() == 6 and not compact.is_empty())
    let bytes = (take frozen).into_bytes()?
    assert(bytes.len() == 6 and bytes[0] == b'c')
    compact.compact()?
    assert(compact.str() == "café!" and third.str() == "café!")
    let str = text(f"{compact} {true}:{42}")?
    assert(str.str() == "café! true:42")
    let argv = args()
    assert(argv.len() == 2 and not argv.is_empty())
    let Ok(Some(program)) = argv.program() else { assert(false); return }
    assert(not program.is_empty())
    let Some(program_bytes) = argv.program_bytes() else { assert(false); return }
    assert(program.len() == program_bytes.len())
    let Ok(None) = argv.get(-1) else { assert(false); return }
    let None = argv.get_bytes(2) else { assert(false); return }
    let Ok(Some(first)) = argv.get(0) else { assert(false); return }
    assert(first == "hello")
    for i in 0..argv.len() {
        let Ok(Some(arg)) = argv.get(i) else { assert(false); return }
        print(arg, end: "|") catch _ => assert(false)
    }
    for a in argv.bytes() { print(a.len(), end: "|") catch _ => assert(false) }
    let Ok(()) = print() else { assert(false); return }
    print("a", 1, true, end: "!", sep: ":") catch _ => assert(false)
}
"#,
    )
    .unwrap();
    assert_eq!(
        success(vero(root, &["run", "main.vro", "--", "hello", "Zürich"])),
        "a||c||hello|Zürich|5|7|\na:1:true!".as_bytes()
    );
}

#[test]
fn repeated_prefix_search_and_split_preserve_exact_views() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("main.vro"),
        r#"
import std.fs.read_bytes
fn main() {
    let Ok(h) = read_bytes("haystack", 5000000) else { assert(false); return }
    let Ok(n) = read_bytes("needle", 2000000) else { assert(false); return }
    let Ok(text) = Str.try_from_bytes(h) else { assert(false); return }
    let Ok(needle) = Str.try_from_bytes(n) else { assert(false); return }
    assert(text.contains(needle))
    let Some((head, tail)) = text.split_once(needle) else { assert(false); return }
    assert(head.len() == text.len() - needle.len() and tail == "")
    assert(not head.contains(needle))
    var count = 0
    for field in text.split(needle) {
        if count == 0 { assert(field == head) } else { assert(field == "") }
        count += 1
    }
    assert(count == 2)
}
"#,
    )
    .unwrap();
    success(vero(root, &["build", "main.vro", "-o", "search"]));
    for size in [1 << 16, 1 << 19, 1 << 22] {
        fs::write(root.join("haystack"), format!("{}b", "a".repeat(size))).unwrap();
        fs::write(root.join("needle"), format!("{}b", "a".repeat(size / 4))).unwrap();
        success(
            Command::new(root.join("search"))
                .current_dir(root)
                .output()
                .unwrap(),
        );
    }
}

#[test]
fn affine_hash_traversal() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("main.vro"),
        r#"
fn main() {
    var set = Set.[Text].with_capacity(1)?
    assert(set.insert(text("hi")?)?)
    set.reserve(100)?
    assert(set.capacity() >= 101)
    assert(not set.insert(text("hi")?)?)
    assert(set.insert(text("bye")?)?)
    assert(set.len() == 2 and set.contains(text("hi")?))
    var another = Set.[Text].new()
    let Ok(true) = another.insert_recover(text("hi")?) else { assert(false); return }
    assert(another != set)
    another.insert(text("bye")?)?
    assert(another == set)
    let Some(removed) = another.remove(text("hi")?) else { assert(false); return }
    assert(removed.str() == "hi")
    for s in set { assert(not s.is_empty()) }
    for s in take set { drop(take s); break }
    var m = Map.[Text, Text].with_capacity(1)?
    m.insert(text("city")?, text(f"Lima{4}")?)?
    m.reserve(100)?
    assert(m.capacity() >= 101)
    for (k, v) in m { assert(k.str() == "city" and v.str() == "Lima4") }
    for k in m.keys() { assert(k.str() == "city") }
    for v in m.values() { assert(v.str() == "Lima4") }
    {
        var values = mut m.values()
        for mut v in values { v = text("ready")? }
    }
    for mut v in m.values() { assert(v.str() == "ready"); v = text("ok")? }
    m.each_entry(|k, mut v| {
        assert(k.str() == "city" and v.str() == "ok")
        v = text("done") catch _ => trap()
        return .Stop
    })
    for (k, v) in take m { assert(k.str() == "city" and v.str() == "done"); break }
}
"#,
    )
    .unwrap();
    success(vero(root, &["run", "main.vro"]));
}

#[test]
fn consuming_traversal_destroys_each_owner_once() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("main.vro"),
        r#"
import std.collections.Hasher
import std.sync.{Arc, Mutex}
fn note(log: Arc[Mutex[TextBuilder]], msg: Str) {
    with m = log.inspect() {
        if let Some(g) = m.try_lock() {
            var guard = take g
            with mut out = guard.access() { print(msg, to: mut out) catch _ => assert(false) }
        }
    }
}
fn note_pair(log: Arc[Mutex[TextBuilder]], label: Str, id: int) {
    with m = log.inspect() {
        if let Some(g) = m.try_lock() {
            var guard = take g
            with mut out = guard.access() { print(label, id, to: mut out) catch _ => assert(false) }
        }
    }
}
struct Key { id: int, log: Arc[Mutex[TextBuilder]] }
impl Equal for Key { fn eq(self, other: Self) -> bool { return self.id == other.id } }
impl Hash for Key { fn hash[H: Hasher](self, mut h: H) { self.id.hash(mut h) } }
impl Drop for Key {
    fn drop(mut self) { note_pair(self.log, "key", self.id) }
}
struct Value { id: int, log: Arc[Mutex[TextBuilder]] }
impl Drop for Value {
    fn drop(mut self) { note_pair(self.log, "value", self.id) }
}
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => trap()
    {
        var set = Set.[Key].new()
        set.insert(Key { id: 1, log: log.share() })?
        set.insert(Key { id: 2, log: log.share() })?
        for key in set { assert(key.id >= 1) }
        note(log, "consume set")
        for key in take set { assert(key.id >= 1); break }
        note(log, "set drained")
        var map = Map.[Key, Value].new()
        map.insert(Key { id: 3, log: log.share() }, Value { id: 3, log: log.share() })?
        map.insert(Key { id: 4, log: log.share() }, Value { id: 4, log: log.share() })?
        for (key, value) in map { assert(key.id == value.id) }
        note(log, "consume map")
        for (key, value) in take map { assert(key.id == value.id); break }
        note(log, "map drained")
    }
    with m = log.inspect() {
        if let Some(g) = m.try_lock() {
            var guard = take g
            with out = guard.inspect() { print(out.str(), end: "") catch _ => assert(false) }
        }
    }
}
"#,
    )
    .unwrap();
    let output = success(vero(root, &["run", "main.vro"]));
    let mut remaining = std::str::from_utf8(&output).unwrap();
    for (kind, expected) in [
        ("set", &["key 1", "key 2"][..]),
        ("map", &["key 3", "key 4", "value 3", "value 4"][..]),
    ] {
        remaining = remaining
            .strip_prefix(&format!("consume {kind}\n"))
            .unwrap();
        let (drops, rest) = remaining.split_once(&format!("{kind} drained\n")).unwrap();
        let mut drops = drops.lines().collect::<Vec<_>>();
        drops.sort_unstable();
        assert_eq!(drops, expected);
        remaining = rest;
    }
    assert!(remaining.is_empty());
}

#[test]
fn display_and_write_dispatch_stop_at_error() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(root.join("main.vro"), r##"
import std.io.Write
import std.text.TextSink

enum Refusal { Full }
struct Label { number: int }
impl Display for Label {
    fn display[S: TextSink](self, mut sink: S) -> void ! S.Error {
        sink.write_str("#")?
        self.number.display(mut sink)?
    }
}
struct Writer { seen: TextBuilder, calls: int }
impl Write for Writer {
    type Error = Refusal
    fn write_all(mut self, bytes: [u8]) -> void ! Refusal {
        self.calls += 1
        if self.calls > 2 { fail .Full }
        let Ok(text) = Str.try_from_bytes(bytes) else { assert(false); return }
        self.seen.append(text) catch _ => fail .Full
    }
}
fn main() {
    var w = Writer { seen: TextBuilder.new(), calls: 0 }
    let label = Label { number: 83 }
    let Err(.Full) = print(label, false, sep: ";", end: ".", to: mut w) else { assert(false); return }
    assert(w.calls == 3 and w.seen.str() == "#83")
    w = Writer { seen: TextBuilder.new(), calls: 0 }
    let a = "a"
    let b = "b"
    let Err(.Full) = print(f"{a}{b}", to: mut w) else { assert(false); return }
    assert(w.calls == 3 and w.seen.str() == "ab")
    w = Writer { seen: TextBuilder.new(), calls: 0 }
    let Err(.Full) = print(f"id={label}!", to: mut w) else { assert(false); return }
    assert(w.calls == 3 and w.seen.str() == "id=#")
    let rendered = text(label)?
    assert(rendered.str() == "#83")
    print(label)?
}
"##).unwrap();
    assert_eq!(success(vero(root, &["run", "main.vro"])), b"#83\n");
}

#[test]
fn dependent_views_cannot_escape() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    for (name, source) in [
        (
            "text",
            "fn escape() -> Str { let owner = text(\"ephemeral\") catch _ => trap(); return owner.str() }",
        ),
        (
            "bytes",
            "fn escape() -> Str ! Utf8Error { var bytes = Bytes.new(); bytes.push(65) catch _ => assert(false); return Str.try_from_bytes(bytes)? }",
        ),
        (
            "builder",
            "fn escape() -> Str { var b = TextBuilder.new(); b.append(\"ephemeral\") catch _ => assert(false); return b.str() }",
        ),
        (
            "split",
            "fn escape() -> opaque Cursor[Str] { let t = text(\",\") catch _ => trap(); return \"hi,bye\".split(t.str()) }",
        ),
        (
            "map",
            "fn escape() -> Str { let m = Map.[Text, int].new(); for key in m.keys() { return key.str() }; return \"\" }",
        ),
    ] {
        fs::write(root.join("lib.vro"), source).unwrap();
        let out = vero(root, &["check", "lib.vro"]);
        let diagnostic = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success()
                && (diagnostic.contains("backing")
                    || diagnostic.contains("outlive")
                    || diagnostic.contains("opaque view result requires")),
            "{name}: {diagnostic}"
        );
    }
}
