use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use vero::util::TempDir;

fn temp() -> TempDir {
    TempDir::new(&std::env::temp_dir()).unwrap()
}

fn write(root: &Path, path: &str, text: &str) -> PathBuf {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

fn vero(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(root)
        .args(args)
        .output()
        .unwrap()
}

fn expect_ok(output: Output) -> String {
    assert!(
        output.status.success(),
        "expected success, got {}\nstdout: {}\nstderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    assert!(
        output.stderr.is_empty(),
        "unexpected stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn expect_reject(name: &str, source: &str, code: &str, needle: &str) {
    let dir = temp();
    write(dir.path(), "main.vro", source);
    let out = vero(dir.path(), &["check", "main.vro"]);
    assert!(
        !out.status.success(),
        "{name}: expected check failure, but succeeded"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(code) && stderr.contains(needle),
        "{name}: expected ({code}, {needle:?}), got:\n{stderr}"
    );
}

#[test]
fn sequence_search_borrows_affine_elements_and_uses_the_declared_bound() {
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'search'\nentry = 'src'\n",
    );
    let storage = r#"import std.ops.Equal
pub struct Token { pub name: Text }
impl Equal for Token {
    fn eq(self, other: Self) -> bool {
        assert(self.name.str() != "stop")
        return self.name == other.name
    }
}
pub fn has[T: Equal](items: [T], needle: T) -> bool {
    return items.contains(target: needle)
}
pub fn has_copy[T: Copy + Equal](items: List[T], needle: T) -> bool {
    let empty = List.[T].new()
    return items.contains(needle) and not empty.contains(needle)
}
"#;
    write(root, "src/storage/lib.vro", storage);
    write(
        root,
        "src/main.vro",
        r#"import .storage.{Token, has, has_copy}
fn main() {
    assert(List.from(["hi"])?.contains("hi"))
    assert(has_copy(List.from(["hi"])?, "hi"))
    var words = List.[Text].new()
    words.push(text("hi")?)?
    assert(words.contains(text("hi")?))
    let target = Token { name: text("hit")? }
    var xs = [Token { name: text("miss")? }, Token { name: text("hit")? }, Token { name: text("stop")? }]
    assert(xs.contains(target))
    assert(has(xs, target))
    assert((mut xs[..]).contains(target))
    var list = List.[Token].new()
    assert(not list.contains(target))
    list.push(Token { name: text("hit")? })?
    assert(list.contains(target))
    assert(xs[0].name.str() == "miss" and target.name.str() == "hit")
}
"#,
    );
    expect_ok(vero(root, &["run"]));

    // Concrete callers must not lend their own Equal witness to an unbounded body.
    let unbounded = storage.replace("T: Equal", "T");
    write(root, "src/storage/lib.vro", &unbounded);
    let out = vero(root, &["check", "--message-format", "json"]);
    assert!(!out.status.success());
    let diag: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(
        diag["message"],
        "method contains requires T to implement Equal"
    );
    assert_eq!(
        diag["primary"]["byte_start"],
        unbounded.find("items.contains").unwrap()
    );
}

#[test]
fn imported_operator_witnesses_read_affine_values_and_preserve_partial_order() {
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'operators'\nentry = 'src'\n",
    );
    write(
        root,
        "src/helper/lib.vro",
        r#"import std.ops.{Add, Neg, BitNot, BitXor, PartialOrder, Ordering}
import std.sync.{Arc, Mutex}
pub struct Bytes { pub n: int }
impl Add for Bytes { fn add(self, other: Self) -> Self { return Bytes { n: self.n + other.n } } }
impl Neg for Bytes { fn neg(self) -> Self { return Bytes { n: -self.n } } }
pub fn plus[T: Add](x: T, y: T) -> T { return x + y }
pub fn minus[T: Neg](x: T) -> T { return -x }
pub fn invert[T: BitNot](x: T) -> T { return ~x }
pub fn bits[T: BitXor](x: T, y: T) -> T { return x ^ y }
pub fn sum[T: Add](take initial: T, xs: [T]) -> T {
    var acc = take initial
    for x in xs { acc += x }
    return take acc
}
pub struct Token { pub n: int, pub log: Arc[Mutex[TextBuilder]] }
impl Drop for Token {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(g) = m.try_lock() {
                var guard = take g
                with mut out = guard.access() { print(self.n, to: mut out) catch _ => assert(false) }
            }
        }
    }
}
impl Add for Token { fn add(self, other: Self) -> Self { return Token { n: self.n + other.n, log: self.log.share() } } }
pub fn le[T: PartialOrder](a: T, b: T) -> bool { return a <= b }
pub fn compare[T: PartialOrder](a: T, b: T) -> Ordering? { return PartialOrder.partial_cmp(a, b) }
pub fn total[T: Order](a: T, b: T) -> Ordering? { return a.partial_cmp(b) }
pub struct Rank { pub n: int }
impl PartialOrder for Rank {
    fn partial_cmp(self, other: Self) -> Ordering? {
        if self.n < 0 or other.n < 0 { return None }
        return Some(Order.cmp(self.n, other.n))
    }
}
"#,
    );
    write(
        root,
        "src/main.vro",
        r#"import .helper.{Bytes, plus, minus, invert, bits, sum, Token, le, compare, total, Rank}
import std.ops.{Add, Sub, Mul, Div, Rem, BitAnd, BitOr, Shl, Shr}
import std.sync.{Arc, Mutex}
fn index(mut log: int) -> int { log = log * 10 + 1; return 0 }
fn step(mut log: int) -> int { log = log * 10 + 2; return 3 }
fn main() {
    let a = Bytes { n: 17 }
    let b = Bytes { n: 25 }
    assert(plus(a,b).n == 42)
    assert((a+b).n == 42)
    assert(Add.add(a,b).n == 42)
    assert(minus(a).n == -17)
    assert(plus(17,25) == 42)
    var doubled = 21
    doubled += doubled
    assert(doubled == 42)
    assert(plus(1.25,2.25) == 3.5)
    assert(minus(1.25) == -1.25)
    assert(invert(0) == -1)
    assert(bits(6,3) == 5)
    assert(Sub.sub(9, 4) == 5 and Mul.mul(6, 7) == 42)
    assert(Div.div(9, 2) == 4 and Rem.rem(17, 3) == 2)
    assert(BitAnd.bit_and(6, 3) == 2 and BitOr.bit_or(4, 3) == 7)
    assert(Shl.shl(3, 2) == 12 and Shr.shr(12, 2) == 3)
    let xs = [take a, take b]
    assert(sum(Bytes { n: 1 }, xs[..]).n == 43)
    let ints = [17, 25]
    assert(sum(0, ints[..]) == 42)
    assert(le(1, 2) and not le(2, 1))
    let nan = 0.0 / 0.0
    assert(not le(nan, nan) and not le(nan, 1.0))
    assert(le(1.0, 1.0) and le(-1.0, 0.0))
    let None = compare(nan, 0.0) else { assert(false); return }
    let Some(.Less) = compare(1, 2) else { assert(false); return }
    let Some(.Greater) = total(2, 1) else { assert(false); return }
    let missing = Rank { n: -1 }
    let valid = Rank { n: 1 }
    assert(not le(valid, missing))
    assert(not (valid < missing or valid > missing or valid <= missing or valid >= missing))
    assert(le(valid, valid))
    var log = 0
    var numbers = [1]
    numbers[index(mut log)] += step(mut log)
    assert(log == 12 and numbers[0] == 4)
    let drop_log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => trap()
    {
        var tokens = [Token { n: 1, log: drop_log.share() }]
        tokens[index(mut log)] += Token { n: step(mut log), log: drop_log.share() }
        assert(log == 1212 and tokens[0].n == 4)
    }
    with m = drop_log.inspect() {
        if let Some(g) = m.try_lock() {
            var guard = take g
            with out = guard.inspect() { print(out.str(), end: "") catch _ => assert(false) }
        }
    }
}
"#,
    );
    expect_ok(vero(root, &["fmt"]));
    expect_ok(vero(root, &["check"]));
    assert_eq!(expect_ok(vero(root, &["run"])), "1\n3\n4\n");

    for (source, message) in [
        (
            "fn bad[T: Copy](a: T, b: T) -> T { return a + b }",
            "does not implement Add",
        ),
        (
            "fn bad(x: u8) -> u8 { return minus(x) }",
            "does not implement Neg",
        ),
        (
            "fn bad(x: f64) -> f64 { return invert(x) }",
            "does not implement BitNot",
        ),
        (
            "fn bad(mut x: Bytes) { x += x }",
            "conflicts with a live loan",
        ),
        (
            "fn bad(x: Bytes, y: int) -> Bytes { return x + y }",
            "expected Bytes",
        ),
        (
            "view struct Ref { s: Str }\nimpl Add for Ref { fn add(self, other: Self) -> Self { return Ref { s: \"\" } } }",
            "requires supertrait Storable",
        ),
        (
            "@derive(Equal, Order)\nstruct Key { n: int }\nimpl PartialOrder for Key { fn partial_cmp(self, other: Self) -> Ordering? { return None } }",
            "conflicting impl of PartialOrder",
        ),
    ] {
        write(
            root,
            "src/main.vro",
            &format!(
                "import .helper.{{Bytes, minus, invert}}\nimport std.ops.{{Add, PartialOrder, Ordering}}\n{source}\nfn main() {{}}\n"
            ),
        );
        let out = vero(root, &["check"]);
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && error.contains(message) && error.contains("main.vro:"),
            "{source}: {error}"
        );
    }
}

#[test]
fn aliases_expand_in_the_defining_module_and_publish_storage_predicates() {
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'aliases'\nentry = 'src'\n",
    );
    let helper = "src/helper/lib.vro";
    let main = "src/main.vro";
    write(
        root,
        helper,
        r#"pub type Rows[T] = Bag[T]
type Bag[T] = List[T]
pub type Entry[T] = Row[T]
pub struct Row[T] { pub value: T }
pub type Fallible = Result[int, int]
pub fn val() -> Fallible { return .Ok(42) }
pub fn append[T](mut rows: Rows[T], take x: T) -> void ! (AllocationError, T) { rows.push_recover(take x)? }
pub fn get[T](take r: Entry[T]) -> T { return take r.value }
pub type Count = int
pub type Page[const N: int] = Array[u8, N]
pub type BytesView = view [u8]
pub fn whole(page: Page[3]) -> BytesView from page { return page[..] }
pub type Dup[T: Copy] = (T, T)
"#,
    );
    write(
        root,
        main,
        r#"import .helper.{Rows, Entry, append, get, val, Count, Page, whole}
fn main() {
    var rows = Rows.[Text].new()
    let entry = Entry.[Text] { value: text("hi")? }
    append(mut rows, get(take entry)) catch _ => { assert(false); return }
    assert(rows[0].str() == "hi")
    let .Ok(n) = val() else { assert(false); return }
    assert(n == 42u8.widen.[Count]())
    let p: Page[3] = [1, 2, 3]
    assert(whole(p)[2] == 3)
}
"#,
    );
    expect_ok(vero(root, &["check"]));
    expect_ok(vero(root, &["run"]));
    let api: Value =
        serde_json::from_str(&expect_ok(vero(root, &["inspect", "--api", helper]))).unwrap();
    let declarations = api["declarations"].as_array().unwrap();
    for name in ["Rows", "Entry", "append", "get"] {
        let item = declarations.iter().find(|d| d["name"] == name).unwrap();
        assert_eq!(
            item["predicates"],
            serde_json::json!(["T: Storable"]),
            "{item}"
        );
    }
    assert!(!declarations.iter().any(|d| d["name"] == "Bag"));
    for (source, message) in [
        ("fn bad(xs: Rows[Str]) {}", "cannot store a dependent view"),
        (
            "fn bad[T]() { let xs = Rows.[T].new() }",
            "cannot store a dependent view",
        ),
        ("fn bad(x: Dup[Text]) {}", "does not implement Copy"),
        (
            "fn bad() -> BytesView { let a: Page[3] = [1, 2, 3]; return whole(a) }",
            "returned view would escape",
        ),
        ("type A = B\ntype B = A", "cyclic type alias"),
        ("type A[T] = A[List[T]]", "cyclic type alias"),
    ] {
        write(
            root,
            main,
            &format!(
                "import .helper.{{Rows, Dup, BytesView, Page, whole}}\n{source}\nfn main() {{}}\n"
            ),
        );
        let out = vero(root, &["check"]);
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && error.contains(message) && error.contains("main.vro:"),
            "{source}: {error}"
        );
    }
}

#[test]
fn aliases_bound_expansion_before_materializing_nested_substitutions() {
    let mut source = String::from("type Pair[T] = (T, T)\ntype T0 = int\n");
    for i in 1..=16 {
        source.push_str(&format!("type T{i} = Pair[T{}]\n", i - 1));
    }
    source.push_str("fn main() {}\n");
    expect_reject(
        "expanding aliases",
        &source,
        "V1011",
        "substitution node limit",
    );
}

#[test]
fn ambiguous_methods_keep_aliases_and_explicit_arguments() {
    let source = r#"trait Add { fn add(self, x: Self) -> Self }
fn test[T: Real + Add](x: T) { let _ = x.add(x) }
fn main() {}"#;
    let dir = temp();
    for (prefix, import, path) in [
        ("", "import std.ops.{Add as StdAdd}", "StdAdd"),
        (
            "trait StdAdd {}\n",
            "import std.ops.{Add as StdAdd2}",
            "StdAdd2",
        ),
        ("import std.ops as ops\n", "", "ops.Add"),
    ] {
        let source = format!("{prefix}{source}");
        let hint = format!("qualify the call: Add.add(receiver, ...) or {path}.add(receiver, ...)");
        let hint = if import.is_empty() {
            hint
        } else {
            format!("{import}; {hint}")
        };
        expect_reject("implied operator", &source, "V1010", &hint);
        let fixed = source.replace("x.add(x)", &format!("{path}.add(x, x)"));
        write(dir.path(), "main.vro", &format!("{import}\n{fixed}"));
        expect_ok(vero(dir.path(), &["check", "main.vro"]));
    }
    expect_reject(
        "aliased operator",
        r#"import std.ops.{Add as Plus}
trait Add { fn add(self, x: Self) -> Self }
fn test[T: Plus + Add](x: T) { let _ = x.add(x) }
fn main() {}"#,
        "V1010",
        "Add.add(receiver, ...) or Plus.add(receiver, ...)",
    );
    expect_reject(
        "generic method",
        r#"trait A { fn pick[U](self) -> U }
trait B { fn pick[U](self) -> U }
fn test[T: A + B](x: T) { let _ = x.pick.[int]() }
fn main() {}"#,
        "V1010",
        "A.pick.[int](receiver) or B.pick.[int](receiver)",
    );
}

#[test]
fn computed_const_method_suggestions_type_check() {
    let source = r#"import .helper.{next as bump}
trait A { fn pick[const I: int](self) -> int }
trait B { fn pick[const I: int](self) -> int }
fn test[T: A + B, const N: int](receiver: T) { let _ = CALL }
fn main() {}"#;
    let dir = temp();
    write(
        dir.path(),
        "vero.toml",
        "[package]\nname = 'client'\nentry = 'src'\n",
    );
    write(
        dir.path(),
        "src/helper/lib.vro",
        "pub const fn next[const N: int]() -> int { return N + 1 }\n",
    );
    for expr in ["(N + 1)", "bump.[N]()", "bump.[const (N + 1)]()"] {
        let suffix = format!("pick.[const {expr}]");
        let calls = format!("A.{suffix}(receiver) or B.{suffix}(receiver)");
        let ambiguous = source.replace("CALL", &format!("receiver.{suffix}()"));
        write(dir.path(), "src/main.vro", &ambiguous);
        let out = vero(dir.path(), &["check"]);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && err.contains("V1010") && err.contains(&calls),
            "{err}"
        );
        for call in calls.split(" or ") {
            write(dir.path(), "src/main.vro", &source.replace("CALL", call));
            expect_ok(vero(dir.path(), &["check"]));
        }
    }
}

#[test]
fn ambiguous_trait_calls_suggest_the_receiver_and_exact_witness() {
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'lookup'\nentry = 'src'\n",
    );
    write(
        root,
        "src/helper/lib.vro",
        r#"pub struct S { pub n: int }
pub trait Encode[T] { fn code(self, x: T) -> int }
impl Encode[u8] for S { fn code(self, x: u8) -> int { return 8 } }
impl Encode[int] for S { fn code(self, x: int) -> int { return 64 } }
pub trait Write[T] { fn put(mut self, x: T) }
impl Write[int] for S { fn put(mut self, x: int) { self.n = x } }
impl Write[bool] for S { fn put(mut self, x: bool) { self.n = 0 } }
pub trait B { fn ping(self); fn finish(take self) }
pub trait A { fn ping(self); fn finish(take self) }
impl B for S { fn ping(self) {}; fn finish(take self) {} }
impl A for S { fn ping(self) {}; fn finish(take self) {} }
"#,
    );
    let caller = |body: &str| {
        write(
            root,
            "src/main.vro",
            &format!(
                "import .helper.{{S, Encode, Write, B, A}}\nfn main() {{ var s = S {{ n: 0 }}; {body} }}\n"
            ),
        );
    };
    for (method, args, hint) in [
        (
            "code",
            "3",
            "Encode.[int].code(receiver, ...) or Encode.[u8].code(receiver, ...)",
        ),
        (
            "put",
            "3",
            "Write.[bool].put(mut receiver, ...) or Write.[int].put(mut receiver, ...)",
        ),
        (
            "finish",
            "",
            "A.finish(take receiver) or B.finish(take receiver)",
        ),
        ("ping", "", "A.ping(receiver) or B.ping(receiver)"),
    ] {
        caller(&format!("s.{method}({args})"));
        let out = vero(root, &["check"]);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success()
                && err.contains("V1010")
                && err.contains(&format!("ambiguous trait method {method}"))
                && err.contains(hint),
            "{err}"
        );
    }
    caller(
        r#"assert(Encode.[u8].code(s, 3) == 8)
    assert(Encode.[int].code(s, 3) == 64)
    Write.[int].put(mut s, 3)
    assert(s.n == 3)
    A.ping(s)
    B.ping(s)
    B.finish(take s)"#,
    );
    expect_ok(vero(root, &["check"]));
    expect_ok(vero(root, &["run"]));
}

#[test]
fn dot_calls_require_a_unique_receiver_member_before_arguments() {
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'lookup'\nentry = 'src'\n",
    );
    let defs = r#"pub struct Record { pub n: int }
pub trait Size { fn size(self) -> int }
impl Size for Record { fn size(self) -> int { return self.n } }
pub struct Hooks { pub size: fn() -> int }
impl Size for Hooks { fn size(self) -> int { return 9 } }
"#;
    let helper = "src/helper/lib.vro";
    let main = "src/main.vro";
    let caller = "import .helper.{Record, Size}\nfn get(r: Record) -> int { return r.size() }\nfn main() {}\n";
    write(root, helper, defs);
    write(root, main, caller);
    expect_ok(vero(root, &["check"]));
    let reject = |needle: &str| {
        let out = vero(root, &["check"]);
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && error.contains(needle) && error.contains("main.vro:2:"),
            "{error}"
        );
    };
    for method in [
        "pub fn size(self) -> int { return 16 }",
        "pub fn size(mut self, n: int) -> int { return n }",
        "fn size(self) -> int { return 16 }",
    ] {
        write(root, helper, &format!("{defs}impl Record {{ {method} }}\n"));
        reject(if method.starts_with("pub") {
            "ambiguous dot call size"
        } else {
            "method size is private"
        });
    }
    write(
        root,
        helper,
        &format!("{defs}impl Record {{ pub fn size(self) -> int {{ return 16 }} }}\n"),
    );
    write(
        root,
        main,
        r#"import .helper.{Record, Size, Hooks}
fn generic[T: Size](x: T) -> int { return x.size() }
fn answer() -> int { return 42 }
fn main() {
    let r = Record { n: 8 }
    assert(Record.size(r) == 16)
    assert(Size.size(r) == 8)
    assert(generic(r) == 8)
    let h = Hooks { size: answer }
    assert((h.size)() == 42)
    assert(Size.size(h) == 9)
    let t = text("one declaration")?
    assert(t.clone().str() == t.str())
}
"#,
    );
    expect_ok(vero(root, &["check"]));
    expect_ok(vero(root, &["run"]));
    for (imports, extra) in [
        ("Hooks, Size", ""),
        (
            "Hooks",
            "impl Hooks { pub fn size(self) -> int { return 16 } }",
        ),
    ] {
        write(root, helper, &format!("{defs}{extra}\n"));
        write(
            root,
            main,
            &format!(
                "import .helper.{{{imports}}}\nfn get(h: Hooks) -> int {{ return h.size() }}\nfn main() {{}}\n"
            ),
        );
        reject("ambiguous dot call size");
    }
}

#[test]
fn check_once_generics_reject_undeclared_methods_and_copies() {
    // 1. Calling a method NOT in the declared bound rejects even when never called.
    expect_reject(
        "undeclared method on uncalled generic",
        r#"
struct Widget { v: int }
impl Widget {
    fn ping(self) -> int { return self.v }
}
fn bad[T](x: T) -> int {
    return x.ping()
}
fn main() {}
"#,
        "V1010",
        "unknown method ping",
    );

    // 2. Calling a method NOT in the declared bound rejects even when only called with a type that has it.
    expect_reject(
        "undeclared method on called generic",
        r#"
struct Widget { v: int }
impl Widget {
    fn ping(self) -> int { return self.v }
}
fn bad[T](x: T) -> int {
    return x.ping()
}
fn main() {
    let w = Widget { v: 1 }
    let _ = bad(w)
}
"#,
        "V1010",
        "unknown method ping",
    );

    // 3. Duplicating an unbounded T without Copy rejects even when called with int.
    expect_reject(
        "duplicate unbounded T without Copy",
        r#"
fn dup[T](take x: T) -> (T, T) {
    return (take x, take x)
}
fn main() {
    let _ = dup(42)
}
"#,
        "V1001",
        "use of moved",
    );

    // 4. Passing a named unbounded T by take without explicit `take` rejects even if called with int.
    expect_reject(
        "missing take for affine generic param",
        r#"
fn consume[T](take x: T) {}
fn forward[T](take x: T) {
    consume(x)
}
fn main() {
    forward(7)
}
"#,
        "V1002",
        "requires take",
    );

    // 5. Using `==` on unbounded T rejects even if called with int.
    expect_reject(
        "eq without Equal bound",
        r#"
fn same[T](a: T, b: T) -> bool {
    return a == b
}
fn main() {
    let _ = same(1, 1)
}
"#,
        "V1010",
        "does not implement Equal",
    );

    // 6. Calling bounded generic with a type that does not implement the bound rejects.
    expect_reject(
        "unsatisfied trait bound at call site",
        r#"
trait Metric {
    fn score(self) -> int
}
struct Plain { n: int }
fn run[T: Metric](x: T) -> int {
    return x.score()
}
fn main() {
    let p = Plain { n: 3 }
    let _ = run(p)
}
"#,
        "V1010",
        "does not implement Metric",
    );
}

fn expect_dependency_error(
    root: &Path,
    args: &[&str],
    primary: (&str, usize),
    related_line: Option<usize>,
    code: &str,
    message: &str,
) {
    let out = vero(root, args);
    assert!(!out.status.success(), "expected check to reject");
    assert!(out.stdout.is_empty());
    let diagnostic: Value = serde_json::from_slice(&out.stderr)
        .unwrap_or_else(|err| panic!("{err}: {}", String::from_utf8_lossy(&out.stderr)));
    assert_eq!(diagnostic["code"], code, "{diagnostic}");
    assert!(
        diagnostic["message"].as_str().unwrap().contains(message),
        "{diagnostic}"
    );
    assert_eq!(
        diagnostic["primary"]["file"],
        root.join(primary.0)
            .canonicalize()
            .unwrap()
            .to_str()
            .unwrap(),
        "{diagnostic}"
    );
    assert_eq!(diagnostic["primary"]["line"], primary.1, "{diagnostic}");
    if let Some(line) = related_line {
        assert_eq!(diagnostic["related"][0]["line"], line, "{diagnostic}");
    }
}

#[test]
fn generic_bodies_check_return_and_writeback_dependencies_once() {
    let dir = temp();
    let args = ["check", "main.vro", "--message-format", "json"];
    write(
        dir.path(),
        "main.vro",
        r#"fn first[T: Copy](x: T, y: T) -> T {
    return x
}
fn leak() -> view [int] {
    let a = [99]
    let b = [24]
    return first(a[..], b[..])
}
"#,
    );
    expect_dependency_error(
        dir.path(),
        &args,
        ("main.vro", 2),
        Some(1),
        "V1005",
        "returned view would escape",
    );

    write(
        dir.path(),
        "main.vro",
        r#"fn save[T: Copy](mut dst: T, src: T) {
    dst = src
}
fn main() {
    let backing = [0]
    var out = backing[..]
    {
        let local = [24]
        save(mut out, local[..])
    }
    assert(out[0] == 24)
}
"#,
    );
    expect_dependency_error(
        dir.path(),
        &args,
        ("main.vro", 2),
        None,
        "V1005",
        "undeclared or self-referential view dependency",
    );
}

#[test]
fn imported_generics_forward_dependencies_through_read_and_take() {
    let dir = temp();
    write(
        dir.path(),
        "vero.toml",
        "[package]\nname = \"app\"\nroot = \"src\"\nentry = \"src\"\n",
    );
    write(
        dir.path(),
        "src/forward/lib.vro",
        r#"
pub fn forward_copy[T: Copy](x: T) -> T { return transfer(x) }
pub fn transfer[T](take x: T) -> T from x { return take x }
pub fn first[T: Copy](x: T, y: T) -> T from x { return x }
"#,
    );
    write(
        dir.path(),
        "src/main.vro",
        r#"import .forward.{forward_copy, transfer, first}

fn main() {
    let backing = [99]
    let shared = backing[..]
    let forwarded = {
        let other = [24]
        let pair = (forward_copy(first(shared, other[..])), 0)
        transfer(pair)
    }
    assert(forwarded.0[0] == 99)

    var number = 9
    let snapshot = forward_copy(number)
    number = 10
    assert(snapshot == 9 and number == 10)

    var writable = [1]
    let span = mut writable[..]
    var moved = transfer(take span)
    moved[0] = 7
    assert(writable[0] == 7)
}
"#,
    );
    expect_ok(vero(dir.path(), &["check"]));
    expect_ok(vero(dir.path(), &["run"]));

    write(
        dir.path(),
        "src/main.vro",
        r#"import .forward.first

fn leak() -> view [int] {
    let a = [99]
    let b = [24]
    return first(a[..], b[..])
}
fn main() {}
"#,
    );
    expect_dependency_error(
        dir.path(),
        &["check", "--message-format", "json"],
        ("src/main.vro", 6),
        Some(4),
        "V1005",
        "returned view would escape",
    );
}

#[test]
fn inferred_call_checks_nested_nominal_storage_without_rechecking_body() {
    let dir = temp();
    write(dir.path(), "vero.toml", "[package]\nname = \"app\"\n");
    write(
        dir.path(),
        "src/boxes/lib.vro",
        r#"struct Boxed[T] { inner: T }
pub view struct Wrapper[T] { item: Boxed[T] }
pub fn wrap[T](take x: T) -> Wrapper[T] {
    return Wrapper { item: Boxed { inner: take x } }
}
"#,
    );
    write(
        dir.path(),
        "src/main.vro",
        r#"import .boxes.wrap
fn main() {
    let a = [99]
    let _ = wrap(a[..])
}
"#,
    );
    expect_dependency_error(
        dir.path(),
        &["check", "--message-format", "json"],
        ("src/main.vro", 4),
        None,
        "V1010",
        "view [int] does not implement Storable",
    );
}

#[test]
fn coherence_orphan_overlap_and_drop_restrictions() {
    // 1. Orphan impl of std trait for built-in type rejects.
    expect_reject(
        "orphan impl std trait for builtin",
        r#"
import std.io.{IoError, ProgressWrite}
impl ProgressWrite for int {
    type Error = IoError
    fn write_some(mut self, input: [u8]) -> (int, Result[void, IoError]) {
        return (0, Ok(()))
    }
}
fn main() {}
"#,
        "V1010",
        "orphan impl",
    );

    // 2. Cross-module orphan impl (neither trait nor target local) rejects.
    {
        let dir = temp();
        write(dir.path(), "vero.toml", "[package]\nname = \"app\"\n");
        write(
            dir.path(),
            "src/defs/lib.vro",
            r#"
pub trait Tag {
    fn tag(self) -> int
}
pub struct Item { pub v: int }
"#,
        );
        write(
            dir.path(),
            "src/main.vro",
            r#"
import .defs.{Tag, Item}
impl Tag for Item {
    fn tag(self) -> int { return self.v }
}
fn main() {}
"#,
        );
        let out = vero(dir.path(), &["check"]);
        assert!(!out.status.success(), "cross-module orphan impl must fail");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("orphan impl"), "{stderr}");
    }

    // 3. Duplicate concrete impl rejects.
    expect_reject(
        "duplicate concrete impl",
        r#"
trait Label {
    fn id(self) -> int
}
struct Box1 { v: int }
impl Label for Box1 {
    fn id(self) -> int { return self.v }
}
impl Label for Box1 {
    fn id(self) -> int { return self.v + 1 }
}
fn main() {}
"#,
        "V1010",
        "overlapping impl",
    );

    // 4. Overlapping generic impls reject.
    expect_reject(
        "overlapping generic impls",
        r#"
trait Tag {
    fn tag(self) -> int
}
struct Pair[A, B] { a: A, b: B }
impl[T] Tag for Pair[T, int] {
    fn tag(self) -> int { return self.b }
}
impl[U] Tag for Pair[int, U] {
    fn tag(self) -> int { return self.a }
}
fn main() {}
"#,
        "V1010",
        "overlapping impl",
    );

    // 5. Direct `x.drop()` rejects with V1011.
    expect_reject(
        "direct dot drop call",
        r#"
struct Handle { id: int }
impl Drop for Handle {
    fn drop(mut self) {}
}
fn main() {
    var h = Handle { id: 1 }
    h.drop()
}
"#,
        "V1011",
        "Drop.drop cannot be called directly",
    );

    // 6. Direct `Drop.drop(mut x)` rejects with V1011.
    expect_reject(
        "direct qualified Drop.drop call",
        r#"
struct Handle { id: int }
impl Drop for Handle {
    fn drop(mut self) {}
}
fn main() {
    var h = Handle { id: 1 }
    Drop.drop(mut h)
}
"#,
        "V1011",
        "Drop.drop cannot be called directly",
    );

    // 7. Copy type cannot implement Drop.
    expect_reject(
        "copy type implementing drop",
        r#"
@derive(Copy)
struct Token { id: int }
impl Drop for Token {
    fn drop(mut self) {}
}
fn main() {}
"#,
        "V1010",
        "Copy type cannot implement Drop",
    );

    // 8. Qualified trait call on consuming method requires `take` for named affine place.
    expect_reject(
        "qualified trait consuming call requires take",
        r#"
trait Finish {
    fn finish(take self) -> int
}
struct Job { n: int }
impl Finish for Job {
    fn finish(take self) -> int { return self.n }
}
fn main() {
    let j = Job { n: 5 }
    let _ = Finish.finish(j)
}
"#,
        "V1002",
        "requires take",
    );

    // 9. Trait impl missing supertrait rejects.
    expect_reject(
        "missing supertrait impl",
        r#"
struct NoEq { n: int }
impl Order for NoEq {
    fn cmp(self, other: Self) -> Ordering {
        return if self.n < other.n { .Less } else if self.n > other.n { .Greater } else { .Equal }
    }
}
fn main() {}
"#,
        "V1010",
        "requires supertrait Equal",
    );
}

#[test]
fn native_build_runs_custom_drop() {
    let dir = temp();
    write(
        dir.path(),
        "main.vro",
        r#"
view struct Token { count: view mut [int] }
impl Drop for Token {
    fn drop(mut self) { self.count[0] += 1 }
}
fn dispose[T](take value: T) {}
fn main() {
    var count = [0]
    dispose(Token { count: mut count[..] })
    assert(count[0] == 1)
}
"#,
    );
    expect_ok(vero(dir.path(), &["check", "main.vro"]));
    expect_ok(vero(dir.path(), &["build", "main.vro", "-o", "test-bin"]));
    expect_ok(Command::new(dir.path().join("test-bin")).output().unwrap());
}

#[test]
fn native_specialization_limits_growing_recursion_without_rejecting_check() {
    let dir = temp();
    for (item, bound) in [("0", "discovery path"), ("x", "type nodes")] {
        let call = format!("descend((x, {item}), depth - 1)");
        let source = format!(
            "fn descend[T: Copy](x: T, depth: int) -> int {{\n    \
             return if depth == 0 {{ 0 }} else {{ {call} }}\n}}\n\
             fn main() {{ assert(descend(false, 4) == 0) }}\n"
        );
        let path = write(dir.path(), "main.vro", &source);
        expect_ok(vero(dir.path(), &["check", "main.vro"]));
        let out = vero(
            dir.path(),
            &[
                "build",
                "main.vro",
                "-o",
                "test-bin",
                "--message-format",
                "json",
            ],
        );
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        let diagnostic: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(diagnostic["class"], "implementation_limit");
        assert_eq!(diagnostic["code"], "V0609");
        assert!(diagnostic["message"].as_str().unwrap().contains(bound));

        let primary = &diagnostic["primary"];
        assert_eq!(
            primary["file"],
            path.canonicalize().unwrap().to_str().unwrap()
        );
        let start = primary["byte_start"].as_u64().unwrap() as usize;
        let end = primary["byte_end"].as_u64().unwrap() as usize;
        assert_eq!(&source[start..end], call);
        assert_eq!(diagnostic["related"][0]["line"], 1);
        assert!(!dir.path().join("test-bin").exists());
    }
}

#[test]
fn native_specialization_reuses_recursive_instances_after_a_type_change() {
    let dir = temp();
    write(
        dir.path(),
        "main.vro",
        r#"
fn descend[T: Copy](x: T, depth: int) -> int {
    return if depth == 0 { 0 } else { 1 + descend(0, depth - 1) }
}
fn main() {
    assert(descend(false, 64) == 64)
}
"#,
    );
    expect_ok(vero(dir.path(), &["run", "main.vro"]));
}

#[test]
fn signature_storage_requirements_cross_modules_without_specializing_bodies() {
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'storage'\nentry = 'src'\n",
    );
    write(
        root,
        "src/helper/lib.vro",
        r#"pub fn append[T](mut dst: List[T], take x: T) -> void ! (AllocationError, T) { dst.push_recover(take x)? }
pub struct Wrapped[T] { inner: Cell[T] }
struct Cell[T] { value: T }
pub struct Tag[T] { pub n: int }
pub fn unwrap[T](take x: Wrapped[T]) -> T { return take x.inner.value }
pub fn wrap[T](take x: T) -> Wrapped[T] { return Wrapped { inner: Cell { value: take x } } }
pub fn fresh[T: Storable]() -> int { let tmp = List.[T].new(); return tmp.len() }
pub fn nested[T](xs: List[T?]) -> int { return fresh.[T]() }
pub trait Source { type Item }
pub fn projected[S: Source](s: S, xs: List[S.Item]) -> int { return fresh.[S.Item]() }
pub fn device[T: Transfer]() -> int { return fresh.[T]() }
pub fn tag[T](x: Tag[T]) -> int { return x.n }
"#,
    );
    write(
        root,
        "src/main.vro",
        r#"import .helper.{append, wrap, unwrap, fresh, nested, device, Tag, tag}
fn main() {
    var xs = List.[Text].new()
    let item = unwrap(wrap(text("owned")?))
    append(mut xs, take item) catch _ => { assert(false); return }
    assert(xs[0].str() == "owned")
    assert(fresh.[Text]() == 0)
    assert(nested(List.[Text?].new()) == 0)
    assert(device.[int]() == 0)
    let t: Tag[Str] = Tag { n: 42 }
    assert(tag(t) == 42)
}
"#,
    );
    expect_ok(vero(root, &["check"]));
    let api = expect_ok(vero(root, &["inspect", "--api", "src/helper/lib.vro"]));
    let api: serde_json::Value = serde_json::from_str(&api).unwrap();
    let declarations = api["declarations"].as_array().unwrap();
    for (name, expected) in [
        ("append", vec!["T: Storable"]),
        ("Wrapped", vec!["T: Storable"]),
        ("wrap", vec!["T: Storable"]),
        ("nested", vec!["T: Storable"]),
        ("projected", vec!["S.Item: Storable"]),
        ("Tag", vec![]),
        ("tag", vec![]),
    ] {
        let decl = declarations.iter().find(|d| d["name"] == name).unwrap();
        assert_eq!(decl["predicates"], serde_json::json!(expected), "{name}");
    }
    expect_ok(vero(root, &["run"]));
    write(
        root,
        "src/main.vro",
        "import .helper.wrap\nfn main() { let _ = wrap(\"literal\") }\n",
    );
    expect_dependency_error(
        root,
        &["check", "--message-format", "json"],
        ("src/main.vro", 2),
        None,
        "V1010",
        "Str does not implement Storable",
    );
}

#[test]
fn view_storage_follows_retained_components_across_modules() {
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'conditional'\nentry = 'src'\n",
    );
    let port = r#"pub view struct Index[T] { rows: Map[Text, Feed[T, Str]] }
pub view struct Count { n: int }
pub struct Parser[T] { input: Feed[T, Str] }
pub view enum Feed[T, P] { End, Data(Frame[T, P]) }
pub view struct Frame[T, P] { data: T }
pub fn hold[T](take x: T) -> Parser[T] {
    return Parser { input: .Data(Frame { data: take x }) }
}
pub fn accept[T](take xs: List[Feed[T, Str]]) { let _ = List.[T].new() }
"#;
    let main = r#"import .port.{hold, Feed, accept}
fn main() {
    let _ = hold(7)
    accept(List.[Feed[int, Str]].new())
}
"#;
    write(root, "src/port/lib.vro", port);
    write(root, "src/main.vro", main);
    expect_ok(vero(root, &["run"]));
    let api = expect_ok(vero(root, &["inspect", "--api", "src/port/lib.vro"]));
    let api: Value = serde_json::from_str(&api).unwrap();
    let decl = |name: &str| {
        api["declarations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["name"] == name)
            .unwrap()
    };
    for name in ["Index", "Parser", "hold", "accept"] {
        assert_eq!(
            decl(name)["predicates"],
            serde_json::json!(["T: Storable"]),
            "{name}"
        );
    }
    assert_eq!(decl("Count")["storable"], true);
    assert_eq!(decl("Feed")["storable"], false);
    assert_eq!(
        decl("Feed")["loan_carriers"]["parameters"],
        serde_json::json!(["T"])
    );
    let public = expect_ok(vero(root, &["inspect", "--public", "src/port/lib.vro"]));
    assert!(
        public.contains("struct Parser[T] where T: Storable"),
        "{public}"
    );

    write(
        root,
        "src/main.vro",
        &main.replace("hold(7)", "hold(\"x\")"),
    );
    expect_dependency_error(
        root,
        &["check", "--message-format", "json"],
        ("src/main.vro", 3),
        None,
        "V1010",
        "Str does not implement Storable",
    );
    // Editing a private field turns a phantom into a real dependency.
    write(root, "src/main.vro", main);
    write(
        root,
        "src/port/lib.vro",
        &port.replace("data: T", "data: T, other: P"),
    );
    for cache in [true, false] {
        let mut args = vec!["check"];
        if !cache {
            args.push("--no-cache");
        }
        let out = vero(root, &args);
        assert!(
            !out.status.success() && String::from_utf8_lossy(&out.stderr).contains("V1006"),
            "{out:?}"
        );
    }
}

#[test]
fn forward_storage_checks_include_callable_and_phantom_arguments() {
    for head in [
        "type Cb = fn(take xs: List[Slot[Str]]) -> void",
        "struct Tag[T] {}\ntype Bad = Tag[List[Slot[Str]]]",
        "fn local[T]() { let _ = List.[Slot[T]].new() }",
    ] {
        expect_reject(
            head,
            &format!("{head}\nview struct Slot[T] {{ value: T }}\nfn main() {{}}"),
            "V1006",
            "List cannot store",
        );
    }
}

#[test]
fn storage_bounds_are_structural_and_never_inferred_from_a_body() {
    for (source, code, reason) in [
        (
            "struct X { n: int }\nimpl Storable for X {}",
            "V1010",
            "cannot be implemented explicitly",
        ),
        (
            "fn bad(x: dyn Storable) {}",
            "V1010",
            "marker cannot be the primary trait",
        ),
        (
            "fn bad[T: Copy](xs: List[T], x: T) { let _ = Box.[T].new(x) }",
            "V1010",
            "T does not implement Storable",
        ),
        (
            "fn bad[T: Send]() { let _ = List.[T].new() }",
            "V1006",
            "List cannot store",
        ),
        (
            "struct Cell[T] { x: T }\nfn bad[T](take x: T) { let _ = Cell { x: take x } }",
            "V1006",
            "owning struct cannot store",
        ),
        (
            "fn bad(x: List[Result[Text, Str]]) {}",
            "V1006",
            "List cannot store",
        ),
        (
            "view struct View { text: Str }\nfn bad(x: List[View]) {}",
            "V1006",
            "List cannot store",
        ),
    ] {
        expect_reject(source, &format!("{source}\nfn main() {{}}\n"), code, reason);
    }
}

#[test]
fn generic_swap_pair_and_inherent_methods_run_natively() {
    let dir = temp();
    write(
        dir.path(),
        "main.vro",
        r#"
struct Token { id: int }

struct Pair[A, B] {
    first: A,
    second: B,
}

impl[A, B] Pair[A, B] {
    fn new(take first: A, take second: B) -> Self {
        return Self { first: take first, second: take second }
    }

    fn flip(take self) -> Pair[B, A] {
        return Pair { first: take self.second, second: take self.first }
    }
}

fn swap_pair[T](take a: T, take b: T) -> (T, T) from a, b {
    return (take b, take a)
}

fn main() {
    let (x, y) = swap_pair(10, 20)
    assert(x == 20)
    assert(y == 10)

    let a = Token { id: 1 }
    let b = Token { id: 2 }
    let (first, second) = swap_pair(take a, take b)
    assert(first.id == 2)
    assert(second.id == 1)

    let p = Pair.new(take first, 99)
    let flipped = (take p).flip()
    assert(flipped.first == 99)
    assert(flipped.second.id == 2)

    let (m, n) = swap_pair.[int](3, 4)
    assert(m == 4 and n == 3)
}
"#,
    );
    expect_ok(vero(dir.path(), &["run", "main.vro"]));
}

#[test]
fn derives_equal_order_clone_debug_on_generic_and_concrete_types_run_natively() {
    let dir = temp();
    write(
        dir.path(),
        "main.vro",
        r#"
@derive(Clone, Equal, Order, Debug)
struct Point[T] {
    x: T,
    y: T,
}

@derive(Clone, Equal, Order, Debug)
enum Boxed[T] {
    Empty,
    Full(T),
}

@derive(Clone, Equal, Debug)
struct AffineVal {
    code: int,
}

fn same[T: Equal](a: T, b: T) -> bool {
    return a == b
}

fn less_than[T: Order](a: T, b: T) -> bool {
    return a < b
}

fn dup_clone[T: Clone](x: T) -> (T, T) {
    return (x.clone(), x.clone())
}

test "derived equality, order, and clone work natively" {
    let p1 = Point { x: 1, y: 2 }
    let p2 = p1.clone()
    let p3 = Point { x: 1, y: 5 }
    assert(p1 == p2)
    assert(p1 != p3)
    assert(p1 < p3)
    assert(p1 <= p2)
    assert(p3 > p1)
    assert(same(p1, p2))
    assert(less_than(p1, p3))

    let e1: Boxed[int] = .Empty
    let e2: Boxed[int] = .Full(10)
    let e3: Boxed[int] = .Full(20)
    assert(e1 < e2)
    assert(e2 < e3)
    assert(e2 != e3)
    assert(e2 == e2.clone())

    let av = AffineVal { code: 77 }
    let (c1, c2) = dup_clone(av)
    assert(c1 == c2)
    assert(c1.code == 77)
    let b1 = Boxed.Full(take c1)
    let b2 = Boxed.Full(take c2)
    assert(b1 == b2)
}

test "generic debug error formatting" -> void ! Boxed[AffineVal] {
    fail .Full(AffineVal { code: 42 })
}
"#,
    );
    let out = vero(
        dir.path(),
        &["test", "main.vro", "--message-format", "json"],
    );
    assert_eq!(
        out.status.code(),
        Some(1),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8(out.stdout).unwrap();
    let events: Vec<Value> = stdout
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(events[0]["status"], "pass");
    assert_eq!(events[1]["status"], "fail");
    assert_eq!(events[1]["error"], "Full(AffineVal { code: 42 })");
    assert_eq!(events[2]["passed"], 1);
    assert_eq!(events[2]["failed"], 1);
}

#[test]
fn inline_some_trait_qualified_calls_and_from_deps_run_natively() {
    let dir = temp();
    write(
        dir.path(),
        "main.vro",
        r#"
trait A {
    fn tag(self) -> int
}

trait B {
    fn tag(self) -> int
}

trait Finish {
    fn finish(take self) -> int
}

trait HasView {
    fn as_str(self) -> Str from self
}

struct Dual { x: int }

impl A for Dual {
    fn tag(self) -> int { return self.x + 1 }
}

impl B for Dual {
    fn tag(self) -> int { return self.x + 100 }
}

impl Finish for Dual {
    fn finish(take self) -> int { return self.x * 2 }
}

view struct NamedView { label: Str }

impl HasView for NamedView {
    fn as_str(self) -> Str from self { return self.label }
}

fn score(item: some A) -> int {
    return item.tag()
}

fn read_label[T: HasView](x: T) -> Str from x {
    return x.as_str()
}

fn main() {
    let d = Dual { x: 5 }
    assert(A.tag(d) == 6)
    assert(B.tag(d) == 105)
    assert(score(d) == 6)
    assert(Finish.finish(take d) == 10)

    let nv = NamedView { label: "vero" }
    let s = read_label(nv)
    assert(s == "vero")

    let c = Control.More
    match c {
        .More => {},
        .Stop => assert(false),
    }
}
"#,
    );
    expect_ok(vero(dir.path(), &["run", "main.vro"]));
}

#[test]
fn trait_method_bounds_are_inherited_and_checked_at_both_call_routes() {
    expect_reject(
        "implementation cannot strengthen an unconstrained method binder",
        r#"
trait Check { fn check[T](self, x: T) -> bool }
struct Checker {}
impl Check for Checker {
    fn check[T: Equal](self, x: T) -> bool { return x == x }
}
fn main() {}
"#,
        "V1010",
        "generic bounds do not match trait requirement",
    );

    let source = r#"
trait Check[A] {
    fn check[T](self, x: T, a: A) -> bool where T: Equal, A: Equal
}

struct Checker[A] { value: A }
struct NoEqual {}
impl[A] Check[A] for Checker[A] {
    fn check(self, x, a) { return x == x and a == self.value }
}
"#;
    let dir = temp();
    write(
        dir.path(),
        "main.vro",
        &format!(
            "{source}\nfn main() {{\n    let c = Checker {{ value: 5 }}\n    assert(c.check(true, 5))\n    assert(Check.[int].check(c, true, 5))\n}}\n"
        ),
    );
    expect_ok(vero(dir.path(), &["run", "main.vro"]));

    for call in [
        "c.check(true, NoEqual {})",
        "Check.[NoEqual].check(c, true, NoEqual {})",
    ] {
        expect_reject(
            "method predicate on a trait type parameter",
            &format!(
                "{source}\nfn main() {{\n    let c = Checker {{ value: NoEqual {{}} }}\n    assert({call})\n}}\n"
            ),
            "V1010",
            "NoEqual does not implement Equal",
        );
    }
}

#[test]
fn standard_and_user_traits_enforce_the_declared_associated_bound() {
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'bounds'\nentry = 'src'\n",
    );
    write(root, "src/main.vro", "import .input.Source\nfn main() {}\n");
    for (contract, method) in [
        ("Read", "fn read(mut self, mut buf) { return 0 }"),
        ("Write", "fn write_all(mut self, input) {}"),
        ("SourcePolicy", ""),
    ] {
        for bound in [": Storable", ""] {
            let source = format!(
                r#"import std.io.{{Read, Write}}
trait SourcePolicy {{ type Error: Storable }}
pub trait Provider {{ type Fault{bound} }}
pub struct Source[T] {{}}
impl[T: Provider] {contract} for Source[T] {{
    type Error = T.Fault
    {method}
}}
"#
            );
            write(root, "src/input/lib.vro", &source);
            let out = vero(root, &["check", "--message-format", "json"]);
            if bound.is_empty() {
                assert!(!out.status.success(), "{contract}");
                let error: Value = serde_json::from_slice(&out.stderr).unwrap();
                assert_eq!(error["primary"]["line"], 6, "{error}");
                assert_eq!(
                    error["message"],
                    "associated type Error = T.Fault does not satisfy bound Storable"
                );
            } else {
                expect_ok(out);
            }
        }
    }
}

#[test]
fn associated_projection_keeps_the_trait_arguments_through_specialization() {
    let dir = temp();
    write(
        dir.path(),
        "main.vro",
        r#"
trait Convert[Input] {
    type Output
    fn convert(self, take input: Input) -> Self.Output from input
}

struct Both {}
impl Convert[int] for Both {
    type Output = int
    fn convert(self, take input: int) -> int { return input + 1 }
}
impl Convert[bool] for Both {
    type Output = bool
    fn convert(self, take input: bool) -> bool { return not input }
}

struct Identity {}
impl[T: Copy] Convert[T] for Identity {
    type Output = T
    fn convert(self, input) { return input }
}

fn as_flag[T: Convert[bool]](x: T) -> T.Output { return x.convert(false) }
fn as_count[T: Convert[int]](x: T) -> T.Output { return x.convert(6) }
fn pair[T: Convert[bool] + Convert[int]](x: T)
    -> (type[T as Convert[bool]].Output, type[T as Convert[int]].Output) {
    return (take as_flag(x), take as_count(x))
}

fn main() {
    let (flag, count) = pair(Both {})
    assert(flag and count == 7)
    let (same_flag, same_count) = pair(Identity {})
    assert(not same_flag and same_count == 6)
}
"#,
    );
    expect_ok(vero(dir.path(), &["run", "main.vro"]));

    expect_reject(
        "shorthand projection with competing trait instantiations",
        r#"
trait Convert[Input] { type Output }
fn ambiguous[T: Convert[int] + Convert[bool]](x: T) -> T.Output {
    assert(false)
}
fn main() {}
"#,
        "V1010",
        "ambiguous associated type Output",
    );
}

#[test]
fn inspect_renders_generics_traits_impls_and_assoc_projections() {
    let dir = temp();
    write(
        dir.path(),
        "lib.vro",
        r#"
import std.io.ProgressWrite

pub enum DeliveryError[E] { Sink(E), NoProgress }

pub trait Measure {
    type Unit
    fn measure(self) -> Self.Unit
}

pub struct Meter { pub value: int }

impl Measure for Meter {
    type Unit = int
    fn measure(self) -> int { return self.value }
}

pub fn deliver[S: ProgressWrite](mut sink: S, data: [u8]) -> ! DeliveryError[S.Error] {
    let (_, outcome) = sink.write_some(data)
    match take outcome {
        Ok(()) => {},
        Err(err) => fail .Sink(take err),
    }
}

pub fn measure_some(x: some Measure) -> int {
    let _ = x.measure()
    return 1
}
"#,
    );
    let human = expect_ok(vero(dir.path(), &["inspect", "lib.vro"]));
    assert!(human.contains("pub enum DeliveryError[E]"), "{human}");
    assert!(human.contains("pub trait Measure"), "{human}");
    assert!(human.contains("impl Measure for Meter"), "{human}");
    assert!(
        human.contains("pub fn deliver[S: ProgressWrite](mut sink: S, data: [u8]) -> void ! DeliveryError[S.Error]"),
        "{human}"
    );
    assert!(
        human.contains("pub fn measure_some(x: some Measure) -> int"),
        "{human}"
    );

    let json_out = expect_ok(vero(dir.path(), &["inspect", "lib.vro", "--json"]));
    let parsed: Value = serde_json::from_str(&json_out).unwrap();
    assert_eq!(parsed["schema_version"], 1);
    assert!(
        parsed["impls"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["signature"] == "impl Measure for Meter"),
        "{parsed}"
    );

    let api_out = expect_ok(vero(dir.path(), &["inspect", "lib.vro", "--api"]));
    let api: Value = serde_json::from_str(&api_out).unwrap();
    assert!(
        api["declarations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["kind"] == "trait" && d["name"] == "Measure"),
        "{api}"
    );
}

#[test]
fn conditional_derives_inherited_signatures_parameterized_traits_and_from_escape() {
    // 1. Conditional @derive(Debug): DeliveryError[Opaque] is NOT Debug when Opaque is not Debug.
    expect_reject(
        "conditional debug derive rejects non-Debug type arg",
        r#"
struct Opaque { n: int }
@derive(Debug)
enum DeliveryError[E] { Sink(E), NoProgress }
fn main() -> ! DeliveryError[Opaque] {
    fail .NoProgress
}
"#,
        "V1010",
        "Debug error type",
    );

    // 2. Generic `from` view escape rejects with V1005.
    expect_reject(
        "generic from view escape rejects",
        r#"
trait HasView {
    fn as_str(self) -> Str from self
}
fn leak[T: HasView](x: T, y: T) -> Str from y {
    return x.as_str()
}
fn main() {}
"#,
        "V1005",
        "returned view would escape",
    );

    // 3. Trait impl signature mismatch rejects.
    expect_reject(
        "trait impl signature mismatch",
        r#"
trait Meter {
    fn sample(self) -> int
}
struct Gauge { v: int }
impl Meter for Gauge {
    fn sample(self) -> bool { return true }
}
fn main() {}
"#,
        "V1010",
        "return type does not match trait requirement",
    );

    // 4. Parameterized trait, where predicate, inherited impl annotations,
    //    and @derive(Equal) composing with a manual impl Equal run natively!
    let dir = temp();
    write(
        dir.path(),
        "main.vro",
        r#"
trait Score {
    fn score(self) -> int
}

trait Convert[Out] {
    fn convert(self) -> Out
}

struct Wrap[T] { inner: T }

struct Leaf { n: int }

impl Score for Leaf {
    fn score(self) {
        return self.n
    }
}

impl[T] Convert[int] for Wrap[T] where T: Score {
    fn convert(self) {
        return self.inner.score() * 10
    }
}

struct CaseInsensitive { code: int }

impl Equal for CaseInsensitive {
    fn eq(self, other: Self) -> bool {
        return (self.code % 10) == (other.code % 10)
    }
}

@derive(Equal)
struct Envelope[T] {
    tag: int,
    payload: T,
}

fn to_int[T: Convert[int]](x: T) -> int {
    return x.convert()
}

fn main() {
    let w = Wrap { inner: Leaf { n: 4 } }
    assert(to_int(w) == 40)

    let a = Envelope { tag: 1, payload: CaseInsensitive { code: 13 } }
    let b = Envelope { tag: 1, payload: CaseInsensitive { code: 23 } }
    let c = Envelope { tag: 1, payload: CaseInsensitive { code: 24 } }
    assert(a == b)
    assert(a != c)
}
"#,
    );
    expect_ok(vero(dir.path(), &["run", "main.vro"]));
}

#[test]
fn trait_call_spelling_preserves_context_for_literals_and_constructors() {
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'relay'\nroot = '.'\nentry = 'app'\n",
    );
    write(
        root,
        "app/pipes/lib.vro",
        r#"
pub fn checked[T: Storable](take x: T) -> T ! AllocationError { return take x }
pub trait Relay {
    fn checked[T: Storable](self, take x: T) -> T ! AllocationError
    fn pass[T: Storable](self, take x: T) -> T
    fn send[T: Storable](take x: T) -> T
    fn map[T: Storable](self, f: (T) -> T, x: T) -> T
}
pub struct Pipe {}
impl Relay for Pipe {
    fn checked[T: Storable](self, take x: T) -> T ! AllocationError { return take x }
    fn pass[T: Storable](self, take x: T) -> T { return take x }
    fn send[T: Storable](take x: T) -> T { return take x }
    fn map[T: Storable](self, f: (T) -> T, x: T) -> T { return f(x) }
}
"#,
    );
    write(
        root,
        "app/main.vro",
        r#"
import .pipes.{Pipe, Relay, checked}
fn relay[P: Relay](p: P) -> ! AllocationError {
    let first: u8 = checked(1)?
    let second: u8 = p.checked(2)?
    let third: u8 = Relay.checked(p, 3) catch _ => trap()
    assert(first + second == third)
    let dot: u8 = p.pass(7)
    let qualified: u8 = Relay.pass(p, 8)
    let bound: u8 = P.send(9)
    let empty: Option[u8] = Relay.pass(p, None)
    let xs: List[u8] = P.send(List.new())
    let mapped: u8 = Relay.map(p, |x| x + 1, 9)
    assert(mapped.widen.[int]() == 10)
    let None = empty else { assert(false); return }
    assert(xs.len() == 0)
    assert(dot.widen.[int]() + qualified.widen.[int]() + bound.widen.[int]() == 24)
}
fn main() { relay(Pipe {})? }
"#,
    );
    expect_ok(vero(root, &["check"]));
    expect_ok(vero(root, &["run"]));

    expect_reject(
        "propagation retains the expected element type",
        "fn main() { let bytes: List[u8] = List.from([1, 256])? }",
        "V1010",
        "integer value is out of range",
    );
    expect_reject(
        "result context checks the literal at its argument",
        "trait Relay { fn pass[T: Storable](self, take x: T) -> T }\nfn bad[P: Relay](p: P) { let v: u8 = Relay.pass(p, 256) }\nfn main() {}",
        "V1010",
        "integer value is out of range",
    );
    expect_reject(
        "type parameters are identified by their declared names",
        "trait Make { fn empty[Item: Storable](self) -> Option[Item] }\nfn bad[P: Make](p: P) { let _ = Make.empty(p) }\nfn main() {}",
        "V1010",
        "cannot infer type argument Item for Make.empty",
    );
}

#[test]
fn static_trait_calls_on_generic_params_resolve_through_declared_bounds() {
    // Positive: `T.decode(...)` resolves the associated trait function
    // through `T`'s declared bound only (check-once), and each concrete
    // instantiation dispatches to its own impl at native run.
    let dir = temp();
    write(
        dir.path(),
        "main.vro",
        r#"
trait Decode {
    fn decode(x: int) -> int
}
struct Wrap { v: int }
impl Decode for Wrap {
    fn decode(x: int) -> int { return x * 2 }
}
struct Other { v: int }
impl Decode for Other {
    fn decode(x: int) -> int { return x + 100 }
}
fn via_t[T: Decode](x: int) -> int { return T.decode(x) }
fn main() {
    assert(via_t.[Wrap](21) == 42)
    assert(via_t.[Other](21) == 121)
}
"#,
    );
    expect_ok(vero(dir.path(), &["run", "main.vro"]));

    // Associated functions with trait type arguments and fallible results
    // propagate through the static call like any trait method call.
    let dir = temp();
    write(
        dir.path(),
        "main.vro",
        r#"
trait Convert[Out] {
    fn convert(x: int) -> Out
}
trait Parse {
    fn parse(x: int) -> int ! Str
}
struct W { v: int }
impl Convert[int] for W {
    fn convert(x: int) -> int { return x + 1 }
}
impl Parse for W {
    fn parse(x: int) -> int ! Str { return x }
}
fn via_convert[T: Convert[int]](x: int) -> int { return T.convert(x) }
fn via_parse[T: Parse](x: int) -> int ! Str { return T.parse(x)? }
fn main() {
    assert(via_convert.[W](41) == 42)
    let _ = via_parse.[W](3)
}
"#,
    );
    expect_ok(vero(dir.path(), &["run", "main.vro"]));

    // Cross-module: trait and impl are published from a helper module; the
    // generic envelope in the entry module delegates through the bound.
    let dir = temp();
    write(
        dir.path(),
        "vero.toml",
        "[package]\nname = \"app\"\nroot = \"src\"\nentry = \"src\"\n",
    );
    write(
        dir.path(),
        "src/codec/lib.vro",
        r#"
pub trait Decode {
    fn decode(x: int) -> int
}
pub struct Wrap { pub v: int }
impl Decode for Wrap {
    fn decode(x: int) -> int { return x * 3 }
}
"#,
    );
    write(
        dir.path(),
        "src/main.vro",
        r#"
import .codec.{Decode, Wrap}
fn envelope[T: Decode](x: int) -> int { return T.decode(x) }
fn main() {
    assert(envelope.[Wrap](14) == 42)
}
"#,
    );
    expect_ok(vero(dir.path(), &["run"]));

    // Negatives are checker decisions made once, even for uncalled generics:
    // no bound, a bound without the method, a receiver method addressed
    // statically, and two bounds offering the same associated name.
    expect_reject(
        "static call without bound",
        r#"
trait Decode {
    fn decode(x: int) -> int
}
struct Wrap { v: int }
impl Decode for Wrap {
    fn decode(x: int) -> int { return x }
}
fn via_t[T](x: int) -> int { return T.decode(x) }
fn main() {}
"#,
        "V1010",
        "has no associated function decode",
    );
    expect_reject(
        "static call not in declared bound",
        r#"
trait Only {
    fn other(x: int) -> int
}
trait Decode {
    fn decode(x: int) -> int
}
struct Wrap { v: int }
impl Decode for Wrap {
    fn decode(x: int) -> int { return x }
}
fn via_t[T: Only](x: int) -> int { return T.decode(x) }
fn main() {
    let _ = via_t.[Wrap](1)
}
"#,
        "V1010",
        "has no associated function decode",
    );
    expect_reject(
        "receiver method addressed statically",
        r#"
trait Metric {
    fn score(self) -> int
}
struct Plain { n: int }
impl Metric for Plain {
    fn score(self) -> int { return self.n }
}
fn via_t[T: Metric](x: int) -> int { return T.score(x) }
fn main() {}
"#,
        "V1010",
        "requires a receiver",
    );
    expect_reject(
        "ambiguous associated function across bounds",
        r#"
trait A { fn make(x: int) -> int }
trait B { fn make(x: int) -> int }
struct W { v: int }
impl A for W { fn make(x: int) -> int { return x } }
impl B for W { fn make(x: int) -> int { return x } }
fn via_t[T: A + B](x: int) -> int { return T.make(x) }
fn main() {}
"#,
        "V1010",
        "ambiguous associated function make",
    );
    expect_reject(
        "static call argument mismatch",
        r#"
trait Decode {
    fn decode(x: int) -> int
}
struct Wrap { v: int }
impl Decode for Wrap {
    fn decode(x: int) -> int { return x }
}
fn via_t[T: Decode](x: Str) -> int { return T.decode(x) }
fn main() {}
"#,
        "V1010",
        "expected int, found Str",
    );
}

#[test]
fn specialized_representation_covers_nested_dispatch_and_cleanup_shapes() {
    // Structural guard for the monomorphic representation: every shape
    // below must reach native code with all types concrete and dispatch
    // resolved. A substitution leak reaches mono_type/layout
    // unreachables and fails the run with a compiler panic instead of
    // succeeding here.
    let dir = temp();
    for source in [
        // Nested generic instantiation chains (outer -> middle -> leaf).
        r#"
fn leaf[T: Copy](x: T) -> T { return x }
fn middle[U: Copy](y: U) -> U { return leaf(y) }
fn outer[V: Copy](z: V) -> V { return middle(z) }
@derive(Copy)
struct Pt { x: int, y: int }
fn main() {
    assert(outer(41) + 1 == 42)
    let p = outer(Pt { x: 3, y: 4 })
    assert(p.x + p.y == 7)
}
"#,
        // Generic Drop instantiations at two type arguments; cleanup
        // hooks resolve per monomorphic type.
        r#"
view struct Counter { cell: view mut [int] }
impl Drop for Counter { fn drop(mut self) { self.cell[0] += 1 } }
fn counter(mut cell: Array[int, 1]) -> Counter from cell {
    return Counter { cell: mut cell[..] }
}
struct Token { v: int }
impl Drop for Token { fn drop(mut self) { } }
struct Pair[T, U] { a: T, tag: U }
impl[T, U] Drop for Pair[T, U] {
    fn drop(mut self) { }
}
fn main() {
    var p = Pair { a: Token { v: 7 }, tag: 5 }
    var q = Pair { a: 9, tag: 6 }
    assert(p.a.v == 7 and p.tag == 5)
    assert(q.a + q.tag == 15)
    var log = [0]
    {
        let c = counter(mut log)
        let _ = c
    }
    assert(log[0] == 1)
}
"#,
        // Closure capturing and mutating state across a generic callee.
        r#"
fn apply[T: Copy](x: T, visit: (T) -> void) { visit(x) }
fn run_with[T: Copy](x: T, base: int) -> int {
    var total = base
    apply(x, |n| { total += 1 })
    return total
}
fn main() {
    assert(run_with(9, 40) == 41)
    assert(run_with(true, 1) == 2)
}
"#,
        // Method on a generic struct dispatching a trait method on T.
        r#"
trait Render { fn render(self) -> int }
struct N { v: int }
impl Render for N { fn render(self) -> int { return self.v * 2 } }
struct Wrap[T] { inner: T }
impl[T: Render] Wrap[T] {
    fn via(self) -> int { return self.inner.render() }
}
fn main() {
    let w = Wrap { inner: N { v: 21 } }
    assert(w.via() == 42)
}
"#,
        // Static trait dispatch nested through another generic fn.
        r#"
trait Decode {
    type Value
    fn decode(x: int) -> Self.Value
}
struct D {}
impl Decode for D {
    type Value = int
    fn decode(x: int) -> int { return x * 3 }
}
fn via_static[T: Decode](x: int) -> T.Value { return T.decode(x) }
fn via_method[T: Decode](x: int) -> T.Value { return via_static.[T](x) }
fn main() {
    assert(via_method.[D](14) == 42)
}
"#,
        // Sort dispatch (Order) through a generic wrapper.
        r#"
fn sort_all[T: Order](mut xs: Array[T, 3]) -> ! AllocationError {
    xs.sort()?
}
fn main() {
    var xs: Array[int, 3] = [3, 1, 2]
    sort_all(mut xs)?
    assert(xs[0] == 1 and xs[1] == 2 and xs[2] == 3)
}
"#,
        // Fn-pointer parameter over a plain function.
        r#"
fn inc(x: int) -> int { return x + 1 }
fn apply_ptr(f: (int) -> int, x: int) -> int { return f(x) }
fn main() {
    assert(apply_ptr(inc, 41) == 42)
}
"#,
        // Trait default-method dispatch through a generic bound.
        r#"
trait Greeter {
    fn base(self) -> int
    fn doubled(self) -> int { return self.base() * 2 }
}
struct G { v: int }
impl Greeter for G { fn base(self) -> int { return self.v } }
fn via[T: Greeter](g: T) -> int { return g.doubled() }
fn main() {
    assert(via(G { v: 21 }) == 42)
}
"#,
    ] {
        write(dir.path(), "main.vro", source);
        expect_ok(vero(dir.path(), &["run", "main.vro"]));
    }

    // Root shapes stay non-generic in the checker, so empty-substitution
    // instantiation at roots can never leak a parameter type.
    expect_reject(
        "generic main",
        "fn main[T](x: T) {}\n",
        "V1010",
        "main must take no generic",
    );
    expect_reject(
        "aggregate const above scalar ceiling",
        "@derive(Copy)\nstruct Pt[T] { x: T, y: T }\nconst ORIGIN: Pt[int] = Pt { x: 0, y: 0 }\nfn main() {}\n",
        "V1010",
        "scalar constant evaluation ceiling",
    );
    expect_reject(
        "recursive owner instantiated with a view",
        "enum Tree[T] { Leaf(T), Node(Box[Tree[T]], Box[Tree[T]]) }\nfn bad(x: Tree[Str]) {}\nfn main() {}\n",
        "V1006",
        "cannot store a dependent view",
    );
}
