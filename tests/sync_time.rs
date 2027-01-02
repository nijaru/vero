use serde_json::Value;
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

fn source(root: &Path, text: &str) {
    fs::write(root.join("main.vro"), text).unwrap();
}

fn success(out: Output) -> String {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn failure(out: Output, expected: &str) {
    assert!(!out.status.success(), "expected {expected}");
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains(expected), "expected {expected}, got {err}");
}

#[test]
fn structural_markers_and_generic_bounds() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(root.join("vero.toml"), "[package]\nname = \"app\"\n").unwrap();
    fs::create_dir_all(root.join("src/payload")).unwrap();
    let file = root.join("src/main.vro");
    fs::write(
        root.join("src/payload/lib.vro"),
        r#"
import std.sync.Shared
pub struct Local { value: Shared[int] }
"#,
    )
    .unwrap();
    let prefix = r#"
import std.sync.{Arc, Atomic, Shared, Weak, ArcWeak, Send as Transfer}
import std.prelude.Share as Concurrent
import .payload.Local
fn send[T: Transfer]() {}
fn share[T: Concurrent]() {}
fn both[T: Send + Share]() { send.[T](); share.[T]() }
"#;
    fs::write(
        &file,
        format!(
            r#"{prefix}
struct Node {{ next: Arc[Node]? }}
fn pass[T: Send + Share](x: T) {{}}
fn transfer[T: Send](x: T) {{}}
fn hide() -> opaque Send + Share {{ return 42 }}
trait Projection {{ type Item: Share }}
fn from_bound[T: Projection]() {{ share.[T.Item]() }}
fn bump(mut n: int) {{ n += 1 }}
fn main() {{
    both.[int]()
    both.[Arc[int]]()
    both.[ArcWeak[int]]()
    both.[Atomic[int]]()
    both.[List[int]]()
    both.[Pool[int]]()
    both.[Id[Local]]()
    both.[Map[int, int]]()
    both.[Node]()
    both.[Array[int, 2]]()
    both.[view [int]]()
    both.[fn() -> void]()
    let n = 1
    let c = own || n
    pass(c)
    pass(hide())
    var m = 1
    let mutable = own mut || bump(mut m)
    transfer(mutable)
}}
"#
        ),
    )
    .unwrap();
    success(vero(root, &["check"]));

    for ty in [
        "Arena",
        "Shared[int]",
        "Weak[int]",
        "Local",
        "Arc[Local]",
        "ArcWeak[Local]",
        "List[Local]",
        "Map[int, Local]",
        "view [Local]",
        "BadNode",
    ] {
        for (f, bound) in [("send", "Send"), ("share", "Share")] {
            fs::write(&file, format!("{prefix}\nstruct BadNode {{ next: Arc[BadNode]?, local: Local }}\nfn main() {{ {f}.[{ty}]() }}")).unwrap();
            failure(
                vero(root, &["check"]),
                &format!("does not implement {bound}"),
            );
        }
    }
    for marker in ["Send", "Share", "Transfer", "Concurrent"] {
        fs::write(
            &file,
            format!("{prefix}\nstruct Mine {{}}\nimpl {marker} for Mine {{}}\nfn main() {{}}"),
        )
        .unwrap();
        failure(vero(root, &["check"]), "structural markers");
    }
    fs::write(
        &file,
        format!("{prefix}\nfn bad[T]() {{ send.[T]() }}\nfn main() {{}}"),
    )
    .unwrap();
    failure(vero(root, &["check"]), "does not implement Send");

    for (body, marker) in [
        (
            "let a = Shared.new(1) catch _ => trap(); let c = own || a.share(); pass(c)",
            "Send",
        ),
        (
            "var n = 1; let c = own mut || bump(mut n); pass(c)",
            "Share",
        ),
        ("pass(hide())", "Send"),
    ] {
        fs::write(&file, format!("{prefix}\nfn pass[T: Send + Share](x: T) {{}}\nfn hide() -> opaque Debug {{ return 1 }}\nfn bump(mut n: int) {{ n += 1 }}\nfn main() {{ {body} }}")).unwrap();
        failure(
            vero(root, &["check"]),
            &format!("does not implement {marker}"),
        );
    }
}

#[test]
fn drop_resolves_parameterized_dispatch_through_a_captured_callback() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let src = r#"trait Work[T] { fn go(self, t: T) }
struct Job {}
impl Work[int] for Job { fn go(self, t: int) { EFFECT } }
fn invoke(f: () -> void) { f() }
fn forward(f: () -> void) { invoke(|| f()) }
fn run[T, X: Work[T]](x: X, t: T) { x.go(t) }
struct Token {}
impl Drop for Token { fn drop(mut self) { forward(|| run(Job {}, 1)) } }
fn main() {}
"#;
    source(root, &src.replace("EFFECT", ""));
    success(vero(root, &["check", "main.vro"]));
    source(root, &src.replace("EFFECT", "let _ = print(t)"));
    failure(
        vero(root, &["check", "main.vro"]),
        "Drop.drop must be non-suspending",
    );
}

#[test]
fn drop_resolves_forwarded_generic_writer_dispatch() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let src = r#"import std.io.Write
import std.time.{Duration, sleep}
struct Writer {}
impl Write for Writer {
    type Error = int
    fn write_all(mut self, bytes: [u8]) -> ! int { EFFECT }
}
fn show[W: Write](mut w: W) -> ! W.Error { print(42, to: mut w)? }
fn forward[W: Write](mut w: W) -> ! W.Error { show(mut w)? }
struct Token {}
impl Drop for Token { fn drop(mut self) {
    var w = Writer {}
    forward(mut w) catch _ => {}
} }
fn main() {}
"#;
    source(root, &src.replace("EFFECT", ""));
    success(vero(root, &["check", "main.vro"]));
    source(
        root,
        &src.replace("EFFECT", "sleep(Duration.ns(0)) catch _ => {}"),
    );
    failure(
        vero(root, &["check", "main.vro"]),
        "Drop.drop must be non-suspending",
    );
}

#[test]
fn drop_tracks_implicit_display_and_debug_sink_dispatch() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let template = r#"import std.time.{Duration, sleep}
struct Sink {}
impl TextSink for Sink {
    type Error = int
    fn write_str(mut self, s: Str) -> ! int { sleep(Duration.ns(0)) catch _ => {} }
}
@derive(Debug)
struct Pair { a: int, b: bool }
fn show[S: TextSink](mut sink: S) -> ! S.Error { 42.display(mut sink)? }
fn render[T: Display, S: TextSink](x: T, mut sink: S) -> ! S.Error { x.display(mut sink)? }
fn forward[S: TextSink](mut sink: S) -> ! S.Error { show(mut sink)? }
struct Token {}
impl Drop for Token { fn drop(mut self) {
    var sink = Sink {}
    CALL catch _ => {}
} }
fn main() {}
"#;
    for call in [
        "42.display(mut sink)",
        "42.debug(mut sink)",
        "\"hi\".display(mut sink)",
        "Display.display(42, mut sink)",
        "forward(mut sink)",
        "render(42, mut sink)",
        "Pair { a: 1, b: true }.debug(mut sink)",
    ] {
        let src = template.replace("CALL", call);
        source(root, &src);
        let out = vero(root, &["check", "main.vro"]);
        assert!(
            !out.status.success()
                && String::from_utf8_lossy(&out.stderr)
                    .contains("Drop.drop must be non-suspending"),
            "{call}: {out:?}"
        );
        source(
            root,
            &src.replace("sleep(Duration.ns(0)) catch _ => {}", ""),
        );
        success(vero(root, &["check", "main.vro"]));
    }
}

#[test]
fn suspension_is_transitive_and_public_and_drop_cannot_suspend() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let helpers = r#"
import std.time.{Duration, sleep}
fn wait() { sleep(Duration.ns(0)) catch _ => {} }
fn noop() {}
trait Work { fn work(self) -> void }
struct Job {}
impl Work for Job { fn work(self) { wait() } }
struct Ready {}
impl Work for Ready { fn work(self) {} }
pub fn generic[T: Work](x: T) { x.work() }
"#;
    source(
        root,
        &format!(
            r#"{helpers}
pub import std.time.sleep as exported_sleep
pub fn transitive() {{ wait() }}
pub fn recursive(n: int) {{ if n == 0 {{ wait() }} else {{ recursive(n - 1) }} }}
pub fn deferred() {{ defer wait() }}
pub fn indirect(f: fn() -> void) {{ f() }}
pub fn indirect_wait() {{ let f: fn() -> void = wait; f() }}
pub fn sync_pointer() {{ let f: fn() -> void = noop; f() }}
pub fn sync_choice(flag: bool) {{
    let f: fn() -> void = if flag {{ noop }} else {{ sync_direct }}
    defer f()
}}
pub fn mixed_choice(flag: bool) {{
    let f: fn() -> void = match flag {{
        true => noop
        false => wait
    }}
    f()
}}
pub fn selecting_wait(flag: bool) {{
    let f: fn() -> void = if flag {{ wait(); noop }} else {{ sync_direct }}
    f()
}}
pub fn generic_ready() {{ generic(Ready {{}}) }}
pub fn generic_wait() {{ generic(Job {{}}) }}
pub fn sync_snapshot(s: Str) -> Text ! AllocationError {{ return text(s)? }}
pub fn always_wait[T: Work](x: T) {{ x.work(); wait() }}
pub fn unconditional() {{ always_wait(Ready {{}}) }}
pub fn trait_wait() {{ Job {{}}.work() }}
pub fn sync_trait() {{ Ready {{}}.work() }}
pub fn sync_direct() {{ noop() }}
pub fn sync_closure() {{ let f = own || noop(); f() }}
pub fn uncalled_closure() {{ let f = own || wait() }}
fn main() {{}}
"#
        ),
    );
    let report = success(vero(root, &["inspect", "main.vro", "--api"]));
    fn effect(j: &Value, name: &str) -> Option<bool> {
        if j["name"] == name {
            return j["may_suspend"].as_bool();
        }
        match j {
            Value::Array(items) => items.iter().find_map(|v| effect(v, name)),
            Value::Object(items) => items.values().find_map(|v| effect(v, name)),
            _ => None,
        }
    }
    let json: Value = serde_json::from_str(&report).unwrap();
    for name in [
        "exported_sleep",
        "transitive",
        "recursive",
        "deferred",
        "indirect",
        "indirect_wait",
        "mixed_choice",
        "selecting_wait",
        "generic",
        "generic_wait",
        "unconditional",
        "trait_wait",
    ] {
        assert_eq!(effect(&json, name), Some(true), "{name}: {report}");
    }
    for name in [
        "sync_trait",
        "generic_ready",
        "sync_snapshot",
        "sync_direct",
        "sync_pointer",
        "sync_choice",
        "sync_closure",
        "uncalled_closure",
    ] {
        assert_eq!(effect(&json, name), Some(false), "{name}: {report}");
    }
    for body in [
        "sleep(Duration.ns(0)) catch _ => {}",
        "wait()",
        "defer wait()",
        "Job {}.work()",
        "generic(Job {})",
        "(self.f)()",
        "let f: fn() -> void = if self.flag { noop } else { wait }; f()",
    ] {
        source(
            root,
            &format!(
                "{helpers}\nstruct Token {{ f: fn() -> void, flag: bool }}\nimpl Drop for Token {{ fn drop(mut self) {{ {body} }} }}\nfn main() {{}}"
            ),
        );
        failure(
            vero(root, &["check", "main.vro"]),
            "Drop.drop must be non-suspending",
        );
    }
    source(
        root,
        &format!(
            "{helpers}\nstruct Token {{}}\nimpl Drop for Token {{ fn drop(mut self) {{ Ready {{}}.work() }} }}\nfn main() {{}}"
        ),
    );
    success(vero(root, &["check", "main.vro"]));

    fs::write(root.join("vero.toml"), "[package]\nname = \"app\"\n").unwrap();
    fs::create_dir_all(root.join("src/clock")).unwrap();
    fs::write(
        root.join("src/clock/lib.vro"),
        format!("{helpers}\npub fn park() {{ wait() }}"),
    )
    .unwrap();
    let file = root.join("src/main.vro");
    let import = "import .clock.park";
    fs::write(
        &file,
        format!("{import}\npub fn through_import() {{ park() }}\nfn main() {{}}"),
    )
    .unwrap();
    let report = success(vero(root, &["inspect", "--api"]));
    assert_eq!(
        effect(&serde_json::from_str(&report).unwrap(), "through_import"),
        Some(true)
    );
    fs::write(&file, format!("{import}\nstruct Token {{}}\nimpl Drop for Token {{ fn drop(mut self) {{ park() }} }}\nfn main() {{}}" )).unwrap();
    failure(vero(root, &["check"]), "Drop.drop must be non-suspending");
}

#[test]
fn drop_rejects_blocking_io_and_compositional_resource_drops() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();

    // Blocking File.sync_all inside Drop.drop must be rejected.
    source(
        root,
        r#"import std.fs.File
struct FlushOnDrop { file: File }
impl Drop for FlushOnDrop {
    fn drop(mut self) { let _ = self.file.sync_all() }
}
fn main() {}
"#,
    );
    failure(
        vero(root, &["check", "main.vro"]),
        "Drop.drop must be non-suspending; this operation may block",
    );

    // Default stdout print inside Drop.drop must be rejected.
    source(
        root,
        r#"struct PrintOnDrop {}
impl Drop for PrintOnDrop {
    fn drop(mut self) { let _ = print("hi") }
}
fn main() {}
"#,
    );
    failure(
        vero(root, &["check", "main.vro"]),
        "Drop.drop must be non-suspending; this operation may block",
    );

    // In-memory TextBuilder sink inside Drop.drop remains non-blocking and legal.
    source(
        root,
        r#"struct BufferOnDrop {}
impl Drop for BufferOnDrop {
    fn drop(mut self) {
        var buf = TextBuilder.new()
        let _ = print("hi", to: mut buf)
    }
}
fn main() {}
"#,
    );
    success(vero(root, &["check", "main.vro"]));

    // Dropping a blocking resource container (List[File]) inside Drop.drop must be rejected.
    source(
        root,
        r#"import std.fs.File
struct ClearFiles { files: List[File] }
impl Drop for ClearFiles {
    fn drop(mut self) { self.files = List.[File].new() }
}
fn main() {}
"#,
    );
    failure(
        vero(root, &["check", "main.vro"]),
        "Drop.drop must be non-suspending; this operation may block",
    );

    // Owning a File in a struct with a non-blocking Drop hook is legal,
    // and functions dropping that struct inherit may_suspend = true.
    source(
        root,
        r#"import std.fs.File
import std.sync.{Arc, Atomic}
pub struct LoggedFile { file: File, drops: Arc[Atomic[int]] }
impl Drop for LoggedFile {
    fn drop(mut self) {
        with c = self.drops.inspect() { c.fetch_add(1); }
    }
}
pub fn release(take item: LoggedFile) {}
fn main() {}
"#,
    );
    success(vero(root, &["check", "main.vro"]));
    fn find_effect(j: &Value, name: &str) -> Option<bool> {
        if j["name"] == name {
            return j["may_suspend"].as_bool();
        }
        match j {
            Value::Array(items) => items.iter().find_map(|v| find_effect(v, name)),
            Value::Object(items) => items.values().find_map(|v| find_effect(v, name)),
            _ => None,
        }
    }
    let report: Value =
        serde_json::from_str(&success(vero(root, &["inspect", "main.vro", "--api"]))).unwrap();
    assert_eq!(find_effect(&report, "release"), Some(true));
}

#[test]
fn drop_specializes_callback_traversal_and_impl_cleanup() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let clear = r#"trait Clear { fn clear_it(mut self) }
struct Boxed[T] { stuff: List[T] }
impl[T] Clear for Boxed[T] { fn clear_it(mut self) { self.stuff.clear() } }
fn forward[T: Clear](mut x: T) { x.clear_it() }"#;
    for (helpers, field, call) in [
        (
            "fn run(f: () -> void) { f() }\nfn outer[T](mut xs: List[T]) { run(|| { xs.clear() }) }",
            "List[T]",
            "outer(mut self.xs)",
        ),
        (
            "fn consume[T](take xs: List[T]) { for x in take xs { break } }",
            "List[List[T]]",
            "consume(self.xs.pop().or_trap())",
        ),
        (clear, "Boxed[T]", "self.xs.clear_it()"),
        (clear, "Boxed[T]", "forward(mut self.xs)"),
    ] {
        for element in ["int", "File"] {
            let field = field.replace('T', element);
            fs::write(
                root.join("main.vro"),
                format!(
                    r#"import std.fs.File
{helpers}
struct Token {{ xs: {field} }}
impl Drop for Token {{ fn drop(mut self) {{ {call} }} }}
fn main() {{}}
"#
                ),
            )
            .unwrap();
            let out = vero(root, &["check", "main.vro", "--no-cache"]);
            if element == "int" {
                success(out);
            } else {
                failure(
                    out,
                    "[V1010]: Drop.drop must be non-suspending; this operation may block",
                );
            }
        }
    }
}

#[test]
fn drop_specializes_collection_cleanup_at_the_call_site() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let helpers = r#"import std.fs.File
import std.collections.{Deque, Hasher, Pool, Table}
import std.ops.Hash
struct Row { file: File }
impl Equal for Row { fn eq(self, other: Self) -> bool { return true } }
impl Hash for Row {
    fn hash[H: Hasher](self, mut hasher: H) { hasher.write(b"row") }
}
fn reset[T](mut xs: List[T]) { xs = List.[T].new() }
fn outer[T](mut xs: List[Option[T]]) { reset(mut xs) }
fn cycle[T](mut xs: List[T], again: bool) {
    if again { cycle(mut xs, false) } else { reset(mut xs) }
}
"#;
    for (ty, operation) in [
        ("List[File]", "reset(mut self.xs)"),
        ("List[File]", "cycle(mut self.xs, true)"),
        ("List[Option[File]]", "outer(mut self.xs)"),
        ("List[File]", "self.xs.clear()"),
        ("List[File]", "self.xs.truncate(0)"),
        ("List[File]", "self.xs.retain(|_| false)"),
        (
            "List[int]",
            "self.xs.retain(|_| { let _ = print(1); return true })",
        ),
        ("List[int]", "self.xs.retain(self.unknown)"),
        ("List[File]", "drop(self.xs.pop())"),
        ("Deque[File]", "self.xs.clear()"),
        ("Table[Row]", "self.xs.clear()"),
        ("Pool[File]", "self.xs.clear()"),
        ("Map[int, File]", "self.xs.clear()"),
        ("Map[int, File]", "self.xs.retain(|_, _| false)"),
        (
            "Map[int, File]",
            "let _ = self.xs.insert(1, self.files.pop().or_trap())",
        ),
        (
            "Map[int, File]",
            "with mut v = self.xs.entry_or_insert(1, self.files.pop().or_trap()) {} catch _ => trap()",
        ),
        (
            "Map[Row, int]",
            "with mut v = self.xs.entry_or_insert_with(self.rows.pop().or_trap(), || 1) {} catch _ => trap()",
        ),
        ("Map[Row, int]", "let _ = self.xs.remove(self.key)"),
        ("Set[Row]", "self.xs.clear()"),
        (
            "Set[Row]",
            "let _ = self.xs.insert(self.rows.pop().or_trap())",
        ),
    ] {
        source(
            root,
            &format!(
                r#"{helpers}
struct Token {{ xs: {ty}, key: Row, files: List[File], rows: List[Row], unknown: fn(int) -> bool }}
impl Drop for Token {{ fn drop(mut self) {{ {operation} }} }}
fn main() {{}}
"#
            ),
        );
        let out = vero(root, &["check", "main.vro"]);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && err.contains("[V1010]: Drop.drop must be non-suspending"),
            "{ty}: {operation}: {err}"
        );
    }

    source(
        root,
        &format!(
            r#"{helpers}
fn reset_copy[T: Copy](mut xs: List[T]) {{ xs = List.[T].new() }}
struct Safe[T: Copy] {{ xs: List[T] }}
impl[T: Copy] Drop for Safe[T] {{
    fn drop(mut self) {{ reset_copy(mut self.xs); self.xs.clear(); self.xs.truncate(0) }}
}}
struct Token {{ ints: List[int], nested: List[Option[Text]], map: Map[int, int], files: Map[int, File] }}
impl Drop for Token {{
    fn drop(mut self) {{
        cycle(mut self.ints, true)
        self.ints.clear()
        self.ints.truncate(0)
        self.ints.retain(|_| false)
        var strings = List.[Str].new()
        reset_copy(mut strings)
        strings.clear()
        strings.truncate(0)
        outer(mut self.nested)
        let _ = self.map.insert(1, 2)
        let _ = self.map == self.map
        self.map.retain(|_, _| false)
        self.map.clear()
        let _ = self.files.contains(1)
    }}
}}
fn main() {{}}
"#
        ),
    );
    success(vero(root, &["check", "main.vro"]));
}

#[test]
fn time_and_atomics_run_natively() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    source(
        root,
        r#"
import std.time.{Duration, Instant, sleep, sleep_until, Cancelled}
import std.time as clock_api
import std.sync.{Atomic, Ordering, Cancelled as SyncCancelled}
import std.ops.Ordering as Comparison
import std.ffi.{Ptr, MutPtr}

fn time() -> ! Cancelled {
    let max: u64 = 18446744073709551615
    assert(Duration.us(10).as_ns() == 10000)
    assert(Duration.ns(1999999).as_ms() == 1)
    assert(Duration.ms(10).as_ms() == 10)
    assert(Duration.secs(1).as_ms() == 1000)
    assert(Duration.ns(max) == Duration.secs(max))
    assert(Duration.us(max).as_ns() == max and Duration.ms(max).as_ns() == max)
    assert(Duration.ns(100) < Duration.us(1))
    let start = Instant.now()
    let end = start.after(Duration.ms(1))
    assert(start < end and start.duration_since(end) == Duration.ns(0))
    assert(end.duration_since(start) == Duration.ms(1))
    let latest = start.after(Duration.ns(max))
    assert(latest.after(Duration.ns(10)) == latest)
    sleep(Duration.us(100))?
    assert(start.elapsed() >= Duration.us(100))
    sleep_until(end)?
    assert(Instant.now() >= end)
    clock_api.sleep_until(start)?
    assert(Cancelled.Cancelled == SyncCancelled.Cancelled)
}
fn update(a: Atomic[i8]) { a.store(42) }
fn atomics() {
    let null = Ptr.[u8].null()
    let p = b"abc".as_ptr()
    let addr = Atomic.[Ptr[u8]].new(null)
    addr.store(p)
    assert(addr.load() == p and addr.swap(null) == p)
    let Ok(previous) = addr.compare_exchange(null, p) else { assert(false); return }
    assert(previous == null and addr.load() == p)
    var data = [1u8, 2u8]
    var bytes = mut data[..]
    let target = bytes.as_mut_ptr()
    let empty = MutPtr.[u8].null()
    let cell = Atomic.[MutPtr[u8]].new(target)
    let Err(actual) = cell.compare_exchange(empty, empty) else { assert(false); return }
    assert(actual == target and cell.swap(empty) == target)
    cell.store(target)
    assert(cell.load() == target)
    let a = Atomic.[i8].new(127)
    assert(a.fetch_add(1) == 127)
    assert(a.load(.Acquire) == -128)
    assert(a.fetch_sub(1, .Release) == -128)
    assert(a.load() == 127)
    update(a)
    assert(a.swap(-7, .AcqRel) == 42)
    let old_value = a.compare_exchange(-7, 8) catch _ => { assert(false); 0 }
    assert(old_value == -7)
    let mismatch = a.compare_exchange(-7, 9, .AcqRel, .Acquire) catch observed => observed
    assert(mismatch == 8 and a.load() == 8)
    a.store(5, order: .Release)
    assert(a.load(order: .Relaxed) == 5)
    assert(Ordering.SeqCst == .SeqCst and Comparison.Equal == .Equal)
    let b = Atomic.new(false)
    assert(not b.load())
    b.store(true)
    assert(b.swap(false))
    let was = b.compare_exchange(false, true, failure: .Relaxed) catch _ => { assert(false); true }
    assert(not was and b.load())
    let wide = Atomic.[u64].new(18446744073709551615)
    assert(wide.fetch_add(1) == 18446744073709551615 and wide.load() == 0)
    let half = Atomic.[i16].new(-32768)
    assert(half.fetch_sub(1) == -32768 and half.load() == 32767)
    let word = Atomic.[u32].new(4294967295)
    assert(word.fetch_add(1) == 4294967295 and word.load() == 0)
}
fn main() -> ! Cancelled { time()?; atomics() }
test "clock and atomic operations" -> ! Cancelled { time()?; atomics() }
"#,
    );
    success(vero(root, &["check", "main.vro"]));
    success(vero(root, &["run", "main.vro"]));
    let result = success(vero(
        root,
        &["test", "main.vro", "--message-format", "json"],
    ));
    assert!(
        result
            .lines()
            .any(|line| serde_json::from_str::<Value>(line).unwrap()["status"] == "pass"),
        "{result}"
    );
}

#[test]
fn atomic_order_diagnostics_and_runtime_traps() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let imports = "import std.sync.{Atomic, Ordering}\nimport std.ffi.Ptr";
    for (expression, diagnostic) in [
        (
            "Atomic.new(Ptr.[u8].null()).fetch_add(Ptr.[u8].null())",
            "require an integer scalar",
        ),
        ("a.load(.Release)", "invalid atomic ordering"),
        ("a.load(.AcqRel)", "invalid atomic ordering"),
        ("a.store(2, .Acquire)", "invalid atomic ordering"),
        ("a.store(2, .AcqRel)", "invalid atomic ordering"),
        (
            "a.compare_exchange(1, 2, .SeqCst, .Release)",
            "failure ordering",
        ),
        (
            "a.compare_exchange(1, 2, .SeqCst, .AcqRel)",
            "failure ordering",
        ),
        (
            "a.compare_exchange(1, 2, .Release, .Acquire)",
            "failure ordering",
        ),
        ("a.compare_exchange(1, 2, .Relaxed)", "failure ordering"),
        (
            "Atomic.new(false).fetch_add(true)",
            "require an integer scalar",
        ),
        (
            "Atomic.[Str].new(\"text\")",
            "Atomic requires bool or an integer scalar",
        ),
    ] {
        source(
            root,
            &format!(
                "{imports}\nfn main() {{ let a = Atomic.new(1); let discarded = {expression} }}"
            ),
        );
        failure(vero(root, &["check", "main.vro"]), diagnostic);
    }
    for (expression, order) in [
        ("a.load(order)", "Release"),
        ("a.store(2, order)", "Acquire"),
        ("a.compare_exchange(1, 2, .Relaxed, order)", "Acquire"),
    ] {
        source(
            root,
            &format!(
                "{imports}\nfn misuse(order: Ordering) {{ let a = Atomic.new(1); let discarded = {expression} }}\nfn main() {{ misuse(.{order}) }}"
            ),
        );
        success(vero(root, &["check", "main.vro"]));
        failure(
            vero(root, &["run", "main.vro"]),
            "trap: invalid atomic ordering",
        );
    }
}

#[test]
fn shared_and_arc_release_payload_before_last_weak() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let prelude = r#"
import std.sync.{Shared, Arc, Atomic}
struct Payload { drops: Arc[Atomic[int]], value: int }
impl Drop for Payload {
    fn drop(mut self) {
        with drops = self.drops.inspect() { drops.fetch_add(self.value); }
    }
}
fn assert_count(drops: Arc[Atomic[int]], expected: int) {
    with counter = drops.inspect() { assert(counter.load() == expected) }
}
"#;
    for family in ["Shared", "Arc"] {
        source(
            root,
            &format!(
                r#"{prelude}
fn main() {{
    let drops = Arc.new(Atomic.new(0))?
    let first = {family}.new(Payload {{ drops: drops.share(), value: 1 }})?
    let retained = first.share()
    let weak = first.downgrade()
    let other_weak = weak.share()
    with p = first.inspect() {{ assert(p.value == 1) }}
    drop(take first)
    assert_count(drops, 0)
    let upgraded = other_weak.upgrade() ?? {{ assert(false); for {{}} }}
    drop(take retained)
    assert_count(drops, 0)
    drop(take upgraded)
    assert_count(drops, 1)
    if let Some(_) = weak.upgrade() {{ assert(false) }}
    drop(take weak)
    drop(take other_weak)
    let accepted = {family}.new_recover(Payload {{ drops: drops.share(), value: 2 }}) catch _ => trap()
    drop(take accepted)
    assert_count(drops, 3)
}}
"#
            ),
        );
        success(vero(root, &["check", "main.vro"]));
        success(vero(root, &["build", "main.vro", "-o", "lifecycle"]));
        success(Command::new(root.join("lifecycle")).output().unwrap());
        source(
            root,
            &format!(
                "{prelude}\nfn main() {{ var x = {family}.new(1)?; with mut value = x.inspect() {{ value = 2 }} }}"
            ),
        );
        failure(
            vero(root, &["check", "main.vro"]),
            "projection binding intent does not match",
        );
        source(
            root,
            &format!(
                "{prelude}\nfn main() {{ let x = {family}.new(1)?; with value = x.inspect() {{ drop(take x); assert(value == 1) }} }}"
            ),
        );
        failure(vero(root, &["check", "main.vro"]), "loan");
        source(
            root,
            &format!(
                "{prelude}\nfn main() {{ let x = {family}.new(1)?; if let value = x.inspect() {{ assert(value == 1) }} }}"
            ),
        );
        failure(
            vero(root, &["check", "main.vro"]),
            "always yields; use with",
        );
        source(
            root,
            &format!("{prelude}\nfn main() {{ let x = {family}.new(\"borrowed\") }}"),
        );
        failure(
            vero(root, &["check", "main.vro"]),
            "Str does not implement Storable",
        );
    }
}
