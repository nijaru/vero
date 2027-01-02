use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use vero::util::TempDir;

fn temp() -> TempDir {
    TempDir::new(&std::env::temp_dir()).unwrap()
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
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn reject(source: &str, code: &str, diagnostic: &str) {
    let dir = temp();
    fs::write(dir.path().join("main.vro"), source).unwrap();
    let out = vero(dir.path(), &["check", "main.vro"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && stderr.contains(code) && stderr.contains(diagnostic),
        "{stderr}"
    );
}

#[test]
fn scoped_approval_survives_receiver_erasure_and_forwarding() {
    let source = r#"struct Order { price: int }
enum Refusal { Closed, Failed }
trait Counter {
    fn sell(mut self, order: Order, approve: once (int) -> bool ! Refusal) -> int ! Refusal
}
fn buy(mut shop: dyn Counter, order: Order, limit: int) -> int ! Refusal {
    return shop.sell(order, |price| Ok(price <= limit))?
}
struct Shop { total: int }
impl Counter for Shop {
    fn sell(mut self, order, approve) {
        if order.price < 0 { fail .Closed }
        if not approve(order.price)? { fail .Failed }
        self.total += order.price
        return self.total
    }
}
struct Relay { shop: Shop }
impl Counter for Relay {
    fn sell(mut self, order, approve) { return forward(mut self.shop, order, take approve)? }
}
fn forward(mut shop: dyn Counter, order: Order, approve: once (int) -> bool ! Refusal) -> int ! Refusal {
    return shop.sell(order, take approve)?
}
fn exercise(mut shop: dyn Counter) {
    var calls = 0
    let Err(.Closed) = shop.sell(Order { price: -1 }, |p| { calls += 1; return Ok(true) }) else { trap() }
    assert(calls == 0)
    let Err(.Failed) = shop.sell(Order { price: 4 }, |p| { calls += 1; return Err(.Failed) }) else { trap() }
    assert(calls == 1)
    let Ok(total) = shop.sell(Order { price: 4 }, |p| { calls += 1; return Ok(true) }) else { trap() }
    assert(calls == 2 and total == 4)
}
fn main() {
    var shop = Shop { total: 0 }
    var relay = Relay { shop: Shop { total: 0 } }
    exercise(mut relay)
    exercise(mut shop)
    assert(shop.total == 4 and relay.shop.total == 4)
    assert((buy(mut shop, Order { price: 2 }, 3) catch _ => trap()) == 6)
}"#;
    let dir = temp();
    for program in [
        source.to_owned(),
        source.replace("buy(mut shop: dyn Counter", "buy[T: Counter](mut shop: T"),
    ] {
        fs::write(dir.path().join("main.vro"), program).unwrap();
        success(vero(dir.path(), &["run", "main.vro"]));
    }
}

#[test]
fn dyn_repeated_callback_uses_bound_associated_type() {
    let dir = temp();
    fs::write(
        dir.path().join("main.vro"),
        r#"trait Apply { type Item; fn twice(self, x: Self.Item, f: (Self.Item) -> int) -> int }
impl Apply for int {
    type Item = int
    fn twice(self, x, f) { return f(x) + f(x) }
}
fn inc(x: int) -> int { return x + 1 }
fn test(a: dyn Apply[Item = int]) {
    var count = 0
    assert(a.twice(2, |x| { count += x; return count }) == 6)
    assert(count == 4)
    assert(a.twice(3, inc) == 8)
    let cb: Box[own (int) -> int] = Box.new(own |x| x + count) catch _ => trap()
    assert(a.twice(3, cb) == 14)
}
fn main() { test(0) }"#,
    )
    .unwrap();
    success(vero(dir.path(), &["run", "main.vro"]));
}

#[test]
fn dyn_callbacks_preserve_projection_writeback_and_intrinsic_forwarding() {
    let dir = temp();
    let source = r#"trait Service {
    fn sorted(self, by: (int, int) -> Ordering) -> int
    fn echo(self, s: Str, f: pure (x: Str) -> Str from value x) -> Str from value s
    fn put(self, mut out: Str <= value s, s: Str, f: (mut dst: Str <= value x, x: Str) -> void)
}
impl Service for int {
    fn sorted(self, by) { var xs = [1, 3, 2]; xs.sort_unstable(by: by); return xs[0] }
    fn echo(self, s, f) { return f(s) }
    fn put(self, mut out, s, f) { f(mut out, s) }
}
fn run(a: dyn Service) {
    assert(a.sorted(|x, y| Order.cmp(y, x)) == 3)
    let s = text("test") catch _ => trap()
    let r = a.echo(s.str(), |x| x)
    var out = ""
    a.put(mut out, r, |mut d, x| { d = x })
    assert(out == "test")
}
fn main() { run(0) }"#;
    fs::write(dir.path().join("main.vro"), source).unwrap();
    success(vero(dir.path(), &["run", "main.vro"]));
    reject(
        &source.replace("assert(out", "drop(take s); assert(out"),
        "V1004",
        "live loan",
    );
    reject(
        &source.replace("|x| x)", "|x| { print(x) catch _ => trap(); return x })"),
        "V1010",
        "pure",
    );
}

#[test]
fn callback_joins_check_modes_before_pointer_formation() {
    reject(
        "fn save(f: own () -> int) {}\nfn main() { save({ || 1 }) }",
        "V1005",
        "expected owned callable",
    );
    for arg in [
        "{ once || 1 }",
        "if b { own once || 1 } else { inc }",
        "if b { own mut || 1 } else { inc }",
    ] {
        reject(
            &format!(
                "fn twice(f: () -> int) -> int {{ return f() + f() }}\nfn inc() -> int {{ return 2 }}\nfn bad(b: bool) {{ let _ = twice({arg}) }}\nfn main() {{}}"
            ),
            "V1010",
            "invocation mode",
        );
    }
    let dir = temp();
    fs::write(
        dir.path().join("main.vro"),
        r#"fn inc() -> int { return 2 }
fn run_once(f: once () -> int) -> int { return f() }
fn run_mut(f: own mut () -> int) -> int { return f() + f() }
fn test(b: bool) {
    assert(run_once(if b { once || 1 } else { inc }) == 1)
    assert(run_mut(if b { own mut || 1 } else { inc }) == 2)
}
fn main() { test(true) }"#,
    )
    .unwrap();
    success(vero(dir.path(), &["run", "main.vro"]));
}

#[test]
fn owned_joins_keep_one_environment_or_select_a_pointer() {
    let dir = temp();
    fs::write(
        dir.path().join("main.vro"),
        r#"fn inc(x: int) -> int { return x + 1 }
fn dec(x: int) -> int { return x - 1 }
fn own_it(f: own (int) -> int) -> int { return f(1) }
fn make(n: int) -> (int) -> int { return { take(n) |x| x + n } }
fn guarded(n: int, b: bool) -> (int) -> int { return if b { take(n) |x| x + n } else { trap() } }
fn make_fn(b: bool) -> (int) -> int { return if b { inc } else { dec } }
fn main() {
    assert(own_it(if true { inc } else { inc }) == 2)
    assert(own_it(if false { inc } else { dec }) == 0)
    assert(own_it({ inc }) == 2)
    assert(make(3)(1) == 4 and guarded(4, true)(1) == 5)
    assert(make_fn(false)(1) == 0)
}"#,
    )
    .unwrap();
    success(vero(dir.path(), &["check", "main.vro"]));
    success(vero(
        dir.path(),
        &["inspect", "--mir", "--decl", "main", "main.vro"],
    ));
    success(vero(dir.path(), &["run", "main.vro"]));
    reject(
        "fn make(n: int, b: bool) -> (int) -> int { return if b { take(n) |x| x + n } else { take(n) |x| x - n } }\nfn main() {}",
        "V1010",
        "expected",
    );
}

#[test]
fn loop_callback_contract_is_not_a_concrete_exit_type() {
    for (first, last) in [("inc", "own |x| x + k"), ("own |x| x + k", "inc")] {
        reject(
            &format!(
                r#"fn inc(x: int) -> int {{ return x + 1 }}
fn apply(f: own (int) -> int) -> int {{ return f(1) }}
fn bad(k: int, b: bool) -> int {{
    return apply({{ for {{ if b {{ break {first} }}; break {last} }} }})
}}
fn main() {{}}"#
            ),
            "V1010",
            "expected",
        );
    }
    inspect_and_run(
        r#"fn apply(f: own (int) -> int) -> int { return f(1) }
fn exercise(k: int) -> int { return apply({ for { break own |x| x + k } }) }
fn main() { assert(exercise(3) == 4) }"#,
        "exercise",
    );
}

#[test]
fn mutable_accessor_pointer_slots_are_invariant() {
    for result in [
        "fn(s: Str) -> Str from value s",
        "unsafe fn(s: Str) -> Str from ()",
    ] {
        reject(
            &format!(
                r#"struct Cell {{ f: fn(s: Str) -> Str from () }}
impl Cell {{ accessor always slot(mut self) -> mut {result} {{ yield mut self.f }} }}
fn main() {{}}"#
            ),
            "V1010",
            "exact signature",
        );
    }
}

#[test]
fn loop_pointer_joins_retain_dependencies_in_both_orders() {
    for (first, last) in [("w", "n"), ("n", "w")] {
        reject(
            &format!(
                r#"fn bad(b: bool, s: Str, w: fn(s: Str) -> Str from value s, n: fn(s: Str) -> Str from ()) -> Str from () {{
    let f = for {{ if b {{ break {first} }}; break {last} }}
    return f(s)
}}
fn main() {{}}"#
            ),
            "V1005",
            "returned view",
        );
    }
}

fn inspect_and_run(source: &str, decl: &str) {
    let dir = temp();
    fs::write(dir.path().join("main.vro"), source).unwrap();
    success(vero(
        dir.path(),
        &["inspect", "--mir", "--decl", decl, "main.vro"],
    ));
    success(vero(dir.path(), &["run", "main.vro"]));
}

#[test]
fn pointer_join_edges_widen_to_sibling_or_callback_contract() {
    inspect_and_run(
        r#"fn empty(s: Str) -> Str from () { return "" }
fn id(s: Str) -> Str from value s { return s }
fn left(x: Str, y: Str) -> Str from value x { return x }
fn right(x: Str, y: Str) -> Str from value y { return y }
fn apply(f: (x: Str, y: Str) -> Str from (value x, value y)) -> Str from () { return f("L", "R") }
fn exercise(b: bool) {
    let n: fn(s: Str) -> Str from () = empty
    let w: fn(s: Str) -> Str from value s = id
    let f = if b { n } else { w }
    let g = if b { w } else { n }
    let h = for { if b { break n }; break w }
    assert(f("a") == (if b { "" } else { "a" }))
    assert(g("a") == (if b { "a" } else { "" }))
    assert(h("a") == f("a"))
    let l: fn(x: Str, y: Str) -> Str from value x = left
    let r: fn(x: Str, y: Str) -> Str from value y = right
    assert(apply(if b { l } else { r }) == (if b { "L" } else { "R" }))
}
fn main() { exercise(true); exercise(false) }"#,
        "exercise",
    );
}

#[test]
fn local_callback_annotations_constrain_the_literal_without_erasing_it() {
    let source = r#"fn apply(f: (pure (int) -> int) + Share) -> int { return f(2) }
fn exercise() {
    let offset = 3
    let add: (pure (int) -> int) + Share = |x| x + offset
    let sub: (pure own (int) -> int) + Send = own |x| x - offset
    let finish: once (int) -> int = once |x| x
    assert(finish(sub(apply(add))) == 2)
}
fn main() { exercise() }"#;
    inspect_and_run(source, "exercise");
    reject(
        &source.replace("finish(sub(apply(add)))", "finish(finish(sub(apply(add))))"),
        "V1001",
        "use of moved",
    );
    reject(
        &source.replace("once |x|", "|x|"),
        "V1010",
        "invocation mode",
    );
    reject(
        &source.replace("own |x|", "|x|"),
        "V1005",
        "expected owned callable",
    );
    for (annotation, reason) in [
        ("pure (int) -> void", "cannot mutate a captured place"),
        ("((int) -> void) + Share", "does not implement Share"),
    ] {
        reject(
            &format!(
                "fn main() {{ var n = 0; let count: {annotation} = |x| {{ n += x }}; count(2) }}"
            ),
            "V1010",
            reason,
        );
    }
}

#[test]
fn named_scoped_literals_prove_purity_only_when_required() {
    let source = r#"fn apply[R](f: pure (int) -> R) -> R { return f(2) }
fn ordinary(f: (int) -> int) -> int { return f(2) }
fn exercise() {
    let offset = 3
    let add = |x: int| x + offset
    let before = ordinary(add)
    let result = apply(add)
    assert(before == 5 and result == before and ordinary(add) == result)
    var total = 0
    let count = |x: int| { total += x; return total }
    assert(ordinary(count) == 2)
}
fn main() { exercise() }"#;
    inspect_and_run(source, "exercise");
    reject(
        &source.replace("ordinary(count)", "apply(count)"),
        "V1010",
        "cannot mutate a captured place",
    );
    reject(
        &source
            .replace("let offset = 3", "var xs = [1, 2]; let s = mut xs[..]")
            .replace("x + offset", "x + s.len()"),
        "V1010",
        "cannot capture mutable caller storage",
    );
    reject(
        &source.replace("|x: int| x + offset", "|x| x + offset"),
        "V1010",
        "cannot infer the type of closure parameter",
    );
    reject(
        "fn apply(f: pure (int) -> int) -> int { return f(2) }\nfn bad(f: (int) -> int) -> int { return apply(f) }",
        "V1010",
        "expected pure",
    );
}

#[test]
fn partial_callback_hints_preserve_named_function_purity() {
    let source = r#"pure fn inc(x: int) -> int { return x + 1 }
pure fn dec(x: int) -> int { return x - 1 }
fn use_it[R](f: pure (int) -> R) -> R { return f(2) }
fn exercise(b: bool) {
    let single = use_it({ inc })
    let chosen = use_it(if b { inc } else { dec })
    assert(single == 3 and chosen == (if b { 3 } else { 1 }))
    let p: fn(int) -> int = inc
    let q = if b { p } else { |x| x - 1 }
    assert(q(2) == chosen)
    let r = if b { p } else { if b { |x| x + 1 } else { |x| x - 1 } }
    assert(r(2) == chosen)
}
fn main() { exercise(true); exercise(false) }"#;
    inspect_and_run(source, "exercise");
    for name in ["inc", "dec"] {
        reject(
            &source.replace(&format!("pure fn {name}"), &format!("fn {name}")),
            "V1010",
            "function declared pure",
        );
    }
}

#[test]
fn pointer_value_widening_survives_mir_stores_and_returns() {
    inspect_and_run(
        r#"fn empty(s: Str) -> Str from () { return "" }
fn widen(p: fn(s: Str) -> Str from ()) -> fn(s: Str) -> Str from value s {
    var local: fn(s: Str) -> Str from value s = p
    local = p
    assert(local("abc") == "")
    return p
}
fn main() { assert(widen(empty)("xyz") == "") }"#,
        "widen",
    );
}

#[test]
fn pointer_dependencies_widen_only_as_values() {
    let dir = temp();
    let prefix = r#"fn empty(s: Str) -> Str from () { return "" }
fn use_it(f: (x: Str) -> Str from value x) {}
"#;
    fs::write(dir.path().join("main.vro"), format!("{prefix}fn main() {{ let p: fn(s: Str) -> Str from () = empty; use_it(p); use_it({{ p }}); use_it(if true {{ p }} else {{ p }}) }}")).unwrap();
    success(vero(dir.path(), &["run", "main.vro"]));
    reject(
        &format!(
            "{prefix}fn update(mut f: fn(s: Str) -> Str from value s) {{}}\nfn main() {{ var p: fn(s: Str) -> Str from () = empty; update(mut p) }}"
        ),
        "V1010",
        "exact signature",
    );
}

#[test]
fn partial_callback_hints_reach_only_value_tails() {
    let dir = temp();
    fs::write(
        dir.path().join("main.vro"),
        r#"fn use_it[R](f: (int) -> R) -> R { return f(2) }
fn check_only[R](f: (int) -> R) {}
fn verify[const B: bool]() {
    check_only(if true { |x| x + 1 } else { |x| x - 1 })
    assert(use_it(if true { |x| x + 1 } else { |x| x - 1 }) == 3)
    assert(use_it(match 1 { 0 => |x| x + 1, _ => |x| x - 1 }) == 1)
    assert(use_it(comptime if B { |x| x + 1 } else { |x| x - 1 }) == 3)
    assert(use_it({ |x| x + 1 }) == 3)
    let repeated = use_it({ for { break |x| x + 1 } })
    let direct = use_it(for { break |x| x - 1 })
    assert(repeated == 3 and direct == 1)
}
fn main() { verify.[true]() }"#,
    )
    .unwrap();
    success(vero(dir.path(), &["run", "main.vro"]));
    for (arm, reason) in [("x + k", "capture-free"), ("true", "expected")] {
        reject(
            &format!(
                "fn use_it[R](f: (int) -> R) {{}}\nfn main() {{ let k = 3; use_it(if true {{ |x| {arm} }} else {{ |x| x - 1 }}) }}"
            ),
            "V1010",
            reason,
        );
    }
}

#[test]
fn inline_callback_joins_preserve_the_interface() {
    let dir = temp();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'calls'\nentry = 'src'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("src/actions")).unwrap();
    fs::write(
        root.join("src/actions/lib.vro"),
        r#"pub fn apply(n: int, f: (int) -> int) -> int { return f(n) }
pub fn clean(f: pure (int) -> int) -> int { return f(10) }
pub fn mobile(f: (own (int) -> int) + Send) -> int { return f(10) }
pub fn owned(f: own (int) -> int) -> int { return f(10) }
pub fn single(f: once (int) -> int) -> int { return f(10) }
pub fn lend(s: Str, f: (x: Str) -> Str from value x) -> Str from value s { return f(s) }
pub fn independent(f: (x: Str) -> Str from ()) {}
"#,
    )
    .unwrap();
    let prefix = r#"import .actions.{apply, clean, mobile, owned, single, lend, independent}
pure fn inc(x: int) -> int { return x + 1 }
pure fn dec(x: int) -> int { return x - 1 }
fn id(x: Str) -> Str from value x { return x }
fn empty(x: Str) -> Str from () { return "" }
"#;
    let path = root.join("src/main.vro");
    let caller = r#"fn selected[const B: bool]() -> int { return apply(10, comptime if B { inc } else { dec }) }
fn verify(b: bool, k: int, want: int) {
    let op = if b { inc } else { dec }
    assert(apply(10, inc) == 11)
    assert(apply(10, op) == want)
    assert(apply(10, if b { inc } else { dec }) == want)
    assert(apply(10, match k { 0 => inc, _ => dec }) == want)
    assert(apply(10, { inc }) == 11)
    assert(apply(10, if b { |x| x + 1 } else { dec }) == want)
    assert(apply(10, if b { |x| x + 1 } else { |x| x - 1 }) == want)
    assert(clean(if b { inc } else { dec }) == want)
    assert(mobile(if b { inc } else { dec }) == want)
    assert(owned(if b { inc } else { dec }) == want)
    assert(single(if b { inc } else { dec }) == want)
    assert(lend("word", if b { id } else { empty }) == (if b { "word" } else { "" }))
}
fn main() {
    verify(true, 0, 11)
    verify(false, 1, 9)
    assert(selected.[true]() == 11 and selected.[false]() == 9)
}
"#;
    fs::write(&path, format!("{prefix}{caller}")).unwrap();
    success(vero(root, &["check"]));
    success(vero(root, &["run"]));
    for (body, reason) in [
        (
            "let k = 5; return apply(10, if b { |x| x + k } else { inc })",
            "capture-free",
        ),
        ("return apply(10, { let y = 1; |x| x + y })", "capture-free"),
        ("return apply(10, if b { f } else { inc })", "V1005"),
        (
            "let k = 5; let local = |x: int| x + k; return apply(10, if b { local } else { inc })",
            "V1005",
        ),
        (
            "return clean(if b { impure } else { inc })",
            "declared pure",
        ),
        ("return apply(10, if b { update } else { inc })", "expected"),
        (
            "return apply(10, if b { flag } else { inc })",
            "expected fn(int) -> int",
        ),
        (
            "independent(if b { id } else { empty }); return 0",
            "dependency",
        ),
        ("let op: (int) -> int = inc; return op(10)", "V0501"),
    ] {
        let caller = format!(
            "{prefix}fn impure(x: int) -> int {{ return x }}
fn update(mut x: int) -> int {{ return x }}
fn flag(x: int) -> bool {{ return x > 0 }}
fn bad(f: (int) -> int, b: bool) -> int {{ {body} }}
fn main() {{}}"
        );
        fs::write(&path, caller).unwrap();
        let out = vero(root, &["check"]);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && err.contains(reason),
            "{body}: {err}"
        );
    }
}

#[test]
fn independent_results_survive_helper_extraction_and_callback_adaptation() {
    let dir = temp();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'calls'\nentry = 'src'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("src/labels")).unwrap();
    let helper = root.join("src/labels/lib.vro");
    let library = r#"pub fn label(s: Str) -> Str from () {
    return if s.is_empty() { "empty" } else { "present" }
}
pub fn labels(s: Str) -> (Str from value s, Str from ()) { return (s, "present") }
pub fn decode(s: Str) -> (Str from value s) ! (Str from ()) {
    if s.is_empty() { fail "empty" }
    return s
}
pub fn apply(s: Str, f: (x: Str) -> Str from ()) -> Str from () { return f(s) }
pub fn suffix(s: Str, offset: int) -> Str { return s.slice(offset..) }
pub fn flag(ok: bool) -> Str { return if ok { "yes" } else { "no" } }
"#;
    fs::write(&helper, library).unwrap();
    fs::write(
        root.join("src/main.vro"),
        r#"import .labels.{label, labels, apply, decode, suffix, flag}
import std.text.Text
fn independent() -> Str {
    let local = text("word") catch _ => trap()
    let (_, second) = labels(local.str())
    return second
}
fn classify() -> Str {
    let local = text("word") catch _ => trap()
    return apply(local.str(), label)
}
fn status() -> Str {
    let ok = true
    return flag(ok)
}
fn main() {
    assert(independent() == "present")
    assert(classify() == "present")
    assert(status() == "yes")
    let slice: fn(Str, int) -> Str = suffix
    assert(slice("word", 2) == "rd")
    let Err(reason) = decode("") else { assert(false); return }
    assert(reason == "empty")
}
"#,
    )
    .unwrap();
    success(vero(root, &["fmt"]));
    success(vero(root, &["fmt", "--check"]));
    assert!(
        fs::read_to_string(&helper)
            .unwrap()
            .contains("(x: Str) -> Str from ()")
    );
    success(vero(root, &["check"]));
    success(vero(root, &["run"]));
    let api = success(vero(root, &["inspect", "--api", "src/labels"]));
    for signature in [
        "label(s: Str) -> Str from ()",
        "suffix(s: Str, offset: int) -> Str from s",
        "f: (arg0: Str) -> Str from ()",
        "(Str from value s, Str from ())",
        "(Str from value s) ! (Str from ())",
    ] {
        assert!(api.contains(signature), "{api}");
    }

    // Use a direct caller: adding a default also changes the callable arity.
    fs::write(
        root.join("src/main.vro"),
        r#"import .labels.label
import std.text.Text
fn describe() -> Str { let local = text("word") catch _ => trap(); return label(local.str()) }
fn main() { assert(describe() == "present") }
"#,
    )
    .unwrap();
    for params in ["s: Str", "s: Str, n: int = 0"] {
        let edited = library.replace("label(s: Str)", &format!("label({params})"));
        fs::write(&helper, &edited).unwrap();
        success(vero(root, &["check"]));
        fs::write(&helper, edited.replacen(" from ()", "", 1)).unwrap();
        for args in [&["check"][..], &["check", "--no-cache"]] {
            let out = vero(root, args);
            assert!(
                !out.status.success() && String::from_utf8_lossy(&out.stderr).contains("V1005"),
                "{out:?}"
            );
        }
    }
}

#[test]
fn elision_distinguishes_direct_loans_forwarding_and_independent_errors() {
    let dir = temp();
    let root = dir.path();
    let provider = r#"pub fn forward[T](take item: T) -> T { return take item }
pub fn first[E](line: Str, accept: (Str) -> bool) -> Str? ! E {
    if accept(line) { return Some(line) }
    return None
}
pub fn both(line: Str, fallback: Str) -> Str { return "ok" }
pub trait Source { fn word(self) -> Str? }
pub struct Doc { bytes: Text }
impl Source for Doc { fn word(self) -> Str? from self { return Some(self.bytes.str()) } }
"#;
    fs::write(root.join("main.vro"), provider).unwrap();
    let api = success(vero(root, &["inspect", "--api", "main.vro"]));
    for signature in [
        "forward[T](take item: T) -> T from value item",
        "first[E](line: Str, accept: (Str) -> bool) -> (Option[Str] from line) ! (E from ())",
        "both(line: Str, fallback: Str) -> Str from ()",
    ] {
        assert!(api.contains(signature), "{api}");
    }
    reject(
        r#"view struct Row { word: Str }
fn main() {
    let project = |line: Str| Row { word: line }
    assert(project("abc").word == "abc")
}"#,
        "V1005",
        "does not allow its result to borrow from 'line'",
    );
    reject(
        "view struct Row { word: Str }\nfn borrowed(take row: Row) -> Str { return row.word }",
        "V1005",
        "include 'value row'",
    );
    reject(
        "fn either(line: Str, fallback: Str) -> Str { return line }",
        "V1005",
        "include 'value line'",
    );
}

#[test]
fn empty_bounds_are_checked_not_elided() {
    for source in [
        "fn bad(s: Str) -> Str from () { return s }",
        "fn bad(s: Str) -> (Str from s, Str from ()) { return (\"ok\", s) }",
        "fn bad(s: Str) -> (Str from s) ! (Str from ()) { fail s }",
        "fn bad[T](take x: T) -> T from () { return take x }",
        "fn bad[T: Copy](s: Str, control: T) -> Str { return s }",
        "trait Label { fn label(self, s: Str) -> Str from () }\nstruct Test {}\nimpl Label for Test { fn label(self, s: Str) -> Str { return s } }",
        "fn apply(s: Str, f: (x: Str) -> Str from ()) -> Str from () { return f(s) }\nfn bad(s: Str) -> Str from () { return apply(\"\", |x| s) }",
        "fn prefix(xs: List[int], n: int) -> view [int] { return xs[..n] }\nfn bad() -> view [int] { let list = List.from([1, 2]) catch _ => trap(); return prefix(list, 1) }",
    ] {
        reject(
            &format!("{source}\nfn main() {{}}"),
            "V1005",
            "returned view",
        );
    }
    reject(
        "fn broad(s: Str) -> Str { return \"ok\" }\nfn main() { let f: fn(x: Str) -> Str from () = broad }",
        "V1010",
        "erase a return backing dependency",
    );
    reject(
        "fn bad(s: Str) -> int from () { return 1 }\nfn main() {}",
        "V1010",
        "requires a result that can carry a view",
    );
    reject(
        "fn bad(s: Str) -> (Str from (), Str) from () { return (s, s) }\nfn main() {}",
        "V1010",
        "cannot combine",
    );
    reject(
        "fn bad(mut out: Str <= ()) {}\nfn main() {}",
        "V0301",
        "writeback origin",
    );
}

#[test]
fn callable_dependencies_bind_each_invocation_not_the_environment() {
    let dir = temp();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'calls'\nentry = 'src'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("src/helper")).unwrap();
    fs::write(root.join("src/helper/lib.vro"), r#"pub fn apply(s: Str, f: (x: Str) -> Str from value x) -> Str from value s { return f(s) }
pub fn first(a: Str, b: Str) -> Str from value a { return a }
pub fn pass(a: Str, b: Str, f: (x: Str, y: Str) -> Str from value x) -> Str from value a { return f(a, b) }
pub fn save(mut dst: Str <= value s, s: Str) { dst = s }
pub fn publish(mut dst: Str <= value s, s: Str, f: (mut out: Str <= value input, input: Str) -> void) { f(mut dst, s) }
pub fn id(x: Str) -> Str from value x { return x }
pub fn pair(a: Str, b: Str) -> (Str from value a, Str from value b) { return (a, b) }
pub fn project(a: Str, b: Str, f: (x: Str, y: Str) -> (Str from value x, Str from value y)) -> Str from value a {
    let (first, _) = f(a, b)
    return first
}
"#).unwrap();
    let path = root.join("src/main.vro");
    fs::write(
        &path,
        r#"import .helper.{apply, first, pass, save, publish, id, pair, project}
fn main() {
    let a = text("long")?
    let b = text("short")?
    let p: fn(Str) -> Str = id
    let local = own |s: Str| s
    assert(local(a.str()) == p(a.str()))
    let x = apply(a.str(), id)
    let y = apply(a.str(), |v| v)
    let z = pass(a.str(), b.str(), first)
    let w = project(a.str(), b.str(), pair)
    let tag = 42
    let v = apply(a.str(), |input| { assert(tag == 42); return input })
    let inferred = first
    let r = inferred(a.str(), b.str())
    drop(take b)
    assert(w == x and v == x and r == x)
    var target = ""
    publish(mut target, a.str(), save)
    let writer: fn(mut slot: Str <= value src, src: Str) -> void = save
    writer(mut target, a.str())
    assert(x == "long" and x == y and y == z and p(a.str()) == target)
}
"#,
    )
    .unwrap();
    success(vero(root, &["fmt"]));
    success(vero(root, &["fmt", "--check"]));
    success(vero(root, &["check"]));
    let api = success(vero(root, &["inspect", "--api", "src/helper"]));
    assert!(
        api.contains("from value arg0") && api.contains("<= value arg1"),
        "{api}"
    );
    success(vero(root, &["run"]));
    for action in [
        "let saved = apply(a.str(), id)",
        "let f = own |s: Str| s; let saved = f(a.str())",
        "var saved = \"\"; publish(mut saved, a.str(), |mut d, x| { d = x })",
        "let p: fn(Str) -> Str = id; let saved = p(a.str())",
        "let f = save; var saved = \"\"; f(mut saved, a.str())",
        "var saved = \"\"; publish(mut saved, a.str(), save)",
    ] {
        fs::write(&path, format!("import .helper.{{apply, id, publish, save}}\nfn main() {{\n    let a = text(\"x\")?\n    {action}\n    drop(take a)\n    assert(saved == \"x\")\n}}\n")).unwrap();
        let out = vero(root, &["check", "--message-format", "json"]);
        assert!(!out.status.success(), "{action}");
        let diag: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(diag["code"], "V1004", "{diag}");
        assert_eq!(diag["primary"]["line"], 5, "{diag}");
    }
    reject(
        "fn apply(s: Str, f: (x: Str) -> Str from value x) -> Str from value s { return f(s) }\nfn bad(a: Str, b: Str) -> Str from value a { return apply(a, |x| b) }\nfn main() {}",
        "V1005",
        "returned view would escape",
    );
    reject(
        "fn bad(a: Str, f: (x: Str) -> Str from value a) {}\nfn main() {}",
        "V1010",
        "unknown from parameter a",
    );
}

#[test]
fn callback_signatures_supply_context_across_arguments() {
    let dir = temp();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'callbacks'\nroot = '.'\nentry = 'app'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("app/helpers")).unwrap();
    fs::write(
        root.join("app/helpers/lib.vro"),
        r#"
pub fn apply[T, R: Storable](project: (T) -> R, x: T) -> R { return project(x) }
pub fn combine[T](f: (int, T) -> int, x: T) -> int { return f(10, x) }
pub fn merge[T: Storable](f: (T, T) -> T, a: T, b: T) -> T { return f(a, b) }
pub fn relay[T: Storable, E: Storable](project: (int) -> Result[T?, E], consume: (T) -> void) -> ! E {
    if let Some(item) = project(7)? { consume(item) }
}
"#,
    )
    .unwrap();
    fs::write(
        root.join("app/main.vro"),
        r#"import .helpers.{apply, combine, merge, relay}
fn widen(x: u8) -> int { return x.widen.[int]() }
fn narrow(n: int) -> u8? ! int { return Some(n.exact.[u8]().or_trap()) }
fn callbacks() -> ! int {
    var sum = 0
    let stored = |n: int| narrow(n)
    let pointer: fn(int) -> Result[u8?, int] = narrow
    relay(consume: |x| { sum += widen(x) }, project: narrow)?
    relay(consume: |x| { sum += widen(x) }, project: stored)?
    relay(consume: |x| { sum += widen(x) }, project: pointer)?
    relay(consume: |x| { sum += widen(x) }, project: |n| -> u8? ! int { return narrow(n)? })?
    assert(sum == 28)
}
trait Apply {
    fn apply[T, R: Storable](self, f: (T) -> R, x: T) -> R
    fn both[T](self, a: (T) -> int, b: (T) -> int, x: T) -> int
}
struct Runner {}
impl Apply for Runner {
    fn apply[T, R: Storable](self, f: (T) -> R, x: T) -> R { return f(x) }
    fn both[T](self, a: (T) -> int, b: (T) -> int, x: T) -> int { return a(x) + b(x) }
}
fn via[A: Apply](runner: A, byte: u8) -> int {
    assert(runner.both(|x| widen(x), |y: u8| widen(y), 7) == 14)
    return runner.apply(|n| n.widen.[int](), byte)
}
fn main() {
    let Ok(()) = callbacks() else { assert(false); return }
    let byte: u8 = 9
    assert(via(Runner {}, byte) == 9)
    let first = apply(|x| x.widen.[int](), byte)
    let last = apply(x: byte, project: |x| x.widen.[int]())
    assert(first == 9 and last == first)
    assert(apply(|x| x.widen.[int](), 7u8) == 7)
    assert(apply(|x| x.widen.[int](), -3i16) == -3)
    assert(apply(|xs| xs[1].widen.[int](), [0, byte, 2]) == 9)
    let rows = [[0, 1], [2, byte]]
    let cell = apply(|xs| widen(xs[0][1]), rows)
    assert(apply(|xs| widen(xs[0][1]), [[0, 1], [2, byte]]) == cell)
    assert(apply(|xs| widen(xs[1][1]), [[2, byte], [0, 1]]) == cell)
    assert(apply(|xs: Array[u8, 3]| xs[2].widen.[int](), [0, 1, 2]) == 2)
    let text = text("abc")?
    assert(apply(|xs: Array[Str, 1]| xs[0].len(), [text]) == 3)
    assert(apply(|x| x.len(), "example") == 7)
    assert(apply(|x| x.len(), b"abc") == 3)
    assert(apply(|x| x.widen.[int](), b'A') == 65)
    assert(apply(|x| if x { 1 } else { 0 }, true) == 1)
    let named = apply(widen, 7)
    let pointer: fn(u8) -> int = widen
    let stored = apply(pointer, 8)
    let typed = apply(|n: u8| n.widen.[int]() + 1, 9)
    let mixed = combine(|base, n: u8| base + n.widen.[int](), 11)
    let merged = merge(|a, b: u8| if a < b { 1 } else { 2 }, 5, 6)
    let by_result = merge(|a, b| -> u8 { return a + b }, 3, 4)
    assert(merged == 1u8 and by_result == 7u8)
    assert(named == 7 and stored == 8 and typed == 10 and mixed == 21)
}"#,
    )
    .unwrap();
    success(vero(root, &["check"]));
    success(vero(root, &["run"]));
}

#[test]
fn inferred_callbacks_still_require_a_consistent_contract() {
    let send = "fn send[T: Storable](sink: (T) -> void, source: () -> T) { sink(source()) }";
    reject(
        &format!("{send}\nfn main() {{ send(|n| print(n) catch _ => assert(false), || 3u8) }}"),
        "V1010",
        "cannot infer the type of closure parameter 'n'",
    );
    reject(
        &format!(
            "{send}\nfn main() {{ var sum = 0; send(|n| {{ sum += n.widen.[int]() }}, || -> u8 {{ return sum.exact.[u8]().or_trap() }}) }}"
        ),
        "V1004",
        "conflicts with a live loan",
    );
    reject(
        "fn apply[T](f: (T) -> int, x: T) -> int { return f(x) }\nfn main() { let byte: u8 = 7; let y = apply(|x: bool| 1, byte) }",
        "V1010",
        "expected (u8) -> int",
    );
    reject(
        "fn run[T](f: (T) -> void, x: T) { f(x) }\nfn main() { var x = 3; run(|y| { x += y }, x) }",
        "V1004",
        "access conflicts with a live loan",
    );
    for (source, message) in [
        (
            "fn run[T: Storable](f: (T) -> int) {}\nfn main() { run(|x: Str| 1) }",
            "type Str does not implement Storable",
        ),
        (
            "fn run[T](f: (T) -> int) {}\nfn main() { run(|x| 1) }",
            "cannot infer the type of closure parameter 'x'",
        ),
        (
            "fn run[T](f: (T, T) -> int) {}\nfn main() { run(|x: u8, y: int| 1) }",
            "expected (u8, u8) -> int",
        ),
        (
            "fn run[T](f: (T) -> void) {}\nfn edit(mut x: u8) { x = 2 }\nfn main() { run(edit) }",
            "mut u8",
        ),
        (
            "fn run[T](f: (int, T) -> int) {}\nfn main() { run(|x: bool, y: u8| 1) }",
            "expected (int, u8) -> int",
        ),
        (
            "fn run[T](f: (x: T, y: Str) -> Str from value y) {}\nfn left(x: Str, y: Str) -> Str from value x { return x }\nfn main() { run(left) }",
            "from value arg1",
        ),
    ] {
        reject(source, "V1010", message);
    }
}

#[test]
fn action_restrictions_follow_the_declared_operation() {
    for (body, message) in [
        ("other()", "named callback"),
        ("invoke(other)", "action restriction"),
        ("defer { other() }", "named callback"),
        ("print(1) catch _ => {}", "named callback"),
    ] {
        reject(
            &format!(
                "fn invoke(f: () -> void) via f {{ f() }}\nfn wrapper(f: () -> void, other: () -> void) via f {{ {body} }}\nfn main() {{}}"
            ),
            "V1010",
            message,
        );
    }
    for (source, message) in [
        (
            "pub fn helper() -> int { return 1 }\npure fn bad() -> int { return helper() }",
            "action restriction",
        ),
        (
            "fn bad(mut x: int, f: () -> void) via f { x += 1; f() }",
            "mutable caller access",
        ),
        (
            "fn apply(f: pure (int) -> int) -> int { return f(1) }\nfn bad() -> int { var xs = [1, 2]; let s = mut xs[..]; return apply(|_| s.len()) }",
            "cannot capture mutable caller storage",
        ),
        ("pure fn bad(f: () -> void) { f() }", "pure contract"),
        ("fn bad(n: int) via n {}", "scoped serial callback"),
        ("fn bad() via missing {}", "unknown via parameter"),
        ("pure fn bad[T](take item: T) {}", "cleanup contract"),
        (
            r#"struct Tag { n: int }
impl Drop for Tag { fn drop(mut self) { print(self.n) catch _ => trap() } }
enum Problem { Bad(Tag) }
pure fn discard(take e: Problem) {}"#,
            "Tag has no checked pure storage",
        ),
        (
            r#"struct Tag { n: int }
impl Equal for Tag { fn eq(self, other: Self) -> bool { print(self.n) catch _ => trap(); return true } }
pure fn same(a: Tag, b: Tag) -> bool { return a == b }"#,
            "pure contract",
        ),
        (
            r#"type Rule = (pure (int) -> int) + Send"#,
            "must be a direct function result",
        ),
        (
            r#"enum Error { Fault }
impl Drop for Error { fn drop(mut self) { print(1) catch _ => trap() } }
pure fn bad() -> int ! Error { fail .Fault }"#,
            "Error has no checked pure storage",
        ),
    ] {
        reject(&format!("{source}\nfn main() {{}}"), "V1010", message);
    }
}

#[test]
fn pure_invocation_is_checked_at_formation_and_survives_storage() {
    let dir = temp();
    let program = r#"
pure fn increment(x: int) -> int { return x + 1 }
fn named() -> (pure (int) -> int) + Send { return increment }
pure fn apply[T](x: T, f: pure (T) -> int) -> int { return f(x) }
fn reader(limit: int) -> (pure (int) -> Result[int, int]) + Send ! int {
    if limit < 0 { fail 1 }
    print("prepared") catch _ => assert(false)
    return own |x| -> Result[int, int] { return if x > limit { Err(2) } else { Ok(x) } }
}
fn choose(left: bool) -> pure (a: Str, b: Str) -> Str from (value a, value b) {
    return own |a, b| if left { a } else { b }
}
fn main() {
    let n = 4
    assert(apply(3, increment) == 4)
    let step = named()
    assert(apply(3, step) == 4)
    assert(apply(3, |x| x + n) == 7)
    let Err(1) = reader(-1) else { assert(false); return }
    let Ok(read) = reader(5) else { assert(false); return }
    let Ok(4) = read(4) else { assert(false); return }
    let Err(2) = read(6) else { assert(false); return }
    let pick = choose(false)
    let right = text("right")?
    let selected = pick("left", right.str())
    drop(take pick)
    assert(selected == "right")
}
"#;
    fs::write(dir.path().join("main.vro"), program).unwrap();
    assert_eq!(
        success(vero(dir.path(), &["run", "main.vro"])),
        "prepared\n"
    );
    reject(
        &program.replace("drop(take pick)", "drop(take right)"),
        "V1004",
        "live loan",
    );
    reject(
        &program.replace("pure fn increment", "fn increment"),
        "V1010",
        "declared pure",
    );
    reject(
        &program.replace(
            "|x| x + n",
            "|x| { print(x) catch _ => assert(false); return x + n }",
        ),
        "V1010",
        "pure contract",
    );
    reject(
        &program
            .replace("|x| x + n", "|x| { n += 1; return x + n }")
            .replace("let n = 4", "var n = 4"),
        "V1010",
        "cannot mutate a captured place",
    );
}

#[test]
fn pure_explicit_output_allows_mut_params_and_simd_but_forbids_captured_mutation() {
    let dir = temp();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'pure_out'\nentry = 'src'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("src/main.vro"),
        r#"import std.simd.Simd

pure fn bump(mut x: int, delta: int) {
    x += delta
}

pure fn scale_chunk(factor: f32, mut chunk: [f32]) {
    var i = 0
    for i + 4 <= chunk.len() {
        let v = Simd.[f32, 4].load(chunk, i)
        let s = Simd.[f32, 4].splat(factor)
        (v * s).store(mut chunk, i)
        i += 4
    }
    for i < chunk.len() {
        chunk[i] = chunk[i] * factor
        i += 1
    }
}

fn apply_chunk(mut xs: [f32], op: (pure (int, mut [f32]) -> void) + Share) {
    op(0, mut xs)
}

fn main() {
    var v = 10
    bump(mut v, 5)
    assert(v == 15)

    var data: Array[f32, 6] = [1.0f32, 2.0f32, 3.0f32, 4.0f32, 5.0f32, 6.0f32]
    let factor = 2.0f32
    apply_chunk(mut data[..], |_, mut chunk| scale_chunk(factor, mut chunk))
    assert(data[0] == 2.0f32 and data[3] == 8.0f32 and data[5] == 12.0f32)
}
"#,
    )
    .unwrap();
    success(vero(root, &["run", "--no-cache", "src"]));
}

#[test]
fn scoped_serial_callbacks_specialize_across_modules() {
    let dir = temp();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'callbacks'\nroot = '.'\nentry = 'app'\n",
    )
    .unwrap();
    fs::create_dir(root.join("app")).unwrap();
    fs::create_dir(root.join("app/visits")).unwrap();
    fs::write(
        root.join("app/visits/helpers.vro"),
        r#"
pub fn twice[T](x: T, visit: (T) -> void) via visit {
    visit(x)
    visit(x)
}
pub fn forward[T](x: T, visit: (T) -> void) via visit {
    twice(visit: visit, x: x)
}
"#,
    )
    .unwrap();
    fs::write(
        root.join("app/main.vro"),
        r#"import .visits.forward
fn exercise() {
    var total = 1
    forward(10, |n| { total += n })
    assert(total == 21)
    forward(3, |n| { total *= n })
    assert(total == 189)
}
fn main() { exercise() }
"#,
    )
    .unwrap();
    fs::write(
        root.join("app/callbacks_test.vro"),
        "test \"serial callback forwarding\" { exercise() }\n",
    )
    .unwrap();
    success(vero(root, &["check", "--manifest", "vero.toml"]));
    success(vero(root, &["run", "--manifest", "vero.toml"]));
    success(vero(root, &["test", "--manifest", "vero.toml"]));
    success(vero(
        root,
        &["build", "--manifest", "vero.toml", "-o", "built"],
    ));
    success(Command::new(root.join("built")).output().unwrap());
    let inspected = success(vero(
        root,
        &[
            "inspect",
            "app/main.vro",
            "--manifest",
            "vero.toml",
            "--at",
            "4:17",
            "--json",
        ],
    ));
    let info: Value = serde_json::from_str(&inspected).unwrap();
    let api = success(vero(root, &["inspect", "app/visits", "--api"]));
    assert!(api.contains("via visit"), "{api}");
    assert_eq!(info["captures"][0]["name"], "total", "{info}");
    assert_eq!(info["captures"][0]["formation"], "mut");
}

#[test]
fn local_scoped_closures_retain_loans_until_last_use() {
    let dir = temp();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'local'\nentry = 'src'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("src/search")).unwrap();
    fs::write(
        root.join("src/search/lib.vro"),
        r#"
pub fn find(input: Str, accept: mut (Str) -> bool) -> bool {
    let check = |row: Str| accept(row)
    let matches = |row: Str| check(row)
    for row in input.lines() {
        if matches(row) { return true }
    }
    return false
}
"#,
    )
    .unwrap();
    fs::write(
        root.join("src/main.vro"),
        r#"import .search.find
struct Stats { seen: int, files: int }
fn missing(row: Str) -> bool { return row.is_empty() }
fn lookup(key: Str) -> int {
    var stats = Stats { seen: 0, files: 0 }
    let project = |row: Str| {
        stats.seen += 1
        return row == key
    }
    if not find("a\nb", project) {
        stats.files += 1
        assert(find("c\nd\nlate", project))
    }
    stats.seen += 10
    return stats.seen + stats.files
}
fn both_read(a: () -> int, b: () -> int) -> int { return a() + b() }
fn call_int(f: (int) -> void, x: int) { f(x) }
fn apply_nested(cb: (int) -> void) {
    let w1 = |x: int| cb(x + 1)
    let w2 = |x: int| w1(x * 2)
    w2(3)
    call_int(w2, 4)
}
fn run_deferred() -> int {
    var runs = 0
    {
        let step = || { runs += 1 }
        defer step()
        let again = || step()
        again()
        step()
    }
    return runs
}
fn main() {
    let owner = text("d")?
    assert(lookup(owner.str()) == 15)
    assert(lookup("b") == 12)
    assert(find("a\n\nlast", missing))
    let base = 5
    let read = || base
    assert(both_read(read, read) == 10)
    assert(both_read(read, || read()) == 10)
    var total = 0
    apply_nested(|n| { total += n })
    assert(total == 16)
    assert(run_deferred() == 3)
    var runs = 0
    let step = || { runs += 1 }
    step()
    step()
    assert(runs == 2)
}
"#,
    )
    .unwrap();
    success(vero(root, &["check", "--no-cache", "src"]));
    success(vero(root, &["run", "--no-cache", "src"]));
    for body in [
        "step(); n = 0; step()",
        "defer step(); n = 0",
        "defer step(); call(step); n = 0",
        "let again = || step(); n = 0; again()",
        "let again = || step(); step(); again()",
        "for _ in 0..2 { step(); n = 0 }",
        "with(step, mut n)",
        "both(step, step)",
        "both(step, || step())",
        "let a = || step(); let b = || step(); both(a, b)",
    ] {
        reject(
            &format!(
                "fn call(f: () -> void) {{ f() }}\nfn both(a: () -> void, b: () -> void) {{ a(); b() }}\nfn with(f: () -> void, mut n: int) {{ f() }}\nfn main() {{ var n = 0; let step = || {{ n += 1 }}; {body} }}"
            ),
            "V1004",
            "conflicts with a live loan",
        );
    }
    for body in [
        "both(cb, cb)",
        "both(cb, || cb())",
        "let a = || cb(); let b = || cb(); both(a, b)",
    ] {
        reject(
            &format!(
                "fn both(a: () -> void, b: () -> void) {{ a(); b() }}\nfn forward(cb: () -> void) {{ {body} }}\nfn main() {{ var n = 0; forward(|| {{ n += 1 }}) }}"
            ),
            "V1004",
            "conflicts with a live loan",
        );
    }
    reject(
        "fn main() { var n = 0; var step = || { n += 1 }; step() }",
        "V1010",
        "scoped closure bindings cannot be writable",
    );
    reject(
        r#"fn main() {
        var backing = text("abc")?
        let slice = backing.str()
        let size = || slice.len()
        backing = text("")?
        let _ = size()
    }"#,
        "V1004",
        "conflicts with a live loan",
    );
    reject(
        "fn main() { let f = once || 1; let _ = f(); let _ = f() }",
        "V1001",
        "use of moved",
    );
    reject(
        "fn main() { let f = || 1; let pair = (f, 0) }",
        "V1005",
        "scoped callable cannot escape",
    );
    reject(
        "fn main() { let f = || 1; let g = own || f() }",
        "V1005",
        "owned closure cannot capture a scoped callable",
    );
    reject(
        "import std.sync.{Shared, SpawnError}\nfn main() -> void ! SpawnError { let s = Shared.new(1) catch _ => trap(); let f = || { var v = 0; with x = s.inspect() { v = x }; return v }; scope jobs { let h = jobs.spawn(|| f())?; let _ = (take h).join() } }",
        "V1010",
        "requires Share",
    );
    // Control is ordinary data, not an affine loop-exit signal.
    fs::write(
        root.join("src/main.vro"),
        r#"fn apply(visit: (int) -> Control) { let f = || visit(1); let _ = f() }
fn main() { apply(|_| .Stop) }"#,
    )
    .unwrap();
    success(vero(root, &["run", "--no-cache", "src"]));
}

#[test]
fn fail_targets_the_outer_result_but_only_a_fallible_header_wraps_success() {
    let invoke = "fn invoke(f: () -> Result[Result[int, int], int]) -> Result[Result[int, int], int] { return f() }";
    let dir = temp();
    let cases = r#"
fn main() {
    assert(invoke(|| fail 7) == Err(7))
    assert(invoke(|| -> Result[Result[int, int], int] { return Ok(Err(7)) }) == Ok(Err(7)))
    assert(invoke(|| -> Result[Result[int, int], int] { return Err(7) }) == Err(7))
    assert(invoke(|| -> Result[Result[int, int], int] { return Err(7) }) == Err(7))
    assert(invoke(|| -> Result[int, int] ! int { return Err(7) }) == Ok(Err(7)))
    assert(invoke(|| -> Result[int, int] ! int { fail 7 }) == Err(7))
}
"#;
    fs::write(dir.path().join("main.vro"), format!("{invoke}\n{cases}")).unwrap();
    success(vero(dir.path(), &["run", "main.vro"]));
    reject(
        "fn main() -> ! int { let f = || fail 7 }",
        "V1010",
        "no enclosing error result",
    );
    reject(
        &format!("{invoke}\nfn main() {{ let _ = invoke(|| 7) }}"),
        "V1010",
        "expected Result",
    );
}

#[test]
fn failure_stays_in_the_policy_across_extraction_and_storage() {
    let dir = temp();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'policies'\nentry = 'src'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("src/policy")).unwrap();
    let path = root.join("src/policy/lib.vro");
    let provider = r#"pub type Check = Result[bool, int]
pub fn run[T](x: T, test: (T) -> Check) -> Check { return test(x) }
pub fn named(n: int) -> Check {
    if n < 0 { fail n }
    return Ok(n == 2)
}
pub fn stored(limit: int) -> Box[own (int) -> Check] ! AllocationError {
    return Box.new(own |n| -> Check {
        if n < 0 { fail n }
        return Ok(n == limit)
    })?
}"#;
    fs::write(&path, provider).unwrap();
    fs::write(
        root.join("src/main.vro"),
        r#"import .policy.{run, named, stored}
fn main() {
    let policy = stored(2)?
    for n in [-1, 2, 3] {
        var checked = 0
        let result = run(n, |v| {
            defer { checked += 1 }
            if v < 0 { fail v }
            return Ok(v == 2)
        })
        assert(checked == 1)
        assert(result == named(n) and result == policy(n))
        if n < 0 { assert(result == Err(-1)) } else { assert(result == Ok(n == 2)) }
    }
}"#,
    )
    .unwrap();
    success(vero(root, &["run"]));

    // Replacing the callback's result with the success type must not send
    // its failure to the caller or silently supply a wrapper.
    fs::write(
        path,
        provider.replace("test: (T) -> Check) -> Check", "test: (T) -> bool) -> bool"),
    )
    .unwrap();
    let out = vero(root, &["check"]);
    assert!(
        !out.status.success()
            && String::from_utf8_lossy(&out.stderr).contains("no enclosing error result"),
        "{out:?}"
    );
}

#[test]
fn closure_local_return_contextual_propagation_and_visit_writeback() {
    let dir = temp();
    fs::write(dir.path().join("main.vro"), r#"
fn use_callback(f: (int) -> Result[int, int], n: int) -> Result[int, int] { return f(n) }
fn parse(n: int) -> int ! int {
    if n < 0 { fail 42 }
    return n + 1
}
fn visit(xs: [u8], cb: (view [u8]) -> void) { cb(xs) }
struct Pair { visited: int, accumulated: int }
fn disjoint(mut item: int, cb: () -> void) { item += 3; cb() }
fn add(mut count: int) { count += 2 }
fn main() {
    var pair = Pair { visited: 0, accumulated: 1 }
    disjoint(mut pair.visited, || { defer add(mut pair.accumulated) })
    assert(pair.visited == 3)
    assert(pair.accumulated == 3)
    let .Ok(n) = use_callback(|x| -> Result[int, int] { if x == 0 { return Ok(5) }; return Ok(parse(x)?) }, 0) else { assert(false); return }
    assert(n == 5)
    let .Err(reason) = use_callback(|x| -> Result[int, int] { return Ok(parse(x)?) }, -1) else { assert(false); return }
    assert(reason == 42)
    var count = 0
    var saved = b"old"
    let xs: Array[u8, 1] = [7]
    visit(xs, |item| { count = item.len(); saved = b"ok" })
    assert(count == 1)
    assert(saved.len() == 2)
}
"#).unwrap();
    success(vero(dir.path(), &["run", "main.vro"]));
}

#[test]
fn borrowing_another_capture_does_not_extend_owned_temporary_storage() {
    reject(
        r#"fn main() {
    let item = List.from([1]) catch _ => trap()
    let n = 1
    let data = (take(item) || { assert(n == 1); return item[..] })()
    assert(data[0] == 1)
}
"#,
        "V1005",
        "view of temporary storage",
    );
}

#[test]
fn rejects_overlapping_captures_argument_loans_and_escaping_visits() {
    for args in ["mut x, || { x += 1 }", "cb: || { x += 1 }, x: mut x"] {
        reject(
            &format!(
                "fn visit(mut x: int, cb: () -> void) {{ cb() }}\nfn main() {{ var x = 0; visit({args}) }}"
            ),
            "V1004",
            "conflicts with a live loan",
        );
    }
    reject(
        r#"
fn visit(a: () -> void, b: () -> void) { a(); b() }
fn main() { var n = 0; visit(|| { n += 1 }, || { n += 2 }) }
"#,
        "V1004",
        "conflicts with a live loan",
    );
    reject(
        r#"
fn visit(xs: [u8], cb: (view [u8]) -> void) { cb(xs) }
fn main() {
    var saved = b"old"
    let xs: Array[u8, 1] = [7]
    visit(xs, |item| { saved = item })
}
"#,
        "V1005",
        "cannot retain a view of 'item' in 'saved'",
    );
    reject(
        r#"
fn visit(xs: [u8], cb: (view [u8]) -> view [u8]) -> view [u8] { return cb(xs) }
fn bad() -> view [u8] { let xs: Array[u8, 1] = [7]; return visit(xs, |item| item) }
fn main() {}
"#,
        "V1005",
        "local backing storage is declared here",
    );
    reject(
        r#"
fn visit(xs: [u8], cb: (view [u8]) -> void) { cb(xs) }
fn write[T: Copy](mut destination: T, src: T) { destination = src }
fn main() {
    var saved = b"old"
    let xs: Array[u8, 1] = [7]
    visit(xs, |item| { defer write(mut saved, item) })
}
"#,
        "V1005",
        "undeclared or self-referential view dependency",
    );
    reject(
        "fn visit(cb: () -> void) { let escaped = cb }\nfn main() {}",
        "V1005",
        "scoped callable cannot escape",
    );
}

#[test]
fn owned_parameter_interfaces_store_forward_and_destroy_concrete_environments() {
    let dir = temp();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'owned'\nentry = 'src'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("src/actions")).unwrap();
    fs::write(
        root.join("src/actions/lib.vro"),
        r#"pub fn twice(f: own (int) -> int) -> int {
    let saved = f
    return saved(1) + saved(2)
}
pub fn advance(f: own mut () -> int) -> int { return f() + f() }
pub fn finish(f: own once () -> int) -> int { return f() }
pub fn forward(f: own () -> int) -> int { return finish(take f) }
pub fn keep(f: own () -> int) -> () -> int { return f }
pub fn discard(f: own once () -> int) {}
"#,
    )
    .unwrap();
    fs::write(
        root.join("src/main.vro"),
        r#"import .actions.{twice, advance, finish, forward, keep, discard}
import std.sync.{Arc, Mutex}
struct Token { n: int, log: Arc[Mutex[TextBuilder]] }
impl Drop for Token {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(g) = m.try_lock() {
                var guard = take g
                with mut out = guard.access() { print("drop", self.n, to: mut out) catch _ => assert(false) }
            }
        }
    }
}
fn use_token(take t: Token) -> int { return t.n }
fn read_token(t: Token) -> int { return t.n }
fn bump(mut t: Token) -> int { t.n += 1; return t.n }
fn inc(n: int) -> int { return n + 1 }
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => trap()
    {
        assert(twice(inc) == 5)
        let offset = 4
        assert(twice(own |n| n + offset) == 11)
        let a = Token { n: 5, log: log.share() }
        assert(advance(own mut || bump(mut a)) == 13)
        let b = Token { n: 8, log: log.share() }
        assert(finish(own once || use_token(take b)) == 8)
        let c = Token { n: 9, log: log.share() }
        assert(forward(own || read_token(c)) == 9)
        let d = Token { n: 10, log: log.share() }
        discard(own once || use_token(take d))
        let e = Token { n: 11, log: log.share() }
        let saved = keep(own || read_token(e))
        assert(saved() == 11)
        with m = log.inspect() {
            if let Some(g) = m.try_lock() {
                var guard = take g
                with mut out = guard.access() { print("done", to: mut out) catch _ => assert(false) }
            }
        }
    }
    with m = log.inspect() {
        if let Some(g) = m.try_lock() {
            var guard = take g
            with out = guard.inspect() { print(out.str(), end: "") catch _ => assert(false) }
        }
    }
}
"#,
    )
    .unwrap();
    success(vero(root, &["check"]));
    assert_eq!(
        success(vero(root, &["run"])),
        "drop 7\ndrop 8\ndrop 9\ndrop 10\ndone\ndrop 11\n"
    );
}

#[test]
fn owned_parameters_reject_scoped_captures_wrong_modes_and_reuse() {
    for contract in ["own", "once", "own once"] {
        reject(
            &format!(
                "fn save[T](f: {contract} () -> T) {{}}\nfn main() {{ let f = own || 1; save(f) }}"
            ),
            "V1002",
            "requires take",
        );
    }
    reject(
        "fn save(f: own () -> int) {}\nfn main() { let x = 1; save(|| x) }",
        "V1005",
        "requires an owned closure",
    );
    reject(
        "fn save(f: own () -> int) {}\nfn pass(g: () -> int) { save(g) }\nfn main() {}",
        "V1005",
        "requires an owned closure",
    );
    reject(
        "fn run(f: own once () -> void) { f(); f() }\nfn main() {}",
        "V1001",
        "use of moved",
    );
    reject(
        "fn save(f: own () -> int) {}\nfn main() { let f = own || 1; save(take f); let _ = f() }",
        "V1001",
        "use of moved",
    );
    reject(
        "fn save(f: own () -> int) {}\nfn main() { let x = 1; save(own mut || { x += 1; return x }) }",
        "V1010",
        "expected",
    );
}

#[test]
fn owned_and_once_environments_and_native_function_values() {
    let dir = temp();
    fs::write(
        dir.path().join("main.vro"),
        r#"
struct Owner { n: int }
fn consume(take x: Owner) -> int { return x.n }
fn call_once(cb: once () -> int) -> int { return cb() }
fn inc(x: int) -> int { return x + 1 }
fn dec(x: int) -> int { return x - 1 }
fn change(mut ptr: fn(int) -> int) -> int { ptr = dec; return 21 }
fn main() {
    let data = Owner { n: 7 }
    assert(call_once(once || consume(take data)) == 7)
    let owned = Owner { n: 8 }
    let finish = own once || consume(take owned)
    assert(finish() == 8)
    let abandoned = Owner { n: 9 }
    let _ = own once || consume(take abandoned)
    let msg = b"hello"
    let size = own || msg.len()
    assert(size() == 5)
    assert(size() == 5)
    let count = 3
    var step = own mut || { count += 1; return count }
    assert(step() == 4)
    assert(step() == 5)
    assert(count == 3)
    var ptr: fn(int) -> int = inc
    assert(ptr(change(mut ptr)) == 22)
    assert(ptr(2) == 1)
    let double: fn(int) -> int = |x| x * 2
    assert(double(6) == 12)
    assert(apply(inc, 4) == 5)
    assert(apply(double, 4) == 8)
}
fn apply(f: (int) -> int, x: int) -> int { return f(x) }
"#,
    )
    .unwrap();
    success(vero(dir.path(), &["run", "main.vro"]));
}

#[test]
fn rejects_invalid_once_moves_and_function_value_formation() {
    reject(
        "fn repeat(cb: once () -> void) { cb(); cb() }\nfn main() {}",
        "V1001",
        "use of moved",
    );
    let owners = "struct Owner { n: int }\nfn consume(take x: Owner) -> int { return x.n }\n";
    reject(
        &format!(
            "{owners}fn main() {{ let x = Owner {{ n: 1 }}; let cb = own || consume(take x) }}"
        ),
        "V1002",
        "moving a capture requires a once closure",
    );
    reject(
        &format!(
            "{owners}fn main() {{ let x = Owner {{ n: 1 }}; let cb = own once || {{ consume(take x); return consume(take x) }} }}"
        ),
        "V1001",
        "use of moved",
    );
    reject(
        &format!(
            "{owners}fn main() {{ let x = Owner {{ n: 1 }}; let cb = own once || consume(take x); let _ = x }}"
        ),
        "V1001",
        "use of moved",
    );
    reject(
        &format!("{owners}fn make(x: Owner) {{ let cb = own || consume(take x) }}\nfn main() {{}}"),
        "V1002",
        "moving a capture requires a once closure",
    );
    reject(
        &format!(
            "{owners}fn make(x: Owner) {{ let cb = own once || consume(take x) }}\nfn main() {{}}"
        ),
        "V1002",
        "cannot move out of a borrowed parameter",
    );
    reject(
        "fn main() { let xs = [1]; let segment = xs[..]; let cb = own || segment.len() }",
        "V1005",
        "owning capture requires program-long view backing",
    );
    reject(
        r#"view struct Table { xs: view [int] }
fn keep(f: own () -> int) -> () -> int { return f }
fn dangle() -> () -> int {
    let data: Array[int, 2] = [10, 20]
    let t = Table { xs: data[..] }
    return keep(take(t) || t.xs[0])
}
fn main() { let f = dangle(); let _ = f() }"#,
        "V1005",
        "owning capture requires program-long view backing",
    );
    reject(
        r#"import std.sync.SpawnError
view struct Table { xs: view [int] }
fn enqueue(s: Scope, f: (own () -> void) + Send + Share) -> void ! SpawnError {
    let _ = s.spawn(take(f) || f())?
}
fn bad() -> void ! SpawnError {
    scope outer {
        {
            let data: Array[int, 2] = [10, 20]
            let t = Table { xs: data[..] }
            enqueue(outer, take(t) || { let _ = t.xs[0] })?
        }
    }
}
fn main() {}"#,
        "V1005",
        "owning capture requires program-long view backing",
    );
    reject(
        "fn main() { let n = 1; let ptr: fn() -> int = || n }",
        "V1010",
        "requires a capture-free closure",
    );
    reject(
        "fn sub(x: Str, y: Str) -> Str from x { return x }\nfn main() { let ptr: fn(a: Str, b: Str) -> Str from b = sub }",
        "V1010",
        "erase a return backing dependency",
    );
}

#[test]
fn scoped_closure_captured_to_captured_writebacks_track_exact_backing() {
    let dir = temp();
    fs::write(
        dir.path().join("main.vro"),
        r#"
import std.sync.SpawnError

view struct Pair {
    pub first: Str,
    pub second: Str,
}

struct Ledger {
    pub a: Text,
    pub b: Text,
    region left { a }
    region right { b }
}

impl Ledger {
    fn left_str(read(left) self) -> Str from self {
        return self.a.str()
    }
    fn set_right(mut(right) self, take t: Text) {
        self.b = take t
    }
}

fn via_for(input: Str) -> Str? from value input {
    let scratch = text("unused") catch _ => trap()
    var saved: Str? = None
    for x in [1, 2, 6] {
        if x == scratch.len() {
            saved = Some(input)
        }
    }
    return saved
}

fn via_sort(input: Str) -> Str? from value input {
    var saved: Str? = None
    var xs = [3, 1, 2]
    xs.sort(by: |a, b| {
        if a > b {
            saved = Some(input)
        }
        return a.cmp(b)
    }) catch _ => trap()
    return saved
}

fn via_nested(input: Str) -> Str? from value input {
    var saved: Str? = None
    for _ in [1] {
        for _ in [2] {
            saved = Some(input)
        }
    }
    return saved
}

fn via_selector(input: Str) -> Str? from value input {
    let local = text("dead") catch _ => trap()
    let pair = Pair { first: input, second: local.str() }
    var saved: Str? = None
    for _ in [1] {
        saved = Some(pair.first)
    }
    return saved
}

fn via_declared_param(mut out: Str? <= value src, src: Str) {
    for _ in [1] {
        out = Some(src)
    }
}

fn via_scope() -> void ! SpawnError {
    let data = text("task") catch _ => trap()
    var saved: Str? = None
    scope s {
        s.spawn(|| { saved = Some(data.str()) })?;
    }
    assert(saved == Some("task"))
}

fn main() {
    let owned = text("hello")?
    assert(via_for(owned.str()) == Some("hello"))
    assert(via_sort(owned.str()) == Some("hello"))
    assert(via_nested(owned.str()) == Some("hello"))
    assert(via_selector(owned.str()) == Some("hello"))

    var out: Str? = None
    via_declared_param(mut out, owned.str())
    assert(out == Some("hello"))

    let local = text("alive")?
    var saved: Str? = None
    for _ in [1] {
        saved = Some(local.str())
    }
    assert(saved == Some("alive"))

    var ledger = Ledger { a: text("keep")?, b: text("old")? }
    var reg_saved: Str? = None
    for _ in [1] {
        reg_saved = Some(ledger.left_str())
    }
    ledger.set_right(text("new")?)
    assert(reg_saved == Some("keep") and ledger.b.str() == "new")

    let Ok(_) = via_scope() else {
        assert(false)
        return
    }
}
"#,
    )
    .unwrap();
    success(vero(dir.path(), &["run", "main.vro"]));

    // Local backing written through a scoped closure cannot escape return or drop.
    reject(
        r#"
fn bad(input: Str) -> Str? from value input {
    let local = text("dead") catch _ => trap()
    var saved: Str? = None
    for _ in [1] { saved = Some(local.str()) }
    return saved
}
fn main() {}
"#,
        "V1005",
        "returned view would escape its permitted backing storage",
    );
    reject(
        r#"
fn main() {
    let local = text("dead")?
    var saved: Str? = None
    for _ in [1] { saved = Some(local.str()) }
    drop(take local)
    assert(saved == Some("dead"))
}
"#,
        "V1004",
        "conflicts with a live loan",
    );
    reject(
        r#"
fn main() {
    let local = text("dead")?
    var arr = ["a", "b"]
    var sp = mut arr[..]
    for _ in [1] { sp[0] = local.str() }
    drop(take local)
    assert(arr[0] == "dead")
}
"#,
        "V1004",
        "conflicts with a live loan",
    );
    reject(
        r#"
view struct Wrap { pub sp: view mut [Str] }
fn main() {
    let local = text("dead")?
    var arr = [local.str(), "ok"]
    let w = Wrap { sp: mut arr[..] }
    var saved: Str? = None
    for _ in [1] { saved = Some(w.sp[0]) }
    drop(take local)
    assert(saved == Some("dead"))
}
"#,
        "V1004",
        "conflicts with a live loan",
    );
    reject(
        r#"
fn main() {
    let local = text("dead")?
    var saved: Str? = None
    for _ in [1] { defer { saved = Some(local.str()) } }
    drop(take local)
    assert(saved == Some("dead"))
}
"#,
        "V1004",
        "conflicts with a live loan",
    );
    reject(
        r#"
struct Ledger { pub a: Text, pub b: Text, region left { a } }
impl Ledger {
    fn left_str(read(left) self) -> Str from self { return self.a.str() }
    fn set_left(mut(left) self, take t: Text) { self.a = take t }
}
fn main() {
    var l = Ledger { a: text("keep")?, b: text("old")? }
    var saved: Str? = None
    for _ in [1] { saved = Some(l.left_str()) }
    l.set_left(text("freed")?)
    assert(saved == Some("keep"))
}
"#,
        "V1004",
        "conflicts with a live loan on region left",
    );
    reject(
        r#"
import std.sync.SpawnError
fn bad() -> void ! SpawnError {
    var saved: Str? = None
    scope s {
        let inner = text("dead") catch _ => trap()
        s.spawn(|| { saved = Some(inner.str()) })?;
    }
    assert(saved == Some("dead"))
}
fn main() {}
"#,
        "V1004",
        "conflicts with a live loan",
    );
    reject(
        r#"
fn bad(input: Str) -> Str? from value input {
    var saved: Str? = None
    for _ in [1] {
        let inner = text("dead") catch _ => trap()
        for _ in [2] { saved = Some(inner.str()) }
    }
    return saved
}
fn main() {}
"#,
        "V1005",
        "undeclared or self-referential writeback dependency",
    );
    reject(
        r#"
view struct Pair { pub a: Text, pub b: Str? }
fn bad(mut p: Pair) {
    for _ in [1] { p.b = Some(p.a.str()) }
}
fn main() {}
"#,
        "V1005",
        "undeclared or self-referential writeback dependency",
    );
    reject(
        r#"
fn bad(mut out: Str?, src: Str) {
    for _ in [1] { out = Some(src) }
}
fn main() {}
"#,
        "V1005",
        "undeclared or self-referential writeback dependency",
    );
    reject(
        r#"
fn main() {
    var buf = text("hi")?
    var saved: Str? = None
    var step = 0
    var xs = [3, 1, 2]
    xs.sort(by: |a, b| {
        if step == 0 { saved = Some(buf.str()) } else { buf = text("freed") catch _ => trap() }
        step += 1
        return a.cmp(b)
    }) catch _ => trap()
    assert(saved == Some("hi"))
}
"#,
        "V1005",
        "undeclared or self-referential view dependency",
    );
    reject(
        r#"
fn main() {
    let local = text("hi")?
    var saved: Str? = None
    var cb = own mut || { saved = Some(local.str()) }
    cb()
}
"#,
        "V1005",
        "undeclared or self-referential view dependency",
    );
    reject(
        r#"
fn dangling() -> view [u8] {
    let data: Array[u8, 3] = [1, 2, 3]
    let extract = own once || data[..]
    return extract()
}
fn main() { assert(dangling()[0] == 1) }
"#,
        "V1004",
        "access conflicts with a live loan",
    );
}
