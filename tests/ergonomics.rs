use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use vero::util::TempDir;

fn fixture() -> TempDir {
    TempDir::new(&std::env::temp_dir()).unwrap()
}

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
    assert!(
        out.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn failure(out: Output, diagnostic: &str) {
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(diagnostic),
        "expected {diagnostic:?} in {stderr}"
    );
}

#[test]
fn generic_record_variants_infer_payloads_and_move_selected_fields() {
    let dir = fixture();
    let root = dir.path();
    fs::create_dir_all(root.join("src/model")).unwrap();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'entries'\nentry = 'src'\n",
    )
    .unwrap();
    fs::write(
        root.join("src/model/lib.vro"),
        r#"
pub enum Entry[T: Storable] { Pair { first: T, second: T }, Single(T) }
"#,
    )
    .unwrap();
    fs::write(
        root.join("src/main.vro"),
        r#"
import .model.Entry
import std.sync.{Arc, Mutex}
struct Item { id: int, log: Arc[Mutex[TextBuilder]] }
impl Drop for Item {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(lk) = m.try_lock() {
                var guard = take lk
                with mut out = guard.access() { print(self.id, to: mut out) catch _ => assert(false) }
            }
        }
    }
}
fn item(log: Arc[Mutex[TextBuilder]], id: int) -> Item { return Item { id, log: log.share() } }
fn stop() -> Item ! int { fail 7 }
fn interrupted(log: Arc[Mutex[TextBuilder]]) -> void ! int {
    var entries = List.[Entry[Item]].new()
    entries.push(.Pair { first: item(log, 4), second: item(log, 5) }) catch _ => fail 99
    entries.push(.Pair { second: item(log, 6), first: stop()? }) catch _ => fail 99
    entries.push(.Single(item(log, 8))) catch _ => fail 99
}
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => { assert(false); return }
    {
        var entries = List.[Entry[Item]].new()
        let pair = Entry.Pair { second: item(log, 2), first: item(log, 1) }
        entries.push(take pair)?
        entries.push(.Single(item(log, 3)))?
        for entry in take entries {
            match take entry {
                .Pair { first, .. } => assert(first.id == 1),
                .Single(value) => assert(value.id == 3),
            }
        }
        match interrupted(log) {
            .Err(code) => assert(code == 7),
            .Ok(_) => assert(false),
        }
    }
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with out = guard.inspect() { print(out.str(), end: "") catch _ => assert(false) }
        }
    }
}
"#,
    )
    .unwrap();
    success(vero(root, &["fmt"]));
    success(vero(root, &["fmt", "--check"]));
    success(vero(root, &["check"]));
    let output = success(vero(root, &["run"]));
    let mut drops: Vec<_> = output.lines().collect();
    drops.sort();
    assert_eq!(drops, ["1", "2", "3", "4", "5", "6"]);
}

#[test]
fn fallible_receiver_replacement_requires_an_owned_batch() {
    let dir = fixture();
    let root = dir.path();
    let program = r#"
struct Batch { text: Text }
fn update(take text: Text) -> Text ! int { fail 7 }
impl Batch {
    fn apply(mut self) -> ! int {
        self.text = update(take self.text)?
    }
}
fn main() {}
"#;
    source(root, program);
    let out = vero(root, &["check", "main.vro"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("parameter 'self' is declared here"),
        "{stderr}"
    );
    assert!(
        stderr.contains("must stay initialized even on failure"),
        "{stderr}"
    );
    failure(out, "V1002");
    source(root, &program.replace("mut self", "take self"));
    success(vero(root, &["check", "main.vro"]));
}

#[test]
fn variant_arguments_require_the_same_transfer_as_consuming_calls() {
    let dir = fixture();
    let root = dir.path();
    let program = r#"
import std.sync.{Arc, Mutex}
enum Problem[E] { Input(E), Pair(E, E) }
struct Fault { id: int, log: Arc[Mutex[TextBuilder]] }
impl Drop for Fault {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(lk) = m.try_lock() {
                var guard = take lk
                with mut out = guard.access() { print(self.id, to: mut out) catch _ => assert(false) }
            }
        }
    }
}
fn forward(take e: Fault) -> Fault { return e }
fn wrap[E](take e: E) -> Problem[E] { return .Input(take e) }
fn stop() -> Fault ! int { fail 7 }
fn interrupted(log: Arc[Mutex[TextBuilder]]) -> ! int {
    let e = Fault { id: 2, log: log.share() }
    let pair = Problem.Pair(take e, stop()?)
}
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => { assert(false); return }
    {
        let e = forward(Fault { id: 1, log: log.share() })
        let wrapped = wrap(take e)
        let code = 7
        let copy = Problem.Input(code)
        assert(code == 7)
        assert(interrupted(log).is_err())
    }
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with out = guard.inspect() { print(out.str(), end: "") catch _ => assert(false) }
        }
    }
}
"#;
    source(root, program);
    assert_eq!(success(vero(root, &["run", "main.vro"])), "2\n1\n");
    for expr in [
        "wrap(e)",
        "Problem.Input(e)",
        "Problem.[Fault].Input(e)",
        "Some((e))",
        "if true { Ok(e) } else { Err(0) }",
        "if true { Ok(0) } else { Err(e) }",
    ] {
        source(root, &program.replace("wrap(take e)", expr));
        failure(vero(root, &["check", "main.vro"]), "V1002");
    }
    source(root, &program.replace(".Input(take e)", ".Input(e)"));
    failure(vero(root, &["check", "main.vro"]), "V1002");
    source(
        root,
        &program.replace("wrap(take e)", "Some(take e); print(e.id)?"),
    );
    failure(vero(root, &["check", "main.vro"]), "V1001");
}

#[test]
fn branch_context_flows_back_without_reordering_effects() {
    let dir = fixture();
    let root = dir.path();
    source(
        root,
        r#"fn main() {
    var count = 0
    let skipped = if false { count += 10; None } else { Some(7) }
    let taken = match skipped {
        Some(x) if x == 7 => { count += 1; None },
        Some(x) => Some(x),
        None => Some(3),
    }
    assert(count == 1 and taken == None)
    let byte: u8 = 7
    let chosen = if let Some(flag) = Some(true) { assert(flag); 1 } else { byte }
    assert(chosen == 1u8)
    let numeric = match Some(byte) { None => 0, Some(value) => value }
    assert(numeric == byte)
    let nested = if true { Some(Some(1)) } else { Some(Some(byte)) }
    assert(nested == Some(Some(1u8)))
    let absent = if true { Some(None) } else { Some(Some(byte)) }
    assert(absent == Some(None))
    let inferred = match 1 { 0 => None, 1 => Some(3), _ => Some(byte) }
    assert(inferred == Some(3u8))
    let defaults = match 1 { 0 => None, 1 => Some(7), _ => None }
    assert(defaults == skipped)
    let reversed = if true { Some(7) } else { None }
    assert(reversed == skipped)
}"#,
    );
    success(vero(root, &["run", "main.vro"]));
    source(
        root,
        "fn main() { let b: u8 = 7; let x = if true { Some(256) } else { Some(b) } }",
    );
    failure(
        vero(root, &["check", "main.vro"]),
        "integer value is out of range",
    );
    for expr in [
        "if true { Some(None) } else { None }",
        "if true { None } else { None }",
        "match true { true => None, false => return }",
    ] {
        source(root, &format!("fn main() {{ let missing = {expr} }}"));
        failure(
            vero(root, &["check", "main.vro"]),
            "None requires a contextual",
        );
    }
}

#[test]
fn array_context_preserves_element_order_scope_and_ownership() {
    let dir = fixture();
    let root = dir.path();
    let program = r#"import std.sync.{Arc, Mutex}
struct Item { id: int, log: Arc[Mutex[TextBuilder]] }
impl Drop for Item {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(lk) = m.try_lock() {
                var guard = take lk
                with mut out = guard.access() { print(self.id, to: mut out) catch _ => assert(false) }
            }
        }
    }
}
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => { assert(false); return }
    {
        let empty = [None, Some(7)]
        let full = [Some(7), None]
        assert(empty[0] == full[1] and empty[1] == full[0])
        var trace = 0
        let byte: u8 = 7
        let row = [
            ({ trace = trace * 10 + 1; let flag = true; assert(flag); None }),
            { trace = trace * 10 + 2; Some(0) },
            { trace = trace * 10 + 3; Some(byte) },
            { trace = trace * 10 + 4; None },
        ]
        assert(trace == 1234)
        assert(row[0] == None and row[1] == Some(0u8))
        assert(row[2] == Some(byte) and row[3] == None)
        let deep = [Some(None), Some(Some(byte))]
        assert(deep[1] == Some(Some(byte)))
        let grid = [[None, None], [Some(0), None], [None, Some(byte)]]
        let reversed = [[None, Some(byte)], [Some(0), None], [None, None]]
        assert(grid[0][0] == reversed[2][0] and grid[2][1] == Some(byte))
        assert(grid[1][0] == Some(0u8))
        let cube = [[[None]], [[Some(7)]]]
        assert(cube[1][0][0] == Some(7))
        let typed: Array[int?, 2] = [None, None]
        assert(typed[0] == None)
        let item = Item { id: 7, log: log.share() }
        let owned = [None, Some(take item)]
        assert(owned.len() == 2)
    }
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with out = guard.inspect() { print(out.str(), end: "") catch _ => assert(false) }
        }
    }
}"#;
    source(root, program);
    assert_eq!(success(vero(root, &["run", "main.vro"])), "7\n");
    source(
        root,
        &program.replace("Some(take item)]", "Some(take item), Some(take item)]"),
    );
    failure(vero(root, &["check", "main.vro"]), "use of moved");
    for (expr, message) in [
        ("[None, None]", "None requires a contextual"),
        ("[[None], [None]]", "None requires a contextual"),
        (
            "[[None], [Some(7u8), None]]",
            "expected 2 array elements, found 1",
        ),
        (
            "[[Some(256)], [Some(7u8)]]",
            "integer value is out of range",
        ),
        ("[Some(256), Some(7u8)]", "integer value is out of range"),
        ("[None, Some(true), Some(7)]", "expected bool, found int"),
    ] {
        source(root, &format!("fn main() {{ let row = {expr} }}"));
        failure(vero(root, &["check", "main.vro"]), message);
    }
}

#[test]
fn tuple_fields_share_context_by_position_across_rows_and_arms() {
    let dir = fixture();
    let root = dir.path();
    source(
        root,
        r#"fn main() {
    var trace = 0
    let rows = [
        (None, { trace = trace * 10 + 1; 2u8 }),
        ({ trace = trace * 10 + 2; Some(7u8) }, 0),
    ]
    assert(trace == 12)
    let (reading, weight) = rows[1]
    assert(reading == Some(7u8) and weight == 0u8)
    let pair = if let Some(n) = reading { (Some(n), 2) } else { (None, 0u8) }
    let (a, b) = pair
    assert(a == reading and b == 2u8)
    let other = match reading {
        None => (None, 0u8),
        Some(x) => { let local = x; (Some(local), 2) },
    }
    let (c, d) = other
    assert(c == a and d == b)
}"#,
    );
    success(vero(root, &["run", "main.vro"]));
    for (expr, message) in [
        ("[(None, 0u8), (None, 2)]", "None requires a contextual"),
        (
            "[(None, 0u8), (Some(1u8), true)]",
            "expected u8, found bool",
        ),
        (
            "[(Some(256), 0u8), (Some(1u8), 2)]",
            "integer value is out of range",
        ),
        (
            "[(None, 0u8), (Some(7u8), 2, 3)]",
            "expected 2 tuple fields, found 3",
        ),
    ] {
        source(root, &format!("fn main() {{ let rows = {expr} }}"));
        failure(vero(root, &["check", "main.vro"]), message);
    }
}

#[test]
fn result_constructors_join_success_and_error_payloads_separately() {
    let dir = fixture();
    let root = dir.path();
    source(
        root,
        r#"fn read() -> u8 ! int { return 7 }
fn main() {
    var trace = 0
    let samples = [
        Ok({ trace += 1; 0 }),
        Err({ trace = trace * 10 + 2; 2 }),
        Ok({ trace = trace * 10 + 3; 7u8 }),
    ]
    assert(trace == 123)
    var total = 0
    for sample in samples {
        match sample {
            Ok(n) => { total += n.widen.[int]() },
            Err(code) => { total -= code },
        }
    }
    assert(total == 5)
    let first = if true { Err(2) } else { Ok(7u8) }
    let second = match first {
        Ok(n) => Err(n.widen.[int]()),
        Err(code) => { let n = code; Ok(n) },
    }
    assert(second == Ok(2))
    let mixed = [Err(2), Ok(0), read()]
    assert(mixed[2] == Ok(7u8))
    let nested = [Ok(None), Err(1), Ok(Some(7u8))]
    assert(nested[2] == Ok(Some(7u8)))
}"#,
    );
    success(vero(root, &["run", "main.vro"]));
    source(
        root,
        r#"fn Ok(n: int) -> int { return n }
fn Err(n: int) -> int { return -n }
fn main() { let xs = [Ok(7), Err(2)]; assert(xs[1] == -2) }"#,
    );
    success(vero(root, &["run", "main.vro"]));
    for (expr, message) in [
        ("[Ok(7), Ok(8)]", "cannot infer the error type of Result"),
        (
            "[Err(2), Err(3)]",
            "cannot infer the success type of Result",
        ),
        (
            "[Ok(None), Err(1)]",
            "cannot infer the success type of Result",
        ),
        ("[Ok(1u8), Err(true), Err(2)]", "expected bool, found int"),
        (
            "[Ok(256), Err(1), Ok(7u8)]",
            "integer value is out of range",
        ),
        ("[.Ok(7), .Err(1)]", "Ok requires a contextual enum"),
    ] {
        source(root, &format!("fn main() {{ let rows = {expr} }}"));
        failure(vero(root, &["check", "main.vro"]), message);
    }
}

#[test]
fn inference_and_coverage_errors_identify_the_conflicting_source() {
    let dir = fixture();
    let root = dir.path();
    for (program, message) in [
        (
            "enum Pair[T: Storable] { Both { a: T, b: T } }\nfn bad() { let _ = Pair.Both { b: 1, a: true } }",
            "expected int, found bool",
        ),
        (
            "enum Pair[T: Storable] { Both { a: T, b: T } }\nfn bad() { let _ = Pair.Both { b: \"one\", a: \"two\" } }",
            "type Str does not implement Storable",
        ),
        (
            "fn fold(xs: List[Text], seed: Str, step: (acc: Str, n: Text) -> Str from acc) {}\nfn bad(xs: List[Text], seed: Str) { fold(xs, seed, |acc, n| n.str()) }",
            "the callback signature does not allow its result to borrow from 'n'",
        ),
        (
            "fn pick(a: Str, take b: Str) -> Str { return b }",
            "include 'value b'",
        ),
        (
            "fn pick(a: Option[bool]) -> int { return match a { .None => 0, .Some(true) => 1 } }",
            "not all .Some cases are covered",
        ),
        (
            "fn bad[T: Clone](rows: List[T]) -> List[T] ! AllocationError { return rows.try_clone() catch .Storage(e) => fail e }",
            "non-exhaustive catch: not all .Item cases are covered",
        ),
        (
            "fn pick(a: u8) -> int { return match a { 0..10 => 0, 11..=255 => 1 } }",
            "missing 10",
        ),
    ] {
        source(root, &format!("{program}\nfn main() {{}}"));
        failure(vero(root, &["check", "main.vro"]), message);
    }
}

#[test]
fn contextual_names_survive_imports_bindings_tests_and_formatting() {
    let dir = fixture();
    let root = dir.path();
    fs::create_dir_all(root.join("src/helper")).unwrap();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'names'\nentry = 'src'\n",
    )
    .unwrap();
    fs::write(
        root.join("src/helper/lib.vro"),
        r#"
pub struct Item { pub read: int, pub test: int }
pub fn read(read item: Item) -> int { return item.read }
pub fn test(read: int, test: int) -> int { return read + test }
"#,
    )
    .unwrap();
    fs::write(
        root.join("src/main.vro"),
        r#"import .helper.{read, test, Item}
fn sum() -> int {
    let item = Item { read: 19, test: 23 }
    let (read, test) = (read(item), item.test)
    let n = test
    assert(n == 23)
    return read + test
}
fn main() { assert(test(sum(), 1) == 43) }
test "contextual names" { assert(sum() == 42) }
"#,
    )
    .unwrap();
    success(vero(root, &["check"]));
    success(vero(root, &["fmt"]));
    success(vero(root, &["fmt", "--check"]));
    success(vero(root, &["test"]));
    success(vero(root, &["run"]));
}

#[test]
fn explicit_conversions_check_once_and_wrap_affine_errors() {
    let dir = fixture();
    let root = dir.path();
    source(
        root,
        r#"
import std.sync.{Arc, Mutex}
struct Detail { id: int, log: Arc[Mutex[TextBuilder]] }
impl Drop for Detail {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(lk) = m.try_lock() {
                var guard = take lk
                with mut out = guard.access() { print(self.id, to: mut out) catch _ => assert(false) }
            }
        }
    }
}
fn log_str(log: Arc[Mutex[TextBuilder]], s: Str) {
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with mut out = guard.access() { print(s, to: mut out) catch _ => assert(false) }
        }
    }
}
impl Debug for Detail {
    fn debug[S: TextSink](self, mut sink: S) -> void ! S.Error { self.id.debug(mut sink)? }
}
@derive(Debug)
pub enum AppError[T] {
    Inner(T), Empty }
fn parse(log: Arc[Mutex[TextBuilder]]) -> int ! Detail { fail Detail { id: 71, log: log.share() } }
fn success() -> int ! Detail { return 2 }
fn run(log: Arc[Mutex[TextBuilder]]) -> int ! AppError[Detail] {
    defer log_str(log, "leaving")
    return parse(log) catch e => fail .Inner(take e)
}
fn explicit(log: Arc[Mutex[TextBuilder]]) -> Result[int, AppError[Detail]] { return Ok(parse(log) catch e => return Err(.Inner(take e))) }
fn declared[T](take source: Result[int, T]) -> int ! AppError[T] { return (take source) catch e => fail .Inner(take e) }
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => { assert(false); return }
    {
        let Err(.Inner(d)) = run(log) else { assert(false); return }
        assert(d.id == 71)
        drop(take d)
        let Err(.Inner(explicit_detail)) = explicit(log) else { assert(false); return }
        drop(take explicit_detail)
        let Err(.Inner(n)) = declared.[int](Err(9)) else { assert(false); return }
        assert(n == 9)
        let cb_log = log.share()
        let cb = own || -> Result[int, AppError[Detail]] { return parse(cb_log).map_err(AppError.[Detail].Inner) }
        let Err(.Inner(callback_detail)) = cb() else { assert(false); return }
        drop(take callback_detail)
    }
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with out = guard.inspect() { print(out.str(), end: "") catch _ => assert(false) }
        }
    }
}
test "fallible header maps errors explicitly" -> ! AppError[Detail] {
    let n = success() catch e => fail .Inner(take e)
    assert(n == 2)
}
"#,
    );
    success(vero(root, &["fmt", "main.vro"]));
    assert!(
        fs::read_to_string(root.join("main.vro"))
            .unwrap()
            .contains("Inner(T)")
    );
    success(vero(root, &["fmt", "--check", "main.vro"]));
    let api: Value =
        serde_json::from_str(&success(vero(root, &["inspect", "main.vro", "--api"]))).unwrap();
    assert!(
        api.to_string().contains("Inner") && !api.to_string().contains(r#""attributes":["from"]"#),
        "{api}"
    );
    assert_eq!(
        success(vero(root, &["run", "main.vro"])),
        "leaving\n71\n71\n71\n"
    );
    success(vero(root, &["test", "main.vro"]));

    // Shared binders cannot be solved independently for the two cases.
    source(
        root,
        "enum Disjoint[T] { A((T, int)), B((bool, T)) }\nfn main() {}",
    );
    success(vero(root, &["check", "main.vro"]));

    for (program, reason) in [
        // Neither shape nor uniqueness of a payload permits implicit conversion.
        (
            "enum Bad { Unit }\nfn bad() -> ! Bad { fail 1 }",
            "expected Bad",
        ),
        (
            "enum Bad { Pair(int, int) }\nfn bad() -> ! Bad { fail (1, 2) }",
            "expected Bad",
        ),
        (
            "enum Bad { Named { value: int } }\nfn bad() -> ! Bad { fail 1 }",
            "expected Bad",
        ),
        (
            "enum Bad { A(Array[int, const 1 + 1]), B(Array[int, 2]) }\nfn bad() -> ! Bad { fail [1, 2] }",
            "expected Bad",
        ),
        (
            "enum E[T, U] { A(T), B(U) }\nfn bad[T, U](take x: T) -> ! E[T, U] { fail take x }",
            "expected E",
        ),
        (
            "enum E[T] { Dynamic(T), Fixed(int) }\nfn bad[T]() -> ! E[T] { fail 1 }",
            "expected E",
        ),
        (
            "enum E[T] { A((T, int)), B((bool, int)) }\nfn bad[T]() -> ! E[T] { fail (true, 1) }",
            "expected E",
        ),
        (
            "trait Source { type Error }\nenum E[T: Source] { A(T.Error), B(int) }\nfn bad[T: Source]() -> ! E[T] { fail 1 }",
            "expected E",
        ),
        (
            "fn f() -> int ! int { fail 1 }\nfn g[E]() -> int ! E { f()? }",
            "cannot propagate int as E",
        ),
        (
            "fn read(x: int?) -> int { return x? }",
            "cannot propagate None without an Option return",
        ),
        (
            "import std.io.stdin\nfn scan() -> ! int { for step in stdin().lines() { let line = step?} }",
            "cannot propagate IoError as int",
        ),
        (
            "enum E { Wrap(int) }\nfn g() -> int ! E { fail 1 }",
            "expected E",
        ),
    ] {
        source(root, program);
        failure(vero(root, &["check", "main.vro"]), reason);
    }
}

#[test]
fn text_coercions_and_views_keep_their_backing() {
    let dir = fixture();
    let root = dir.path();
    source(
        root,
        r#"
fn borrow(text: Str) -> Str from text { return text }
fn read_owner(text: Text) -> Str from text { return borrow(text) }
fn main() {
    let owner = text(" xx,é\nzz ")?
    let tuple = (text("field")?,)
    let field: Str = tuple.0
    assert(field == "field")
    var builder = TextBuilder.new()
    builder.append("xx")?
    let xs: Str = builder
    assert(xs == "xx" and builder.str() == "xx")
    assert(owner.str() == read_owner(owner))
    assert(owner.starts_with(" ") and owner.ends_with(" ") and owner.contains(builder))
    assert(owner.trim() == "xx,é\nzz" and owner.trim(ascii: true) == owner.trim())
    let Some(prefix) = owner.strip_prefix(" ") else { assert(false); return }
    let Some(suffix) = owner.strip_suffix(" ") else { assert(false); return }
    assert(prefix == "xx,é\nzz " and suffix == " xx,é\nzz")
    let Some((a, b)) = owner.split_once(",") else { assert(false); return }
    assert(a == " xx" and b == "é\nzz ")
    var parts = 0
    for part in owner.split(",") { assert(part == a or part == b); parts += 1 }
    for line in owner.lines() { assert(not line.is_empty()); parts += 1 }
    assert(parts == 4 and owner.bytes()[0] == b' ' and a.bytes()[1] == b'x')
    assert(owner.slice(4..6) == "é")
    let Ok(accent) = owner.try_slice(4..6) else { assert(false); return }
    let Err(_) = owner.try_slice(4..5) else { assert(false); return }
    assert(accent == "é")
    assert(borrow(text("temporary")?) == "temporary")
}
"#,
    );
    success(vero(root, &["run", "main.vro"]));
    for body in [
        "let text = text(\"x\") catch _ => trap(); return text",
        "return text(\"x\") catch _ => trap()",
        "let b = TextBuilder.new(); return b",
        "let text = text(\"x\") catch _ => trap(); return borrow(text)",
        "let text = text(\"x\") catch _ => trap(); return text.trim()",
    ] {
        source(
            root,
            &format!(
                "fn borrow(s: Str) -> Str from s {{ return s }}\nfn escape() -> Str {{ {body} }}"
            ),
        );
        failure(vero(root, &["check", "main.vro"]), "backing");
    }
    source(
        root,
        r#"fn main() {
        var b = TextBuilder.new()
        let s: Str = b
        b.append("x")?
        assert(s == "")
    }"#,
    );
    failure(
        vero(root, &["check", "main.vro"]),
        "conflicts with a live loan",
    );
}

#[test]
fn bounded_files_and_printing() {
    let dir = fixture();
    let root = dir.path();
    fs::write(root.join("valid"), "é\n").unwrap();
    fs::write(root.join("bad"), [0xff]).unwrap();
    let large = fs::File::create(root.join("large")).unwrap();
    large.set_len(67_108_865).unwrap();
    source(
        root,
        r#"
import std.fs
import std.fs.{read_bytes, File}
fn main() {
    let Ok(bytes) = read_bytes("valid") else { assert(false); return }
    let Ok(bytes2) = read_bytes("valid", max_bytes: 3) else { assert(false); return }
    assert(bytes.len() == 3 and bytes2[1] == 169)
    let Err(.TooLarge) = read_bytes("valid", 2) else { assert(false); return }
    let Ok(text) = fs.read("valid") else { assert(false); return }
    let Ok(named) = fs.read(path: "valid", max_bytes: 3) else { assert(false); return }
    let Ok(positional) = fs.read("valid", 3) else { assert(false); return }
    assert(text == named and named == positional and text.str() == "é\n")
    let Err(.TooLarge) = fs.read("valid", max_bytes: 2) else { assert(false); return }
    let Err(.InvalidUtf8) = fs.read("bad") else { assert(false); return }
    let Err(.Argument) = fs.read("missing", -1) else { assert(false); return }
    let Err(.TooLarge) = fs.read("large") else { assert(false); return }
    let Err(.TooLarge) = read_bytes("large") else { assert(false); return }
    let Ok(large) = fs.read("large", max_bytes: 67108865) else { assert(false); return }
    assert(large.len() == 67108865)
    let Ok(file) = File.create("output") else { assert(false); return }
    var writer = take file
    let Ok(()) = print("file", to: mut writer) else { assert(false); return }
    let Ok(()) = print("try", 1, sep: ":", end: " ") else { assert(false); return }
    print("default")?
}
"#,
    );
    assert_eq!(success(vero(root, &["run", "main.vro"])), "try:1 default\n");
    assert_eq!(fs::read_to_string(root.join("output")).unwrap(), "file\n");

    source(
        root,
        r#"fn main() {
        let Err(.Write) = print("fallible") else { assert(false); return }
        print("propagated")?
    }"#,
    );
    success(vero(root, &["build", "main.vro", "-o", "printer"]));
    let out = Command::new(root.join("printer"))
        .stdout(Stdio::from(fs::File::open(root.join("valid")).unwrap()))
        .output()
        .unwrap();
    failure(out, "Write");
}

#[test]
fn entry_or_insert_drops_only_unstored_owners_and_yields_the_slot() {
    let dir = fixture();
    let root = dir.path();
    source(
        root,
        r#"
import std.collections.Hasher
import std.ops.Hash
import std.sync.{Arc, Mutex}
fn log_str(log: Arc[Mutex[TextBuilder]], s: Str) {
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with mut out = guard.access() { print(s, to: mut out) catch _ => assert(false) }
        }
    }
}
fn log_pair(log: Arc[Mutex[TextBuilder]], tag: Str, n: int) {
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with mut out = guard.access() { print(tag, n, to: mut out) catch _ => assert(false) }
        }
    }
}
struct Key { key: int, stamp: int, log: Arc[Mutex[TextBuilder]] }
impl Equal for Key { fn eq(self, other: Self) -> bool { return self.key == other.key } }
impl Hash for Key {
    fn hash[H: Hasher](self, mut h: H) { log_pair(self.log, "hash", self.stamp); h.write(b"collision") }
}
impl Drop for Key { fn drop(mut self) { log_pair(self.log, "key", self.stamp) } }
struct Item { value: int, log: Arc[Mutex[TextBuilder]] }
impl Drop for Item { fn drop(mut self) { log_pair(self.log, "value", self.value) } }
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => { assert(false); return }
    {
        var map = Map.[Key, Item].new()
        let first = Key { key: 1, stamp: 10, log: log.share() }
        let original = Item { value: 100, log: log.share() }
        with mut item = map.entry_or_insert(take first, take original) { item.value += 1 }?
        log_str(log, "inserted")
        let duplicate = Key { key: 1, stamp: 20, log: log.share() }
        let unused = Item { value: 200, log: log.share() }
        with mut item = map.entry_or_insert(take duplicate, default: take unused) { item.value += 1 }?
        assert(map.len() == 1)
        log_str(log, "updated")
        drop(take map)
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
    assert_eq!(
        success(vero(root, &["run", "main.vro"])),
        "hash 10\ninserted\nhash 20\nvalue 200\nkey 20\nupdated\nvalue 102\nkey 10\n"
    );
    source(
        root,
        r#"fn main() {
        var map = Map.[int, int].new()
        with mut n = map.entry_or_insert(1, 2) { map.insert(3, n)? }?
    }"#,
    );
    failure(
        vero(root, &["check", "main.vro"]),
        "conflicts with a live loan",
    );
}

#[test]
fn sort_families_preserve_every_element_across_sizes_and_receivers() {
    let dir = fixture();
    let root = dir.path();
    source(
        root,
        r#"
fn sort[T: Order](mut a: [T]) { a.sort_unstable() }
fn main() {
    for n in 0..130 {
        var a = List.[int].new()
        var b = List.[int].new()
        for i in 0..n {
            let v = (i * 17 + n) % 23
            a.push(v)?
            b.push(v)?
        }
        let Ok(()) = a.sort() else { assert(false); return }
        sort(mut b)
        assert(a.len() == n and b.len() == n)
        for i in 0..n {
            if i > 0 { assert(a[i - 1] <= a[i]) }
            assert(a[i] == b[i])
        }
        let descending = true
        b.sort_unstable(by: |x, y| { return if descending { Order.cmp(y, x) } else { Order.cmp(x, y) } })
        for i in 0..n { assert(b[i] == a[n - 1 - i]) }
    }
    var pair = [2, 1]
    pair.sort_unstable()
    assert(pair[0] == 1 and pair[1] == 2)
}
"#,
    );
    success(vero(root, &["check", "main.vro"]));
    success(vero(root, &["run", "main.vro"]));
    source(
        root,
        "fn bad(mut xs: List[int]) -> ! AllocationError { xs.append(mut xs)? }",
    );
    failure(vero(root, &["check", "main.vro"]), "loan");
}

#[test]
fn reorder_affine_elements_stably_and_copy_spans_into_lists() {
    let dir = fixture();
    let root = dir.path();
    source(
        root,
        r#"
import std.sync.{Arc, Mutex}
struct Cell { value: int }
struct Item { key: int, id: int, log: Arc[Mutex[TextBuilder]] }
impl Drop for Item {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(lk) = m.try_lock() {
                var guard = take lk
                with mut out = guard.access() { print(self.id, to: mut out) catch _ => assert(false) }
            }
        }
    }
}
fn log_str(log: Arc[Mutex[TextBuilder]], s: Str) {
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with mut out = guard.access() { print(s, to: mut out) catch _ => assert(false) }
        }
    }
}
fn compare(a: Item, b: Item) -> Ordering { return Order.cmp(a.key, b.key) }
fn sort_generic[T: Order](mut span: [T]) -> ! AllocationError { span.sort()? }
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => { assert(false); return }
    {
        var table = Table.[Cell].new()
        table.push(Cell { value: 5 })?
        var rows = mut table.span()
        rows.value[0] += 2
        assert(table.value[0] == 7)

        let bytes: List[u8] = List.from([1, 255])?
        let repeated: List[u8] = List.filled(2, 255) catch _ => trap()
        let spare: List[u8] = List.with_capacity(2)?
        assert(bytes[1] == repeated[1] and spare.capacity() >= 2)
        let sorted = List.from([1, 2, 3])?
        assert(sorted.len() == 3 and sorted[2] == 3)
        var nums = List.from([3, 1, 2])?
        sort_generic(mut nums)?
        assert(nums[0] == 1 and nums[2] == 3)
        var copy = List.from(nums[..])?
        copy.reverse()
        assert(copy[0] == 3 and nums[0] == 1)
        var small = [3, 2, 1]
        small.reverse()
        small.sort()?
        small.sort(by: |a, b| Order.cmp(b, a))?
        assert(small[0] == 3 and small[2] == 1)
        var span = mut small[..]
        span.reverse()
        span.sort(by: |a, b| Order.cmp(a, b))?
        assert(span[0] == 1 and span[2] == 3)
        var empty = List.[int].from([])?
        empty.sort()?
        empty.sort_unstable()
        var other = List.[int].new()
        let Ok(()) = empty.append(mut other) else { assert(false); return }
        empty.reverse()
        assert(empty.is_empty())

        var items = List.[Item].new()
        items.push(Item { key: 2, id: 10, log: log.share() })?
        items.push(Item { key: 1, id: 20, log: log.share() })?
        items.push(Item { key: 2, id: 30, log: log.share() })?
        items.push(Item { key: 1, id: 40, log: log.share() })?
        let descending = false
        items.sort(by: |a, b| { return if descending { compare(b, a) } else { compare(a, b) } })?
        assert(items[0].id == 20 and items[1].id == 40 and items[2].id == 10 and items[3].id == 30)
        let pointer: fn(Item, Item) -> Ordering = compare
        items.sort(by: pointer)?
        assert(items[0].id == 20 and items[1].id == 40 and items[2].id == 10 and items[3].id == 30)
        items.reverse()
        assert(items[0].id == 30 and items[3].id == 20)
        log_str(log, "drop")
        drop(take items)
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
    assert_eq!(
        success(vero(root, &["run", "main.vro"])),
        "drop\n20\n40\n10\n30\n"
    );

    source(
        root,
        r#"struct X { value: int }
    impl Drop for X { fn drop(mut self) {} }
    fn bad(items: [X]) { let xs = List.from(items) }"#,
    );
    failure(vero(root, &["check", "main.vro"]), "Copy");
    source(
        root,
        r#"struct X { value: int }
    fn bad(mut xs: List[X]) { xs.sort() }"#,
    );
    failure(vero(root, &["check", "main.vro"]), "sort requires Order");

    // After a permutation, a slot formerly backed by static storage can
    // hold a view of local storage, including through a span or a helper.
    for reorder in [
        "xs.reverse()",
        "var s = mut xs[..]; s.reverse()",
        "flip(mut xs)",
    ] {
        source(
            root,
            &format!(
                r#"
            fn flip(mut s: [Str]) {{ s.reverse() }}
            fn escape() -> Str {{
                let owner = text("local") catch _ => trap()
                var xs = ["static", owner.str()]
                {reorder}
                return xs[0]
            }}
        "#
            ),
        );
        failure(
            vero(root, &["check", "main.vro"]),
            "returned view would escape",
        );
    }
    source(
        root,
        r#"
        fn escape() -> Str {
            let owner = text("local") catch _ => trap()
            var xs = [["static", owner.str()]]
            var s = mut xs[..]
            s[0].reverse()
            return xs[0][0]
        }
    "#,
    );
    failure(
        vero(root, &["check", "main.vro"]),
        "returned view would escape",
    );
}

#[test]
fn ascii_matches_the_byte_contract_over_the_full_domain() {
    let dir = fixture();
    let root = dir.path();
    source(
        root,
        r#"fn main() {
    var byte = 0u8
    for {
        print(byte.is_ascii_digit(), byte.is_ascii_whitespace(), byte.is_ascii_alphabetic(), byte.is_ascii_alphanumeric(), byte.to_ascii_lowercase(), byte.to_ascii_uppercase())?
        if byte == 255 { break }
        byte += 1
    }
}
"#,
    );
    let output = success(vero(root, &["run", "main.vro"]));
    let mut lines = output.lines();
    for byte in u8::MIN..=u8::MAX {
        let expected = format!(
            "{} {} {} {} {} {}",
            byte.is_ascii_digit(),
            byte.is_ascii_whitespace(),
            byte.is_ascii_alphabetic(),
            byte.is_ascii_alphanumeric(),
            byte.to_ascii_lowercase(),
            byte.to_ascii_uppercase()
        );
        assert_eq!(lines.next(), Some(expected.as_str()), "byte {byte}");
    }
    assert_eq!(lines.next(), None);
}

#[test]
fn ascii_radix_and_logical_continuations() {
    let dir = fixture();
    let root = dir.path();
    source(
        root,
        r#"
fn main() {
    let yes = (b'9'.is_ascii_digit()
        and b'Z'.is_ascii_alphabetic()
        or false)
    var count = 0
    for yes
        and count < 2 {
        count += 1
    }
    if count == 2
        and b'\n'.is_ascii_whitespace()
        or false {
        assert(b'A'.to_ascii_lowercase() == b'a' and b'z'.to_ascii_uppercase() == b'Z')
    } else { assert(false) }
    assert(b'5'.is_ascii_alphanumeric() and b'k'.is_ascii_alphanumeric())
    assert(not b'_'.is_ascii_alphanumeric() and not 255u8.is_ascii_alphabetic())
    assert(255u8.to_ascii_lowercase() == 255 and b'?'.to_ascii_uppercase() == b'?')
    assert(i64.min.to_text(radix: 16)?.str() == "-8000000000000000")
    assert(u64.max.to_text(radix: 36)?.str() == "3w5e11264sgsf")
    assert(u64.max.to_text(radix: 10)?.str() == "18446744073709551615")
    assert(i8.min.to_text(radix: 2)?.str() == "-10000000")
    assert(i16.min.to_text(radix: 16)?.str() == "-8000")
    assert(i32.min.to_text(radix: 16)?.str() == "-80000000")
    assert(u8.max.to_text(radix: 16)?.str() == "ff")
    assert(u16.max.to_text(radix: 16)?.str() == "ffff")
    assert(u32.max.to_text(radix: 16)?.str() == "ffffffff")
    assert(0.to_text(radix: 10)?.str() == "0" and uint.max.to_text(radix: 36)?.str() == "3w5e11264sgsf")
}
"#,
    );
    success(vero(root, &["fmt", "main.vro"]));
    success(vero(root, &["fmt", "--check", "main.vro"]));
    success(vero(root, &["run", "main.vro"]));
    for radix in [-1, 0, 1, 37] {
        source(
            root,
            &format!("fn main() {{ print(10.to_text({radix})?) catch _ => assert(false) }}"),
        );
        failure(vero(root, &["run", "main.vro"]), "radix must be in 2..=36");
    }
    source(
        root,
        "kernel[gpu] fn bounds(a: bool, b: bool)\nrequires a\nand b\nor false {}\n",
    );
    success(vero(root, &["fmt", "main.vro"]));
    success(vero(root, &["fmt", "--check", "main.vro"]));
    source(root, "fn main() {\nlet a = true\nand false\n}");
    failure(vero(root, &["check", "main.vro"]), "expected");
}

#[test]
fn text_retention_uses_the_clone_trait_spelling() {
    let dir = fixture();
    let root = dir.path();
    source(
        root,
        r#"fn main() { let t = text("value")?; let _ = t.share() }"#,
    );
    failure(vero(root, &["check", "main.vro"]), "unknown method share");
}

#[test]
fn standard_readers_use_the_read_trait_spelling() {
    let dir = fixture();
    let root = dir.path();
    for (module, reader) in [("fs", "File"), ("io", "Stdin"), ("net", "TcpStream")] {
        let program = format!(
            "import std.{module}.{reader}\nfn consume(mut input: {reader}, mut buf: [u8]) {{ let _ = input.read(mut buf) }}\nfn main() {{}}"
        );
        source(root, &program);
        success(vero(root, &["check", "main.vro"]));
        source(root, &program.replace("input.read(", "input.read_into("));
        failure(
            vero(root, &["check", "main.vro"]),
            "unknown method read_into",
        );
    }
}

#[test]
fn whole_file_operations_have_one_canonical_fs_spelling() {
    let dir = fixture();
    let root = dir.path();
    for name in ["File", "SeekFrom", "read_file", "read_text"] {
        source(root, &format!("import std.io.{name}\nfn main() {{}}"));
        failure(
            vero(root, &["check", "main.vro"]),
            &format!("std.io has no public member {name:?}"),
        );
    }
    for (name, args) in [
        ("read_file", r#""unused""#),
        ("read_text", r#""unused""#),
        ("write_file", r#""unused", b"""#),
        ("write_text", r#""unused", """#),
    ] {
        source(
            root,
            &format!("import std.fs.{name}\nfn main() {{ let _ = {name}({args}) }}"),
        );
        failure(
            vero(root, &["check", "main.vro"]),
            "unresolved standard import",
        );
        source(
            root,
            &format!("import std.fs\nfn main() {{ let _ = fs.{name}({args}) }}"),
        );
        failure(vero(root, &["check", "main.vro"]), "unresolved callable");
    }
}

#[test]
fn modern_day_one_program_runs_natively() {
    const DAY_ONE: &str = r#"import std.{fs, io}
@derive(Debug)
enum Error { File(io.IoError), Number(ParseIntError), Storage(AllocationError), Columns }

fn main() -> ! Error {
    let input = fs.read("input.txt") catch e => fail .File(e)
    var left = List.[int].new()
    var right = List.[int].new()
    for line in input.lines() {
        let Some((a, b)) = line.split_once("   ") else { fail .Columns }
        left.push(int.parse(a) catch e => fail .Number(e)) catch e => fail .Storage(e)
        right.push(int.parse(b) catch e => fail .Number(e)) catch e => fail .Storage(e)
    }
    left.sort() catch e => fail .Storage(e); right.sort() catch e => fail .Storage(e)
    var distance = 0
    for i in 0..left.len() { distance += max(left[i], right[i]) - min(left[i], right[i]) }
    print(distance) catch _ => assert(false)
}
"#;
    assert_eq!(DAY_ONE.lines().count(), 18);
    let dir = fixture();
    let root = dir.path();
    source(root, DAY_ONE);
    fs::write(
        root.join("input.txt"),
        "3   4\n4   3\n2   5\n1   3\n3   9\n3   3\n",
    )
    .unwrap();
    assert_eq!(success(vero(root, &["run", "main.vro"])), "11\n");
    fs::write(root.join("input.txt"), "3   x\n").unwrap();
    failure(vero(root, &["run", "main.vro"]), "Number(InvalidDigit)");
}
