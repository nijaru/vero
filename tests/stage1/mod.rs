use std::fs;
use std::path::Path;
use vero::checked::{self, CheckedProgram};
use vero::diag::SourceMap;
use vero::hir;
use vero::pkg::{self, Mode, Target};

pub type Program = (CheckedProgram, SourceMap);

pub const MUT_SPAN: &str = r#"fn fill_first(mut dst: [int]) { dst[0] = 99 }
fn main() {
    var a = [1, 2, 3]
    fill_first(mut a)
    assert(a[0] == 99)
    assert(a[1] == 2)
    assert(a[2] == 3)
}"#;

pub const SPAN: &str =
    "fn first(xs: [int]) -> int { return xs[0] }\nfn main() { assert(first([42, 1]) == 42) }";

pub const DEFER_PICK: &str = r#"struct Cell { n: int }
impl Cell {
    accessor pick(mut self) -> mut int { if self.n > 0 { yield mut self.n } }
}
fn read(mut c: Cell) -> int {
    defer { if let mut x = c.pick() { x += 1 } }
    return 7
}
fn main() {
    var c = Cell { n: 1 }
    assert(read(mut c) == 7)
    assert(c.n == 2)
    c.n = 0
    assert(read(mut c) == 7)
    assert(c.n == 0)
}"#;

pub const PATTERN: &str = r#"fn one(x: Option[int]) -> int {
    if let Some(1) = x { return 1 }
    return 0
}
fn nested(x: Option[Option[int]]) -> int {
    if let Some(Some(2)) = x { return 2 }
    return 0
}
fn main() {
    assert(one(Some(1)) == 1)
    assert(one(Some(0)) == 0)
    assert(one(None) == 0)
    assert(nested(Some(Some(2))) == 2)
    assert(nested(Some(Some(3))) == 0)
    assert(nested(Some(None)) == 0)
}"#;

pub const MUT_GPU: &str = r#"import std.gpu
fn check(real: bool) {
    if real {
        let d = gpu.open() catch _ => trap()
        var src = d.upload.[u32]([4u32, 9]) catch _ => trap()
        var xs = mut src.span()
        assert(xs.len() == 2)
    }
}
fn main() { check(false) }"#;

// Debug builds of the recursive frontend exceed the test runner's stack at depth 16.
pub fn deep_fixture(f: fn()) {
    std::thread::Builder::new()
        .stack_size(32 << 20)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap();
}

pub fn task_exits(n: usize) -> String {
    let mut s = String::from("fn read(i: int) -> int {\n");
    for k in 0..n {
        s.push_str(&format!("scope s{k} {{\nif i == {k} {{ return i }}\n"));
    }
    s.push_str(&"}\n".repeat(n));
    s.push_str("return -1\n}\nfn main() {\n");
    for k in 0..n {
        s.push_str(&format!("assert(read({k}) == {k})\n"));
    }
    s.push_str(&format!("assert(read({n}) == -1)\n}}"));
    s
}

pub fn hello() -> Program {
    check_path(Path::new(env!("CARGO_MANIFEST_DIR")), "examples/hello.vro")
}

pub fn check(source: &str) -> Program {
    let dir = vero::util::TempDir::new(&std::env::temp_dir()).unwrap();
    let main_path = dir.path().join("main.vro");
    fs::write(&main_path, source).unwrap();
    check_path(dir.path(), "main.vro")
}

fn check_path(cwd: &Path, target: &str) -> Program {
    let mut sources = SourceMap::default();
    let graph = pkg::load_with_sources(
        cwd,
        Some(Path::new(target)),
        None,
        Target::host(),
        Mode::Test,
        &mut sources,
    )
    .expect("pkg::load_with_sources");
    let hir_prog = hir::build(&graph, &mut sources).expect("hir::build");
    let checked = checked::check_package(&hir_prog, &graph).expect("check_package");
    (checked, sources)
}

pub const LOOP: &str = r#"fn sum_range(xs: [int], n: int) -> int {
    var total = 0
    for i in 0..n {
        total += xs[i]
    }
    return total
}
fn main() {
    let a = [10, 20, 30, 40]
    assert(sum_range(a, 4) == 100)
}
"#;

pub const DEFER: &str = r#"struct Counter { n: int }
fn compute(mut c: Counter, fail_it: bool) -> int ! int {
    defer { c.n += 10 }
    if fail_it {
        fail c.n
    }
    return c.n
}
fn main() {
    var c = Counter { n: 1 }
    let ok = compute(mut c, false) catch _ => -1
    assert(ok == 1)
    assert(c.n == 11)
    let err = compute(mut c, true) catch e => -e
    assert(err == -11)
    assert(c.n == 21)
}
"#;

pub const SCOPED_MUT: &str = r#"import std.sync.{Arc, Mutex}
struct Token { n: int, log: Arc[Mutex[TextBuilder]] }
impl Drop for Token {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(lk) = m.try_lock() {
                var guard = take lk
                with mut out = guard.access() { print(if self.n == 1 { "1" } else { "2" }, to: mut out) catch _ => trap() }
            }
        }
    }
}
fn make(log: Arc[Mutex[TextBuilder]]) -> Token { return Token { n: 1, log: log.share() } }
fn replace(mut t: Token) { let log = t.log.share(); t = Token { n: 2, log: take log } }
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => trap()
    {
        var token = make(log)
        replace(mut token)
    }
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with mut out = guard.access() { print("done", to: mut out) catch _ => trap() }
        }
    }
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with out = guard.inspect() { print(out.str(), end: "") catch _ => trap() }
        }
    }
}"#;

pub const FALLBACK: &str = r#"struct Slot { n: int }
impl Slot {
    accessor entry(mut self) -> mut int { if self.n > 0 { yield mut self.n } }
}
struct Outer { inner: Slot, fallback: int }
impl Outer {
    accessor entry(mut self) -> mut int {
        if let mut v = self.inner.entry() { yield mut v }
        else { yield mut self.fallback }
    }
}
fn visit(mut o: Outer, early: bool) -> int {
    if let mut v = o.entry() {
        v += 1
        if early { return v }
    } else { trap() }
    return -1
}
fn main() {
    var o = Outer { inner: Slot { n: 0 }, fallback: 40 }
    assert(visit(mut o, false) == -1 and o.fallback == 41)
    assert(visit(mut o, true) == 42 and o.fallback == 42)
    o.inner.n = 5
    assert(visit(mut o, true) == 6 and o.fallback == 42)
}"#;

pub const ELSE_ONLY_FALLBACK: &str = r#"struct Slot { n: int }
impl Slot {
    accessor entry(mut self) -> mut int { if self.n > 0 { yield mut self.n } }
}
struct Outer { inner: Slot, fallback: int }
impl Outer {
    accessor entry(mut self) -> mut int {
        if let mut v = self.inner.entry() { v += 1 }
        else { yield mut self.fallback }
    }
}
fn visit(mut o: Outer, early: bool) -> int {
    if let mut v = o.entry() {
        v += 1
        if early { return v }
    } else { return -2 }
    return -1
}
fn main() {
    var o = Outer { inner: Slot { n: 5 }, fallback: 40 }
    assert(visit(mut o, true) == -2 and o.inner.n == 6 and o.fallback == 40)
    o.inner.n = 0
    assert(visit(mut o, true) == 41 and o.fallback == 41)
    assert(visit(mut o, false) == -1 and o.fallback == 42)
}"#;

pub const GPU_PROPAGATE: &str = r#"import std.gpu
fn reject() -> int ! int { fail 45 }
fn download() -> int ! int {
    var host = [0u32; 2]
    let d = gpu.open() catch _ => return 37
    let src = d.upload.[u32]([4u32, 9]) catch _ => trap()
    let copy = d.download_async(src.span(), mut host) catch _ => trap()
    drop(take copy)
    var scratch = [0u32; 2]
    for i in 0..2 {
        let ticket = d.download_async(src.span(), mut scratch) catch _ => trap()
        (take ticket).wait() catch _ => trap()
    }
    return reject()?
}
fn main() { assert((download() catch e => e) == 37) }
test "error receipt" { assert((download() catch e => e) == 45) }"#;

pub const SINGLETON: &str = r#"struct Cell { n: int }
impl Cell {
    accessor always value(mut self) -> mut int {
        defer { self.n += 1 }
        yield mut self.n
    }
}
fn bump(mut c: Cell) {
    with mut v = c.value() {
        v += 5
    }
}
fn main() {
    var c = Cell { n: 10 }
    bump(mut c)
    assert(c.n == 16)
}
"#;

#[allow(dead_code)]
pub fn nested_exits(n: usize) -> String {
    let mut source = SINGLETON.split("fn bump").next().unwrap().to_owned();
    source.push_str("fn read(mut a: Cell, mut b: Cell, mode: int) -> int {\nwith mut x = a.value() {\nwith mut y = b.value() {\n");
    for _ in 0..n {
        source.push_str("defer { y += 1 }\n");
    }
    for i in 0..n - 1 {
        source.push_str(&format!("if mode == {i} {{ return x }}\n"));
    }
    source.push_str("return y\n}\n}\n}\nfn main() { var a = Cell { n: 13 }\n var b = Cell { n: 29 }\n assert(read(mut a, mut b, 0) == 13)\n assert(a.n == 14)\n");
    source.push_str(&format!("assert(b.n == {})\n}}\n", 30 + n));
    source
}

pub fn nested() -> String {
    let exits = r#"s.cancel()
            if let mut n = outer.nested() {
                if mode == 0 { return n }
                if mode == 1 { fail n }
                if mode == 2 { reject()? }
                if mode == 3 { break }
                continue
            }"#;
    r#"import std.gpu
struct Slot { n: int }
impl Slot {
    accessor entry(mut self) -> mut int {
        defer { self.n += 1 }
        if self.n > 0 { yield mut self.n }
    }
}
struct Outer { slot: Slot }
impl Outer {
    accessor nested(mut self) -> mut int {
        if let mut n = self.slot.entry() {
            defer { n += 2 }
            yield mut n
        }
    }
}
fn reject() -> ! int { fail 9 }
fn exercise(mut outer: Outer, mode: int, real: bool) -> int ! int {
    var host = [0u32; 2]
    for i in 0..1 {
        scope s {
            s.spawn(|| { assert(true) }) catch _ => trap()
            if real {
                let d = gpu.open() catch _ => trap()
                let src = d.upload.[u32]([4u32, 9]) catch _ => trap()
                let copy = d.download_async(src.span(), mut host) catch _ => trap()
                drop(take copy)
                EXITS
            }
            EXITS
        }
    }
    return 0
}
fn control() {
    for mode in 0..5 {
        var outer = Outer { slot: Slot { n: 1 } }
        let value = exercise(mut outer, mode, false) catch e => -e
        assert(outer.slot.n == 4)
        assert(value == [1, -1, -9, 0, 0][mode])
    }
}
fn main() { control() }
test "nested drain reasons" { control() }
"#
    .replace("EXITS", exits)
}

pub fn callback() -> Program {
    let dir = vero::util::TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(
        dir.path().join("vero.toml"),
        "[package]\nname = 'callback'\nroot = '.'\nentry = 'src'\n",
    )
    .unwrap();
    fs::create_dir_all(dir.path().join("src/helper")).unwrap();
    fs::write(
        dir.path().join("src/helper/lib.vro"),
        "pub fn apply[T](x: T, f: fn(T) -> T) -> T from x { return f(x) }\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("src/main.vro"),
        r#"import .helper.apply
fn inc(x: int) -> int { return x + 1 }
fn main() {
    let y = apply(41, inc)
    assert(y == 42)
}
"#,
    )
    .unwrap();
    check_path(dir.path(), "src")
}

pub const MAPPER: &str = r#"trait Mapper { fn call(mut self, x: int) -> int }
struct Add { k: int }
impl Mapper for Add { fn call(mut self, x: int) -> int { return x + self.k } }
struct Mul { k: int }
impl Mapper for Mul { fn call(mut self, x: int) -> int { return x * self.k } }
struct Pipe[F: Mapper, G: Mapper] { f: F, g: G }
impl[F: Mapper, G: Mapper] Pipe[F, G] {
    fn run(mut self, x: int) -> int {
        return self.f.call(self.g.call(x))
    }
}
fn main() {
    var p = Pipe { f: Add { k: 2 }, g: Mul { k: 3 } }
    assert(p.run(5) == 17)
}
"#;

pub const PORTABLE: &str = r#"import std.gpu
import std.compute.{DeviceSpan, DeviceMutSpan}
portable fn scaled(x: f32, gain: f32) -> f32 {
    if x > 0.0 {
        return x * gain
    }
    return 0.0
}
fn barrier_helper(block: gpu.Block[2, 2]) {
    block.sync()
}
pub kernel[gpu] fn k(grid: gpu.Grid[2, 2], src: DeviceSpan[f32], mut dst: DeviceMutSpan[f32])
    requires src.len() >= 4 and dst.len() >= 4
{
    let block = grid.block()
    barrier_helper(block)
    for mut x in grid.partition(mut dst) {
        x = scaled(x, 2.0)
    }
}
fn main() {
    assert(scaled(3.0, 2.0) == 6.0)
}
"#;
