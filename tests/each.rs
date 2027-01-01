use std::fs;
use std::process::{Command, Output};
use vero::util::TempDir;

fn invoke(source: &str, action: &str) -> Output {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(dir.path().join("main.vro"), source).unwrap();
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(dir.path())
        .args([action, "--no-cache", "main.vro"])
        .output()
        .unwrap()
}

fn run(source: &str) -> String {
    let out = invoke(source, "run");
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

fn reject(source: &str, reason: &str) {
    let out = invoke(source, "check");
    assert!(
        !out.status.success() && String::from_utf8_lossy(&out.stderr).contains(reason),
        "{source}\nexpected {reason}: {out:?}"
    );
}

const FEED: &str = r#"
struct Feed { data: Array[u8, 3], pos: int }
impl Cursor[view [u8]] for Feed {
    fn next(mut self) -> view [u8]? from self {
        if self.pos == self.data.len() { return None }
        self.pos += 1
        return Some(self.data[..self.pos])
    }
}
fn feed() -> Feed { return Feed { data: [1, 2, 3], pos: 0 } }
"#;

#[test]
fn borrowed_steps_end_on_continue_and_resume_after_break_and_return() {
    run(&format!(
        "{FEED}{}",
        r#"
fn one(mut scan: dyn Cursor[view [u8]]) -> int {
    for bytes in mut scan { return bytes.len() }
    return 0
}
fn main() {
    var scan = feed()
    for bytes in mut scan {
        if bytes.len() == 1 { continue }
        assert(bytes.len() == 2)
        break
    }
    assert(one(mut scan) == 3)
    assert(one(mut scan) == 0)
}
"#
    ));
}

#[test]
fn fallible_items_and_lending_through_a_generic_cursor() {
    run(r#"
enum Err { Bad }
view struct Packets { data: view [u8], pos: int }
impl Cursor[Result[view [u8], Err]] for Packets {
    fn next(mut self) -> Result[view [u8], Err]? from self {
        self.pos += 1
        if self.pos == 2 { return Some(.Err(.Bad)) }
        if self.pos > 4 { return None }
        return Some(Ok(self.data[..self.pos]))
    }
}
fn packets(data: [u8]) -> Packets from data lends(next.Some.Ok from data) {
    return Packets { data, pos: 0 }
}
fn first_long[C: Cursor[Result[view [u8], Err]]](mut scan: C lends(next.Some.Ok from value scan), n: int) -> view [u8]? ! Err from value scan {
    for item in mut scan {
        let bytes = (take item)?
        if bytes.len() >= n { return Some(bytes) }
    }
    return None
}
fn main() {
    let data: Array[u8, 4] = [1, 2, 3, 4]
    var scan = packets(data)
    let .Err(.Bad) = first_long(mut scan, 3) else { trap() }
    let Ok(Some(a)) = first_long(mut scan, 3) else { trap() }
    let Ok(Some(b)) = first_long(mut scan, 3) else { trap() }
    assert(a.len() == 3 and b.len() == 4)
}
"#);
}

#[test]
fn owned_sources_are_evaluated_once_and_dropped_on_every_exit() {
    assert_eq!(
        run(r#"
import std.sync.{Arc, Mutex}
struct Count { n: int, log: Arc[Mutex[TextBuilder]] }
impl Cursor[int] for Count {
    fn next(mut self) -> int? {
        if self.n == 3 { return None }
        self.n += 1
        return Some(self.n)
    }
}
impl Drop for Count {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(lk) = m.try_lock() {
                var guard = take lk
                with mut out = guard.access() { print(self.n, to: mut out) catch _ => trap() }
            }
        }
    }
}
fn log_int(log: Arc[Mutex[TextBuilder]], n: int) {
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with mut out = guard.access() { print(n, to: mut out) catch _ => trap() }
        }
    }
}
fn make_cursor(log: Arc[Mutex[TextBuilder]]) -> Count { return Count { n: 0, log: log.share() } }
fn early(log: Arc[Mutex[TextBuilder]], stop: bool) -> ! int {
    for n in make_cursor(log) {
        if stop { return }
        if n == 2 { fail 9 }
    }
}
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => trap()
    {
        early(log, true) catch _ => trap()
        let Err(9) = early(log, false) else { trap() }
        for n in make_cursor(log) { break }
        log_int(log, 8)
        let named = make_cursor(log)
        for n in take named { assert(n <= 3) }
        log_int(log, 9)
    }
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with out = guard.inspect() { print(out.str(), end: "") catch _ => trap() }
        }
    }
}
"#),
        "1\n2\n1\n8\n3\n9\n"
    );
}

#[test]
fn cursor_step_cannot_escape_the_loop_or_overlap_the_next_call() {
    for body in [
        "for bytes in mut scan { let _ = scan.next(); assert(bytes.len() > 0) }",
        "var saved: view [u8]? = None; for bytes in mut scan { saved = Some(bytes) }; let Some(last) = saved else { trap() }; assert(last.len() > 0)",
        "var saved: view [u8]? = None; for bytes in mut scan { saved = Some(bytes); break }; let Some(last) = saved else { trap() }; assert(last.len() > 0)",
    ] {
        reject(
            &format!("{FEED}fn main() {{ var scan = feed(); {body} }}"),
            "loan",
        );
    }
}

#[test]
fn only_one_builtin_protocol_and_one_item_parameter() {
    for name in ["Each", "EachMut", "EachTake", "Pull"] {
        reject(
            &format!("fn bad[C: {name}[int]](x: C) {{}}\nfn main() {{}}"),
            "unknown",
        );
        reject(
            &format!("import std.collections.{name}\nfn main() {{}}"),
            "unresolved standard import",
        );
    }
    reject(
        "fn bad[C: Cursor[int, int]](x: C) {}\nfn main() {}",
        "argument",
    );
}

#[test]
fn cursor_loops_require_declared_evidence_even_for_matching_steps() {
    let source = r#"
struct S { n: int }
impl S {
    fn next(mut self) -> int? {
        self.n += 1
        if self.n > 1 { return None }
        return Some(self.n)
    }
}
fn main() {
    var scan = S { n: 0 }
    for n in mut scan { assert(n == 1) }
    assert(scan.n == 2)
}
"#;
    reject(source, "requires Cursor[Item]");
    run(&source.replace("n in mut scan", "let Some(n) = scan.next()"));

    for signature in [
        "read(mut scan: S)",
        "read[C: Step](mut scan: C)",
        "read(mut scan: dyn Step)",
        "read(mut scan: Box[dyn Step])",
    ] {
        reject(
            &format!(
                r#"
trait Step {{ fn next(mut self) -> int? }}
struct S {{}}
impl Step for S {{ fn next(mut self) -> int? {{ return None }} }}
fn {signature} {{ for n in mut scan {{}} }}
fn main() {{}}
"#
            ),
            "requires Cursor[Item]",
        );
    }
}

#[test]
fn invalid_steps_and_patterns_have_specific_diagnostics() {
    reject(
        r#"
struct S {}
impl Cursor[int] for S { fn next(mut self) -> int? { return None } }
impl Cursor[bool] for S { fn next(mut self) -> bool? { return None } }
fn main() { var scan = S {}; for n in mut scan {} }
"#,
        "ambiguous cursor loop",
    );
    reject(
        r#"
struct S {}
impl Cursor[int?] for S { fn next(mut self) -> Option[Option[int]] { trap() } }
fn main() { var scan = S {}; for Some(n) in mut scan {} }
"#,
        "irrefutable",
    );
    reject(
        &format!("{FEED}fn main() {{ var scan = feed(); for bytes in scan {{}} }}"),
        "in mut cursor",
    );
    reject(
        &format!(
            "{FEED}fn main() {{ var scan = feed(); for bytes in take scan {{}}; let _ = scan.next() }}"
        ),
        "moved",
    );
}

#[test]
fn bundled_cursors_publish_errors_as_items() {
    run(r#"
import std.fs.File
import std.json.parse
import std.query.max_by
fn main() {
    let doc = parse("{\"a\":1,\"b\":2}") catch _ => trap()
    let root = doc.root()
    var fields = root.fields([("a", 1)]) catch _ => trap()
    let Some(Ok((tag, value))) = fields.next() else { trap() }
    assert(tag == 1 and value.raw() == "1")
    let Some(Err(.Unknown(_))) = fields.next() else { trap() }
    let None = fields.next() else { trap() }
    var short = File.open("main.vro") catch _ => trap()
    var limited = short.lines(limit: Some(1))
    # The source starts with an empty line followed by an overlong import.
    let Some(Ok("")) = limited.next() else { trap() }
    let Some(Err(.TooLarge)) = limited.next() else { trap() }
    let None = limited.next() else { trap() }
    var file = File.open("main.vro") catch _ => trap()
    var lines = file.lines()
    let Some(best) = max_by(mut lines, |line| line.len()) catch _ => trap() else { trap() }
    assert(best.len() > 20)
}
"#);
}

#[test]
fn ordinary_visitors_are_not_loop_protocols() {
    let source = r#"
struct Bag {}
impl Bag {
    fn each(self, visit: (int) -> Control) {
        if visit(1) == .Stop { return }
        let _ = visit(2)
    }
}
fn main() {
    var bag = Bag {}
    var count = 0
    bag.each(|n| { count += n; return .More })
    assert(count == 3)
}
"#;
    run(source);
    reject(
        &source.replace("assert(count == 3)", "for n in mut bag {}"),
        "requires Cursor[Item]",
    );
}

#[test]
fn sparse_and_columnar_owners_visit_only_live_items_and_drop_the_suffix() {
    let output = run(r#"
import std.sync.{Arc, Mutex}
struct Token { id: int, log: Arc[Mutex[TextBuilder]] }
impl Drop for Token {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(lk) = m.try_lock() {
                var guard = take lk
                with mut out = guard.access() { print(self.id, to: mut out) catch _ => trap() }
            }
        }
    }
}
struct Row { token: Token, count: int }
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => trap()
    {
        var rows = Table.[Row].new()
        rows.push(Row { token: Token { id: 1, log: log.share() }, count: 0 })?
        rows.push(Row { token: Token { id: 2, log: log.share() }, count: 1 })?
        for row in mut rows { row.count += 3; break }
        assert(rows.count[0] == 3 and rows.count[1] == 1)
        for row in take rows { assert(row.count == 3); break }
        var pool = Pool.[Token].new()
        let dead = pool.insert(Token { id: 3, log: log.share() }) catch _ => trap()
        let _ = pool.insert(Token { id: 4, log: log.share() }) catch _ => trap()
        let _ = pool.insert(Token { id: 5, log: log.share() }) catch _ => trap()
        drop(pool.remove(dead))
        for token in mut pool { token.id += 10 }
        var total = 0
        for token in pool { total += token.id }
        assert(total == 29)
        for token in take pool { break }
    }
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with out = guard.inspect() { print(out.str(), end: "") catch _ => trap() }
        }
    }
}
"#);
    assert_eq!(output, "1\n2\n3\n14\n15\n");
}

#[test]
fn map_set_and_deque_storage_do_not_require_a_cursor_impl() {
    run(r#"
import std.collections.Deque
fn main() {
    var map = Map.[int, int].new()
    map.insert(1, 7)?
    for value in mut map.values() { value += 1 }
    for key in map.keys() { assert(key == 1) }
    for (k, v) in take map { assert(k + v == 9) }
    var set = Set.[int].new()
    let _ = set.insert(2)?
    for n in set { assert(n == 2) }
    var q = Deque.[int].new()
    q.push_back(4)?
    for n in mut q { n += 1 }
    for n in take q { assert(n == 5) }
}
"#);
}

#[test]
fn direct_collections_support_read_mutate_and_transfer() {
    run(r#"
fn main() {
    var xs = List.from([1, 2, 3])?
    for x in mut xs { x += 1 }
    var n = 0
    for x in xs { n += x }
    for x in take xs { n += x }
    assert(n == 18)
    var bytes: Array[u8, 2] = [1, 2]
    for b in mut bytes { b += 1 }
    for b in bytes[..] { assert(b > 1) }
    let lanes: Array[i32, 6] = [1, 2, 3, 4, 5, 6]
    let (chunks, tail) = lanes[..].simd_chunks.[4]()
    for block in chunks { assert((block > 0).all()) }
    assert(tail.len() == 2)
    var width = 0
    for part in lanes[..].chunks(4) { width += part.len() }
    for part in lanes[..].windows(2) { width += part.len() }
    assert(width == 16)
    var count = 0
    for b in "AB" { count += 1 }
    let label = text("CD")?
    for b in label { count += 1 }
    assert(count == 4)
}
"#);
}

#[test]
fn only_repeating_visits_contribute_writebacks_to_later_snapshots() {
    let choose = |body: &str| {
        format!(
            r#"
fn choose(a: Str, b: Str) -> Str from value a {{
    var x = a
    for n in [1, 2] {{
        {body}
    }}
    return a
}}
fn main() {{ assert(choose("original", "changed") == "original") }}
"#
        )
    };
    for body in [
        "defer { x = b }; return x",
        "if n == 1 { x = b; x = a; continue }; return x",
        "defer { assert(n > 0) }; if n == 1 { x = b; break }; if n == 2 { return x }",
    ] {
        run(&choose(body));
    }
    // A stopped traversal still publishes its writes to the enclosing frame.
    reject(
        &choose("defer { x = b }; break").replace("return a", "return x"),
        "returned view would escape",
    );
    for body in [
        "if n == 1 { x = b; continue }; return x",
        "if n == 1 { defer { x = b }; continue }; return x",
        "if n == 1 { x = b } else { return x }",
        "defer { x = b }; if n == 1 { continue }; return x",
        "x = b; return x",
    ] {
        let wrong = choose(body);
        reject(&wrong, "returned view would escape");
        run(&wrong
            .replace("from value a", "from (value a, value b)")
            .replace("== \"original\"", "== \"changed\""));
    }
}

#[test]
fn nested_snapshots_follow_the_selected_exit_through_cleanup() {
    let select = |body: &str| {
        format!(
            r#"
fn select(a: Str, b: Str) -> Str from value a {{
    var x = a
    'outer: for n in [1, 2] {{
        for m in [1, 2] {{
            {body}
        }}
    }}
    return a
}}
fn main() {{ assert(select("first", "second") == "first") }}
"#
        )
    };
    for body in [
        "defer { x = b }; return x",
        "for _ in [1] { defer { x = b }; return x }",
        "defer { x = b }; if n == 1 { break 'outer }; return x",
        "if m == 1 { x = b; x = a; continue }; return x",
    ] {
        run(&select(body));
    }
    let singleton = select("defer { x[0] = b }; return x[0]").replace("var x = a", "var x = [a]");
    run(&singleton);
    reject(
        &singleton.replace("return x[0]", "if n == 1 { continue 'outer }; return x[0]"),
        "returned view would escape",
    );
    for body in [
        "x = b; return x",
        "defer { x = b }; if m == 1 { continue }; return x",
        "defer { x = b }; if n == 1 { continue 'outer }; return x",
        "if n == 1 { x = b; break }; return x",
    ] {
        let wrong = select(body);
        reject(&wrong, "returned view would escape");
        run(&wrong
            .replace("from value a", "from (value a, value b)")
            .replace("== \"first\"", "== \"second\""));
    }
}

#[test]
fn nested_visitors_keep_the_selected_array_element_backing() {
    let source = r#"
fn pick(a: Str, b: Str) -> Str from value a {
    var slots = [a, b]
    for _ in [1] {
        for n in [1, 2] {
            defer { slots[0] = b }
            return slots[0]
        }
    }
    return a
}
fn main() { assert(pick("first", "second") == "first") }
"#;
    run(source);
    run(&source.replace("defer { slots[0] = b }", ""));
    let copy = r#"
fn pick(a: Str, b: Str) -> Str from value a {
    let slots = [a, b]
    var x = a
    for _ in [1] { x = slots[0] }
    return x
}
fn main() { assert(pick("first", "second") == "first") }
"#;
    run(copy);
    run(&copy.replace("[a, b]", "[a]"));
    reject(
        &copy.replace("slots[0]", "slots[1]"),
        "returned view would escape",
    );
    for wrong in [
        source.replace("slots[0]", "slots[1]"),
        source.replace("return slots[0]", "if n == 1 { continue }; return slots[0]"),
        source.replace(
            "defer { slots[0] = b }",
            "if n == 1 { slots[0] = slots[1]; continue }",
        ),
        source.replace("return slots[0]", "return slots[n - 1]"),
    ] {
        reject(&wrong, "returned view would escape");
    }
}

#[test]
fn overwritten_capture_writes_do_not_depend_on_an_unrelated_exit_slot() {
    let source = r#"
fn select(a: Str, b: Str) -> Str from value a {
    var x = a
    for n in [1, 2] {
        x = b
        x = a
        break
    }
    return x
}
fn main() { assert(select("first", "second") == "first") }
"#;
    run(source);
    run(&source.replace("x = b", "if n == 3 { return a }; x = b"));
    reject(
        &source.replace("        x = a", ""),
        "returned view would escape",
    );
}

#[test]
fn nested_dispatch_preserves_caller_writeback_obligations() {
    let source = r#"
fn choose() {
    var owner = text("old") catch _ => trap()
    var saved = "stable"
    'outer: for n in [1, 2] {
        for _ in [1] {
            if n == 2 { break 'outer }
            defer { saved = owner.str() }
            return
        }
    }
    owner = text("new") catch _ => trap()
    assert(saved == "stable")
}
fn main() { choose() }
"#;
    run(source);
    for exit in ["break", "continue", "break 'outer", "continue 'outer"] {
        reject(
            &source.replace("            return", &format!("            {exit}")),
            "V1004",
        );
    }
    // Overwriting a descriptor removes it from the next iteration, but
    // does not authorize an undeclared store through a caller parameter.
    for body in [
        r#"x = b; x = "ok"; break"#,
        r#"x = b; x = "ok"; return"#,
        r#"for _ in [1] { x = b; x = "ok"; return }"#,
    ] {
        let wrong = format!(
            r#"
fn write(mut x: Str, b: Str) {{
    for _ in [1] {{ {body} }}
}}
fn main() {{
    var x = "start"
    write(mut x, "second")
    assert(x == "ok")
}}
"#
        );
        reject(
            &wrong,
            "undeclared or self-referential writeback dependency",
        );
        run(&wrong.replace("mut x: Str", "mut x: Str <= value b"));
    }
}

#[test]
fn traversal_cleanup_can_restore_a_transferred_owner() {
    let source = r#"fn pick(take src: Text, n: int) -> Text? {
    var item = take src
    defer { assert(item.len() > 0) }
    for i in [1, 2] {
        defer { item = text("changed") catch _ => trap() }
        if i == n { return Some(take item) }
    }
    return None
}
fn main() {
    for n in 0..3 {
        if let Some(v) = pick(text("kept")?, n) { print(v.str())? }
    }
}
"#;
    assert_eq!(run(source), "kept\nchanged\n");
    reject(
        &source.replace("defer { item =", "defer { assert(item.len() > 0); item ="),
        "already moved into a traversal exit",
    );
    // The enclosing defer reads the replacement, so every returning path needs one.
    reject(
        &source.replace(
            "item = text(\"changed\") catch _ => trap()",
            "if n == 1 { item = text(\"changed\") catch _ => trap() }",
        ),
        "use of moved",
    );
    reject(
        &source
            .replace("if i == n { return Some(take item) }", "drop(take item)")
            .replace("defer { item = text(\"changed\") catch _ => trap() }", ""),
        "restore the moved owner",
    );
}

#[test]
fn traversal_cleanup_reports_only_the_fields_still_missing() {
    let source = r#"struct Pair { left: Text, right: Text }
fn pick(take src: Pair) -> Pair {
    var pair = take src
    defer { assert(pair.left.str() == "new") }
    for _ in [1] {
        defer { pair.left = text("new") catch _ => trap() }
        return take pair
    }
    trap()
}
fn main() {
    let pair = pick(Pair { left: text("old")?, right: text("right")? })
    print(pair.left.str(), pair.right.str())?
}
"#;
    assert_eq!(run(source), "old right\n");
    reject(
        &source.replace("assert(pair.left", "assert(pair.right"),
        "use of moved",
    );
    reject(
        &source.replace(
            "fn pick",
            "impl Drop for Pair { fn drop(mut self) {} }\nfn pick",
        ),
        "restore the whole",
    );
}

#[test]
fn traversal_transfers_the_exclusive_loan_with_its_descriptor() {
    let source = r#"fn choose(take s: view mut [int]) -> view mut [int] from value s {
    for i in [1, 2] {
        if i == 1 { return take s }
    }
    return take s
}
fn main() {
    var a = [3, 2]
    let m: view mut [int] = mut a[..]
    var b = choose(take m)
    b[0] = 4
    print(a[0])?
}
"#;
    assert_eq!(run(source), "4\n");
    reject(&source.replace("b[0] = 4", "a[0] = 8; b[0] = 4"), "V1004");
}

#[test]
fn labeled_owner_exit_keeps_independent_field_backing_until_rebound() {
    let source = r#"view struct W { slot: Text, key: Str, other: Str }
fn f(take x: W) -> Str from value x.key {
    let out = 'outer: for {
        for _ in [1] { break 'outer take x }
        trap()
    }
    return out.key
}
fn main() {
    let a = text("a")?
    let b = text("b")?
    let z = f(W { slot: text("l")?, key: a.str(), other: b.str() })
    drop(take b)
    print(z)?
}
"#;
    assert_eq!(run(source), "a\n");
    reject(&source.replace("out.key", "out.other"), "V1005");
    reject(
        &source.replace(
            "for _ in [1] {",
            "for i in [1, 2] { if i == 1 { x.key = x.other; continue };",
        ),
        "V1005",
    );
}

#[test]
fn traversal_snapshots_a_view_and_a_local_owner_beside_an_enclosing_move() {
    let source = r#"fn find(take item: Text, a: Str, b: Str, n: int) -> (Text, Text, Str)? from (value a, value b) {
    var v = a
    for i in [1, 2] {
        defer { v = b }
        let local = text("L") catch _ => trap()
        if i == n { return Some((item, local, v)) }
    }
    return None
}
fn main() {
    let a = text("a")?
    let b = text("b")?
    for i in 0..3 {
        if let Some((owner, local, held)) = find(text("x")?, a.str(), b.str(), i) {
            print(owner.str(), local.str(), held)?
        }
    }
}
"#;
    assert_eq!(run(source), "x L a\nx L b\n");
    reject(
        &source.replace("(value a, value b)", "value a"),
        "returned view would escape",
    );
}

#[test]
fn traversal_exit_acquires_constructor_operands_in_written_order() {
    let source = r#"
struct Item { id: int, name: Text }
fn pick(take item: Item) -> (int, Item)? {
    for _ in [1] { return Some((item.id, item)) }
    return None
}
fn main() {
    if let Some((id, it)) = pick(Item { id: 42, name: text("kept")? }) {
        print(id, it.name.str())?
    }
}
"#;
    assert_eq!(run(source), "42 kept\n");
    reject(
        &source
            .replace("(int, Item)", "(Item, int)")
            .replace("(item.id, item)", "(item, item.id)")
            .replace("((id, it))", "((it, id))"),
        "already moved into a traversal exit",
    );
}

#[test]
fn constructor_exit_protects_each_moved_field_only_on_the_selected_path() {
    let source = r#"
struct Entry { name: Text, note: Text }
fn select(take entry: Entry, n: int) -> (Text, Text)? {
    for i in [1, 2] {
        if i == n { return Some((entry.note, entry.name)) }
    }
    print(entry.name.str()) catch _ => trap()
    return None
}
fn main() {
    for n in 0..3 {
        let entry = Entry { name: text("name")?, note: text("note")? }
        if let Some((a, b)) = select(take entry, n) { print(a.str(), b.str())? }
    }
}
"#;
    assert_eq!(run(source), "name\nnote name\nnote name\n");
    for field in ["name", "note"] {
        let cleanup = format!("defer {{ assert(entry.{field}.len() == 4) }}; if i == n");
        reject(&source.replace("if i == n", &cleanup), "V1002");
    }
    reject(
        &source.replace("entry.note, entry.name", "entry.note, entry.note"),
        "V1002",
    );
    reject(
        &source
            .replace("take entry:", "entry:")
            .replace("select(take entry", "select(entry"),
        "cannot move out of a borrowed parameter",
    );
}

#[test]
fn visitor_snapshots_copied_views_before_cleanup() {
    run(r#"
fn choose() -> Str {
    var answer = ""
    for _ in [1] {
        answer = "chosen"
        defer { answer = "clobbered" }
        return answer
    }
    return ""
}
fn main() { assert(choose() == "chosen") }
"#);
    reject(
        r#"
fn choose(mut owner: Text) -> Str from owner {
    let answer = owner.str()
    for _ in [1] {
        defer { owner = text("changed") catch _ => trap() }
        return answer
    }
    return ""
}
fn main() {}
"#,
        "V1004",
    );
}

#[test]
fn cursor_index_pins_the_owner_but_preserves_disjoint_elements() {
    let types = r#"
struct Counter { n: Array[int, 1] }
impl Cursor[int] for Counter {
    fn next(mut self) -> int? { return None }
}
impl Counter {
    fn peek(self) -> view [int] from self { return self.n[..] }
}
struct Owner { cells: Array[Counter, 1] }
fn index(mut owner: Box[Owner]) -> int { return 0 }
"#;
    reject(
        &format!(
            r#"{types}
fn main() {{
    var owner = Box.new(Owner {{ cells: [Counter {{ n: [1] }}] }})?
    for n in mut owner.cells[index(mut owner)] {{ assert(n > 0) }}
}}
"#
        ),
        "V1004",
    );
    run(&format!(
        r#"{types}
fn main() {{
    var cs = [Counter {{ n: [1] }}, Counter {{ n: [2] }}]
    let x = cs[1].peek()
    for n in mut cs[0] {{ assert(n > 0) }}
    assert(x[0] == 2)
}}
"#
    ));
}

#[test]
fn indexed_mutable_cursor_source_evaluates_index_once() {
    run(r#"
struct Counter { n: int }
impl Cursor[int] for Counter {
    fn next(mut self) -> int? {
        if self.n == 2 { return None }
        self.n += 1
        return Some(self.n)
    }
}
fn pick(mut calls: int) -> int {
    calls += 1
    return 0
}
fn main() {
    var calls = 0
    var cursors = [Counter { n: 0 }]
    for n in mut cursors[pick(mut calls)] { assert(n > 0) }
    assert(calls == 1)
}
"#);
}
