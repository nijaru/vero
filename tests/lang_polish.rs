use serde_json::json;
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Output};
use vero::diag::{FileId, SourceMap};
use vero::util::TempDir;

#[path = "support/lsp.rs"]
mod lsp;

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

fn run(dir: &TempDir) {
    let out = vero(dir, "run");
    assert!(out.status.success(), "{out:?}");
}

fn reject(source: &str, reason: &str) {
    let out = vero(&project(source), "check");
    assert!(
        !out.status.success() && String::from_utf8_lossy(&out.stderr).contains(reason),
        "{out:?}"
    );
}

#[test]
fn discarded_parameters_keep_argument_order_and_ownership_but_bind_no_name() {
    let dir = project(
        r#"
import std.sync.{Arc, Mutex}
struct Token { id: int, log: Arc[Mutex[TextBuilder]] }
impl Drop for Token {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(lk) = m.try_lock() {
                var guard = take lk
                with mut out = guard.access() { print(self.id, to: mut out) catch _ => assert(false) }
            }
        }
    }
}
fn log_int(log: Arc[Mutex[TextBuilder]], n: int) {
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with mut out = guard.access() { print(n, to: mut out) catch _ => assert(false) }
        }
    }
}
fn make(log: Arc[Mutex[TextBuilder]], id: int) -> Token { log_int(log, id); return Token { id, log: log.share() } }
fn consume(log: Arc[Mutex[TextBuilder]], take _: Token, take _: Token) { log_int(log, 0) }
fn apply(f: (_: int, _: int) -> int) -> int { return f(1, 2) }
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => { assert(false); return }
    {
        let _count = 3
        assert(apply(|_, _| _count) == 3)
        consume(log, make(log, 1), make(log, 2))
    }
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with out = guard.inspect() { print(out.str(), end: "") catch _ => assert(false) }
        }
    }
}
"#,
    );
    let out = vero(&dir, "run");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"1\n2\n0\n2\n1\n");
    for source in [
        "fn f(_: int) -> int { return _ }",
        "fn f() { let g = |_: int| _ }",
        "fn f(_: int) {}\nfn main() { f(_: 1) }",
        "fn f(_: Str) -> Str from _ { return \"\" }",
    ] {
        reject(source, "`_` discards a binding");
    }
    reject("fn f(x: int, x: int) {}", "duplicate parameter");
    reject(
        "fn f() { let g = |x: int, x: int| x }",
        "duplicate closure parameter",
    );
}

#[test]
fn intrinsic_labels_bind_operands_without_reordering_effects() {
    run(&project(
        r#"
import std.math
import std.simd.Simd
fn mark(mut order: int, n: int) -> int { order = order * 10 + n; return n }
fn main() {
    let Ok(3) = int.parse(s: "3") else { assert(false); return }
    let Ok(31) = int.parse(radix: 16, s: "1f") else { assert(false); return }
    assert(f64.parse(s: "1.5").is_ok())
    assert(1.wrapping_add(other: 2) == 3)
    assert(1.wrapping_shl(count: 2) == 4)
    assert(1.saturating_add(other: 2) == 3)
    assert(1.try_mul(other: 2).is_ok())
    assert("abc".slice(range: 0..1) == "a")
    assert(123.to_text(radix: 10)?.str() == "123")
    assert(math.sqrt(x: 9.0) == 3.0)
    var order = 0
    assert(math.clamp(hi: mark(mut order, 4), x: mark(mut order, 9), lo: mark(mut order, 2)) == 4)
    assert(order == 492)
    assert(2.0.mul_add(b: 1.0, a: 3.0) == 7.0)
    var v = Simd.[i32, 4].splat(value: 1)
    let i = Index.[4].new(i: 2).or_trap()
    v = v.replace(value: 7, lane: i)
    assert(v.extract(lane: i) == 7)
    var xs = List.from(items: [2, 1])?
    xs.push(item: 3)?
    xs.sort(by: |a, b| a.cmp(other: b))?
    xs.sort_unstable(by: |a, b| a.cmp(b))
    assert(xs.sort(by: |a, b| a.cmp(b)).is_ok())
    assert(xs[..].try_slice(range: 0..1).is_ok())
    assert(xs.contains(target: 1))
    var m = Map.[int, int].new()
    m.insert(key: 1, value: 2)?
    assert(m.get(key: 1) == Some(2))
}
"#,
    ));
    for (expr, reason) in [
        ("1.wrapping_add(rhs: 2)", "unknown parameter label rhs"),
        ("int.parse(s: \"3\", s: \"4\")", "parameter supplied twice"),
        ("math.pow(exponent: 2.0, 3.0)", "parameter supplied twice"),
        (
            "\"abc\".slice(bounds: 0..1)",
            "unknown parameter label bounds",
        ),
    ] {
        reject(
            &format!("import std.math\nfn main() {{ let _ = {expr} }}"),
            reason,
        );
    }
}

#[test]
fn filesystem_reports_the_host_error() {
    let dir = project(
        r#"
import std.fs
import std.fs.File
import std.io.IoError
fn main() -> ! IoError {
    let Err(.NotFound) = File.open("missing") else { assert(false); return }
    let Err(.NotFound) = fs.read("missing") else { assert(false); return }
    let Err(.NotFound) = fs.metadata("missing") else { assert(false); return }
    let Err(.NotFound) = fs.remove_file("missing") else { assert(false); return }
    let Err(.NotFound) = fs.remove_dir("missing") else { assert(false); return }
    let Err(.NotFound) = fs.rename("missing", "new") else { assert(false); return }
    let Err(.NotFound) = fs.write("missing/file", "text") else { assert(false); return }
    let Err(.AlreadyExists) = fs.create_dir(".") else { assert(false); return }
    let m = fs.metadata("main.vro")?
    assert(m.is_file and not m.is_dir and m.size > 0)
}
"#,
    );
    run(&dir);
    let path = dir.path().join("private");
    fs::write(&path, "").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    // A privileged test process may still open mode-000 files.
    if fs::File::open(&path).is_err_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied) {
        fs::write(
            dir.path().join("main.vro"),
            r#"import std.fs.File
fn main() {
    let Err(.PermissionDenied) = File.open("private") else { assert(false); return }
}"#,
        )
        .unwrap();
        run(&dir);
    }
    reject(
        "import std.fs.File\nfn main() { let _ = File.open_detailed(\"path\") }",
        "no such associated function",
    );
}

#[test]
fn adapters_specialize_and_forward_stop_without_allocating() {
    let dir = project(
        r#"
view struct Selected { xs: view [int], i: int }
impl Cursor[int] for Selected {
    fn next(mut self) -> int? {
        for self.i < self.xs.len() {
            let n = self.xs[self.i]
            self.i += 1
            if n > 1 { return Some(n + 1) }
        }
        return None
    }
}
fn consume(take xs: some Cursor[int]) -> int {
    var total = 0
    for n in take xs { total += n }
    return total
}
fn selected(xs: [int]) -> opaque Cursor[int] from xs { return Selected { xs, i: 0 } }
fn sum(xs: [int], f: (int) -> int) -> int {
    var result = 0
    for x in xs { if x > 0 { result += f(x) } }
    return result
}
fn first(start: int) -> int {
    for v in start.. { return v * 2 }
    return -1
}
fn main() {
    let xs = [-1, 0, 2, 3, 4]
    let factor = 2
    assert(sum(xs, |x| x * 2) == 18)
    assert(sum(xs, |x| x * factor) == 18)
    assert(consume(selected(xs)) == 12)
    assert(first(3) == 6)
    var calls = 0
    var total = 0
    let double = |x: int| { calls += 1; return x * 2 }
    for item in xs {
        if item <= 0 { continue }
        let v = double(item)
        total += v
        if v == 6 { break }
    }
    assert(calls == 2 and total == 10)
}
"#,
    );
    run(&dir);
    assert_static_traversal(&dir);
}

const CURSOR: &str = r#"
struct Numbers { next: int }
impl Cursor[Result[int, int]] for Numbers {
    fn next(mut self) -> Result[int, int]? {
        if self.next == 5 { return Some(Err(77)) }
        let n = self.next
        self.next += 1
        return Some(Ok(n))
    }
}
fn step(mut input: Numbers, keep: (int) -> bool) -> Result[int?, int] {
    for item in mut input {
        let n = item catch e => return Err(e)
        if keep(n) { return Ok(Some(n * 2)) }
    }
    return Ok(None)
}
"#;

#[test]
fn stream_adapters_drop_moved_fresh_and_unvisited_sources_once() {
    let source = r#"
import std.sync.{Arc, Mutex}
struct Numbers { next: int, log: Arc[Mutex[TextBuilder]] }
impl Cursor[Result[int, int]] for Numbers {
    fn next(mut self) -> Result[int, int]? {
        if self.next == 5 { return Some(Err(77)) }
        let n = self.next
        self.next += 1
        return Some(Ok(n))
    }
}
fn step(mut input: Numbers, keep: (int) -> bool) -> Result[int?, int] {
    for item in mut input {
        let n = item catch e => return Err(e)
        if keep(n) { return Ok(Some(n * 2)) }
    }
    return Ok(None)
}
impl Drop for Numbers {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(lk) = m.try_lock() {
                var guard = take lk
                with mut out = guard.access() { print(self.next, to: mut out) catch _ => assert(false) }
            }
        }
    }
}
struct Filter { source: Numbers }
impl Cursor[int] for Filter {
    fn next(mut self) -> int? { return step(mut self.source, |n| n > 0) catch _ => trap() }
}
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => { assert(false); return }
    {
        let cursor = Numbers { next: 0, log: log.share() }
        var taken = Filter { source: take cursor }
        let Some(2) = taken.next() else { assert(false); return }
        drop(take taken)
        var matched = false
        for item in (Numbers { next: 0, log: log.share() }) {
            let n = item?
            if n + 1 == 4 { matched = true; break }
        }
        assert(matched)
        let unused = Filter { source: Numbers { next: 0, log: log.share() } }
    }
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with out = guard.inspect() { print(out.str(), end: "") catch _ => assert(false) }
        }
    }
}
"#;
    let out = vero(&project(source), "run");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"2\n4\n0\n");
    reject(
        &source.replace("drop(take taken)", "let _ = cursor.next"),
        "moved or partially moved",
    );
}

#[test]
fn stream_adapters_resume_without_upgrading_the_shared_predicate() {
    let source = [
        CURSOR,
        r#"
fn over(n: int) -> pure (int) -> bool { return own |x| x > n }
fn main() {
    let keep = over(1)
    let xs = [1, 2, 3]
    let replay = || {
        var total = 0
        for x in xs { if keep(x) { total += x * 2 } }
        return total
    }
    assert(replay() == 10)
    var cursor = Numbers { next: 0 }
    let forward = || step(mut cursor, keep)
    let Ok(Some(4)) = forward() else { assert(false); return }
    assert(replay() == 10)
    let Ok(Some(6)) = forward() else { assert(false); return }
    assert(cursor.next == 4)
    let finish = || -> Result[int, int] {
        var total = 0
        for item in mut cursor {
            let n = item catch e => return Err(e)
            total += n + 1
        }
        return Ok(total)
    }
    let Err(77) = finish() else { assert(false); return }
    assert(cursor.next == 5)
}
"#,
    ]
    .concat();
    let dir = project(&source);
    run(&dir);
    assert_static_traversal(&dir);
    for use_before_resume in ["let _ = cursor.next", "drop(take keep)"] {
        reject(
            &source.replace(
                "let Ok(Some(6))",
                &format!("{use_before_resume}; let Ok(Some(6))"),
            ),
            "live loan",
        );
    }
}

fn assert_static_traversal(dir: &TempDir) {
    let graph = vero::pkg::load(
        dir.path(),
        Some(&dir.path().join("main.vro")),
        None,
        vero::pkg::Target::host(),
        vero::pkg::Mode::Compile,
    )
    .unwrap();
    let mut sources = SourceMap::default();
    let hir = vero::hir::build(&graph, &mut sources).unwrap();
    let checked = vero::checked::check_package(&hir, &graph).unwrap();
    let ir = vero::backend::emit_llvm_ir(&checked, &sources).unwrap();
    assert!(!ir.lines().any(|l| l.contains("call ") && !l.contains('@')));
    assert!(
        ir.lines()
            .any(|l| l.contains("call ") && l.contains("@vero_fn_"))
    );
    for token in ["malloc", "calloc", "realloc", "__vero_alloc"] {
        assert!(!ir.contains(token), "unexpected {token}");
    }
}

#[test]
fn imported_adapters_specialize_for_each_callers_callback() {
    let dir = project(
        r#"import .stats.{positives, apply, sizes}
fn main() {
    let xs = [-2, 3, 4]
    let n = 2
    assert(apply(positives(xs), |x| x * n) == 28)
    assert(apply(positives(xs), |x| x + 2) == 18)
    assert(apply(positives([-2, 3]), |x| x + 2) == 8)
    assert(apply(positives([-2]), |x| x + 2) == 0)
    var words = List.[Text].new()
    words.push(text("four")?)?
    words.push(text("two")?)?
    assert(consume(sizes(words[..])) == 7)
    assert(apply(sizes(words[..]), |x| x + 1) == 9)
    let lengths = own || consume(sizes(words[..]))
    assert(lengths() == 7)
    assert(lengths() == 7)
}
fn consume(take xs: some Cursor[int]) -> int {
    var total = 0
    for n in take xs { total += n }
    return total
}"#,
    );
    fs::write(
        dir.path().join("vero.toml"),
        "[package]\nname = 'meter'\nroot = '.'\nentry = '.'\n",
    )
    .unwrap();
    fs::create_dir(dir.path().join("stats")).unwrap();
    fs::write(
        dir.path().join("stats/lib.vro"),
        r#"view struct Sizes { words: view [Text], i: int }
impl Cursor[int] for Sizes {
    fn next(mut self) -> int? {
        if self.i == self.words.len() { return None }
        let n = self.words[self.i].len()
        self.i += 1
        return Some(n)
    }
}
pub fn sizes(xs: [Text]) -> opaque Cursor[int] from xs { return Sizes { words: xs, i: 0 } }
view struct Positives { xs: view [int], i: int }
impl Cursor[int] for Positives {
    fn next(mut self) -> int? {
        for self.i < self.xs.len() {
            let x = self.xs[self.i]
            self.i += 1
            if x > 0 { return Some(x * 2) }
        }
        return None
    }
}
pub fn positives(xs: [int]) -> opaque Cursor[int] from xs { return Positives { xs, i: 0 } }
pub fn apply(take xs: some Cursor[int], f: (int) -> int) -> int {
    var sum = 0
    for x in take xs { sum += f(x) }
    return sum
}"#,
    )
    .unwrap();
    run(&dir);

    // A generic result can carry a caller's adapter, not extend its callback's life.
    fs::write(
        dir.path().join("main.vro"),
        r#"import .stats.sizes
fn bad(xs: [Text], pred: (Text) -> bool) -> () -> int {
    return own || if pred(xs[0]) { 1 } else { 0 }
}
fn main() {}
"#,
    )
    .unwrap();
    let out = vero(&dir, "check");
    let error = String::from_utf8(out.stderr).unwrap();
    assert!(!out.status.success());
    assert!(
        error.contains("owned closure cannot capture a scoped callable"),
        "{error}"
    );
    assert!(error.contains("pred(xs[0])"), "{error}");
}

#[test]
fn loops_select_cursor_even_with_unrelated_next_methods() {
    let dir = project(
        r#"import .consumer.first
struct Scan { pos: int }
impl Scan { fn next(mut self) -> int? { trap() } }
impl Cursor[Result[int, int]] for Scan {
    fn next(mut self) -> Result[int, int]? {
        self.pos += 1
        if self.pos == 2 { return Some(Err(2)) }
        return Some(Ok(self.pos))
    }
}
trait Stream: Cursor[Result[int, int]] { fn next(mut self) -> int? }
impl Stream for Scan { fn next(mut self) -> int? { trap() } }
fn erased(mut scan: dyn Stream) -> int {
    for item in mut scan { return item catch _ => trap() }
    trap()
}
fn main() {
    var scan = Scan { pos: 0 }
    for item in mut scan {
        let Ok(n) = item else { trap() }
        assert(n == 1)
        break
    }
    let Err(e) = first(mut scan) else { trap() }
    assert(e == 2)
    assert(erased(mut scan) == 3)
    assert(scan.pos == 3)
}
"#,
    );
    fs::write(
        dir.path().join("vero.toml"),
        "[package]\nname = 'steps'\nroot = '.'\nentry = '.'\n",
    )
    .unwrap();
    fs::create_dir(dir.path().join("consumer")).unwrap();
    fs::write(
        dir.path().join("consumer/lib.vro"),
        r#"pub fn first[C: Cursor[Result[int, int]]](mut scan: C) -> Result[int, int] {
    for item in mut scan { return item }
    trap()
}
"#,
    )
    .unwrap();
    run(&dir);
}

#[test]
fn stop_precedes_producer_failure_and_mapped_owners_live_through_visits() {
    run(&project(
        r#"
struct Input { n: int }
impl Cursor[Result[int, int]] for Input {
    fn next(mut self) -> Result[int, int]? {
        self.n += 1
        if self.n > 2 { return Some(Err(77)) }
        return Some(Ok(self.n))
    }
}
fn first(mut input: Input) -> int ! int {
    for item in mut input { let n = item?; if n > 1 { return n + 4 } }
    return 0
}
fn sum(take input: Input) -> int ! int {
    var total = 0
    for item in take input { total += item? * 2 }
    return total
}
fn main() {
    var input = Input { n: 0 }
    let Ok(6) = first(mut input) else { assert(false); return }
    assert(input.n == 2)
    let Err(77) = sum(Input { n: 0 }) else { assert(false); return }
    var words = List.[Text].new()
    words.push(text("a")?)?
    words.push(text("bbb")?)?
    for s in take words { if s.len() > 1 { assert(s.str() == "bbb") } }
}
"#,
    ));
}

#[test]
fn adapters_preserve_source_and_visit_loans() {
    run(&project(
        r#"
fn main() {
    let s = "abc\ndef"
    let total = || {
        var length = 0
        for line in s.lines() { length += line.slice(1..).len() }
        return length
    }
    assert(total() == 4)
    assert(total() == 4)
}
"#,
    ));
    reject(
        "fn bad(f: (int) -> int) -> (int) -> int { return own |n| f(n) }\nfn main() {}",
        "owned closure cannot capture a scoped callable",
    );
    reject(
        "fn main() { var xs = List.from([1])?; let p = xs[..].chunks(1); xs.push(2)?; for x in take p {} }",
        "live loan",
    );
    reject(
        "fn main() { var xs = List.from([1])?; let p = take xs; xs.clear(); for n in p {} }",
        "moved or partially moved",
    );
    reject(
        r#"fn forward(take xs: some Cursor[view [int]]) -> opaque Cursor[view [int]] from value xs {
    return take xs
}
fn main() { var xs = List.from([1])?; let p = forward(xs[..].chunks(1)); xs.clear(); for n in take p {} }"#,
        "live loan",
    );
    reject(
        "fn main() { var s = \"\"; for x in \"a\".lines() { s = x }; print(s) catch _ => assert(false) }",
        "access conflicts with a live loan",
    );
}

#[test]
fn declaration_recovery_keeps_offsets_and_live_navigation() {
    let source = "fn bad() { let x = }\nfn good() -> int { return 42 }\nfn also_bad() { let y = }\nfn main() { assert(good() == 42) }\n";
    let nested =
        "impl Foo { fn bad() { let x = }\nfn member() {} }\nfn broken() {\nfn survivor() {}";
    let (ast, errors) = vero::syntax::ast::File::parse_recovering(nested, FileId(0)).unwrap();
    assert_eq!(errors.len(), 2);
    assert_eq!(ast.declarations.len(), 1);
    assert_eq!(
        ast.declarations[0].span.start as usize,
        nested.find("fn survivor").unwrap()
    );
    let (ast, errors) = vero::syntax::ast::File::parse_recovering(source, FileId(0)).unwrap();
    assert_eq!(errors.len(), 2);
    assert_eq!(ast.declarations.len(), 2);
    assert_eq!(
        vero::syntax::parse(source, FileId(0)).unwrap_err().primary,
        errors[0].primary
    );
    let dir = project(source);
    let uri = lsp::uri(&dir.path().join("main.vro"));
    let mut client = lsp::Client::launch(dir.path());
    client.open(&uri, source);
    let published = client.diagnostics(&uri);
    assert_eq!(
        published["diagnostics"].as_array().unwrap().len(),
        2,
        "{published}"
    );
    let pos = lsp::at(&uri, 3, 20);
    let location = client.request("textDocument/definition", pos.clone());
    assert_eq!(location["range"], lsp::range(1, 3, 7), "{location}");
    assert!(!client.request("textDocument/hover", pos).is_null());
    let symbols = client.request(
        "textDocument/documentSymbol",
        json!({"textDocument":{"uri":uri}}),
    );
    assert!(
        symbols
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["name"] == "good")
    );
    client.close(&uri);
    client.finish();
}

#[test]
fn completions_enumerate_checked_intrinsic_modules() {
    let dir = project("fn main() {}");
    let uri = lsp::uri(&dir.path().join("main.vro"));
    let mut client = lsp::Client::launch(dir.path());
    client.open(&uri, "fn main() {}");
    for (version, (&module, members)) in vero::checked::standard_library().iter().enumerate() {
        let text = format!("import std.{module} as lib\nfn main() {{ lib. }}\n");
        client.change(&uri, 2 + version as u64, &text);
        let result = client.request("textDocument/completion", lsp::at(&uri, 1, 16));
        let labels = result
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["label"].as_str().unwrap())
            .collect::<BTreeSet<_>>();
        let mut expected = members.keys().map(String::as_str).collect::<BTreeSet<_>>();
        if module == "prelude" {
            expected.extend(vero::checked::PRELUDE_TYPES);
        } else if module == "ops" {
            expected.insert("CloneError");
        } else if module == "compute" {
            expected.extend(["fill", "for_each_chunk", "reduce"]);
        } else if module == "io" {
            expected.extend([
                "read_exact",
                "read_exact_recover",
                "write_all_progress",
                "write_all_recover",
                "ReadExactError",
                "ProgressError",
            ]);
        }
        assert_eq!(labels, expected, "std.{module}");
    }
    client.finish();
}
