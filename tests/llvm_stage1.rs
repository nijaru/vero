//! Qualify direct LLVM IR and native execution at O0 and O2.
mod stage1;

use std::path::Path;
use std::process::{Command, Output};
use vero::backend::{NativeOptions, Tools, llvm};
use vero::util::TempDir;

fn run(binary: &Path, case: Case) -> Output {
    let mut command = Command::new(binary);
    let harness = matches!(case, Case::Harness | Case::Receipt(_));
    let receipt = binary.with_extension("receipt");
    if let Case::Receipt(reason) = case {
        command
            .env("VERO_GPU_BACKEND", "vulkan")
            .env("VK_DRIVER_FILES", LAVAPIPE)
            .env("VERO_GATE4_RECEIPT", &receipt)
            .env("VERO_GATE4_HOLD", format!("1:publish:{reason}"));
    } else {
        command.env("VERO_GPU_BACKEND", "disabled");
    }
    let confirmation = binary.with_extension("confirm");
    if harness {
        command
            .env("VERO_TEST_INDEX", "0")
            .env("VERO_TEST_CONFIRM_PATH", &confirmation);
    }
    let output = command.output().unwrap();
    if harness {
        assert_eq!(
            std::fs::read(confirmation).unwrap_or_default(),
            b"VERO\x01\0\0\0\0\0\0\0\0\0\0\0\0",
            "{output:?}"
        );
    }
    if let Case::Receipt(reason) = case {
        let log = std::fs::read_to_string(receipt).unwrap();
        assert!(
            log.contains(&format!("gate=publish release={reason}"))
                && log.contains("copies=3 live=0"),
            "{log}"
        );
    }
    output
}

const LAVAPIPE: &str = "/usr/share/vulkan/icd.d/lvp_icd.json";

#[derive(Clone, Copy)]
enum Case {
    Hello,
    Success,
    Trap(&'static str),
    ReportedTrap(&'static [u8]),
    Error(&'static [u8]),
    Output(&'static [u8]),
    Harness,
    Receipt(&'static str),
}

fn qualify((program, sources): stage1::Program, case: Case) -> String {
    let required = std::env::var("VERO_REQUIRE_LLVM").as_deref() == Ok("1");
    if let Err(reason) = Tools::discover() {
        assert!(!required, "{reason}");
        eprintln!("skipping native qualification: {reason}");
        return llvm::lower_to_llvm_ir(&program, &sources, "", "").unwrap();
    }
    let mut unoptimized = String::new();
    let harness = matches!(case, Case::Harness | Case::Receipt(_));
    let tests = harness.then_some(&[0usize][..]);
    for level in [0, 2] {
        let compiler = NativeOptions::new(level);
        let temp = TempDir::new(&std::env::temp_dir()).unwrap();
        let (binary, ir) =
            llvm::build_executable_via_llvm(&program, &sources, &[], temp.path(), &compiler, tests)
                .unwrap();
        assert!(!ir.contains("!llvm."));
        if level == 0 {
            unoptimized = ir;
        }
        let direct = run(&binary, case);
        assert_eq!(
            direct.stdout,
            match case {
                Case::Hello => &b"Vero\n"[..],
                Case::Output(bytes) => bytes,
                _ => b"",
            },
            "-O{level}: {direct:?}"
        );
        if let Case::Error(stderr) = case {
            assert_eq!(direct.status.code(), Some(1), "{direct:?}");
            assert_eq!(direct.stderr, stderr, "{direct:?}");
        } else if let Case::ReportedTrap(report) = case {
            assert!(
                !direct.status.success() && direct.stderr.starts_with(report),
                "{direct:?}"
            );
            assert!(
                direct.stderr[report.len()..].ends_with(b": trap: explicit trap\n"),
                "{direct:?}"
            );
        } else if let Case::Trap(message) = case {
            assert!(!direct.status.success());
            assert!(
                direct
                    .stderr
                    .ends_with(format!(": trap: {message}\n").as_bytes()),
                "{direct:?}"
            );
        } else {
            assert!(
                direct.status.success() && direct.stderr.is_empty(),
                "-O{level}: {direct:?}"
            );
        }
    }
    unoptimized
}

#[test]
fn expansion_labeled_outer_exits_run_continuation_once() {
    qualify(
        stage1::check(
            r#"view struct Counter { cell: view mut [int] }
impl Drop for Counter { fn drop(mut self) { self.cell[0] += 1 } }
fn run(stop: int, mut drops: Array[int, 1]) {
    let token = Counter { cell: mut drops[..] }
    var count = 0
    'outer: for j in 0..4 {
        comptime for i in 0..2 {
            if j == stop and i == 1 { break 'outer }
            if j == 0 { continue 'outer }
            count += 1
        }
    }
    assert(count == 3)
    print(count) catch _ => trap()
}
fn main() { var drops = [0]; run(2, mut drops); assert(drops[0] == 1) }"#,
        ),
        Case::Output(b"3\n"),
    );
}

#[test]
fn expansion_runtime_break_continue_and_defer() {
    qualify(
        stage1::check(
            r#"fn run(skip: int, stop: int) -> int {
    var n = 0
    comptime for i in 0..3 {
        if i == skip { continue }
        if i == stop { break }
        n += i + 1
    }
    comptime for i in 0..3 {
        defer { n += 10 }
        if i == skip { continue }
        if i == stop { break }
        n += i + 1
    }
    return n
}
fn main() { assert(run(0, 2) == 34); assert(run(2, 1) == 22); assert(run(1, 4) == 38) }"#,
        ),
        Case::Success,
    );
}

#[test]
fn expansion_selected_accessor_site() {
    qualify(
        stage1::check(
            r#"struct Cell { x: int, y: int }
impl Cell {
    accessor always value(mut self) -> mut int {
        defer { self.x += 1 }
        comptime if false { yield mut self.x } else { yield mut self.y }
    }
}
fn read(mut c: Cell, early: bool) -> int {
    with mut v = c.value() { if early { return v }; v += 1 }
    return c.x
}
fn main() { var c = Cell { x: 3, y: 9 }; assert(read(mut c, true) == 9); assert(read(mut c, false) == 5); assert(c.y == 10) }"#,
        ),
        Case::Success,
    );
}

#[test]
fn expansion_repeated_accessor_site() {
    qualify(
        stage1::check(
            r#"struct Cell { x: int }
impl Cell {
    accessor value(mut self, sel: int) -> mut int {
        comptime for i in 0..2 {
            if sel == i { defer { self.x += i }; yield mut self.x; return }
        }
    }
}
fn read(mut c: Cell, sel: int) -> int {
    if let mut v = c.value(sel) { v += 2; return v }
    return -1
}
fn main() { var c = Cell { x: 3 }; assert(read(mut c, 0) == 5); assert(read(mut c, 1) == 7); assert(c.x == 8); assert(read(mut c, 2) == -1) }"#,
        ),
        Case::Success,
    );
}

#[test]
fn expansion_accessor_span_arguments() {
    qualify(
        stage1::check(
            r#"struct Cell { x: int }
impl Cell {
    accessor always value(mut self, src: [int], mut dst: [int]) -> mut int {
        self.x += src[0]
        defer { dst[0] = self.x }
        yield mut self.x
    }
}
fn main() {
    var c = Cell { x: 1 }
    var a = [4, 7]
    var xs = List.[int].new()
    xs.push(0) catch _ => trap()
    with mut v = c.value(a, mut xs) { v += 2 }
    assert(xs[0] == 7)
    with mut v = c.value(xs, mut a) { v += 2 }
    assert(a[0] == 16)
}"#,
        ),
        Case::Success,
    );
}

#[test]
fn expansion_borrowed_arena_variant() {
    qualify(
        stage1::check(
            r#"struct Record { name: Option[Text] }
fn main() {
    var arena = Arena.new(256) catch _ => trap()
    let row = arena.alloc(Record { name: Some(text("ok") catch _ => trap()) }) catch _ => trap()
    if let Some(s) = row.name { assert(s.str() == "ok") } else { trap() }
    assert(row.name.is_some())
}"#,
        ),
        Case::Success,
    );
}

#[test]
fn expansion_empty_clone() {
    qualify(
        stage1::check(
            "@derive(Clone) enum Empty {}\nfn main() { let x: Option[Empty] = None; let _ = x.clone() }",
        ),
        Case::Success,
    );
}

#[test]
fn expansion_void_and_never_calls() {
    qualify(
        stage1::check(
            r#"fn apply[R: Storable](f: () -> R) -> R { return f() }
fn forward[R: Storable](f: () -> R) -> R { return apply.[R](f) }
fn noop() { print("unit") catch _ => trap() }
fn diverge() -> never { trap() }
trait Convert { type Output; fn convert(self) -> Self.Output }
struct Unit {}
impl Convert for Unit { type Output = void; fn convert(self) { noop() } }
fn convert_one[T: Convert](x: T) -> T.Output { return x.convert() }
fn run(fail_it: bool) { if fail_it { forward.[never](diverge) }; forward.[void](noop); convert_one(Unit {}) }
fn main() { run(false) }"#,
        ),
        Case::Output(b"unit\nunit\n"),
    );
}

#[test]
fn hello() {
    let ir = qualify(stage1::hello(), Case::Hello);
    assert!(!ir.contains("@__vero_env_init"));
}
#[test]
fn checked_loop() {
    let (program, sources) = stage1::check(stage1::LOOP);
    let ir = qualify((program, sources), Case::Success);
    assert!(!ir.contains("@__vero_env_init"));
    assert!(!ir.contains("@__vero_report_status"));
}
#[test]
fn bounds_trap() {
    qualify(
        stage1::check(&stage1::LOOP.replace("sum_range(a, 4)", "sum_range(a, 5)")),
        Case::Trap("index out of bounds"),
    );
}
#[test]
fn protected_result() {
    qualify(stage1::check(stage1::DEFER), Case::Success);
}
#[test]
fn singleton() {
    qualify(stage1::check(stage1::SINGLETON), Case::Success);
}
#[test]
fn nested_main() {
    qualify(stage1::check(&stage1::nested()), Case::Success);
}
#[test]
fn nested_harness() {
    qualify(stage1::check(&stage1::nested()), Case::Harness);
}
#[test]
fn generic_callback() {
    qualify(stage1::callback(), Case::Success);
}
#[test]
fn nested_mapper() {
    qualify(stage1::check(stage1::MAPPER), Case::Success);
}
#[test]
fn portable_helper() {
    qualify(stage1::check(stage1::PORTABLE), Case::Success);
}

#[test]
fn gpu_unavailable() {
    qualify(
        stage1::check(
            r#"import std.gpu
fn main() {
    let Err(error) = gpu.open() else { trap() }
    match error { .Unavailable => assert(true)
        _ => trap() }
}"#,
        ),
        Case::Success,
    );
}

#[test]
fn gpu_ordinary_receipt() {
    let source = r#"import std.gpu
fn download() -> int {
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
    return 38
}
fn main() { assert(download() == 37) }
test "early" { assert(download() == 37) }"#;
    let ir = if std::env::var_os("VERO_CPU_ONLY").is_none() && Path::new(LAVAPIPE).exists() {
        qualify(stage1::check(stage1::GPU_PROPAGATE), Case::Receipt("error"));
        // The retirement probe holds read 1 until reads 2 and 3 have completed.
        // A pre-cancelled crossing must pass reason 2, not the ordinary zero.
        let cancelled = source
            .replace("var host", "scope s {\n    var host")
            .replace("return 38", "s.cancel()\n    return 38\n    }")
            .replace("== 37", "== 38");
        qualify(stage1::check(&cancelled), Case::Receipt("cancel"));
        let void = cancelled
            .replace("download() -> int", "download()")
            .replace("return 37", "trap()")
            .replace("return 38", "return")
            .replace("assert(download() == 38)", "download()");
        qualify(stage1::check(&void), Case::Receipt("cancel"));
        let failure = source
            .replace("download() -> int", "download() -> int ! int")
            .replace("return 37", "trap()")
            .replace("return 38", "fail 45")
            .replace("download() == 37", "(download() catch e => e) == 45");
        qualify(stage1::check(&failure), Case::Receipt("error"));
        qualify(
            stage1::check(&source.replace("== 37", "== 38")),
            Case::Receipt("drain"),
        )
    } else {
        qualify(stage1::check(source), Case::Harness)
    };
    assert!(ir.contains("call void @__vero_gpu_drain"));
}

#[test]
fn singleton_payload_and_linear_growth() {
    let sizes = [2, 4, 8].map(|n| {
        let ir = qualify(stage1::check(&stage1::nested_exits(n)), Case::Success);
        assert!(!ir.contains("switch i32"));
        [
            ir.lines().filter(|l| l.ends_with(':')).count(),
            ir.lines().filter(|l| l.starts_with("  ")).count(),
        ]
    });
    for i in 0..2 {
        let delta = sizes[1][i] - sizes[0][i];
        assert!(delta > 0);
        assert_eq!(sizes[2][i] - sizes[1][i], 2 * delta, "{sizes:?}");
    }
}

#[test]
fn distinct_forward_routes() {
    let source = stage1::SINGLETON
        .split("fn bump")
        .next()
        .unwrap()
        .to_owned()
        + r#"
fn read(mut a: Cell, mut b: Cell, mode: int) -> int ! bool {
    with mut x = a.value() {
        if mode == 0 { fail false }
        with mut y = b.value() {
            if mode == 1 { return x + y }
            if mode == 2 { fail true }
        }
        return 100
    }
}
fn main() {
    var a = Cell { n: 12 }
    var b = Cell { n: 25 }
    assert((read(mut a, mut b, 1) catch _ => -1) == 37)
    let Err(e) = read(mut a, mut b, 2) else { trap() }
    assert(e)
    assert(a.n == 14 and b.n == 27)
}"#;
    let program = stage1::check(&source);
    let native = vero::lower::specialize(&program.0).unwrap();
    let mir = &native.mir;
    assert!(mir.functions.values().any(|b| b.0.blocks.iter().flat_map(|b| &b.instructions).any(|inst|matches!(&inst.kind,vero::mir::InstKind::ForwardPending{route_map,..} if route_map.iter().any(|(src,dst)| src!=dst)))));
    let ir = qualify(program, Case::Success);
    assert!(ir.contains("forward_join"));
}

#[test]
fn multi_yield() {
    qualify(
        stage1::check(
            r#"struct Pair { x: int, y: int }
impl Pair {
    accessor pick(mut self, side: bool) -> mut int {
        if side { yield mut self.x } else { yield mut self.y }
    }
}
fn read(mut c: Pair, side: bool) -> int {
    if let mut v = c.pick(side) { if v > 0 { return v } }
    return 0
}
fn main() {
    var p = Pair { x: 7, y: 9 }
    assert(read(mut p, true) == 7)
    assert(read(mut p, false) == 9)
}"#,
        ),
        Case::Success,
    );
}

#[test]
fn borrowed_sum() {
    qualify(
        stage1::check(
            r#"fn read(item: Option[Text]) -> bool {
    if let Some(other) = item { assert(other.str() == "borrow") }
    return match item { Some(t) => t.str() == "borrow"
        None => false }
}
fn main() { let owned = Some(text("borrow") catch _ => trap())
    assert(read(owned))
    drop(take owned)
}"#,
        ),
        Case::Success,
    );
}

#[test]
fn moved_text() {
    qualify(
        stage1::check(
            r#"fn pass(take owner: Text) -> Text { return take owner }
fn main() {
    let owned = text("retained") catch _ => trap()
    let returned = pass(take owned)
    assert(returned.str() == "retained")
    drop(take returned)
}"#,
        ),
        Case::Success,
    );
}

#[test]
fn drop_paths_and_overwrite() {
    qualify(
        stage1::check(
            r#"import std.sync.{Arc, Mutex}
struct Token { name: Text, log: Arc[Mutex[TextBuilder]] }
impl Drop for Token {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(lk) = m.try_lock() {
                var guard = take lk
                with mut out = guard.access() { print(self.name.str(), to: mut out) catch _ => trap() }
            }
        }
    }
}
fn token(log: Arc[Mutex[TextBuilder]], s: Str) -> Token { return Token { name: text(s) catch _ => trap(), log: log.share() } }
struct Pair { left: Token, right: Token }
fn pass(take owner: Token) -> Token { return take owner }
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => trap()
    {
        var p = Pair { left: token(log, "a"), right: token(log, "b") }
        let first = pass(take p.left)
        p.left = token(log, "c")
        p.right = token(log, "d")
        drop(take first)
        let nested = Some(([token(log, "e"), token(log, "f")], token(log, "g")))
        drop(take nested)
    }
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with out = guard.inspect() { print(out.str(), end: "") catch _ => trap() }
        }
    }
}"#,
        ),
        Case::Output(b"b\na\ng\nf\ne\nd\nc\n"),
    );
}

#[test]
fn captured_task_and_result_drop() {
    let ir = qualify(
        stage1::check(
            r#"import std.sync.{Arc, Mutex}
struct Token { n: int, drops: Arc[Mutex[int]] }
impl Drop for Token {
    fn drop(mut self) {
        assert(self.n == 42)
        with m = self.drops.inspect() {
            if let Some(lk) = m.try_lock() {
                var guard = take lk
                with mut count = guard.access() { count += 1 }
            }
        }
    }
}
fn pass(take h: TaskHandle[Token]) -> TaskHandle[Token] from h { return take h }
fn main() {
    let drops = Arc.new(Mutex.new(0) catch _ => trap()) catch _ => trap()
    {
        var n = 2
        let input = [40, 1]
        scope s {
            let h = s.spawn(|| { n += input[0]; return Token { n: n, drops: drops.share() } }) catch _ => trap()
            let moved = pass(take h)
            drop(take moved)
        }
        assert(n == 42)
    }
    with m = drops.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with count = guard.inspect() {
                for _ in 0..count { print("result") catch _ => trap() }
            }
        }
    }
}"#,
        ),
        Case::Output(b"result\n"),
    );
    assert!(
        ir.lines()
            .any(|l| l.contains("call ptr @__vero_scope_spawn") && l.contains("ptr @vero_drop_"))
    );
}

#[test]
fn refused_task() {
    qualify(
        stage1::check(
            r#"import std.sync.{Arc, Mutex}
struct Token { n: int, drops: Arc[Mutex[int]] }
impl Drop for Token {
    fn drop(mut self) {
        with m = self.drops.inspect() {
            if let Some(lk) = m.try_lock() {
                var guard = take lk
                with mut count = guard.access() { count += 1 }
            }
        }
    }
}
fn main() {
    let drops = Arc.new(Mutex.new(0) catch _ => trap()) catch _ => trap()
    {
        scope s {
            s.cancel()
            var item = Token { n: 41, drops: drops.share() }
            let Err(_) = s.spawn(take(item) || { item.n += 1 }) else { trap() }
            let pending = Token { n: 42, drops: drops.share() }
            let Err((.Refused, recovered)) = s.spawn_with(take pending, |x| take x) else { trap() }
            assert(recovered.n == 42)
            drop(take recovered)
        }
    }
    with m = drops.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with count = guard.inspect() {
                for _ in 0..count { print("released") catch _ => trap() }
            }
        }
    }
}"#,
        ),
        Case::Output(b"released\nreleased\n"),
    );
}

#[test]
fn direct_capture() {
    qualify(
        stage1::check(
            r#"fn main() {
    let pair = [10, 32]
    let add = |i: int| pair[0] + pair[i]
    assert(add(1) == 42)
    var n = 1
    let advance = |delta: int| { n += delta; return n }
    assert(advance(10) == 11)
    assert(advance(31) == 42)
}"#,
        ),
        Case::Success,
    );
}

#[test]
fn abandoned_temporaries() {
    qualify(
        stage1::check(
            r#"import std.sync.{Arc, Mutex}
struct Token { name: Text, log: Arc[Mutex[TextBuilder]] }
impl Drop for Token {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(lk) = m.try_lock() {
                var guard = take lk
                with mut out = guard.access() { print(self.name.str(), to: mut out) catch _ => trap() }
            }
        }
    }
}
fn log_str(log: Arc[Mutex[TextBuilder]], s: Str) {
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with mut out = guard.access() { print(s, to: mut out) catch _ => trap() }
        }
    }
}
fn token(log: Arc[Mutex[TextBuilder]], s: Str) -> Token { return Token { name: text(s) catch _ => trap(), log: log.share() } }
fn failer() -> ! int { fail 9 }
fn discard(take t: Token, n: int) { assert(n == 0) }
fn exercise(log: Arc[Mutex[TextBuilder]]) -> ! int {
    let lexical = token(log, "lexical")
    defer { log_str(log, "defer") }
    let _ = token(log, "wildcard")
    discard(token(log, "arg"), { failer()?; 0 })
}
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => trap()
    exercise(log) catch e => assert(e == 9)
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with out = guard.inspect() { print(out.str(), end: "") catch _ => trap() }
        }
    }
}"#,
        ),
        Case::Output(b"wildcard\narg\ndefer\nlexical\n"),
    );
}

#[test]
fn full_expression_and_guard_owners() {
    qualify(
        stage1::check(
            r#"import std.sync.{Arc, Mutex}
struct Token { name: Text, log: Arc[Mutex[TextBuilder]] }
impl Drop for Token {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(lk) = m.try_lock() {
                var guard = take lk
                with mut out = guard.access() { print(self.name.str(), to: mut out) catch _ => trap() }
            }
        }
    }
}
fn log_str(log: Arc[Mutex[TextBuilder]], s: Str) {
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with mut out = guard.access() { print(s, to: mut out) catch _ => trap() }
        }
    }
}
fn token(log: Arc[Mutex[TextBuilder]], s: Str) -> Token { return Token { name: text(s) catch _ => trap(), log: log.share() } }
fn label(t: Token) -> Str from t { return t.name.str() }
fn failer() -> ! int { fail 9 }
fn exercise(log: Arc[Mutex[TextBuilder]]) -> ! int {
    log_str(log, label(token(log, "view")))
    match token(log, "guard") {
        _ if { failer()?; true } => {},
        _ => {},
    }
}
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => trap()
    exercise(log) catch e => assert(e == 9)
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with out = guard.inspect() { print(out.str(), end: "") catch _ => trap() }
        }
    }
}"#,
        ),
        Case::Output(b"view\nview\nguard\n"),
    );
}

#[test]
fn accessor_argument_survives_early_return() {
    qualify(
        stage1::check(
            r#"import std.sync.{Arc, Mutex}
struct Token { name: Text, log: Arc[Mutex[TextBuilder]] }
impl Drop for Token {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(lk) = m.try_lock() {
                var guard = take lk
                with mut out = guard.access() { print(self.name.str(), to: mut out) catch _ => trap() }
            }
        }
    }
}
fn log_str(log: Arc[Mutex[TextBuilder]], s: Str) {
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with mut out = guard.access() { print(s, to: mut out) catch _ => trap() }
        }
    }
}
fn token(log: Arc[Mutex[TextBuilder]], s: Str) -> Token { return Token { name: text(s) catch _ => trap(), log: log.share() } }
struct Cell { n: int }
impl Cell {
    accessor always value(mut self, t: Token) -> mut int {
        defer {
            log_str(t.log, "resume")
            log_str(t.log, t.name.str())
        }
        yield mut self.n
    }
}
fn read(mut c: Cell, log: Arc[Mutex[TextBuilder]]) -> int {
    defer { log_str(log, "outer") }
    with mut x = c.value(token(log, "argument")) {
        let inner = token(log, "body")
        return x
    }
}
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => trap()
    {
        var c = Cell { n: 1 }
        assert(read(mut c, log) == 1)
    }
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with out = guard.inspect() { print(out.str(), end: "") catch _ => trap() }
        }
    }
}"#,
        ),
        Case::Output(b"body\nresume\nargument\nargument\nouter\n"),
    );
}

#[test]
fn catch_and_defer_temporary_owners() {
    qualify(
        stage1::check(
            r#"import std.sync.{Arc, Mutex}
struct Token { n: int, log: Arc[Mutex[TextBuilder]] }
impl Drop for Token {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(lk) = m.try_lock() {
                var guard = take lk
                with mut out = guard.access() { print(if self.n == 1 { "catch" } else { "defer" }, to: mut out) catch _ => trap() }
            }
        }
    }
}
fn log_str(log: Arc[Mutex[TextBuilder]], s: Str) {
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with mut out = guard.access() { print(s, to: mut out) catch _ => trap() }
        }
    }
}
fn observe(t: Token) { log_str(t.log, "read") }
fn recover(t: Token) -> int { observe(t); return t.n }
fn failer() -> int ! int { fail 9 }
fn body(log: Arc[Mutex[TextBuilder]], n: int) { assert(n == 1); log_str(log, "body") }
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => trap()
    {
        defer { log_str(log, "end") }
        defer observe(Token { n: 2, log: log.share() })
        body(log, failer() catch _ => recover(Token { n: 1, log: log.share() }))
    }
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with out = guard.inspect() { print(out.str(), end: "") catch _ => trap() }
        }
    }
}"#,
        ),
        Case::Output(b"read\ncatch\nbody\nread\ndefer\nend\n"),
    );
}

#[test]
fn fresh_mutable_argument() {
    qualify(
        stage1::check(stage1::FRESH_MUT),
        Case::Output(b"1\n2\ndone\n"),
    );
}

#[test]
fn report_precedes_trapping_drop() {
    qualify(
        stage1::check(
            r#"struct Problem { pub code: int }
impl Drop for Problem { fn drop(mut self) { trap() } }
fn bad() -> ! Problem { fail Problem { code: 7 } }
fn main() { bad()? }"#,
        ),
        Case::ReportedTrap(b"Problem { code: 7 }\n"),
    );
}

#[test]
fn report_error() {
    for header in ["", " -> ! int"] {
        qualify(
            stage1::check(&format!(
                "fn failer() -> ! int {{ fail 9 }}\nfn main(){header} {{ failer()? }}"
            )),
            Case::Error(b"9\n"),
        );
    }
}

#[test]
fn array_to_mutable_span() {
    qualify(stage1::check(stage1::MUT_SPAN), Case::Success);
}

#[test]
fn temporary_span() {
    qualify(stage1::check(stage1::SPAN), Case::Success);
}
#[test]
fn pending_cleanup_accessor() {
    qualify(stage1::check(stage1::DEFER_PICK), Case::Success);
}
#[test]
fn nested_pattern() {
    qualify(stage1::check(stage1::PATTERN), Case::Success);
}
#[test]
fn mutable_gpu_span() {
    qualify(stage1::check(stage1::MUT_GPU), Case::Success);
}
#[test]
fn linear_task_cancellation() {
    stage1::deep_fixture(|| {
        for n in [2, 4, 8, 16] {
            let ir = qualify(stage1::check(&stage1::task_exits(n)), Case::Success);
            assert_eq!(ir.matches("call void @__vero_scope_cancel(").count(), n);
        }
    });
}

#[test]
fn checked_arithmetic() {
    for (expr, case) in [
        ("(-9223372036854775807 - 1) % -1", Case::Success),
        ("1 >> -1", Case::Trap("shift count out of bounds")),
        ("1 << 63", Case::Trap("left shift overflow")),
        ("9223372036854775807 + 1", Case::Trap("integer overflow")),
    ] {
        qualify(
            stage1::check(&format!("fn main() {{ assert(({expr}) == 0) }}")),
            case,
        );
    }
}

#[test]
fn indirect_read_forwarded_view() {
    qualify(
        stage1::check(
            r#"struct Packet { data: Array[u8, 8] }
fn bytes(p: Packet) -> view [u8] from p { return p.data[..] }
fn forward(p: Packet) -> view [u8] from p { return bytes(p) }
fn main() {
    let p = Packet { data: [1u8, 2, 3, 4, 5, 6, 7, 8] }
    let xs = forward(p)
    assert(xs.len() == 8 and xs[0] == 1 and xs[7] == 8)
}"#,
        ),
        Case::Success,
    );
}

#[test]
fn indirect_read_inline_atomic() {
    qualify(
        stage1::check(
            r#"import std.sync.Atomic
struct Counter { n: Atomic[int] }
fn bump(c: Counter) { assert(c.n.fetch_add(2) == 40) }
fn main() {
    let c = Counter { n: Atomic.new(40) }
    bump(c)
    assert(c.n.load() == 42)
}"#,
        ),
        Case::Success,
    );
}

#[test]
fn nested_accessor_yielding_fallback() {
    qualify(stage1::check(stage1::FALLBACK), Case::Success);
}

#[test]
fn nested_accessor_yielding_only_in_else() {
    qualify(stage1::check(stage1::ELSE_ONLY_FALLBACK), Case::Success);
}

#[test]
fn tagged_empty_return() {
    qualify(
        stage1::check(
            r#"struct Cell { n: int }
impl Cell {
    accessor always value(mut self) -> mut int {
        defer { self.n += 1 }
        yield mut self.n
    }
}
fn read(mut c: Cell, early: bool) -> Array[u8, 0] {
    with mut v = c.value() {
        if early { return [0u8; 0] }
        v += 10
    }
    return [0u8; 0]
}
fn main() {
    var c = Cell { n: 1 }
    assert(read(mut c, true).len() == 0 and c.n == 2)
    assert(read(mut c, false).len() == 0 and c.n == 13)
}"#,
        ),
        Case::Success,
    );
}

#[test]
fn lane_receiver_traps_first() {
    qualify(
        stage1::check(
            r#"import std.simd.Simd
fn update(i: int, divisor: int) {
    var rows = [Simd.[int, 2].splat(0); 1]
    let lane = Index.[2].new(0).or_trap()
    rows[i] = rows[i].replace(lane, 1 / divisor)
}
fn main() { update(1, 0) }"#,
        ),
        Case::Trap("index out of bounds"),
    );
}

#[test]
fn same_width_widen() {
    qualify(
        stage1::check(
            r#"import std.simd.Simd
fn main() {
    let lane = Index.[2].new(1).or_trap()
    assert(Simd.[int, 2].splat(-3).widen.[i64]().extract(lane) == -3)
    assert(Simd.[uint, 2].splat(5).widen.[u64]().extract(lane) == 5)
}"#,
        ),
        Case::Success,
    );
}

#[test]
fn assignment_order() {
    qualify(
        stage1::check(
            r#"fn bump(mut i: int) -> int { i += 1; return i }
fn main() {
    var i = 0
    var xs = [0, 0, 0]
    xs[bump(mut i)] = bump(mut i)
    assert(xs[2] == 1 and i == 2)
}"#,
        ),
        Case::Success,
    );
    qualify(
        stage1::check(
            r#"fn bump() -> int { trap() }
fn oob() -> int { return 2 }
fn main() {
    var xs = [0, 0]
    xs[oob()] += bump()
}"#,
        ),
        Case::Trap("index out of bounds"),
    );
}
