//! Qualify direct LLVM IR and native execution at O0 and O2.
#[allow(dead_code)]
mod stage1;
use std::process::Command;
use vero::backend::{NativeOptions, Tools, llvm};
use vero::util::TempDir;

fn available() -> bool {
    if let Err(reason) = Tools::discover() {
        assert_ne!(
            std::env::var("VERO_REQUIRE_LLVM").as_deref(),
            Ok("1"),
            "{reason}"
        );
        eprintln!("skipping native differential test: {reason}");
        return false;
    }
    true
}
fn compare(source: &str) {
    expect_stdout(source, b"");
}

fn expect_stdout(source: &str, stdout: &[u8]) {
    let (program, sources) = stage1::check(source);
    if !available() {
        return;
    }
    for level in [0, 2] {
        let dir = TempDir::new(&std::env::temp_dir()).unwrap();
        let compiler = NativeOptions::new(level);
        let (binary, ir) =
            llvm::build_executable_via_llvm(&program, &sources, &[], dir.path(), &compiler, None)
                .unwrap();
        let direct = Command::new(binary).output().unwrap();
        assert!(direct.status.success(), "-O{level}: {direct:?}");
        assert_eq!(direct.stdout, stdout, "-O{level}: {direct:?}");
        assert!(direct.stderr.is_empty(), "-O{level}: {direct:?}");
        assert!(!ir.contains("!llvm."));
    }
}

#[test]
fn erased_dispatch() {
    compare(
        r#"trait Read { fn get(self) -> int }
struct Cell { x: int }
impl Read for Cell { fn get(self) -> int { return self.x } }
fn read(x: dyn Read) -> int { return x.get() }
fn main() {
    let c = Cell { x: 11 }
    assert(read(c) == 11)
    let owner: Box[dyn Read] = Box.new(Cell { x: 42 }) catch _ => trap()
    assert(read(owner) == 42)
}"#,
    )
}

#[test]
fn erased_callback() {
    compare(
        r#"fn apply(f: Box[own (int) -> int]) -> int { return f(4) }
fn main() {
    let n = 3
    assert(apply(Box.new(own |x| x + n) catch _ => trap()) == 7)
}"#,
    )
}

#[test]
fn arena() {
    compare(
        r#"struct Row { x: int }
fn main() {
    var arena = Arena.new(64) catch _ => trap()
    let row = arena.alloc(Row { x: 17 }) catch _ => trap()
    assert(row.x == 17)
    arena.reset()
}"#,
    )
}

#[test]
fn list_growth() {
    compare(
        r#"fn main() {
    var xs = List.from([1, 2, 3]) catch _ => trap()
    xs.push(4) catch _ => trap()
    assert(xs.len() == 4 and xs.capacity() >= 4)
    assert(xs.swap_remove(1) == 2 and xs[1] == 4)
    let Some(last) = xs.pop() else { trap() }
    assert(last == 3)
    xs.clear()
    assert(xs.is_empty())
}"#,
    )
}

#[test]
fn chunks() {
    compare(
        r#"import std.simd.Simd
fn scale(mut xs: [f32]) {
    var (chunks, tail) = xs.simd_chunks.[4]()
    for mut v in chunks { v = v * 2.0 }
    for mut x in tail { x += 3.0 }
}
fn main() {
    var xs: Array[f32, 9] = [1.0; 9]
    scale(mut xs)
    assert(xs[3] == 2.0 and xs[7] == 2.0 and xs[8] == 4.0)
}"#,
    )
}

#[test]
fn deque_growth() {
    compare(
        r#"import std.collections.Deque
fn main() {
    var q = Deque.[int].new()
    for i in 0..10 { q.push_front(i) catch _ => trap() }
    q.push_back(20) catch _ => trap()
    let Some(a) = q.pop_front() else { trap() }
    let Some(b) = q.pop_back() else { trap() }
    assert(a == 9 and b == 20 and q.len() == 9)
    q.clear()
    assert(q.is_empty())
}"#,
    )
}

#[test]
fn table() {
    compare(
        r#"import std.collections.Table
struct Row { x: int, y: int }
fn main() {
    var rows = Table.[Row].new()
    for i in 0..6 { rows.push(Row { x: i, y: i * 2 }) catch _ => trap() }
    let old = rows.swap_remove(2)
    assert(old.x == 2 and rows.y[2] == 10)
    rows.x[1] = 9
    assert(rows.x[1] == 9 and rows.len() == 5)
    rows.clear()
    assert(rows.is_empty())
}"#,
    )
}

#[test]
fn reorder() {
    compare(
        r#"fn main() {
    var xs = [2, 4, 1, 3, 5]
    xs.reverse()
    xs.swap(0, 1)
    assert(xs[0] == 3 and xs[1] == 5)
    xs.sort() catch _ => trap()
    assert(xs[0] == 1 and xs[4] == 5)
    xs.sort(by: |a, b| Order.cmp(b, a)) catch _ => trap()
    assert(xs[0] == 5 and xs[4] == 1)
    xs.sort_unstable()
    assert(xs[0] == 1 and xs[4] == 5)
}"#,
    )
}

#[test]
fn c_library() {
    if !available() {
        return;
    }
    let (program, sources) = stage1::check(
        r#"extern "C" fn narrow(x: i8) -> i8
extern "C" fn bump(x: i8) -> i8 { return unsafe { narrow(x) } + 1 }
fn main() {}"#,
    );
    for level in [0, 2] {
        let dir = TempDir::new(&std::env::temp_dir()).unwrap();
        let (archive, ir) = llvm::build_library_via_llvm(
            &program,
            &sources,
            dir.path(),
            &NativeOptions::new(level),
        )
        .unwrap();
        assert!(!ir.contains("define i32 @main("));
        let host = dir.path().join("host.c");
        let bin = dir.path().join("host");
        std::fs::write(&host,"#include <stdint.h>\nextern int8_t bump(int8_t);\nint8_t narrow(int8_t x) {return x*2;}\nint main(void) {return bump(-4)!=-7;}\n").unwrap();
        let link = Command::new("cc")
            .arg(host)
            .arg(archive)
            .arg("-lm")
            .arg("-o")
            .arg(&bin)
            .output()
            .unwrap();
        assert!(link.status.success(), "{link:?}");
        assert!(Command::new(bin).status().unwrap().success());
    }
}

#[test]
fn map_and_set() {
    compare(
        r#"fn main() {
    var map = Map.[int, int].new()
    var set = Set.[int].new()
    for i in 0..20 {
        map.insert(i, i + 1) catch _ => trap()
        assert(set.insert(i) catch _ => trap())
    }
    assert(map.len() == 20 and set.contains(4))
    if let mut v = map.entry(4) { v += 2 } else { trap() }
    let Some(x) = map.get(4) else { trap() }
    assert(x == 7)
    let Some(removed) = set.remove(4) else { trap() }
    assert(removed == 4 and not set.contains(4))
    var sum = 0
    for (k, v) in map { sum += v - k }
    assert(sum == 22)
    map.clear()
    assert(map.is_empty())
}"#,
    )
}

#[test]
fn pool() {
    compare(
        r#"import std.collections.Pool
fn main() {
    var p = Pool.[int].new()
    let first = p.insert(7) catch _ => trap()
    if let mut v = p.entry(first) { v += 1 } else { trap() }
    let Some(x) = p.remove(first) else { trap() }
    assert(x == 8)
    let second = p.insert(9) catch _ => trap()
    if let Some(_) = p.get(first) { trap() }
    if let v = p.inspect(second) { assert(v == 9) } else { trap() }
    assert(p.len() == 1)
    p.clear()
    assert(p.is_empty())
}"#,
    )
}

#[test]
fn entry_factory() {
    compare(
        r#"fn main() {
    var m = Map.[int,int].new()
    var calls = 0
    for i in 0..3 {
        with mut v = m.entry_or_insert_with(3, || { calls += 1; return 7 }) { v += 1 } catch _ => trap()
    }
    let Some(v) = m.get(3) else { trap() }
    assert(v == 10 and calls == 1)
}"#,
    )
}

#[test]
fn bytes_and_conversions() {
    compare(
        r#"fn main() {
    let bytes = "_abcd".bytes()
    let x = bytes.read_be.[u32](1) catch _ => trap()
    assert(x == 0x61626364)
    let data = x.to_le_bytes()
    assert(data[0] == 100 and data[3] == 97)
    let Err(_) = bytes.read_le.[u32](2) else { trap() }
    let Err(_) = 3.5.exact.[i32]() else { trap() }
    let Ok(value) = 3.0.exact.[i32]() else { trap() }
    assert(value.widen.[i64]() == 3)
}"#,
    )
}

#[test]
fn numeric() {
    compare(
        r#"import std.math
fn check(x: f64, n: u32) {
    assert(math.sqrt(x) == 3.0 and math.floor(x / 2.0) == 4.0)
    assert(math.sin(x - x) == 0.0 and math.cos(x - x) == 1.0)
    assert(math.is_finite(x) and not math.is_nan(x))
    assert(math.clamp(x, 1.0, 5.0) == 5.0)
    assert(f64.from_bits(x.to_bits()).mul_add(2.0, 1.0) == 19.0)
    assert(n.wrapping_add(1) == 0 and n.count_ones() == 32)
    assert(n.wrapping_shl(33) == 0xfffffffe)
}
fn main() { check(9.0, 0xffffffff) }"#,
    )
}

#[test]
fn lanes() {
    compare(
        r#"import std.simd.{Simd, Mask}
fn main() {
    let i = Index.[4].new(2).or_trap()
    var v = Simd.[f32, 4].splat(2.0)
    v = v.replace(i, 5.0)
    assert(v.extract(i) == 5.0)
    let high: Mask[4] = v > 3.0
    assert(high.to_bits() == 4 and high.count() == 1)
    assert(high.select(v, v + v).reduce_sum() == 17.0)
}"#,
    )
}

#[test]
fn volatile_raw() {
    compare(
        r#"import std.mem.MutPtr
fn main() {
    var buf: Array[u32, 2] = [7, 0]
    var cells = mut buf[..]
    let ptr = cells.as_mut_ptr()
    unsafe {
        ptr.write_volatile(0x1234)
        let second = ptr.offset(1)
        second.write_volatile(9)
        assert(second.read_volatile() == 9)
        assert(ptr.read_volatile() == 0x1234)
    }
    assert(cells[0] == 0x1234 and cells[1] == 9)
}"#,
    )
}

#[test]
fn raw_ranges_and_native_pointer() {
    compare(
        r#"import std.mem.{Ptr, MutPtr}
fn bump(n: int) -> int { return n + 1 }
fn apply(f: fn(int) -> int, n: int) -> int { return f(n) }
fn main() {
    assert(apply(bump, 6) == 7)
    assert(Ptr.[u8].null().is_null())
    let p = b"hello".as_ptr()
    let data = unsafe { Ptr.from_static_raw_parts(p, 5) }
    assert(data[2] == b'l')
    var buf: Array[u8, 2] = [1, 2]
    var bytes = mut buf[..]
    let ptr = bytes.as_mut_ptr()
    unsafe {
        assert(ptr.write_replace(3) == 1)
        assert(ptr.read_move() == 3)
        ptr.write(4)
        assert(ptr.offset(1).read_copy() == 2)
    }
    var raw = unsafe { MutPtr.from_raw_parts(mut bytes, ptr, 2) }
    assert(raw[0] == 4)
}"#,
    )
}

#[test]
fn masked_memory() {
    compare(
        r#"import std.simd.{Simd, Mask}
fn main() {
    let fallback = Simd.[i32, 3].splat(10)
    let mask = Mask.from([false, true, true])
    let input: Array[i32, 2] = [2, 5]
    let result = Simd.masked_load(input, -1, mask, fallback)
    assert(result.reduce_sum() == 17)
    var output: Array[i32, 3] = [8, 9, 99]
    result.masked_store(mut output, -1, mask)
    assert(output[0] == 2 and output[1] == 5 and output[2] == 99)
    let (partial, active) = Simd.[i32, 3].load_partial(input, 1, 0)
    assert(partial.reduce_sum() == 5 and active.to_bits() == 1)
}"#,
    )
}

#[test]
fn erased_owner_cleanup() {
    expect_stdout(
        r#"import std.sync.{Arc, Mutex}
trait Read { fn value(self) -> int }
struct Token { n: int, log: Arc[Mutex[TextBuilder]] }
impl Drop for Token {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(g) = m.try_lock() {
                var guard = take g
                with mut out = guard.access() { print("released", self.n, to: mut out) catch _ => trap() }
            }
        }
    }
}
impl Read for Token { fn value(self) -> int { return self.n } }
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => trap()
    {
        let owner: Box[dyn Read] = Box.new(Token { n: 8, log: log.share() }) catch _ => trap()
        assert(owner.value() == 8)
        var xs = List.[Token].new()
        xs.push(Token { n: 2, log: log.share() }) catch _ => trap()
        xs.clear()
    }
    with m = log.inspect() {
        if let Some(g) = m.try_lock() {
            var guard = take g
            with out = guard.inspect() { print(out.str(), end: "") catch _ => trap() }
        }
    }
}"#,
        b"released 2\nreleased 8\n",
    )
}

#[test]
fn c_aggregate_callback() {
    compare(
        r#"@repr(C)
struct Large { tag: u8, value: u64, flag: bool }
extern "C" fn update(x: Large) -> Large {
    return Large { tag: x.tag, value: x.value + 2, flag: not x.flag }
}
fn main() {
    let f: extern "C" fn(Large) -> Large = update
    let x = Large { tag: 4, value: 8000, flag: true }
    let y = unsafe { f(x) }
    assert(y.value == 8002 and y.tag == 4 and not y.flag)
}"#,
    )
}

#[test]
fn c_calls() {
    compare(
        r#"extern "C" fn abs(n: i32) -> i32
extern "C" fn bump(n: i8) -> i8 { return n + 1 }
fn main() {
    let f: extern "C" fn(i8) -> i8 = bump
    unsafe { assert(abs(-7) == 7 and f(3) == 4) }
}"#,
    )
}
