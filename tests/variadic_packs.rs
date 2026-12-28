use std::fs;
use std::process::Command;
use vero::util::TempDir;

fn project(library: &str, main: &str) -> TempDir {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'packs'\nentry = 'src'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("src/log")).unwrap();
    fs::write(root.join("src/log/lib.vro"), library).unwrap();
    fs::write(root.join("src/main.vro"), main).unwrap();
    dir
}

fn run(dir: &TempDir) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(dir.path())
        .arg("run")
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn reject(source: &str, message: &str) {
    let dir = project("", source);
    let out = Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(dir.path())
        .args(["check", "--message-format", "json"])
        .output()
        .unwrap();
    assert!(!out.status.success(), "{source}");
    let diag: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert!(
        diag["message"].as_str().unwrap().contains(message),
        "{source}: {diag}"
    );
    assert_eq!(diag["class"], "invalid_source", "{diag}");
}

#[test]
fn a_borrowed_receipt_can_be_saved_without_retaining_its_inputs() {
    let library = r#"import std.io.Write
pub fn send[W: Write, T: Display](mut out: W, line: T) -> ! W.Error {
    print(line, to: mut out)?
}
pub fn save[T: Display](line: T) -> Text ! AllocationError { return text(line)? }
"#;
    let main = r#"import .log.{send, save}
import std.io.stdout
import std.text
fn next(mut n: int) -> int { n += 1; return n }
fn main() {
    var city = TextBuilder.new()
    city.append("Lima")?
    var n = 0
    let line = f"{city}: {next(mut n)}"
    var out = stdout()
    send(mut out, line)?
    let saved = save(line)?
    city.clear()
    assert(n == 1 and saved.str() == "Lima: 1")
    let copy = text(f"{saved}!")?
    assert(copy.str() == "Lima: 1!")
    print(saved)?
}
"#;
    assert_eq!(run(&project(library, main)), "Lima: 1\nLima: 1\n");
}

#[test]
fn print_uses_the_destination_contract_visible_in_the_provider() {
    let library = r#"import std.io.Write
pub fn receipt[S: TextSink, ...T: Display](mut out: S, cells: ...T) -> ! S.Error {
    print(...cells, sep: ": ", to: mut out)?
}
pub fn bytes[W: Write](mut out: W) -> ! W.Error {
    print("bytes", to: mut out)?
}
"#;
    let main = r#"import .log.{receipt, bytes}
import std.io.{Write, stdout}
import std.text
struct Both { count: int }
impl TextSink for Both {
    type Error = int
    fn write_str(mut self, s: Str) -> ! int {
        self.count += 1
        if self.count == 2 { fail s.len() }
    }
}
impl Write for Both {
    type Error = bool
    fn write_all(mut self, data: [u8]) -> ! bool { fail true }
}
fn main() {
    var out = Both { count: 0 }
    let Err(2) = print("a", "b", sep: "--", to: mut out) else { assert(false); return }
    let Err(true) = bytes(mut out) else { assert(false); return }
    assert(out.count == 2)
    let saved = text.build(|mut b| receipt(mut b, "total", 42))?
    assert(saved.str() == "total: 42\n")
    receipt(stdout(), "total", 42)?
}
"#;
    assert_eq!(run(&project(library, main)), "total: 42\n");
}

#[test]
fn separate_module_visits_and_forwards_in_place() {
    let library = r#"import std.io.Write
fn line[W: Write, ...U: Display](mut out: W, items: ...U, separator: Str) -> void ! W.Error {
    print(...items, to: mut out, sep: separator, end: "!")?
}
pub fn log[W: Write, ...T: Display](mut out: W, values: ...T, sep: Str) -> void ! W.Error {
    print(f"sep={sep}:", ...values, sep: "|", to: mut out)?
    line(mut out, "[", ...values, "]", separator: sep)?
    comptime for v in values {
        print(v, end: ";", to: mut out)?
    }
    print(...values, sep: sep) catch _ => assert(false)
}
"#;
    let main = r#"import .log.log
import std.io.Write
import std.text.TextBuilder
enum Error { Full }
struct Buffer { text: TextBuilder }
impl Write for Buffer {
    type Error = Error
    fn write_all(mut self, bytes: [u8]) -> void ! Error {
        let Ok(text) = Str.try_from_bytes(bytes) else { fail .Full }
        self.text.append(text) catch _ => fail .Full
    }
}
fn main() {
    var out = Buffer { text: TextBuilder.new() }
    log(mut out, sep: "/") catch _ => { assert(false) }
    log(mut out, 7, sep: " ") catch _ => { assert(false) }
    log(mut out, "hi", true, 42, sep: ",") catch _ => { assert(false) }
    assert(out.text.str() == "sep=/:\n[/]!sep= :|7\n[ 7 ]!7;sep=,:|hi|true|42\n[,hi,true,42,]!hi;true;42;")
}
"#;
    let dir = project(library, main);
    assert_eq!(run(&dir), "\n7\nhi,true,42\n");
    let api = Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(dir.path())
        .args(["inspect", "src/log", "--api"])
        .output()
        .unwrap();
    assert!(api.status.success(), "{api:?}");
    let text = String::from_utf8(api.stdout).unwrap();
    assert!(
        text.contains("...T: Display") && text.contains("values: ...T"),
        "{text}"
    );
    fs::write(
        dir.path().join("src/log/lib.vro"),
        library.replace("print(...values", "print(0, ...values"),
    )
    .unwrap();
    assert_eq!(run(&dir), "0\n0 7\n0,hi,true,42\n");
}

#[test]
fn user_trait_dispatch_and_named_tail_use_written_acquisition_order() {
    let source = r#"trait Weight { fn weight(self) -> int }
struct A { n: int }
struct B { n: int }
impl Weight for A { fn weight(self) -> int { return self.n } }
impl Weight for B { fn weight(self) -> int { return self.n * 10 } }
fn arg(i: int) -> int { print(i) catch _ => assert(false); return i }
fn sum[P: Display, ...T: Weight](prefix: P, values: ...T, first: int, second: int) {
    var total = 0
    comptime for v in values { total += v.weight() }
    print(prefix, total, first, second) catch _ => assert(false)
}
fn main() {
    sum.[int](arg(1), A { n: arg(2) }, B { n: arg(3) }, second: arg(4), first: arg(5))
}
"#;
    assert_eq!(run(&project("", source)), "1\n2\n3\n4\n5\n1 32 5 4\n");
}

#[test]
fn nested_visits_have_independent_types_and_borrow_affine_inputs() {
    let source = r#"fn copies[...T: Copy + Display](xs: ...T) {
    comptime for x in xs {
        let item = x
        defer print(item, end: "!") catch _ => assert(false)
    }
}
fn pairs[...T: Display](values: ...T, end: Str = ";") {
    comptime for left in values {
        comptime for right in values {
            print(left, right, sep: ":", end: end) catch _ => assert(false)
        }
    }
}
fn main() {
    let owner = text("msg")?
    pairs(1, owner)
    assert(owner.str() == "msg")
    copies(17, "copy", false)
}
"#;
    assert_eq!(
        run(&project("", source)),
        "1:1;1:msg;msg:1;msg:msg;17!copy!false!"
    );
}

#[test]
fn preparation_and_visits_have_ordinary_exit_cleanup() {
    let source = r#"struct Token { id: int }
impl Drop for Token { fn drop(mut self) { print("drop", self.id) catch _ => assert(false) } }
fn token(n: int) -> Token { print("make", n) catch _ => assert(false); return Token { id: n } }
fn stop() -> int ! int { print("stop") catch _ => assert(false); fail 9 }
fn emit[...T: Display](take t: Token, xs: ...T, tail: int) { print(t.id, ...xs, tail) catch _ => assert(false) }
fn number(n: int) -> int { print(n) catch _ => assert(false); return n }
fn prepare() -> void ! int {
    defer print("outer") catch _ => assert(false)
    emit(token(1), number(2), token(3).id, stop()?, tail: number(4))
}
fn visit[...T: Display](mode: int, xs: ...T) -> void ! int {
    defer print("done") catch _ => assert(false)
    var n = 0
    comptime for v in xs {
        defer print("after", v) catch _ => assert(false)
        n += 1
        if n == 1 { continue }
        if mode == 1 { break }
        if mode == 2 { return }
        if mode == 3 { let _ = stop()? }
        print(v) catch _ => assert(false)
    }
    print("end") catch _ => assert(false)
}
fn main() {
    let Err(9) = prepare() else { assert(false); return }
    for i in 0..4 { visit(i, 1, "two", true) catch _ => { assert(i == 3) } }
}
"#;
    assert_eq!(
        run(&project("", source)),
        concat!(
            "make 1\n2\nmake 3\nstop\ndrop 3\ndrop 1\nouter\n",
            "after 1\ntwo\nafter two\ntrue\nafter true\nend\ndone\n",
            "after 1\nafter two\nend\ndone\n",
            "after 1\nafter two\ndone\n",
            "after 1\nstop\nafter two\ndone\n"
        )
    );
}

#[test]
fn checks_bounds_even_for_zero_visits_and_never_treats_a_pack_as_a_value() {
    for (source, message) in [
        ("fn f[...T: Display](mut xs: ...T) {}", "read-only"),
        ("fn f[...T: Display](take xs: ...T) {}", "read-only"),
        ("fn f[...T: Display, U](xs: ...T, u: U) {}", "trailing"),
        ("fn f[...T](xs: ...T) {}", "element bound"),
        (
            "fn f[...T: Display](xs: ...T, mut dst: Text) {}\nfn g(mut s: Text) { f(s, dst: mut s) }",
            "conflicts with a live loan",
        ),
        (
            "fn same[T](x: T, y: T) {}\nfn f[...T: Display](xs: ...T) { comptime for x in xs { comptime for y in xs { same(x, y) } } }",
            "expected",
        ),
        (
            "fn f[...T: Display](xs: ...T) { comptime for x in xs { drop(take x) } }",
            "cannot move",
        ),
        (
            "fn f[...T: Copy](xs: ...T) { comptime for x in xs { print(x) catch _ => assert(false) } }",
            "requires Display",
        ),
        (
            "fn f[...T: Display](xs: ...T) { print(xs) catch _ => assert(false) }",
            "only be spread",
        ),
        (
            "fn f[...T: Display](xs: ...T, n: int) {}\nfn g() { f(1, 2) }",
            "named-only",
        ),
        (
            "struct S {}\nfn f[...T: Display](xs: ...T) {}\nfn g() { f(1, S {}) }",
            "does not implement Display",
        ),
        (
            "fn f[...T: Display](xs: ...T) {}\nfn g[...U: Copy](xs: ...U) { f(...xs) }",
            "does not implement Display",
        ),
        (
            "fn f[...T: Display](xs: ...T) {}\nfn g() { f(...1) }",
            "expected a pack",
        ),
    ] {
        reject(&format!("{source}\nfn main() {{}}\n"), message);
    }
}
