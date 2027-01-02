use std::{
    fs,
    process::{Command, Output},
};

fn invoke(source: &str, args: &[&str]) -> Output {
    let dir = vero::util::TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(dir.path().join("main.vro"), source).unwrap();
    let trace = dir.path().join("trace");
    let out = Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(dir.path())
        .args(args)
        .args(["--no-cache", "main.vro"])
        .env("VERO_GATE1_BODY_TRACE", &trace)
        .output()
        .unwrap();
    if !cfg!(feature = "qualification-hooks") {
        assert!(!trace.exists());
    }
    out
}
fn success(out: Output) -> String {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}
fn check(source: &str) {
    success(invoke(source, &["check"]));
}
fn reject(source: &str, message: &str) {
    let out = invoke(source, &["check"]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && err.contains(message),
        "{source}\n{err}"
    );
}

#[test]
fn dyn_callbacks_preserve_permissions_and_require_fixed_signatures() {
    let source = r#"trait Gate { fn ask(mut self, f: once () -> void) }
impl Gate for int { fn ask(mut self, f) { f() } }
fn run(mut shop: dyn Gate) { shop.ask(|| {}) }
fn main() {}"#;
    check(source);
    reject(&source.replace("f()", "f(); f()"), "use of moved");
    reject(
        &source.replace("f()", "let saved = f"),
        "scoped callable cannot escape",
    );
    reject(
        &source.replace("shop.ask(|| {})", "shop.ask(|| { run(mut shop) })"),
        "access conflicts with a live loan",
    );
    reject(
        "trait Open { fn ask(self, f: (Self) -> bool) }\nfn run(x: dyn Open) {}\nfn main() {}",
        "no fixed erased signature",
    );
    reject(
        "trait Open { fn ask[T](self, f: (T) -> bool) }\nfn run(x: dyn Open) { x.ask(|n| true) }\nfn main() {}",
        "no erased method",
    );
    let publish = r#"trait Sink { fn visit(self, f: (mut out: Str <= value input, input: Str) -> void) }
fn run(x: dyn Sink) { x.visit(|mut dst, s| { dst = s }) }
fn main() {}"#;
    check(publish);
    reject(&publish.replace(" <= value input", ""), "writeback");
}

const RANGES: &str = r#"view struct Slot[B] { bytes: B }
view struct Frame[B] { slot: Slot[B] }

pub fn fill(mut dst: [u8], byte: u8) {
    for i in 0..dst.len() { dst[i] = byte }
}
pub fn sum(xs: [int]) -> int {
    var total = 0
    for x in xs { total += x }
    return total
}
pub fn prefix(xs: [u8], n: int) -> view [u8] from xs { return xs[..n] }
pub fn reset(mut dst: view [u8] <= value other, other: view [u8]) { dst = other }
pub fn replace_tail(mut dst: view mut [u8] <= value other, take other: view mut [u8]) {
    dst = take other
    dst[0] = 9
}
fn exchange_slots[B](mut a: Frame[B] <= value b, mut b: Frame[B] <= value a) {
    swap(mut a.slot, mut b.slot)
}
trait Painter { fn paint(self, mut dst: [u8]) }
struct Brush {}
impl Painter for Brush {
    fn paint(self, mut dst) { fill(mut dst, 4) }
}
fn paint(mut a: Frame[view mut [u8]]) { Brush {}.paint(mut a.slot.bytes) }
fn apply(f: (mut [u8], u8) -> int, mut row: [u8]) -> int { return f(mut row, 7) }
fn main() {
    var arr: Array[u8, 3] = [0; 3]
    fill(mut arr, 1)
    fill(mut arr[1..], 2)
    assert(arr[0] == 1 and arr[2] == 2)
    var list = List.from([0u8])?
    fill(mut list, 3)
    assert(list[0] == 3)
    var a = Frame { slot: Slot { bytes: mut arr[..] } }
    var b = Frame { slot: Slot { bytes: mut list[..] } }
    paint(mut a)
    exchange_slots(mut a, mut b)
    fill(mut a.slot.bytes, 5)
    assert(arr[0] == 4 and list[0] == 5)
    var ints = [1, 2, 3]
    let numbers = List.from([6])?
    let head = ints[..2]
    assert(sum(ints) == 6 and sum(numbers) == 6 and sum(head) == 3 and sum(ints[..2]) == 3)
    var tail = mut ints[1..]
    assert(sum(tail) == 5)
    var shared = prefix(arr, 1)
    let copy = shared
    reset(mut shared, list[..])
    assert(copy[0] == 4 and shared[0] == 5)
    var exclusive = mut arr[..]
    replace_tail(mut exclusive, take mut list[..])
    assert(exclusive[0] == 9)
    let count = apply(|mut row: [u8], byte: u8| { fill(mut row, byte); return row.len() }, mut arr)
    assert(count == 3 and arr[2] == 7)
    assert(apply(|mut row, byte| { row[0] = byte; return row.len() }, mut list) == 1)
    let label = text("ok")?
    let bytes: view [u8] = label.as_bytes()
    assert(bytes[0] == "ok".bytes()[0])
}
"#;

#[test]
fn ranges_lend_elements_and_exchange_stored_views() {
    success(invoke(RANGES, &["run"]));
    reject(
        &RANGES
            .replace(" <= value b,", ",")
            .replace(" <= value a)", ")"),
        "undeclared",
    );
    for mode in ["--api", "--public"] {
        let text = success(invoke(RANGES, &["inspect", mode]));
        for fragment in ["mut dst: [u8]", "xs: [int]", "view [u8]", "view mut [u8]"] {
            assert!(text.contains(fragment), "{mode}: {text}");
        }
        assert!(!text.contains("Span["));
    }
}

#[test]
fn borrowed_range_writeback_updates_cells_without_rebinding_the_descriptor() {
    let source = r#"fn edit(mut rows: [Str] <= value next, i: int, next: Str) -> ! int {
    rows[i] = next
    fail 1
}
fn main() {
    let base = text("first")?
    let delta = text("second")?
    var storage = [""; 2]
    var rows = mut storage[..]
    let cb: fn(mut rows: [Str] <= value next, i: int, next: Str) -> ! int = edit
    let Err(1) = edit(mut rows, 0, base.str()) else { trap() }
    let Err(1) = cb(mut rows, 1, delta.str()) else { trap() }
    let a = rows[0]
    let b = rows[1]
    storage = [""; 2]
    assert(a == "first" and b == "second")
}
"#;
    for opt in ["0", "2"] {
        success(invoke(source, &["run", "--opt", opt]));
    }
    for owner in ["base", "delta"] {
        reject(
            &source.replace(
                "    assert(a",
                &format!("    drop(take {owner})\n    assert(a"),
            ),
            "V1004",
        );
    }
    reject(
        &format!(
            "{source}\nfn bad(mut rows: [Str], x: Str) {{ edit(mut rows, 0, x) catch _ => {{}} }}"
        ),
        "V1005",
    );
    reject(
        &source.replace("    let a", "    storage = [\"\"; 2]\n    let a"),
        "V1004",
    );
}

#[test]
fn list_spans_lend_slots_but_element_copies_keep_only_their_backing() {
    let source = r#"fn put(mut rows: [Str] <= value next, next: Str) { rows[0] = next }
fn main() {
    let owner = text("kept")?
    var xs = List.from(["", ""])?
    var (left, right) = mut xs.split_at(1)
    put(mut left, owner.str())
    right.fill("literal")
    let saved = xs[0]
    xs = List.from(["new"])?
    assert(saved == "kept" and xs[0] == "new")
    drop(take owner)
    assert(xs[0] == "new")
}
"#;
    success(invoke(source, &["run"]));
    reject(
        &source.replace("    put(mut left", "    xs.reserve(4)?\n    put(mut left"),
        "V1004",
    );
    reject(
        &source
            .replace("    drop(take owner)", "")
            .replace("    assert(saved", "    drop(take owner)\n    assert(saved"),
        "V1004",
    );
    reject(
        "fn bad(xs: List[Str]) -> view [Str] from value xs[*] { return xs[..] }\nfn main() {}",
        "V1005",
    );
}

#[test]
fn dependent_lists_cannot_hide_self_borrows_or_escape_in_owned_closures() {
    let source = r#"view struct Store { data: Text, rows: List[Str] }
fn add(mut s: Store <= value item, item: Str) -> ! AllocationError { s.rows.push(item)? }
fn main() {
    let owner = text("hi")?
    let xs = List.from(["hi"])?
    let f = own || xs[0].len()
    assert(f() == 2)
}
"#;
    check(source);
    reject(&source.replace("push(item)", "push(s.data.str())"), "V1005");
    reject(
        &source.replace("List.from([\"hi\"])", "List.from([owner.str()])"),
        "V1005",
    );
}

#[test]
fn independent_slots_need_no_cross_writeback() {
    let source = r#"view struct Slot[B] { bytes: B }
view struct Frame[B] { slot: Slot[B] }
fn exchange_slots(mut a: Frame[List[u8]], mut b: Frame[List[u8]]) {
    swap(mut a.slot, mut b.slot)
}
fn main() {}"#;
    check(source);
    reject(&source.replace("List[u8]", "view mut [u8]"), "undeclared");
}

#[test]
fn borrowed_ranges_are_not_stored_values() {
    for decl in [
        "fn bad() -> [u8] { return b\"\" }",
        "view struct Bad { data: [u8] }",
        "view enum Bad { Data([u8]) }",
        "type Bad = [u8]",
        "fn bad(take data: [u8]) {}",
        "fn bad() { let data: [u8] = b\"\" }",
        "fn bad() { var data: [u8] = b\"\" }",
        "fn bad(data: Option[[u8]]) {}",
        "view struct Frame[B] { bytes: B }\nfn bad(data: Frame[[u8]]) {}",
        "fn bad(f: (take [u8]) -> int) {}",
    ] {
        reject(
            &format!("{decl}\nfn main() {{}}"),
            "view [T] or view mut [T]",
        );
    }
    for old in ["Span", "MutSpan"] {
        reject(
            &format!("fn bad(x: {old}[u8]) {{}}\nfn main() {{}}"),
            "unknown type",
        );
    }
}

#[test]
fn descriptor_mutability_is_independent_of_element_access() {
    for (decl, message) in [
        ("fn bad(xs: List[view mut [u8]]) {}", "cannot store"),
        ("fn bad(dst: [u8]) { dst[0] = 0 }", "immutable"),
        (
            "fn rebind(mut v: view mut [u8]) { v = mut v[1..] }\nfn bad(mut dst: [u8]) { rebind(mut dst) }",
            "cannot rebind",
        ),
        (
            "fn bad(dst: [u8], other: [u8]) { dst = other }",
            "cannot rebind",
        ),
        (
            "fn bad(mut dst: [u8], other: view mut [u8]) { dst = other }",
            "cannot rebind",
        ),
        ("fn bad(mut dst: view [u8]) { dst[0] = 0 }", "mut dst: [u8]"),
        ("fn bad(dst: view [u8]) { dst[0] = 0 }", "immutable"),
        ("fn bad(dst: view [u8]) { dst = b\"\" }", "immutable"),
        ("fn bad(dst: view mut [u8]) { dst[0] = 0 }", "immutable"),
        (
            "fn bad(mut dst: view [u8], other: view [u8]) { dst = other }",
            "undeclared",
        ),
        (
            "fn store(x: view [u8]) {}\nfn bad() { store([1u8]) }",
            "view [u8]",
        ),
        (
            "fn bad() { var a = [1]; let v = mut a[..]; let copy = v; assert(v[0] == 1) }",
            "moved",
        ),
    ] {
        reject(&format!("{decl}\nfn main() {{}}"), message);
    }
}

const WORDS: &str = r#"pub trait Feed { fn next(mut self) -> Option[Result[Str, Str]] from self }
pub view struct Words { slot: Text, route: Str, key: Str }
impl Feed for Words {
    fn next(mut self) -> Option[Result[Str, Str]] from self {
        if self.key == "" { return Some(Ok(self.slot.str())) }
        return Some(Err(self.route))
    }
}
"#;
const MAKE: &str = r#"pub fn words(route: Str, key: Str) -> Words from (value route, value key)
    lends(next.Some.Err from value route) {
    return Words { slot: text("inline") catch _ => trap(), route, key }
}
"#;
#[test]
fn partial_publication_preserves_unrelated_maxima() {
    let erased = MAKE
        .replace("words(", "erased(")
        .replace("-> Words", "-> opaque Feed");
    let adapter = "fn adapt(take q: Words lends(next.Some.Err from value q)) -> Words from value q lends(next.Some.Err from value q) { return take q }";
    for init in [
        r#"words("r", "k")"#,
        r#"if true { words("one", "a") } else { words("two", "b") }"#,
        r#"erased("r", "k")"#,
        r#"adapt(words("r", "k"))"#,
    ] {
        let source = format!(
            r#"{WORDS}{MAKE}{erased}{adapter}
fn main() {{
    var saved: Str = ""
    {{
        var q = {init}
        saved = match q.next() {{ Some(Err(s)) => s
            _ => trap() }}
    }}
    print(saved)?
}}
"#
        );
        check(&source);
        reject(&source.replace("Some(Err(s))", "Some(Ok(s))"), "V1004");
    }
}
#[test]
fn captured_providers_preserve_invariants_in_either_order() {
    for read in ["", "see(q);"] {
        let consumer =
            format!("fn corrupt(mut q: Words) {{ call(|| {{ {read} q.route = q.key }}) }}\n");
        for body in [format!("{MAKE}{consumer}"), format!("{consumer}{MAKE}")] {
            let source = format!(
                "{WORDS}fn see(q: Words) {{}}\nfn call(f: () -> void) {{ f() }}\n{body}fn main() {{}}"
            );
            reject(&source, "V1005");
            check(&source.replace("q.route = q.key", "q.route = q.route"));
        }
    }
}
#[test]
fn all_publishers_constrain_earlier_and_later_writes() {
    let write = "fn corrupt(mut q: Words) { q.route = q.key }\n";
    for body in [
        format!("{write}{MAKE}"),
        format!("{MAKE}{write}"),
        format!(
            "{}{MAKE}",
            MAKE.replace("fn words(", "fn other(mut q: Words, ")
                .replace("return Words", "q.route = q.key\n    return Words")
        ),
    ] {
        reject(&format!("{WORDS}{body}fn main() {{}}"), "V1005");
    }
}
const EXTRACT: &str = r#"pub fn extract(take q: Words lends(next.Some.Err from value q)) -> Str from value q {
    var w = take q
    match w.next() { Some(Err(s)) => return s
        _ => trap() }
}
"#;
#[test]
fn function_values_and_callback_types_enforce_lending() {
    let untrusted = r#"Words { slot: text("inline")?, route: "r", key: "k" }"#;
    for call in [
        "let _ = extract(take q)",
        "let e = extract\n    let _ = e(take q)",
    ] {
        let source =
            format!("{WORDS}{MAKE}{EXTRACT}fn main() {{ let q = {untrusted}\n    {call}\n}}");
        reject(&source, "required next.Some.Err bound");
        check(&source.replace(untrusted, r#"words("r", "k")"#));
    }
    let source = format!(
        "{WORDS}{MAKE}{EXTRACT}\nfn apply(e: (take x: Words lends(next.Some.Err from value x)) -> Str from value x, take q: Words) -> Str from value q {{ return e(take q) }}\nfn main() {{ let q = {untrusted}\n let _ = apply(extract, take q)\n}}"
    );
    reject(&source, "required next.Some.Err bound");
    reject(
        &source.replace(" lends(next.Some.Err from value x)", ""),
        "function value",
    );
    reject(
        &source.replace("next.Some.Err from value x", "missing from value x"),
        "lending operation missing",
    );
}

#[test]
fn callback_results_require_a_real_publication() {
    let source = format!(
        r#"{WORDS}{MAKE}
fn use_make(make: (r: Str, k: Str) -> Words from (value r, value k)
    lends(next.Some.Err from value r)) {{
    var saved: Str = ""
    {{
        var q = make("r", "k")
        saved = match q.next() {{ Some(Err(s)) => s
            _ => trap() }}
    }}
    print(saved) catch _ => trap()
}}
fn main() {{ use_make(words) }}"#
    );
    check(&source);
    reject(
        &source.replace(" lends(next.Some.Err from value route)", ""),
        "function value",
    );
    reject(&source.replace("Some(Err(s))", "Some(Ok(s))"), "V1004");
}

#[test]
fn trait_requirements_apply_at_generic_and_dynamic_calls() {
    let bound = " lends(next.Some.Err from value q)";
    for receiver in ["[T: Use](u: T", "(u: dyn Use"] {
        let source = format!(
            "{WORDS}trait Use {{ fn use_it(self, take q: Words{bound}) }}\nstruct User {{}}\nimpl Use for User {{ fn use_it(self, take q: Words{bound}) {{}} }}\nfn call{receiver}, take q: Words) {{ u.use_it(take q) }}\nfn main() {{}}\n"
        );
        reject(&source, "required next.Some.Err bound");
        reject(
            &source.replacen(bound, "", 1),
            "lending contract does not match",
        );
        check(&source.replace(
            ", take q: Words) { u.",
            &format!(", take q: Words{bound}) {{ u."),
        ));
    }
}
#[test]
fn result_context_is_not_an_implicit_success_wrapper() {
    for ret in ["Result[int, int]", "int ! int"] {
        let source = format!(
            "fn read() -> int ! int {{ return 3 }}\nfn invoke(f: () -> {ret}) -> Result[int, int] {{ return f() }}\nfn main() {{ let _ = invoke(|| read())\n}}"
        );
        for body in [
            "read()",
            "{ return read() }",
            "{ let x = read()?; return Ok(x) }",
            "-> int ! int { return read()? }",
            "Ok(3)",
            "-> int ! int { return 3 }",
            "-> Result[int, int] { return Ok(3) }",
        ] {
            check(&source.replace("|| read()", &format!("|| {body}")));
        }
        for body in [
            "3",
            "read()?",
            "{ read()? }",
            "{ return read()? }",
            "-> Result[int, int] { read()? }",
        ] {
            reject(&source.replace("|| read()", &format!("|| {body}")), "V1010");
        }
    }
}
fn save_ok(setup: &str) -> String {
    format!(
        r#"fn main() {{
    var saved: Str = ""
    {{
        {setup}
        saved = match q.next() {{ Some(Ok(s)) => s
            _ => trap() }}
    }}
    print(saved)?
}}"#
    )
}

#[test]
fn mapper_input_is_the_trait_slot_not_the_impl_spelling() {
    let mapper = r#"trait Mapper { fn call(mut self, take x: Str) -> Str from (self, value x) }
view struct Mapped[Q: Feed, F: Mapper] { q: Q, f: F }
fn map[Q: Feed, F: Mapper](take q: Q, take f: F) -> Mapped[Q, F] from (value q, value f)
    lends(next.Some.Ok from f.call(value x from q.next.Some.Ok), next.Some.Err from q.next.Some.Err) {
    return Mapped { q: take q, f: take f }
}
impl[Q: Feed, F: Mapper] Feed for Mapped[Q, F] {
    fn next(mut self) -> Option[Result[Str, Str]] from self {
        return match self.q.next() {
            Some(Ok(name)) => Some(Ok(self.f.call(take name)))
            Some(Err(label)) => Some(Err(label))
            None => None
        }
    }
}
struct Trim {}
impl Mapper for Trim { fn call(mut self, take item: Str) -> Str from value item { return item.trim() } }
"#;
    let caller = save_ok(r#"var q = map(words("r", ""), Trim {})"#);
    for name in ["x", "item"] {
        let source = format!("{WORDS}{MAKE}{}{caller}", mapper.replace("item", name));
        reject(&source, "V1004");
        check(&source.replace("Some(Ok(s))", "Some(Err(s))"));
    }
}

#[test]
fn result_projection_tracks_mapper_and_cursor_independently() {
    let helper = r#"trait Mapper { fn call(mut self, take x: Str) -> Str from (self, value x) }
struct Trim {}
impl Mapper for Trim {
    fn call(mut self, take item: Str) -> Str from value item { return item.trim() }
}
view struct Label { data: Str }
impl Mapper for Label {
    fn call(mut self, take item: Str) -> Str from self { return self.data }
}
fn label(s: Str) -> Label from value s lends(call from value s) { return Label { data: s } }
fn apply[F: Mapper](mut f: F, take row: Str) -> Str from f.call(value x from value row) {
    return f.call(take row)
}
fn pick[Q: Feed, F: Mapper](mut q: Q, mut f: F) -> Str from f.call(value x from q.next.Some.Ok) {
    let Some(Ok(row)) = q.next() else { trap() }
    return apply(mut f, take row)
}
"#;
    let nested = r#"fn compose[F: Mapper, G: Mapper](mut f: F, mut g: G, take s: Str) -> Str
    from f.call(value x from g.call(value x from value s)) {
    let inner = apply(mut g, take s)
    return apply(mut f, take inner)
}
"#;
    let composition = format!("{WORDS}{helper}{nested}fn main() {{}}");
    check(&composition);
    reject(&composition.replace("apply(mut g, take s)", "s"), "V1005");
    let caller = r#"fn main() {
    var q = words("stable", "")
    var f = Trim {}
    let saved = pick(mut q, mut f)
    let _ = q.next()
    assert(saved == "inline")
}"#;
    let source = format!("{WORDS}{MAKE}{helper}{caller}");
    reject(&source, "V1004");
    check(&source.replace("    let _ = q.next()\n", ""));
    let stable = source
        .replace("Some.Ok", "Some.Err")
        .replace("Some(Ok(row))", "Some(Err(row))")
        .replace(r#"words("stable", "")"#, r#"words("stable", "err")"#)
        .replace(r#"saved == "inline""#, r#"saved == "stable""#);
    success(invoke(&stable, &["run"]));
    let captured = source
        .replace("var f = Trim {}", "var f = label(\"tag\")")
        .replace("saved == \"inline\"", "saved == \"tag\"");
    success(invoke(&captured, &["run"]));
    // The unchanged body cannot narrow a widened public contract.
    reject(
        &captured.replace(
            "from self { return self.data }",
            "from (self, value item) { return self.data }",
        ),
        "V1004",
    );
    reject(
        &captured.replace("return f.call(take row)", "return row"),
        "V1005",
    );
    reject(
        &captured.replace("q.next.Some.Ok", "q.next.Some.Err"),
        "V1005",
    );
    let escape = captured.replace(
        "var f = label(\"tag\")\n    let saved = pick(mut q, mut f)",
        r#"var saved: Str = ""
    {
        let tag = text("tag") catch _ => trap()
        var f = label(tag.str())
        saved = pick(mut q, mut f)
    }"#,
    );
    reject(&escape, "V1004");
}

#[test]
fn result_refinement_uses_the_selected_trait_arguments() {
    let source = r#"pub trait Pick[T] {
    fn pick(self, a: Str, b: Str) -> Str from (value a, value b) { return b }
}
pub struct Split {}
impl Pick[int] for Split {
    fn pick(self, first: Str, second: Str) -> Str from value first { return first }
}
impl Pick[u8] for Split {
    fn pick(self, first: Str, second: Str) -> Str from value second { return second }
}
impl Pick[bool] for Split {}
fn choose(s: Split, a: Str, b: Str) -> Str from value a {
    return Pick.[int].pick(s, a, b)
}
fn main() { assert(choose(Split {}, "1", "2") == "1") }"#;
    success(invoke(source, &["run"]));
    let projected = source
        .replace(
            "fn choose(",
            r#"fn apply[K, T: Pick[K]](s: T, a: Str, b: Str) -> Str
    from s.pick(value a from value a, value b from value b) {
    return s.pick(a, b)
}
fn relay[T: Pick[K], K](s: T, a: Str, b: Str) -> Str
    from s.pick(value a from value a, value b from value b) {
    return apply.[K, T](s, a, b)
}
fn choose("#,
        )
        .replace("Pick.[int].pick", "relay.[Split, int]");
    success(invoke(&projected, &["run"]));
    let other = projected.replace("Split, int]", "Split, u8]");
    reject(&other, "V1005");
    check(&other.replace("-> Str from value a {", "-> Str from value b {"));
    let inherited = projected.replace("Split, int]", "Split, bool]");
    reject(&inherited, "V1005");
    check(&inherited.replace("-> Str from value a {", "-> Str from (value a, value b) {"));

    let second = source.replace("Pick.[int]", "Pick.[u8]");
    reject(&second, "V1005");
    check(&second.replace("-> Str from value a {", "-> Str from value b {"));
    // A default body returning b still promises only the trait's maximum.
    let default = source.replace("Pick.[int]", "Pick.[bool]");
    reject(&default, "V1005");
    reject(
        &default.replace("-> Str from value a {", "-> Str from value b {"),
        "V1005",
    );
}

#[test]
fn a_blanket_impl_cannot_prove_a_different_trait_application() {
    let source = r#"trait Pick[K] {
    fn pick(self, a: Str, b: Str) -> Str from (value a, value b)
}
impl[T] Pick[u8] for T {
    fn pick(self, a: Str, b: Str) -> Str from value b { return b }
}
fn via[T: Pick[u8]](s: T, a: Str, b: Str) -> Str
    from s.pick(value a from value a, value b from value b) {
    return s.pick(a, b)
}
fn apply[T: Pick[int]](s: T, a: Str, b: Str) -> Str
    from s.pick(value a from value a, value b from value b) {
    return Pick.[int].pick(s, a, b)
}
fn main() {}"#;
    // Both calls are well typed. Only the int call proves the result
    // projection, even before there is a concrete caller to specialize.
    check(source);
    for wrong in ["Pick.[u8].pick(s, a, b)", "via(s, a, b)"] {
        reject(&source.replace("Pick.[int].pick(s, a, b)", wrong), "V1005");
    }
}

#[test]
fn a_published_operation_cannot_discharge_another_trait_instantiation() {
    let source = r#"trait Feed[K] { fn get(self) -> Str from self }
impl[T] Feed[u8] for T { fn get(self) -> Str from self { return "other" } }
fn read[T: Feed[int]](s: T lends(get from value s)) -> Str from value s {
    return Feed.[int].get(s)
}
fn main() {}"#;
    check(source);
    reject(&source.replace("Feed.[int]", "Feed.[u8]"), "V1005");
}

#[test]
fn generic_publications_follow_the_receiver_and_factory_binders() {
    let source = r#"pub trait Feed[K] {
    fn get(self) -> Str from self
}
pub view struct Label[K, J] { data: Str }
impl[J, K] Feed[K] for Label[K, J] {
    fn get(self) -> Str from self { return self.data }
}
pub fn make[K](data: Str) -> Label[K, u8] from value data lends(get from value data) {
    return Label { data }
}
pub trait Factory[K] {
    fn make_it(self, data: Str) -> Label[K, u8] from value data lends(get from value data)
}
pub struct Maker {}
impl Factory[int] for Maker {
    fn make_it(self, data: Str) -> Label[int, u8] from value data lends(get from value data) {
        return make.[int](data)
    }
}
pub fn read[K](s: Label[K, u8] lends(get from value s)) -> Str from value s { return s.get() }
fn choose(a: Str) -> Str from value a {
    let s = Maker {}.make_it(a)
    return read(s)
}
fn main() { assert(choose("yes") == "yes") }"#;
    success(invoke(source, &["run"]));
    reject(
        &source.replace(
            "lends(get from value data) {\n        return make",
            "{\n        return make",
        ),
        "V1010",
    );
}

#[test]
fn projected_and_direct_calls_select_the_same_enum_method() {
    let source = r#"trait Pick {
    fn pick(self, take a: Str, take b: Str) -> Str from (value a, value b)
}
enum Side { First }
impl Pick for Side {
    fn pick(self, take left: Str, take right: Str) -> Str from value left { return left }
}
fn apply[T: Pick](s: T, a: Str, b: Str) -> Str from s.pick(value a from value a, value b from value b) {
    return s.pick(a, b)
}
fn choose(s: Side, a: Str, b: Str) -> Str from value a {
    return apply(s, a, b)
}
fn main() { assert(choose(Side.First, "1", "2") == "1") }"#;
    for caller in [
        source.to_owned(),
        source.replace("apply(s, a, b)", "s.pick(a, b)"),
    ] {
        check(&caller);
        reject(
            &caller.replace("from value left {", "from (value left, value right) {"),
            "V1005",
        );
    }
}

#[test]
fn result_substitutions_require_the_declared_receiver_and_slot() {
    let source = r#"trait Pick {
    fn call(mut self, take x: Str, take y: Str) -> Str from (value x, value y)
}
fn choose[F: Pick](mut f: F, mut g: F, a: Str, b: Str) -> Str
    from f.call(value x from value a, value y from value b) {
    return f.call(a, b)
}
fn main() {}"#;
    check(source);
    for wrong in ["g.call(a, b)", "f.call(b, a)", "a"] {
        reject(
            &source.replace("return f.call(a, b)", &format!("return {wrong}")),
            "V1005",
        );
    }
}

#[test]
fn callback_widening_must_cover_substituted_inputs() {
    let source = r#"struct Trim {}
impl Trim { fn call(mut self, take row: Str) -> Str from value row { return row.trim() } }
fn apply(mut f: Trim, take row: Str) -> Str from f.call(value row from value row) {
    return f.call(take row)
}
fn invoke(cb: (mut m: Trim, take s: Str) -> Str from m) {
    var f = Trim {}
    let _ = cb(mut f, "x")
}
fn main() { invoke(apply) }"#;
    reject(source, "erase a return backing dependency");
    check(&source.replace("from m)", "from (m, value s))"));
}

#[test]
fn nested_mapper_preserves_transitive_inputs() {
    let adapter = r#"trait Mapper { fn call(mut self, take x: Str) -> Str from (self, value x) }
view struct Label { label: Str }
fn label(s: Str) -> Label from value s lends(call from value s) { return Label { label: s } }
impl Mapper for Label {
    fn call(mut self, take x: Str) -> Str from (self, value x) {
        if x == "" { return self.label }
        return x
    }
}
struct Trim {}
impl Mapper for Trim { fn call(mut self, take item: Str) -> Str from value item { return item.trim() } }
view struct Nested[Q: Feed, F: Mapper, G: Mapper] { q: Q, f: F, g: G }
fn nest[Q: Feed, F: Mapper, G: Mapper](take q: Q, take f: F, take g: G) -> Nested[Q, F, G]
    from (value q, value f, value g)
    lends(next.Some.Ok from f.call(value x from g.call(value x from q.next.Some.Ok))) {
    return Nested { q: take q, f: take f, g: take g }
}
impl[Q: Feed, F: Mapper, G: Mapper] Feed for Nested[Q, F, G] {
    fn next(mut self) -> Option[Result[Str, Str]] from self {
        return match self.q.next() {
            Some(Ok(s)) => Some(Ok(self.f.call(self.g.call(take s))))
            _ => None
        }
    }
}
"#;
    for (signature, call) in [
        ("", "q.next()"),
        ("[T: Feed](mut a: T)", "read(mut q)"),
        (
            "(mut a: dyn Feed lends(next.Some.Ok from a))",
            "read(mut q)",
        ),
    ] {
        let helper = if signature.is_empty() {
            String::new()
        } else {
            format!(
                "fn read{signature} -> Option[Result[Str from a.next.Some.Ok, Str from a.next.Some.Err]] {{ return a.next() }}\n"
            )
        };
        let main = save_ok(r#"var q = nest(words(outer.str(), ""), Trim {}, label("fallback"))"#)
            .replace("var saved", "let outer = text(\"outer\")?\n    var saved")
            .replace("q.next()", call);
        let source = format!("{WORDS}{MAKE}{adapter}{helper}{main}");
        reject(&source, "V1004");
        check(&source.replace("self.slot.str()", "self.route").replace(
            "next.Some.Err from value route",
            "next.Some.Ok from value route",
        ));
    }
}

#[test]
fn dynamic_index_requires_each_carriers_publication() {
    let raw = r#"Words { slot: text("inline") catch _ => trap(), route: tmp.str(), key: "k" }"#;
    let source = format!(
        r#"{WORDS}{MAKE}view struct Pair {{ inner: Words }}
fn select(i: int) {{
    var saved: Str = ""
    {{
        let tmp = text("short") catch _ => trap()
        var a = [Pair {{ inner: words("r", "") }}, Pair {{ inner: {raw} }}]
        saved = match a[i].inner.next() {{ Some(Err(s)) => s
            _ => trap() }}
    }}
    print(saved) catch _ => trap()
}}
fn main() {{ select(1) }}"#
    );
    reject(&source, "V1004");
    check(&source.replace(raw, r#"words("r", tmp.str())"#));
    let fresh = MAKE
        .replace(
            "words(route: Str, key: Str) -> Words from (value route, value key)",
            "fresh() -> Words",
        )
        .replace("lends(next.Some.Err from value route)", "")
        .replace("route, key }", r#"route: "r", key: "k" }"#);
    reject(
        &format!("{fresh}{}", source.replace(raw, "fresh()")),
        "V1004",
    );
}

#[test]
fn inherited_operation_checks_concrete_delegate() {
    let words = r#"pub trait Feed {
    fn next(mut self) -> Option[Result[Str, Str]] from self { return self.raw() }
    fn raw(mut self) -> Option[Result[Str, Str]] from self
}
pub view struct Words { slot: Text, route: Str, key: Str }
impl Feed for Words {
    fn raw(mut self) -> Option[Result[Str, Str]] from self { return Some(Ok(self.slot.str())) }
}
"#;
    let make = MAKE.replace("next.Some.Err", "next.Some.Ok");
    for provider in [make.clone(), make.replace("-> Words", "-> opaque Feed")] {
        let source = format!("{words}{provider}fn main() {{}}");
        for source in [source.clone(), source.replace("return self.raw()", "return self.forward() }\n    fn forward(mut self) -> Option[Result[Str, Str]] from self { return self.raw()")]{
            reject(&source, "V1005");
            check(&source.replace("self.slot.str()", "self.route"));
            reject(&source.replace("self.slot.str()", "self.key"), "V1005");
        }
    }
}

#[test]
fn nested_provider_does_not_inherit_enclosing_publication() {
    let wrapper = r#"view struct Wrapper { inner: Words, name: Str }
impl Feed for Wrapper {
    fn next(mut self) -> Option[Result[Str, Str]] from self { return Some(Ok(self.name)) }
}
fn wrap(take inner: Words, name: Str) -> Wrapper from (value inner, value name)
    lends(next.Some.Ok from value name) { return Wrapper { inner: take inner, name } }
"#;
    let caller =
        save_ok("let w = wrap(words(\"r\", \"\"), \"hello\")\n        var q = take w.inner");
    let source = format!("{WORDS}{MAKE}{wrapper}{caller}");
    reject(&source, "V1004");
    check(
        &source
            .replace("let w =", "var w =")
            .replace("var q = take w.inner", "")
            .replace("match q.next()", "match w.next()"),
    );
}

#[test]
fn join_does_not_combine_sibling_publications() {
    let source = format!(
        r#"{WORDS}{MAKE}{EXTRACT}view struct Pair {{ a: Words, b: Words }}
fn main() {{
    let raw = Words {{ slot: text("inline")?, route: "r", key: "" }}
    let pair = if true {{ Pair {{ a: words("r", "k"), b: take raw }} }}
        else {{ Pair {{ a: take raw, b: words("r", "k") }} }}
    let _ = extract(take pair.a)
}}"#
    );
    reject(&source, "required next.Some.Err bound");
    check(&source.replace(
        "a: take raw, b: words(\"r\", \"k\")",
        "a: words(\"r\", \"k\"), b: take raw",
    ));
}

#[test]
fn forwarding_constructor_rechecks_mutated_provider() {
    let forward = "fn newone(route: Str, key: Str) -> Words from (value route, value key) lends(next.Some.Err from value route) { var q = words(route, key); q.route = q.key; return take q }\n";
    for body in [format!("{forward}{MAKE}"), format!("{MAKE}{forward}")] {
        let source = format!("{WORDS}{body}fn main() {{}}");
        check(&source.replace("q.route = q.key;", ""));
        check(&source.replace("q.route = q.key;", "q.route = q.route;"));
        check(&source.replace("q.route = q.key;", "q.route = route;"));
        reject(&source, "V1005");
    }
}

#[test]
fn default_method_establishes_its_own_publication() {
    let maker = r#"trait Maker {
    fn make(self, route: Str, key: Str) -> Words from (value route, value key)
        lends(next.Some.Ok from value route) {
        return Words { slot: text("inline") catch _ => trap(), route, key }
    }
}
struct Factory {}
impl Maker for Factory {}
"#;
    for receiver in ["(m: Factory", "[T: Maker](m: T", "(m: dyn Maker"] {
        let source = format!(
            "{WORDS}{maker}fn use_it{receiver}) {{ let _ = m.make(\"r\", \"\") }}\nfn main() {{}}"
        );
        reject(&source, "V1005");
        check(&source.replace("next.Some.Ok", "next.Some.Err"));
    }
}

#[test]
fn cached_trait_default_delegation_edit_revalidates_provider() {
    let dir = vero::util::TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("lib/src")).unwrap();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'app'\n[dependencies.lib]\npath = 'lib'\n",
    )
    .unwrap();
    fs::write(root.join("lib/vero.toml"), "[package]\nname = 'lib'\n").unwrap();
    let dep = r#"pub trait Feed {
    fn next(mut self) -> Option[Result[Str, Str]] from self { return self.good() }
    fn good(mut self) -> Option[Result[Str, Str]] from self
    fn bad(mut self) -> Option[Result[Str, Str]] from self
}
"#;
    let caller = r#"import lib.Feed
pub view struct Words { slot: Text, route: Str, key: Str }
impl Feed for Words {
    fn good(mut self) -> Option[Result[Str, Str]] from self { return Some(Err(self.route)) }
    fn bad(mut self) -> Option[Result[Str, Str]] from self { return Some(Err(self.key)) }
}
"#;
    fs::write(
        root.join("src/main.vro"),
        format!("{caller}{MAKE}fn main() {{}}\n"),
    )
    .unwrap();
    let lib = root.join("lib/src/lib.vro");
    let run = |flags: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(root)
            .arg("check")
            .args(flags)
            .output()
            .unwrap()
    };
    fs::write(&lib, dep).unwrap();
    success(run(&[]));
    fs::write(lib, dep.replace("self.good()", "self.bad()")).unwrap();
    let cached = run(&[]);
    let fresh = run(&["--no-cache"]);
    assert!(
        !cached.status.success() && !fresh.status.success(),
        "{cached:?} {fresh:?}"
    );
    assert_eq!(cached.stderr, fresh.stderr);
    assert!(String::from_utf8_lossy(&cached.stderr).contains("V1005"));
}

#[test]
fn cached_dependency_constructor_edit_revalidates_downstream_write() {
    check_provider_edit(false);
}

#[test]
fn unrelated_runtime_edit_reuses_provider_check_until_invariant_changes() {
    check_provider_edit(true);
}

fn check_provider_edit(edit_helper: bool) {
    let dir = vero::util::TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("lib/src")).unwrap();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'app'\n[dependencies.lib]\npath = 'lib'\n",
    )
    .unwrap();
    fs::write(root.join("lib/vero.toml"), "[package]\nname = 'lib'\n").unwrap();
    fs::write(
        root.join("src/main.vro"),
        "import lib.Words\nfn corrupt(mut q: Words) { q.route = q.key }\nfn main() {}\n",
    )
    .unwrap();
    let lib = root.join("lib/src/lib.vro");
    let source = format!(
        "{}{MAKE}",
        WORDS.replace(
            "slot: Text, route: Str, key: Str",
            "slot: Text, pub route: Str, pub key: Str"
        )
    );
    let run = |flags: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(root)
            .arg("check")
            .args(flags)
            .output()
            .unwrap()
    };
    let safe = source.replace("route, key }", "route, key: route }");
    fs::write(&lib, format!("fn helper() -> int {{ return 1 }}\n{safe}")).unwrap();
    success(run(&[]));
    let mut helper = "fn helper() -> int { return 1 }\n";
    if edit_helper {
        let record = fs::read_dir(root.join(".vero-cache/v1"))
            .unwrap()
            .map(|e| e.unwrap().path().join("check.json"))
            .find(|p| p.is_file())
            .unwrap();
        let epoch = std::time::SystemTime::UNIX_EPOCH;
        fs::File::open(&record)
            .unwrap()
            .set_modified(epoch)
            .unwrap();
        helper = "fn helper() -> int { return 100 + 5 }\n\n";
        fs::write(&lib, format!("{helper}{safe}")).unwrap();
        success(run(&[]));
        assert_eq!(record.metadata().unwrap().modified().unwrap(), epoch);
    }
    fs::write(&lib, format!("{helper}{source}")).unwrap();
    let cached = run(&[]);
    let fresh = run(&["--no-cache"]);
    assert!(!cached.status.success() && !fresh.status.success());
    assert_eq!(cached.stderr, fresh.stderr);
    assert!(String::from_utf8_lossy(&cached.stderr).contains("V1005"));
}

#[test]
fn stored_callable_lending_is_resolved_before_use() {
    let sig = "fn(take x: Words lends(next.Some.Err from value x)) -> Str from value x";
    for decl in [
        format!("type Cb = {sig}"),
        format!("struct Holder {{ cb: {sig} }}"),
        format!("enum Action {{ Apply({sig}) }}"),
        format!("enum Action {{ Apply {{ cb: {sig} }} }}"),
    ] {
        let source = format!("{WORDS}{MAKE}{EXTRACT}{decl}\nfn main() {{}}");
        check(&source);
        reject(
            &source.replace("next.Some.Err from value x", "missing from value x"),
            "V1010",
        );
    }
    for declaration in [
        format!("struct Holder {{ cb: {sig} }}"),
        format!("type Cb = {sig}\nstruct Holder {{ cb: Cb }}"),
    ] {
        check(&format!(
            "{WORDS}{MAKE}{EXTRACT}{declaration}\nfn main() {{ let _ = Holder {{ cb: extract }} }}"
        ));
    }
    reject(
        &format!(
            "{WORDS}fn factory() -> (take x: Words lends(missing from value x)) -> Str from value x {{ trap() }}\nfn main() {{}}"
        ),
        "lending operation missing",
    );
}

#[test]
fn captured_publication_is_checked_at_formation() {
    let source = format!(
        r#"{WORDS}{MAKE}{EXTRACT}fn main() {{
        let q = words("r", "k")
        let cb = own once || extract(take q)
        let _ = cb()
    }}"#
    );
    for source in [
        source.clone(),
        source.replace(
            "extract(take q)",
            "{ let tmp = take q; return extract(take tmp) }",
        ),
        source.replace(
            "extract(take q)",
            "{ let a = take q; let b = take a; return extract(take b) }",
        ),
        source.replace(
            "own once || extract(take q)",
            "once || { let _ = extract(take q) }",
        ),
    ] {
        check(&source);
        reject(
            &source.replace(" lends(next.Some.Err from value route)", ""),
            "required next.Some.Err bound",
        );
    }
}

#[test]
fn inspect_renders_trait_and_impl_method_contracts() {
    let source = format!(
        r#"{WORDS}{MAKE}pub trait Use {{
    fn use_it(self, take q: Words lends(next.Some.Err from value q))
    fn make(self, r: Str, k: Str) -> Words from (value r, value k)
}}
pub struct User {{}}
impl Use for User {{
    fn use_it(self, take q: Words lends(next.Some.Err from value q)) {{}}
    fn make(self, r: Str, k: Str) -> Words from (value r, value k)
        lends(next.Some.Err from value r) {{ return words(r, k) }}
}}
fn main() {{}}"#
    );
    let public = success(invoke(&source, &["inspect", "--public"]));
    assert!(
        public
            .lines()
            .any(|l| l.contains("fn use_it") && l.contains("lends(next.Some.Err from value q)")),
        "{public}"
    );
    assert!(
        public.contains("impl Use for User {")
            && public.contains("lends(next.Some.Err from value r)"),
        "{public}"
    );
    let impls = |s: &str| {
        let api = success(invoke(s, &["inspect", "--api"]));
        serde_json::from_str::<serde_json::Value>(&api).unwrap()["impls"].to_string()
    };
    let api = impls(&source);
    let guarantee = "lends(next.Some.Err from value r)";
    assert!(
        api.contains(guarantee) && api.contains("lends(next.Some.Err from value q)"),
        "{api}"
    );
    assert_ne!(api, impls(&source.replace(guarantee, "")));

    let lookup = source.replace(
        "fn main() {}",
        r#"fn lookup(m: User, r: Str, k: Str) -> Str from value r {
    var q = m.make(r, k)
    let Some(Err(saved)) = q.next() else { trap() }
    return saved
}
fn main() { assert(lookup(User {}, "a", "b") == "a") }"#,
    );
    success(invoke(&lookup, &["run"]));
    reject(&lookup.replace(guarantee, ""), "V1005");
    for abstract_receiver in ["[T: Use](m: T", "(m: dyn Use"] {
        reject(&lookup.replace("(m: User", abstract_receiver), "V1005");
    }
    let swapped = source.replace(
        "fn make(self, r: Str, k: Str) -> Words from (value r, value k)\n        lends",
        "fn make(self, k: Str, r: Str) -> Words from (value k, value r)\n        lends",
    );
    assert_ne!(api, impls(&swapped));
}

#[test]
fn bundled_specializations_and_trace_isolation() {
    check(
        "import std.json\nimport std.path\nimport std.fmt\nfn identity[T](take x: T) -> T from value x { return take x }\nfn main() { let _ = identity(3)\n}\n",
    );
}
// The device branch must pass LLVM IR verification even though the CPU
// control deliberately never opens a device. Both exits resume the same
// conditional accessor and the control checks its deferred side effect.
fn accessor_program(full: bool, cancel: bool) -> String {
    let mut source = String::from("import std.gpu\n");
    let (setup, result) = if full {
        source.push_str(WORDS);
        source.push_str(MAKE);
        (
            r#"var q = words("r", "key")
        let Some(Err(lent)) = q.next() else { trap() }
        s.spawn(|| { assert(true) }) catch _ => trap()"#,
            "n + lent.len() - 1",
        )
    } else {
        ("", "n")
    };
    let cancel = if cancel { "s.cancel()" } else { "" };
    source.push_str(&format!(
        r#"struct Slot {{ n: int }}
impl Slot {{
    accessor entry(mut self) -> mut int {{
        defer {{ self.n += 1 }}
        if self.n > 0 {{ yield mut self.n }}
    }}
}}
fn exercise(mut slot: Slot, real: bool) -> int ! gpu.Error {{
    var host = [0u32; 2]
    scope s {{
        {setup}
        if real {{
            let d = gpu.open()?
            let src = d.upload.[u32]([4u32, 9])?
            let copy = d.download_async(src.span(), mut host)?
            drop(take copy)
            {cancel}
            if let mut n = slot.entry() {{ return {result} }}
        }}
        {cancel}
        if let mut n = slot.entry() {{ return {result} }}
    }}
    return 0
}}
fn main() {{
    var slot = Slot {{ n: 1 }}
    assert((exercise(mut slot, false) catch _ => trap()) == 1)
    assert(slot.n == 2)
}}
"#
    ));
    source
}

#[test]
fn accessor_readback_exits_check() {
    for (full, cancel) in [(false, false), (true, false), (true, true)] {
        check(&accessor_program(full, cancel));
    }
}

#[test]
fn accessor_readback_exits_native() {
    for (full, cancel) in [(false, false), (true, false), (true, true)] {
        success(invoke(
            &accessor_program(full, cancel),
            &["run", "--opt", "0"],
        ));
    }
}

// Both entries must lower the same nested resume paths. The real branch
// keeps the readback live until *after* the two accessors have resumed.
#[test]
fn nested_readback_cancellation_all_exits_in_both_entries() {
    let exits = r#"s.cancel()
            if let mut n = outer.nested() {
                if mode == 0 { return n }
                if mode == 1 { fail n }
                if mode == 2 { reject()? }
                if mode == 3 { break }
                continue
            }"#;
    let source = r#"import std.gpu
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
    .replace("EXITS", exits);
    success(invoke(&source, &["run", "--opt", "0"]));
    let tests = success(invoke(&source, &["test", "--opt", "0"]));
    assert!(tests.contains("1 passed"), "{tests}");
}

#[test]
fn public_interfaces_include_lending() {
    let source = format!(
        r#"{WORDS}{MAKE}{EXTRACT}
pub fn change(mut q: Words <= value label lends(next.Some.Err <= value label), label: Str) {{ q.route = label }}
pub trait Map {{ fn call(self, x: Str) -> Str from (self, value x) }}
pub fn forward[F: Map](take q: Words lends(next.Some.Err from f.call(value x from q.next.Some.Err)), f: F) {{}}
fn main() {{}}"#
    );
    for mode in ["--api", "--public"] {
        let text = success(invoke(&source, &["inspect", mode]));
        for clause in [
            "lends(next.Some.Err from value route)",
            "lends(next.Some.Err from value q)",
            "lends(next.Some.Err <= value label)",
            "lends(next.Some.Err from f.call(value x from q.next.Some.Err))",
        ] {
            assert!(text.contains(clause), "{text}");
        }
    }
}

#[test]
fn nested_index_distinguishes_a_copy_from_a_borrow_of_element_storage() {
    for ty in ["List[view [Str]]", "Array[view [Str], 2]", "[view [Str]]"] {
        check(&format!(
            r#"fn broad(xs: {ty}) -> Str from value xs[*] {{ let r = xs[1..]; return r[0][0] }}
fn copy(xs: {ty}) -> Str from value xs[*][*] {{ let r = xs[1..]; return r[0][0] }}
fn first(row: [Str]) -> Str from value row[*] {{ return row[0] }}
fn via_call(xs: {ty}) -> Str from value xs[*][*] {{ return first(xs[1]) }}
fn main() {{}}"#
        ));
        // The span itself still borrows the row, even when its elements are Copy.
        reject(
            &format!(
                "fn bad(xs: {ty}) -> view [Str] from value xs[*][*] {{ return xs[0] }}\nfn main() {{}}"
            ),
            "V1005",
        );
        let owned = ty.replace("Str", "Text");
        for body in [
            "return xs[..][0][0].str()",
            "let r = xs[1..]; return r[0][0].str()",
            "let row = xs[0]; return row[0].str()",
        ] {
            let source = format!(
                "fn read(xs: {owned}) -> Str from value xs[*] {{ {body} }}\nfn main() {{}}"
            );
            check(&source);
            reject(&source.replace("xs[*]", "xs[*][*]"), "V1005");
        }
    }
}

#[test]
fn field_selection_between_span_indices_preserves_element_precision() {
    check(
        r#"view struct Row { cells: view [Str] }
fn first(s: [Str]) -> Str from value s[*] { return s[0] }
fn direct(xs: [Row]) -> Str from value xs[*].cells[*] {
    return xs[0].cells[0]
}
fn named(xs: [Row]) -> Str from value xs[*].cells[*] {
    let cells = xs[0].cells
    return cells[0]
}
fn forwarded(xs: [Row]) -> Str from value xs[*].cells[*] {
    return first(xs[0].cells)
}
fn main() {}"#,
    );
}

#[test]
fn walking_recursive_span_fields_reaches_a_fixed_point() {
    check(
        r#"view struct Node { children: view [Node] }
fn walk(xs: [Node]) {
    var next = xs[..]
    for next.len() > 0 { next = next[0].children }
}
fn main() {}"#,
    );
}

#[test]
fn indexing_a_range_inherits_the_element_not_the_container() {
    for ty in ["List[Str]", "Array[Str, 2]", "[Str]"] {
        check(&format!(
            r#"fn read(xs: {ty}) -> Str from value xs[*] {{ return xs[..][0] }}
fn offset(xs: {ty}, i: int) -> Str from value xs[*] {{ return xs[i..][0] }}
fn named(xs: {ty}) -> Str from value xs[*] {{ let r = xs[..]; return r[0] }}
fn trimmed(xs: {ty}) -> Str from value xs[*] {{ return xs[..][0].trim() }}
fn main() {{}}"#
        ));
        let owned = ty.replace("Str", "Text");
        reject(
            &format!(
                "fn bad(xs: {owned}) -> Str from value xs[*] {{ return xs[..][0].str() }}\nfn main() {{}}"
            ),
            "V1005",
        );
    }
    let source = r#"fn main() {
    let owner = text("hi")?
    let xs = List.from(["", owner.str()])?
    let v = xs[1..][0]
    drop(take xs)
    assert(v == "hi")
}"#;
    success(invoke(source, &["run", "--opt", "0"]));
    reject(
        &source.replace("assert(v", "drop(take owner); assert(v"),
        "conflicting loan",
    );
}
