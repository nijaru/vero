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
struct Token { id: int }
impl Drop for Token { fn drop(mut self) { print(self.id) catch _ => assert(false) } }
fn make(id: int) -> Token { print(id) catch _ => assert(false); Token { id } }
fn consume(take _: Token, take _: Token) { print(0) catch _ => assert(false) }
fn apply(f: (_: int, _: int) -> int) -> int { f(1, 2) }
fn main() {
    let _count = 3
    assert(apply(|_, _| _count) == 3)
    consume(make(1), make(2))
}
"#,
    );
    let out = vero(&dir, "run");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"1\n2\n0\n2\n1\n");
    for source in [
        "fn f(_: int) -> int { _ }",
        "fn f() { let g = |_: int| _ }",
        "fn f(_: int) {}\nfn main() { f(_: 1) }",
        "fn f(_: Str) -> Str from _ { \"\" }",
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
fn mark(mut order: int, n: int) -> int { order = order * 10 + n; n }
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
    var v = Simd[i32, 4].splat(value: 1)
    let i = Index[4].new(i: 2).or_trap()
    v = v.replace(value: 7, lane: i)
    assert(v.extract(lane: i) == 7)
    var xs = List.from(items: [2, 1])?
    xs.push(item: 3)?
    xs.sort(by: |a, b| a.cmp(other: b))?
    xs.sort_unstable(by: |a, b| a.cmp(b))
    assert(xs.sort(by: |a, b| a.cmp(b)).is_ok())
    assert(xs.span().try_slice(range: 0..1).is_ok())
    assert(xs.contains(target: 1))
    var m = Map[int, int].new()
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
import std.collections.Each
fn consume(xs: some Each[int]) -> int { xs.fold(0, |s, x| s + x) }
fn selected(xs: Span[int]) -> opaque Each[int] from xs {
    xs.filter(|x| x > 1).map(|x| x + 1)
}
fn sum(xs: some Each[int], f: (int) -> int) -> int {
    let pipeline = xs.filter(pred: |x| x > 0).map(f: f)
    consume(pipeline)
}
fn first(xs: some Each[int]) -> int {
    for v in xs.map(|x| x * 2) { return v }
    -1
}
fn main() {
    let xs = [-1, 0, 2, 3, 4]
    let factor = 2
    assert(xs.filter(|x| x > 0).map(|x| x * 2).fold(0, |s, x| s + x) == 18)
    assert(sum(xs, |x| x * factor) == 18)
    assert(consume(selected(xs)) == 12)
    assert(first(3..) == 6)
    var calls = 0
    var total = 0
    for v in xs.filter(|x| x > 0).map(|x| { calls += 1; x * 2 }) {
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
struct Cursor { next: int }
impl Pull[int, int] for Cursor {
    fn next(mut self) -> int? ! int {
        if self.next == 5 { fail 77 }
        let n = self.next
        self.next += 1
        Some(n)
    }
}
"#;

#[test]
fn stream_adapters_drop_moved_fresh_and_unvisited_sources_once() {
    let source = [
        CURSOR,
        r#"
impl Drop for Cursor { fn drop(mut self) { print(self.next) catch _ => assert(false) } }
fn main() {
    let cursor = Cursor { next: 0 }
    var taken = (take cursor).filter(|n| n > 0).map(|n| n * 2)
    let Ok(Some(2)) = taken.find_map(|n| Some(n)) else { assert(false); return }
    drop(take taken)
    let Ok(true) = Cursor { next: 0 }.map(|n| n + 1).any(|n| n == 4) else { assert(false); return }
    let unused = Cursor { next: 0 }.filter(|_| true)
}
"#,
    ]
    .concat();
    let out = vero(&project(&source), "run");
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
fn over(n: int) -> pure (int) -> bool { own |x| x > n }
fn main() {
    let keep = over(1)
    let xs = [1, 2, 3]
    let replay = xs.filter(keep).map(|x| x * 2)
    assert(replay.fold(0, |a, x| a + x) == 10)
    var cursor = Cursor { next: 0 }
    var forward = cursor.filter(keep).map(|x| x * 2)
    let Ok(Some(4)) = forward.find_map(|x| Some(x)) else { assert(false); return }
    assert(replay.fold(0, |a, x| a + x) == 10)
    let Ok(Some(6)) = forward.find_map(|x| Some(x)) else { assert(false); return }
    drop(take forward)
    assert(cursor.next == 4)
    let Err(77) = cursor.map(|x| x + 1).fold(0, |a, x| a + x) else { assert(false); return }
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
    let mlir = vero::backend::emit_mlir(&checked, &sources).unwrap();
    assert!(mlir.contains("llvm.call @vero_fn_"));
    for token in ["llvm.call %", "malloc", "calloc", "realloc", "__vero_alloc"] {
        assert!(!mlir.contains(token), "unexpected {token}");
    }
}

#[test]
fn imported_adapters_specialize_for_each_callers_callback() {
    let dir = project(
        r#"import std.collections.Each
import .stats.{positives, apply, sizes}
fn main() {
    let xs = [-2, 3, 4]
    let ys = positives(xs)
    let n = 2
    assert(apply(ys, |x| x * n) == 28)
    assert(apply(ys, |x| x + 2) == 18)
    assert(apply(xs, |x| x + 1) == 8)
    let words = List.of(text("four")?, text("two")?)?
    assert(consume(sizes(words.span())) == 7)
    let lengths = sizes(take words)
    assert(consume(lengths) == 7)
    assert(consume(lengths) == 7)
}
fn consume(xs: some Each[int]) -> int {
    xs.fold(0, |total, n| total + n)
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
        r#"import std.collections.Each
pub fn sizes(take xs: some Each[Text]) -> opaque Each[int] from value xs {
    (take xs).map(|s| s.len())
}
pub fn positives(xs: Span[int]) -> opaque Each[int] from xs {
    xs.filter(|n| n > 0).map(|n| n * 2)
}
pub fn apply(xs: some Each[int], f: (int) -> int) -> int {
    xs.map(f).fold(0, |s, x| s + x)
}"#,
    )
    .unwrap();
    run(&dir);

    // A generic result can carry a caller's adapter, not extend its callback's life.
    fs::write(
        dir.path().join("main.vro"),
        r#"import .stats.sizes
import std.collections.Each
fn bad(xs: Span[Text], pred: (Text) -> bool) -> opaque Each[int] from xs, pred {
    sizes(xs.filter(pred))
}
fn main() {}
"#,
    )
    .unwrap();
    let out = vero(&dir, "check");
    let error = String::from_utf8(out.stderr).unwrap();
    assert!(!out.status.success());
    assert!(
        error.contains("scoped traversal adapter cannot escape"),
        "{error}"
    );
    assert!(
        error.contains("adapter borrows this call's storage here"),
        "{error}"
    );
}

#[test]
fn stop_precedes_producer_failure_and_mapped_owners_live_through_visits() {
    run(&project(
        r#"
import std.collections.{Each, Control}
struct Input {}
impl Each[int, int] for Input {
    fn each(self, visit) -> ! int {
        if let .Stop = visit(1) { return }
        if let .Stop = visit(2) { return }
        fail 77
    }
}
fn first(input: Input) -> int ! int {
    for x in input.filter(|n| n > 1).map(|n| n + 4) { return x }?
    0
}
fn main() {
    let input = Input {}
    let Ok(6) = first(input) else { assert(false); return }
    let Err(77) = input.map(|x| x * 2).fold(0, |a,x| a + x) else { assert(false); return }
    let p = List.of(text("a")?, text("bbb")?)?.filter(|s| s.len() > 1).map(|s| s.str())
    for s in p { assert(s == "bbb") }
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
    let parts = s.lines().map(|line| line.slice(1..))
    assert(parts.fold(0, |n, p| n + p.len()) == 4)
    assert(parts.fold(0, |n, p| n + p.len()) == 4)
}
"#,
    ));
    reject(
        "import std.collections.Each\nfn bad(xs: Span[int], f: (int) -> int) -> opaque Each[int] from xs, f { xs.map(f) }\nfn main() {}",
        "scoped traversal adapter cannot escape",
    );
    reject(
        "fn main() { var xs = List.of(1)?; let p = xs.filter(|x| true); xs.push(2)?; for x in p {} }",
        "live loan",
    );
    reject(
        "fn main() { var xs = List.of(1)?; let p = (take xs).map(|n| n); xs.clear(); for n in p {} }",
        "moved or partially moved",
    );
    reject(
        r#"import std.collections.Each
fn forward(take xs: some Each[int]) -> opaque Each[int] from value xs {
    (take xs).map(|n| n)
}
fn main() { var xs = List.of(1)?; let p = forward(xs.span()); xs.clear(); for n in p {} }"#,
        "live loan",
    );
    reject(
        "fn main() { var s = \"\"; for x in \"a\".lines().map(|line| line) { s = x }; print(s) catch _ => assert(false) }",
        "escape",
    );
}

#[test]
fn declaration_recovery_keeps_offsets_and_live_navigation() {
    let source = "fn bad() { let x = }\nfn good() -> int { 42 }\nfn also_bad() { let y = }\nfn main() { assert(good() == 42) }\n";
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
        } else if module == "io" {
            expected.extend([
                "read_exact",
                "write_all_progress",
                "ReadExactError",
                "ProgressError",
            ]);
        }
        assert_eq!(labels, expected, "std.{module}");
    }
    client.finish();
}
