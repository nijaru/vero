use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use vero::util::TempDir;

const LIB: &str = r#"
import std.collections.Each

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
pub fn stable() -> opaque Each[int] { return [3, 4] }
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
    pub fn stream(mut self) -> opaque Pull[view [u8], ScanError] from self {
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
impl Pull[view [u8], ScanError] for Reader {
    fn next(mut self) -> view [u8]? ! ScanError {
        self.scrub()
        if self.cursor == self.bytes.len() { fail .End }
        let i = self.cursor
        self.cursor += 1
        return Some(self.bytes[i..self.cursor])
    }
}
pub fn stream_of(mut buf: Buf) -> opaque Pull[view [u8], ScanError] from buf {
    return Reader { bytes: mut buf.bytes[..], cursor: 0 }
}
pub fn direct_reader(mut buf: Buf) -> void ! ScanError {
    var reader = Reader { bytes: mut buf.bytes[..], cursor: 0 }
    let Some(first) = reader.find(|item| item[0] == 1)? else { assert(false); return }
    assert(first[0] == 1)
    let .Some(n) = reader.find_map(|item| Some(item[0]))? else { assert(false); return }
    assert(n == 2)
}
"#;

const IMPORT: &str = "import .lib.{Extra, Metric, Buf, ScanError, direct_reader, checked_metric, metric, second, stable, tagged, make_adder, make_step, finish, stream_of}\n";

const MAIN: &str = r#"
fn add[T: Metric[int]](v: T) -> int { return v.measure(2) }
fn same[T](a: T, b: T) {}
fn double(x: int) -> Option[int] { return Some(x * 2) }
fn apply(f: (int) -> int, n: int) -> int { return f(n) }
fn exercise_stream(mut buf: Buf) -> void ! ScanError {
    var s = stream_of(mut buf)
    for let Some(item) = s.next()? {
        assert(item[0] == 1)
        break
    }
    let Some(matched) = s.find(|item| item[0] == 2)? else { assert(false); return }
    assert(matched[0] == 2)
    let .Some(n) = s.find_map(|item| Some(item[0]))? else { assert(false); return }
    assert(n == 3)
    let .Some(last) = s.find_map.[u8](|item| if item[0] == 4 { Some(item[0]) } else { None })? else { assert(false); return }
    assert(last == 4)
    let .Err(.End) = s.find(|_| true) else { assert(false); return }
    let .Err(.End) = s.find_map(|item| Some(item[0])) else { assert(false); return }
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
    let .Ok(Some(_)) = stream.find(|item| item[0] == 1) else { assert(false); return }
    drop(take stream)
    assert(method_buf.first() == 0)
    let xs = [6, 7, 8]
    var seen = 0
    assert(xs.find(|x| x == 7, |x| { seen = x }))
    assert(seen == 7)
    let .Some(x) = xs.find_map(|x| if x > 6 { Some(x + 1) } else { None }) else { assert(false); return }
    assert(x == 8)
    let slice = xs[..]
    assert(not slice.find(|x| x == 9, |_| { assert(false) }))
    let .Some(doubled) = slice.find_map(double) else { assert(false); return }
    assert(doubled == 12)
    let absent: Option[int] = slice.find_map(|_| None)
    let .None = absent else { assert(false); return }
    let source = stable()
    var sum = 0
    for item in source { sum += item }
    assert(sum == 7)
    assert(source.find(|x| x == 4, |_| {}))
}
fn main() { exercise() }
test "opaque results and traversal defaults" { exercise() }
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
fn opaque_returns_and_search_use_native_direct_calls_and_cleanup() {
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
            output.contains("opaque Pull[view [u8], ScanError] from buf"),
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
    let mlir = vero::backend::emit_mlir(&checked, &sources).unwrap();
    assert!(mlir.contains("llvm.call @vero_fn_"));
    for forbidden in ["llvm.call %", "malloc", "calloc", "realloc", "__vero_alloc"] {
        assert!(
            !mlir.contains(forbidden),
            "unexpected {forbidden} in native MLIR"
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
            "fn bad(mut buf: Buf) -> opaque Pull[view [u8], ScanError] { return Reader { bytes: mut buf.bytes[..], cursor: 0 } }",
            "",
            "opaque view result requires a `from`",
        ),
        (
            "fn bad(mut a: Buf, mut b: Buf) -> opaque Pull[view [u8], ScanError] from a { return stream_of(mut b) }",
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
            "fn main() { var b = Buf.new(); var s = stream_of(mut b); let _ = s.find_map(|item| Some(item)) }",
            "returned view would escape",
        ),
        (
            "",
            "fn main() { var b = Buf.new(); var s = stream_of(mut b); var saved: Option[view [u8]] = None; let _ = s.find(|item| { saved = Some(item); return true }) }",
            "cannot retain a view of 'item' in 'saved'",
        ),
        (
            "",
            "fn main() { var b = Buf.new(); var s = stream_of(mut b); let _ = b.first(); let _ = s.find(|_| true) }",
            "loan",
        ),
    ] {
        reject(lib, main, message);
    }
}
