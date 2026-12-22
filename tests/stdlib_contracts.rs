//! Executable collection contracts: check the public call, then exercise the
//! native implementation. Invalid programs only go through the checker.
use std::fs;
use std::process::{Command, Output};
use vero::util::TempDir;

fn project(source: &str) -> TempDir {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(dir.path().join("main.vro"), source).unwrap();
    dir
}

fn vero(dir: &TempDir, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(dir.path())
        .args(args)
        .arg("main.vro")
        .output()
        .unwrap()
}

fn exercise(source: &str) {
    let dir = project(source);
    for action in ["check", "run"] {
        let out = vero(&dir, &[action]);
        assert!(out.status.success(), "{action}: {out:?}");
        assert!(out.stderr.is_empty(), "{out:?}");
    }
}

#[test]
fn text_probes_borrow_utf8_bytes_and_never_replace_the_resident_key() {
    exercise(
        r#"
fn lookup[V: Copy](m: Map[Text, V], key: Str) -> V? from value m { m.get(key) }
fn main() {
    var m = Map[Text, int].new()
    var s = Set[Text].new()
    let backing = text("!héllo?")?
    let key = backing.str().slice(1..7)
    m.insert(text("héllo")?, 41)?
    assert(s.insert(text(key)?)?)
    assert(m.contains(key) and s.contains(key))
    assert(not m.contains("hello") and not s.contains("hello"))
    assert(lookup(m, key) == Some(41) and m.get("missing") == None)
    if let mut n = m.entry(key) { n += 1 } else { assert(false) }
    if let n = m.inspect(key) { assert(n == 42) } else { assert(false) }
    if let mut n = m.entry("absent") { assert(false) }
    if let n = m.inspect("absent") { assert(false) }
    let owned = text(key)?
    assert(m.get(owned) == Some(42) and s.contains(owned))
    assert(m.remove(key) == Some(42) and m.remove(key) == None)
    let Some(old) = s.remove(key) else { assert(false); return }
    assert(old.str() == key and s.is_empty() and m.is_empty())
    if let Some(_) = s.remove(key) { assert(false) }
    m.insert(text("")?, 7)?
    assert(m.get("") == Some(7))
    var words = Map.of((text(key)?, text("value")?))?
    if let v = words.inspect(key) { assert(v.str() == "value") } else { assert(false) }
    let Some(v) = words.remove(key) else { assert(false); return }
    assert(v.str() == "value" and words.is_empty())
}
"#,
    );
}

#[test]
fn specialized_probes_and_folds_have_no_heap_copy_or_virtual_call() {
    // Empty owners keep the program free of allocation even during setup.
    // Inspect the unoptimized lowering, before dead branches can disappear.
    let dir = project(
        r#"
import std.collections.Each
import std.map.Key
fn lookup[K: Key](m: Map[K, int], key: K.Query) -> int? { m.get(key) }
fn sum(xs: some Each[int]) -> int { xs.fold(0, |a, x| a + x) }
fn probe(mut m: Map[Text, int], mut s: Set[Text], k: Str) {
    assert(not m.contains(k) and lookup(m, k) == None)
    if let v = m.inspect(k) { assert(false) }
    if let mut v = m.entry(k) { assert(false) }
    assert(m.remove(k) == None and not s.contains(k))
    if let Some(_) = s.remove(k) { assert(false) }
}
fn main() {
    var m = Map[Text, int].new()
    var s = Set[Text].new()
    probe(mut m, mut s, "needle")
    assert(sum(0..4) == 6)
    assert((0..4).any(|x| x == 2))
    assert((0..4).all(|x| x < 4))
    let Ok(3) = (1..3).try_fold(0, |a, n| -> int ! int { a + n }) else { assert(false); return }
}
"#,
    );
    let graph = vero::pkg::load(
        dir.path(),
        Some(&dir.path().join("main.vro")),
        None,
        vero::pkg::Target::host(),
        vero::pkg::Mode::Compile,
    )
    .unwrap();
    let mut sources = vero::diag::SourceMap::default();
    let hir = vero::hir::build(&graph, &mut sources).unwrap();
    let checked = vero::checked::check_package(&hir, &graph).unwrap();
    let mlir = vero::backend::emit_mlir(&checked, &sources).unwrap();
    assert!(mlir.contains("llvm.call @__vero_hash_write"));
    assert!(mlir.contains("llvm.call @__vero_compare_bytes"));
    for call in [
        "llvm.call %",
        "llvm.call @__vero_alloc",
        "llvm.call @__vero_builder_push",
        "llvm.call @__vero_text_retain",
    ] {
        assert!(!mlir.contains(call), "unexpected {call}");
    }
}

#[test]
fn get_and_set_share_the_maps_query_type_across_modules() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("src/desk")).unwrap();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname='orders'\nentry='src'\n",
    )
    .unwrap();
    fs::write(root.join("src/desk/lib.vro"), r#"
import std.map.Key
import std.mem.AllocationError

@derive(Copy)
pub struct Receipt { pub group: int, pub left: int }

pub fn save[K: Key](mut rows: Map[K, Receipt], id: K.Query, left: int) -> Receipt? ! AllocationError {
    let old = rows.get(id)
    rows.set(id, Receipt { group: 3, left })?
    old
}
"#).unwrap();
    fs::write(
        root.join("src/main.vro"),
        r#"
import .desk.{Receipt, save}
import std.map.set

fn main() {
    var orders = Map[u64, Receipt].new()
    let None = save(mut orders, u64.max, 9)? else { assert(false); return }
    let None = save(mut orders, 0, 6)? else { assert(false); return }
    let Some(prior) = save(mut orders, u64.max, 3)? else { assert(false); return }
    assert(prior.left == 9)
    let Some(first) = orders.get(u64.max) else { assert(false); return }
    assert(first.group == 3 and first.left == 3)
    var digits = 0
    for (_, row) in orders { digits = digits * 10 + row.left }
    assert(digits == 36)

    var names = Map[Text, Receipt].new()
    var name = text("Lima")?
    let None = save(mut names, name.str(), 4)? else { assert(false); return }
    let Some(before) = save(mut names, "Lima", 2)? else { assert(false); return }
    assert(before.left == 4)
    name = text("Rome")?
    let Some(old) = names.get("Lima") else { assert(false); return }
    assert(old.left == 2 and not names.contains(name))

    var counts = Map[int, int].new()
    set(mut counts, -1, 6)?
    counts.set(-1, 7)?
    assert(counts.len() == 1 and counts.get(-1) == Some(7))
}
"#,
    )
    .unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(root)
        .arg("run")
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
}

#[test]
fn map_order_survives_growth_replacement_removal_and_reuse() {
    exercise(
        r#"
fn main() {
    var m = Map[int, int].new()
    for i in 0..128 { m.insert(i, i)? }
    for i in 0..128 { m.insert(i, i + 1)? }
    m.retain(|k, v| k % 2 == 1)
    assert(m.remove(1) == Some(2) and m.remove(127) == Some(128))
    m.insert(1, 2)?
    with mut last = m.entry_or_insert(127, 0) { last = 128 }?
    m.reserve(512)?
    var i = 0
    for key in m.keys() {
        let expected = if i == 62 { 1 } else if i == 63 { 127 } else { 3 + i * 2 }
        assert(key == expected)
        i += 1
    }
    assert(i == 64)
    m.clear()
    m.insert(9, 3)?
    m.insert(2, 5)?
    var total = 0
    for value in m.values() { total = total * 10 + value }
    assert(total == 35)
    var keys = 0
    for (k, v) in take m { keys = keys * 10 + k }
    assert(keys == 92)
}
"#,
    );
}

#[test]
fn ordered_list_edits_and_span_searches() {
    exercise(
        r#"
fn search[T: Order](xs: Span[T], x: T) -> int ! int { xs.binary_search(x)? }
fn main() {
    var xs = List[int].new()
    assert(xs.first() == None and xs.last() == None)
    let Err(0) = xs.binary_search(3) else { assert(false); return }
    assert(xs.span().position(|x| true) == None)
    xs.insert(0, 3)?
    xs.insert(0, 1)?
    xs.insert(2, 7)?
    xs.insert(2, 5)?
    xs.insert(4, 9)?
    assert(xs == List.of(1, 3, 5, 7, 9)?)
    assert(xs.remove(2) == 5 and xs.remove(3) == 9 and xs.remove(0) == 1)
    xs.reverse()
    assert(xs.first() == Some(7) and xs.last() == Some(3))
    xs.reverse()
    let Ok(1) = xs.binary_search(7) else { assert(false); return }
    let Err(0) = search(xs, 1) else { assert(false); return }
    let Err(1) = search(xs, 5) else { assert(false); return }
    let Err(2) = search(xs, 8) else { assert(false); return }
    let shared = xs.span()
    assert(shared.first() == Some(3) and shared.last() == Some(7))
    var calls = 0
    assert(shared.position(|n| { calls += 1; n > 1 }) == Some(0) and calls == 1)
    var span = xs.span_mut()
    span.fill(8)
    assert(span.first() == Some(8) and span.last() == Some(8))
    span.copy_from([2, 6])
    assert(span.position(|x| x == 6) == Some(1))
    let Ok(0) = span.binary_search(2) else { assert(false); return }
    var (left, right) = xs.split_at(1)
    left.copy_from(right.as_span())
    assert(xs == List.of(6, 6)?)
    let words = List.of(text("cat")?, text("dog")?)?
    let Ok(1) = search(words, text("dog")?) else { assert(false); return }
    assert(words.span().position(|s| s.str() == "owl") == None)
    var empty = List[int].new()
    var slice = empty.span_mut()
    assert(slice.first() == None and slice.last() == None)
    slice.fill(1)
    slice.copy_from(xs.span().slice(0..0))
}
"#,
    );
}

#[test]
fn span_copies_preserve_element_dependencies() {
    exercise(
        r#"
fn fill(mut xs: MutSpan[Str] <= value label, label: Str) { xs.fill(label) }
fn copy(mut xs: MutSpan[Str] <= value labels[*], labels: Span[Str]) { xs.copy_from(labels) }
fn main() {
    let word = text("word")?
    var dst = ["", ""]
    var span = dst.span_mut()
    fill(mut span, word.str())
    assert(span.first() == Some("word"))
    let src = ["first", "last"]
    copy(mut span, src)
    assert(span.last() == Some("last"))
}
"#,
    );
}

#[test]
fn affine_list_edits_destroy_only_the_rejected_owners() {
    exercise(
        r#"
struct Item { id: int, drops: Arc[Atomic[int]] }
impl Drop for Item { fn drop(mut self) { with d = self.drops.inspect() { d.fetch_add(1); } } }
fn main() {
    let drops = Arc.new(Atomic.new(0))?
    var xs = List[Item].with_capacity(8)?
    for i in 0..8 { xs.insert(i, Item { id: i, drops: drops.share() })? }
    let cap = xs.capacity()
    let removed = xs.remove(2)
    assert(removed.id == 2 and xs[2].id == 3)
    with d = drops.inspect() { assert(d.load() == 0) }
    var visits = 0
    xs.retain(|item| { visits += 1; item.id % 2 == 1 })
    assert(visits == 7 and xs.len() == 4)
    for i in 0..4 { assert(xs[i].id == 2 * i + 1) }
    with d = drops.inspect() { assert(d.load() == 3) }
    xs.truncate(10)
    xs.truncate(2)
    with d = drops.inspect() { assert(d.load() == 5) }
    xs.clear()
    xs.clear()
    assert(xs.is_empty() and xs.capacity() == cap)
    with d = drops.inspect() { assert(d.load() == 7) }
    drop(take removed)
    drop(take xs)
    with d = drops.inspect() { assert(d.load() == 8) }
}
"#,
    );
}

#[test]
fn key_updates_hash_once_per_operation() {
    exercise(
        r#"
import std.collections.Hasher
struct Key { calls: Arc[Atomic[int]] }
impl Equal for Key { fn eq(self, other: Self) -> bool { true } }
impl Hash for Key {
    fn hash[H: Hasher](self, mut h: H) {
        with n = self.calls.inspect() { n.fetch_add(1); }
        h.write(b"same")
    }
}
fn main() {
    let calls = Arc.new(Atomic.new(0))?
    var m = Map[Key, int].with_capacity(4)?
    with mut v = m.entry_or_insert(Key { calls: calls.share() }, 1) { v += 1 }?
    with mut v = m.entry_or_insert_with(Key { calls: calls.share() }, || 0) { v += 1 }?
    let key = Key { calls: calls.share() }
    if let mut v = m.entry(key) { v += 1 }
    assert(m.get(key) == Some(4))
    with n = calls.inspect() { assert(n.load() == 4) }
}
"#,
    );
}

#[test]
fn lazy_entries_and_retention_with_collisions_and_affine_keys() {
    exercise(
        r#"
import std.collections.Hasher
struct Key { id: int, drops: Arc[Atomic[int]] }
impl Equal for Key { fn eq(self, other: Self) -> bool { self.id == other.id } }
impl Hash for Key { fn hash[H: Hasher](self, mut h: H) { h.write(b"collision") } }
impl Drop for Key { fn drop(mut self) { with d = self.drops.inspect() { d.fetch_add(1); } } }
fn make(id: int, drops: Arc[Atomic[int]]) -> Key { Key { id: id, drops: drops.share() } }
fn main() {
    let keys = Arc.new(Atomic.new(0))?
    let vals = Arc.new(Atomic.new(0))?
    var m = Map[Key, Key].with_capacity(16)?
    let cap = m.capacity()
    var calls = 0
    for i in 0..32 {
        with mut v = m.entry_or_insert_with(make(i % 16, keys), || { calls += 1; make(i, vals) }) {
            assert(v.id == i)
            v.id += 16
        }?
    }
    assert(calls == 16 and m.len() == 16)
    with d = keys.inspect() { assert(d.load() == 16) }
    with d = vals.inspect() { assert(d.load() == 0) }
    var seen = 0
    m.retain(|k, v| { seen += 1; assert(v.id == k.id + 32); k.id % 4 == 0 })
    assert(m.len() == 4 and seen == 16)
    with d = keys.inspect() { assert(d.load() == 28) }
    with d = vals.inspect() { assert(d.load() == 12) }
    for i in 0..16 {
        let probe = make(i, keys)
        assert(m.contains(probe) == (i % 4 == 0))
    }
    assert(m.capacity() < cap)
    m.clear()
    assert(m.is_empty() and m.capacity() == cap)
    m.insert(make(91, keys), make(9, vals))?
    m.retain(|k, v| false)
    m.clear()
    drop(take m)
    with d = keys.inspect() { assert(d.load() == 49) }
    with d = vals.inspect() { assert(d.load() == 17) }
    var s = Set.of(make(1, keys), make(2, keys))?
    assert(s.is_subset(s))
    s.clear()
    assert(s.is_empty())
    with d = keys.inspect() { assert(d.load() == 51) }
}
"#,
    );
}

#[test]
fn clear_reuses_storage_without_reviving_ids_or_redropping_fields() {
    exercise(
        r#"
struct Token { drops: Arc[Atomic[int]] }
impl Drop for Token { fn drop(mut self) { with d = self.drops.inspect() { d.fetch_add(1); } } }
struct Row { a: Token, b: Token }
fn main() {
    let d = Arc.new(Atomic.new(0))?
    var t = Table[Row].new()
    var p = Pool[Token].new()
    assert(t.is_empty() and p.is_empty())
    for i in 0..4 { t.push(Row { a: Token { drops: d.share() }, b: Token { drops: d.share() } })? }
    let cap = t.capacity()
    t.clear()
    assert(t.is_empty() and t.capacity() == cap)
    with n = d.inspect() { assert(n.load() == 8) }
    t.push(Row { a: Token { drops: d.share() }, b: Token { drops: d.share() } })?
    drop(take t)
    let Ok(a) = p.insert(Token { drops: d.share() }) else { assert(false); return }
    let Ok(b) = p.insert(Token { drops: d.share() }) else { assert(false); return }
    let Some(old) = p.remove(a) else { assert(false); return }
    assert(p.len() == 1)
    let room = p.capacity()
    p.clear()
    p.clear()
    assert(p.is_empty() and p.capacity() == room)
    with n = d.inspect() { assert(n.load() == 11) }
    for i in 0..2 {
        let Ok(new) = p.insert(Token { drops: d.share() }) else { assert(false); return }
        assert(new != a and new != b)
    }
    if let item = p.inspect(b) { assert(false) }
    if let Some(item) = p.remove(a) { assert(false) }
    assert(p.len() == 2)
    drop(take p)
    drop(take old)
    with n = d.inspect() { assert(n.load() == 14) }
    var ids = Pool[int].new()
    for i in 0..300 {
        let Ok(id) = ids.insert(i) else { assert(false); return }
        assert(ids.len() == 1)
        ids.clear()
        assert(ids.len() == 0 and ids.remove(id) == None)
    }
    let x = Set.of(1, 2)?
    let y = Set.of(2, 3)?
    assert(not x.is_subset(y) and Set[int].new().is_subset(x))
    assert(x.union(y)? == Set.of(1, 2, 3)?)
    assert(x.intersection(y)? == Set.of(2)? and x.difference(y)? == Set.of(1)?)
}
"#,
    );
}

#[test]
fn folds_retain_the_seed_not_the_collection() {
    let source = r#"import std.collections.Each
struct Steps { n: int }
impl Pull[int] for Steps {
    fn next(mut self) -> int? {
        if self.n == 2 { return None }
        self.n += 1
        Some(self.n)
    }
}
fn keep(xs: some Each[int], seed: Str) -> Str from value seed {
    xs.fold(seed, |a, n| a)
}
fn main() {
    let steps = List.of(1, 2)?
    let word = text("xxseed")?
    assert(keep(steps, word.str()) == "xxseed")
    assert(steps.fold(word.str(), |a, n| a.strip_prefix("x") ?? a) == "seed")
    let Err(rest) = steps.try_fold(word.str(), |a, n| -> Str ! Str {
        if n == 2 { fail a }
        a.strip_prefix("x") ?? a
    }) else { assert(false); return }
    assert(rest == "xseed")
    var stream = Steps { n: 0 }
    let Err(first) = stream.try_fold(word.str(), |a, n| -> Str ! Str { fail a }) else { assert(false); return }
    assert(first == "xxseed" and stream.n == 1)
    var backing = text("seed")?
    let xs = List[int].new()
    let result = keep(xs, backing.str())
    let Ok(other) = xs.try_fold(backing.str(), |a, n| -> Str ! int { "visited" }) else { assert(false); return }
    drop(take xs)
    assert(result == "seed" and other == result)
}
"#;
    exercise(source);
    for keep in ["result", "other"] {
        let bad = source
            .replace("drop(take xs)", "backing = text(\"new\")?")
            .replace(
                "result == \"seed\" and other == result",
                &format!("{keep} == \"seed\""),
            );
        let out = vero(&project(&bad), &["check"]);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success()
                && err.contains("live loan")
                && err.contains("backing = text(\"new\")?"),
            "{err}"
        );
    }
}

#[test]
fn folds_specialize_through_each_and_preserve_failure_source() {
    exercise(
        r#"
import std.collections.Each
fn total(xs: some Each[int]) -> int { xs.fold(0, |a, n| a + n) }
fn checked(xs: some Each[int]) -> int ! int { xs.try_fold(0, add)? }
fn count[T](xs: some Each[T]) -> int { xs.fold(0, |a, x| a + 1) }
fn add(take a: int, n: int) -> int ! int { if n == 3 { fail n }; a + n }
struct Broken { n: int }
impl Each[int, int] for Broken {
    fn each(self, visit) { if let .Stop = visit(self.n) { return }; fail 42 }
}
fn main() {
    let xs = List.of(1, 2, 3, 4)?
    assert(total(xs) == 10 and total(xs.span()) == 10 and total(1..5) == 10)
    assert(count(List.of(text("x")?)?) == 1)
    assert((0..0).fold(7, |a, n| a + n) == 7)
    let built = xs.fold(List[int].new(), |take a, n| { a.push(n) catch _ => assert(false); take a })
    assert(built == xs)
    let Err(3) = checked(xs.span()) else { assert(false); return }
    let Err(3) = xs.try_fold(0, add) else { assert(false); return }
    let Ok(3) = (1..3).try_fold(0, add) else { assert(false); return }
    var calls = 0
    let Err(3) = (0..).try_fold(List[int].new(), |take a, n| -> List[int] ! int {
        calls += 1
        if n == 3 { fail a.len() }
        a.push(n) catch _ => assert(false)
        take a
    }) else { assert(false); return }
    assert(calls == 4)
    let source = Broken { n: 3 }
    let Err(42) = source.fold(0, |a, n| a + n) else { assert(false); return }
    let Ok(Err(3)) = source.try_fold(0, add) else { assert(false); return }
    let other = Broken { n: 1 }
    let Err(42) = other.try_fold(0, add) else { assert(false); return }
}
"#,
    );
}

#[test]
fn invalid_edits_trap_before_access() {
    let dir = project(
        r#"
test "negative insertion" -> ! AllocationError { var x = List.of(1)?; x.insert(-1, 2)? }
test "past end insertion" -> ! AllocationError { var x = List.of(1)?; x.insert(2, 2)? }
test "negative removal" -> ! AllocationError { var x = List.of(1)?; let _ = x.remove(-1) }
test "end removal" -> ! AllocationError { var x = List.of(1)?; let _ = x.remove(1) }
test "unequal lengths" { var x = [0, 0]; var s = x.span_mut(); s.copy_from([1]) }
"#,
    );
    let out = vero(&dir, &["test"]);
    let report = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.status.code(), Some(1), "{report}");
    assert_eq!(report.matches("assertion failed").count(), 5, "{report}");
}

#[test]
fn rejects_conflicting_loans_and_missing_bounds_at_the_operation() {
    for (prefix, operation, suffix, message) in [
        (
            "fn bad(mut m: Map[u64, int]) {",
            "let _ = m.set(\"7\", 1)",
            "}",
            "expected u64, found Str",
        ),
        (
            "fn bad(mut m: Map[Text, int]) { if let mut v = m.entry(\"k\") {",
            "m.clear()",
            "v += 1 } }",
            "live loan",
        ),
        (
            "fn bad(mut m: Map[int, int]) { with mut v = m.entry_or_insert_with(1, || 0) {",
            "let _ = m.get(1)",
            "v += 1 } catch _ => trap() }",
            "live loan",
        ),
        (
            "fn bad(mut xs: List[int]) {",
            "xs.retain(|x| { xs.clear(); true })",
            "}",
            "conflict",
        ),
        (
            "fn bad(xs: List[Text]) -> Str {",
            "xs.fold(\"\", |acc, x| x.str())",
            "}",
            "returned view",
        ),
        (
            "fn bad(mut m: Map[int, int]) {",
            "m.retain(|k, v| { m.clear(); true })",
            "}",
            "conflict",
        ),
        (
            "fn bad(xs: List[f64]) {",
            "let _ = xs.binary_search(1.0)",
            "}",
            "Order",
        ),
        (
            "fn bad[T](xs: Span[T], x: T) {",
            "let _ = xs.binary_search(x)",
            "}",
            "Order",
        ),
        (
            "fn bad(xs: List[Text]) {",
            "let _ = xs.first()",
            "}",
            "Copy",
        ),
        (
            "fn bad(mut xs: MutSpan[Text], x: Text) {",
            "xs.fill(x)",
            "}",
            "Copy",
        ),
        (
            "fn bad(mut m: Map[Text, int], k: Str) {",
            "m.insert(k, 1)",
            "}",
            "Text",
        ),
        (
            "fn bad(mut xs: MutSpan[Str], labels: Span[Str]) {",
            "xs.copy_from(labels)",
            "}",
            "writeback",
        ),
        (
            "fn bad(mut xs: MutSpan[Str], label: Str) {",
            "xs.fill(label)",
            "}",
            "writeback",
        ),
    ] {
        let source = format!("{prefix}\n    {operation}\n{suffix}\n");
        let dir = project(&source);
        let out = vero(&dir, &["check", "--message-format", "json"]);
        assert!(!out.status.success(), "accepted {source}");
        let d: serde_json::Value =
            serde_json::from_slice(&out.stderr).unwrap_or_else(|_| panic!("{out:?}"));
        assert_eq!(d["primary"]["line"], 2, "{source}: {d}");
        assert!(
            d["message"].as_str().unwrap().contains(message),
            "{source}: {d}"
        );
    }
}

#[test]
fn borrowed_text_entry_or_insert_hashes_once_and_allocates_only_on_miss() {
    let source = r#"
fn bump(mut counts: Map[Text, int], word: Str) -> ! AllocationError {
    with mut count = counts.entry_or_insert(word, 0) {
        count += 1
    }?
}

fn main() {
    var counts = Map[Text, int].new()
    bump(mut counts, "alpha")?
    bump(mut counts, "alpha")?
    var calls = 0
    with mut count = counts.entry_or_insert_with("alpha", || { calls += 1; 99 }) {
        count += 10
    }?
    assert(calls == 0 and counts.get("alpha") == Some(12))
    with mut count = counts.entry_or_insert_with("beta", || { calls += 1; 7 }) {
        count += 1
    }?
    assert(calls == 1 and counts.get("beta") == Some(8))
    # Empty borrowed key uses the null Text representation with no allocation.
    bump(mut counts, "")?
    bump(mut counts, "")?
    assert(counts.get("") == Some(2))
}
"#;
    let dir = project(source);
    let out = vero(&dir, &["run"]);
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let graph = vero::pkg::load(
        dir.path(),
        Some(&dir.path().join("main.vro")),
        None,
        vero::pkg::Target::host(),
        vero::pkg::Mode::Compile,
    )
    .unwrap();
    let mut sources = vero::diag::SourceMap::default();
    let hir = vero::hir::build(&graph, &mut sources).unwrap();
    let checked = vero::checked::check_package(&hir, &graph).unwrap();
    let mlir = vero::backend::emit_mlir(&checked, &sources).unwrap();
    // Verify bump itself hashes once (no double probe).
    let bump_fn = mlir
        .split("llvm.func ")
        .find(|block| {
            block.contains("%arg0: !llvm.ptr {llvm.noalias}, %arg1: !llvm.struct<(ptr, i64)>")
                && block.contains("__vero_hash_write")
        })
        .expect("bump MLIR function");
    assert_eq!(
        bump_fn.matches("llvm.call @__vero_hash_write").count(),
        1,
        "borrowed entry_or_insert must hash only once:\n{bump_fn}"
    );
}
