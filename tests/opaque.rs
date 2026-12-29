use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use vero::util::TempDir;

const LIB: &str = r#"
import std.collections.Cursor

pub trait Metric[T] { fn measure(self, bias: T) -> T }
pub trait Flag { fn present(self) -> bool }
pub trait Extra { fn extra(self) -> int }
struct Hidden { n: int }
impl Drop for Hidden { fn drop(mut self) { assert(self.n >= 0); self.n = -1 } }
impl Metric[int] for Hidden { fn measure(self, bias) { return self.n + bias } }
impl Flag for Hidden { fn present(self) { return true } }
impl Extra for Hidden { fn extra(self) { return self.n } }
impl Hidden { fn secret(self) -> int { return self.n } }
pub fn metric(n: int) -> opaque Metric[int] + Flag { return Hidden { n: n } }
pub fn second(n: int) -> opaque Metric[int] + Flag { return Hidden { n: n } }
struct Numbers { n: int }
impl Cursor[int] for Numbers {
    fn next(mut self) -> int? {
        if self.n > 4 { return None }
        self.n += 1
        return Some(self.n - 1)
    }
}
pub fn stable() -> opaque Cursor[int] { return Numbers { n: 3 } }
struct Tag[T] { n: int }
impl[T] Metric[int] for Tag[T] { fn measure(self, bias) { return self.n + bias } }
pub fn tagged[T](n: int) -> opaque Metric[int] {
    if n > 0 { return Tag.[T] { n: n } }
    return Tag.[T] { n: 0 }
}

pub fn make_adder(base: int) -> (int) -> int { return own |n| base + n }
struct Counted { n: int }
impl Drop for Counted { fn drop(mut self) { assert(self.n > 0); self.n = 0 } }
fn current(c: Counted) -> int { return c.n }
fn bump(mut c: Counted, by: int) -> int { c.n += by; return c.n }
pub fn make_step(base: int) -> mut (int) -> int {
    var data = Counted { n: base }
    return own mut |n| bump(mut data, n)
}
pub fn finish(n: int) -> once () -> int {
    let data = Counted { n: n }
    return own once || current(data)
}

pub enum ScanError { End }
pub fn checked_adder(base: int) -> ((int) -> int) ! ScanError {
    if base < 0 { fail .End }
    return own |n| base + n
}
pub fn checked_metric(n: int) -> opaque Metric[int] ! ScanError {
    if n < 0 { fail .End }
    return Hidden { n: n }
}
pub struct Buf { bytes: Array[u8, 4] }
impl Buf {
    pub fn new() -> Buf { return Buf { bytes: [1, 2, 3, 4] } }
    pub fn first(self) -> u8 { return self.bytes[0] }
    pub fn stream(mut self) -> opaque Cursor[Result[view [u8], ScanError]] from self {
        return stream_of(mut self)
    }
}
view struct Reader { bytes: view mut [u8], cursor: int }
impl Reader {
    fn scrub(mut self) {
        if self.cursor > 0 { self.bytes[self.cursor - 1] = 0 }
    }
}
impl Drop for Reader { fn drop(mut self) { self.scrub() } }
impl Cursor[Result[view [u8], ScanError]] for Reader {
    fn next(mut self) -> Result[view [u8], ScanError]? from self {
        self.scrub()
        if self.cursor == self.bytes.len() { return Some(Err(.End)) }
        let i = self.cursor
        self.cursor += 1
        return Some(Ok(self.bytes[i..self.cursor]))
    }
}
pub fn stream_of(mut buf: Buf) -> opaque Cursor[Result[view [u8], ScanError]] from buf {
    return Reader { bytes: mut buf.bytes[..], cursor: 0 }
}
pub fn direct_reader(mut buf: Buf) -> void ! ScanError {
    var reader = Reader { bytes: mut buf.bytes[..], cursor: 0 }
    let Some(Ok(first)) = reader.next() else { trap() }
    assert(first[0] == 1)
    let Some(Ok(second)) = reader.next() else { trap() }
    assert(second[0] == 2)
}
"#;

const IMPORT: &str = "import .lib.{Extra, Metric, Buf, ScanError, direct_reader, checked_metric, metric, second, stable, tagged, make_adder, make_step, finish, stream_of}\n";

const MAIN: &str = r#"
fn add[T: Metric[int]](v: T) -> int { return v.measure(2) }
fn same[T](a: T, b: T) {}
fn apply(f: (int) -> int, n: int) -> int { return f(n) }
fn exercise_stream(mut buf: Buf) -> void ! ScanError {
    var s = stream_of(mut buf)
    var expected: u8 = 1
    for item in mut s {
        let bytes = (take item)?
        assert(bytes[0] == expected)
        expected += 1
        if expected == 5 { break }
    }
    let Some(Err(.End)) = s.next() else { trap() }
}
fn exercise() {
    let m = metric(7)
    assert(m.present())
    assert(add(m) == 9)
    same(m, metric(0))
    drop(take m)
    same(tagged.[int](3), tagged.[int](-1))
    assert(add(tagged.[bool](8)) == 10)
    let .Ok(metric) = checked_metric(3) else { assert(false); return }
    assert(metric.measure(6) == 9)
    let .Err(.End) = checked_metric(-1) else { assert(false); return }
    let adder = make_adder(5)
    assert(adder(7) == 12)
    assert(apply(adder, 8) == 13)
    var step = make_step(4)
    assert(step(2) == 6)
    assert(step(3) == 9)
    let call = finish(10)
    assert(call() == 10)
    let _ = finish(11)
    var concrete_buf = Buf.new()
    let .Ok(()) = direct_reader(mut concrete_buf) else { assert(false); return }
    var buf = Buf.new()
    let .Ok(()) = exercise_stream(mut buf) else { assert(false); return }
    assert(buf.first() == 0)
    var method_buf = Buf.new()
    var stream = method_buf.stream()
    let Some(Ok(_)) = stream.next() else { trap() }
    drop(take stream)
    assert(method_buf.first() == 0)
    var source = stable()
    var sum = 0
    for item in mut source { sum += item }
    assert(sum == 7)
    let None = source.next() else { trap() }
}
fn main() { exercise() }
test "opaque results and cursor traversal" { exercise() }
"#;

fn project(lib: &str, main: &str) -> TempDir {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'opaque_gate'\nroot = '.'\nentry = 'app'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("app/lib")).unwrap();
    fs::write(root.join("app/lib/lib.vro"), lib).unwrap();
    fs::write(root.join("app/main.vro"), format!("{IMPORT}{main}")).unwrap();
    dir
}

fn vero(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(root)
        .args(args)
        .output()
        .unwrap()
}

fn success(out: Output) -> String {
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn opaque_returns_and_cursors_use_native_direct_calls_and_cleanup() {
    let dir = project(LIB, MAIN);
    let root = dir.path();
    for command in ["check", "run", "build", "test"] {
        success(vero(root, &[command, "--manifest", "vero.toml"]));
    }
    for mode in [None, Some("--json"), Some("--api")] {
        let mut args = vec!["inspect", "app/lib"];
        args.extend(mode);
        let output = success(vero(root, &args));
        assert!(
            output.contains("make_adder(base: int) -> (int) -> int"),
            "{output}"
        );
        assert!(
            output.contains("checked_adder(base: int) -> (int) -> int ! ScanError"),
            "{output}"
        );
        assert!(
            output.contains("opaque Cursor[Result[view [u8], ScanError]] from buf"),
            "{output}"
        );
        if mode == Some("--api") {
            for name in ["Hidden", "Counted", "Reader", "closure@"] {
                assert!(!output.contains(name), "{output}");
            }
        }
    }
    let graph = vero::pkg::load(
        root,
        None,
        Some(&root.join("vero.toml")),
        vero::pkg::Target::host(),
        vero::pkg::Mode::Compile,
    )
    .unwrap();
    let mut sources = vero::diag::SourceMap::default();
    let hir = vero::hir::build(&graph, &mut sources).unwrap();
    let checked = vero::checked::check_package(&hir, &graph).unwrap();
    let ir = vero::backend::emit_llvm_ir(&checked, &sources).unwrap();
    assert!(!ir.lines().any(|l| l.contains("call ") && !l.contains('@')));
    assert!(
        ir.lines()
            .any(|l| l.contains("call ") && l.contains("@vero_fn_"))
    );
    for forbidden in ["malloc", "calloc", "realloc", "__vero_alloc"] {
        assert!(
            !ir.contains(forbidden),
            "unexpected {forbidden} in native LLVM IR"
        );
    }
}

#[test]
fn opaque_environments_destroy_captures_on_call_and_abandonment() {
    for body in [
        "let f = finish(0); let _ = f()",
        "let _ = finish(0)",
        "let _ = make_step(0)",
        "let _ = metric(-1)",
    ] {
        let dir = project(LIB, &format!("fn main() {{ {body} }}"));
        success(vero(dir.path(), &["check", "--manifest", "vero.toml"]));
        let out = vero(dir.path(), &["run", "--manifest", "vero.toml"]);
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(
            !out.status.success() && stderr.contains("assertion failed"),
            "expected Drop trap: {stderr}"
        );
    }
}

fn reject(lib: &str, main: &str, message: &str) {
    let dir = project(&format!("{LIB}\n{lib}"), main);
    let out = vero(dir.path(), &["check", "--manifest", "vero.toml"]);
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(
        !out.status.success() && stderr.contains(message),
        "wanted {message}: {stderr}"
    );
}

#[test]
fn rejects_opaque_identity_leaks_and_visit_escapes() {
    for (lib, main, message) in [
        (
            "struct Other {}\nimpl Flag for Other { fn present(self) { return false } }\nfn bad(b: bool) -> opaque Flag { if b { return Hidden { n: 1 } }; return Other {} }",
            "",
            "different concrete types",
        ),
        (
            "fn bad() -> opaque Flag { return 1 }",
            "",
            "hidden type does not implement Flag",
        ),
        (
            "fn bad() -> opaque Flag { return bad() }",
            "",
            "recursive opaque result",
        ),
        (
            "fn a() -> opaque Flag { return b() }\nfn b() -> opaque Flag { return a() }",
            "",
            "recursive opaque result",
        ),
        (
            "fn boom() -> opaque Flag { return for {} }",
            "",
            "no concrete return type",
        ),
        (
            "fn bad(bytes: [u8]) -> (int) -> u8 { return own |i| bytes[i] }",
            "",
            "opaque view result requires a `from`",
        ),
        (
            "view struct Wrap[T] { val: T }\nimpl[T] Flag for Wrap[T] { fn present(self) { return true } }\nfn bad[T](take x: T, y: T) -> opaque Flag from value y { return Wrap { val: take x } }",
            "",
            "returned view would escape",
        ),
        (
            "pub fn reader_fn(bytes: [u8]) -> (int) -> u8 from bytes { return own |i| bytes[i] }",
            "import .lib.reader_fn\nfn main() { var a: Array[u8, 2] = [1, 2]; let f = reader_fn(a[..]); a[0] = 9; assert(f(0) == 1) }",
            "loan",
        ),
        ("", "fn main() { let m = metric(1); let _ = m.n }", "field"),
        (
            "",
            "fn main() { let m = metric(1); let _ = m.secret() }",
            "unknown method secret",
        ),
        (
            "",
            "fn main() { let m = metric(1); let _ = Extra.extra(m) }",
            "does not implement Extra",
        ),
        (
            "",
            "fn same[T](a: T, b: T) {}\nfn main() { same(metric(1), second(1)) }",
            "expected opaque",
        ),
        (
            "fn bad(mut buf: Buf) -> opaque Cursor[Result[view [u8], ScanError]] { return Reader { bytes: mut buf.bytes[..], cursor: 0 } }",
            "",
            "opaque view result requires a `from`",
        ),
        (
            "fn bad(mut a: Buf, mut b: Buf) -> opaque Cursor[Result[view [u8], ScanError]] from a { return stream_of(mut b) }",
            "",
            "returned view would escape",
        ),
        (
            "fn bad(v: opaque Flag) {}",
            "",
            "only permitted in a function result",
        ),
        (
            "struct Bad { field: opaque Flag }",
            "",
            "only permitted in a function result",
        ),
        (
            "fn bad() -> opaque (int) -> int { return |x| x }",
            "",
            "write a callable result directly",
        ),
        (
            "fn bad() -> (int) -> int { return |x| x }",
            "",
            "expected own",
        ),
        (
            "",
            "fn main() { let f = finish(1); let _ = f(); let _ = f() }",
            "moved",
        ),
        (
            "",
            "fn main() { let f = make_step(1); let _ = f(1) }",
            "cannot mutate an immutable place",
        ),
        (
            "",
            "fn main() { var b = Buf.new(); var s = stream_of(mut b); let first = s.next(); let _ = s.next(); drop(take first) }",
            "loan",
        ),
        (
            "",
            "fn main() { var b = Buf.new(); var s = stream_of(mut b); for item in mut s { let _ = s.next(); drop(take item) } }",
            "loan",
        ),
        (
            "",
            "fn main() { var b = Buf.new(); var s = stream_of(mut b); let _ = b.first(); let _ = s.next() }",
            "loan",
        ),
    ] {
        reject(lib, main, message);
    }
}
