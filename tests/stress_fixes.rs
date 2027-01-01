use std::fs;
use std::process::{Command, Output};
use vero::util::TempDir;

struct Fixture(TempDir);

impl Fixture {
    fn new() -> Self {
        Self(TempDir::new(&std::env::temp_dir()).unwrap())
    }

    fn source(&self, text: &str) {
        fs::write(self.0.path().join("main.vro"), text).unwrap();
    }

    fn vero(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(self.0.path())
            .args(args)
            .output()
            .unwrap()
    }

    fn success(&self, args: &[&str]) -> String {
        let out = self.vero(args);
        assert!(out.status.success(), "{out:?}");
        assert!(out.stderr.is_empty(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    fn run(&self) -> String {
        self.success(&["run", "main.vro"])
    }

    fn reject(&self, source: &str, diagnostic: &str) {
        self.source(source);
        let out = self.vero(&["check", "main.vro", "--message-format", "json"]);
        assert!(!out.status.success(), "{source}");
        let output = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stderr),
            String::from_utf8_lossy(&out.stdout)
        );
        assert!(
            output.contains(diagnostic),
            "expected {diagnostic:?} in {output}"
        );
    }
}

#[test]
fn generic_owned_array_field_is_not_a_span() {
    let f = Fixture::new();
    f.source(
        r#"
import std.sync.{Arc, Mutex}
struct Slots[T] { items: Array[T?, 1] }
fn put[T](take src: Slots[T], take item: T) -> Slots[T] {
    var dst = take src
    dst.items[0] = Some(take item)
    return take dst
}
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
        let initial = Slots.[Item] { items: [Some(Item { id: 1, log: log.share() })] }
        let next = put(take initial, Item { id: 2, log: log.share() })
        drop(take next)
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
    assert_eq!(f.run(), "1\n2\n");
    f.reject(
        r#"
fn publish[T](mut dst: [T?], take item: T) {
    dst[0] = Some(take item)
}
"#,
        "assignment through a range would publish",
    );
}

#[test]
fn integer_and_byte_pattern_intervals() {
    let f = Fixture::new();
    f.source(
        r#"
const last_digit: u8 = b'9'
const LO: int = -2
const HI: int = 0
const fn small(n: int) -> bool { return match n { 1..=3 => true, _ => false } }
const TWO: bool = small(2)
fn half(n: int) -> int { return match n { LO..HI => 1, 0..3 => 2, _ => 3 } }
fn digit(c: u8) -> bool { return match c { b'0'..=last_digit => true, _ => false } }
fn all(n: u8) -> int { return match n { 0..=255 => 42 } }
fn limits(n: u64) -> bool { return match n { 0..u64.max => false, 18446744073709551615u64 => true } }
fn rectangle(a: i8, b: bool) -> int {
    return match (a, b) { (-128..0, _) => -1, (0..=127, true) => 1, (0..=127, false) => 0 }
}
fn main() {
    assert(TWO and not small(4))
    assert(half(-2) == 1 and half(-1) == 1 and half(0) == 2 and half(2) == 2 and half(3) == 3)
    assert(not digit(b'/') and digit(b'0') and digit(b'9') and not digit(b':'))
    assert(all(0) == 42 and all(255) == 42)
    assert(limits(u64.max) and not limits(0))
    assert(rectangle(-128, true) == -1 and rectangle(127, true) == 1 and rectangle(0, false) == 0)
}
"#,
    );
    f.run();
    for (program, diagnostic) in [
        (
            "fn f(n: u8) -> int { return match n { 0..255 => 1 } }",
            "non-exhaustive match",
        ),
        (
            "fn f(n: u8) -> int { return match n { 0..=255 if n == 0 => 1 } }",
            "non-exhaustive match",
        ),
        (
            "fn f(n: u8) -> int { return match n { 0..=256 => 1, _ => 0 } }",
            "out of range",
        ),
        (
            "fn f(n: int) -> int { return match n { b'0'..=b'9' => 1, _ => 0 } }",
            "expected int",
        ),
        (
            "fn f(n: int) -> int { return match n { 3..=1 => 1, _ => 0 } }",
            "empty or reversed",
        ),
        (
            "fn f(n: int) -> int { return match n { 3..3 => 1, _ => 0 } }",
            "empty or reversed",
        ),
        (
            "fn f(n: int, a: int) -> int { return match n { a..3 => 1, _ => 0 } }",
            "integer literal or constant",
        ),
        (
            "fn f(n: bool) -> int { return match n { false..=true => 1, _ => 0 } }",
            "requires an integer scrutinee",
        ),
    ] {
        f.reject(program, diagnostic);
    }
}

#[test]
fn written_origin_lists_check_format_and_run() {
    let f = Fixture::new();
    f.source(
        r#"
struct Picker { first: bool }
impl Picker {
    fn choose(self, a: Str, b: Str) -> Str from(a,b) { return if self.first { a } else { b } }
}
fn select(first: bool, a: Str, b: Str) -> Str from(a,b) {
    return Picker { first }.choose(a, b)
}
fn save(mut dst: Str<=src, src: Str) { dst = src }
fn forward[T](mut dst: T <= src, take src: T) { dst = take src }
fn save_then_fail(mut dst: Str<=(a,b), past: bool, a: Str, b: Str) -> void ! int {
    save(mut dst, select(past, a, b))
    fail 7
}
fn main() {
    let a = text("alpha")?
    let b = text("beta")?
    var dst = "old"
    assert(select(true, a.str(), b.str()) == "alpha")
    save(mut dst, a.str())
    assert(dst == "alpha")
    save_then_fail(mut dst, false, a.str(), b.str()) catch e => { assert(e == 7) }
    assert(dst == "beta")
    var x = Some("old")
    forward(mut x, Some(a.str()))
    assert(x == Some("alpha"))
}
"#,
    );
    f.success(&["fmt", "main.vro"]);
    f.success(&["fmt", "--check", "main.vro"]);
    let formatted = fs::read_to_string(f.0.path().join("main.vro")).unwrap();
    for fragment in [
        "from (a, b)",
        "mut dst: Str <= src",
        "mut dst: Str <= (a, b)",
    ] {
        assert!(
            formatted.contains(fragment),
            "missing {fragment:?} in {formatted}"
        );
    }
    f.success(&["check", "main.vro"]);
    f.run();
    for (program, diagnostic) in [
        (
            "fn bad(mut dst: Str, src: Str) { dst = src }",
            "undeclared or self-referential view dependency",
        ),
        (
            "fn bad(mut dst: Str <= src, src: Str) { let local = text(src) catch _ => trap(); dst = local.str() }",
            "undeclared or self-referential view dependency",
        ),
        (
            "fn bad(dst: Str <= src, src: Str) {}",
            "require a view-bearing mut or take parameter",
        ),
        (
            "fn bad(mut dst: Str <= unknown, src: Str) {}",
            "unknown writeback dependency",
        ),
        (
            "fn save(mut dst: Str <= src, src: Str) { dst = src }\nfn bad(mut dst: Str, src: Str) { save(mut dst, src) }",
            "undeclared or self-referential writeback dependency",
        ),
        (
            "fn save(mut dst: Str <= src, src: Str) { dst = src }\nfn bad(mut dst: [Str], src: Str) { save(mut dst[0], src) }",
            "undeclared or self-referential writeback dependency",
        ),
        (
            "fn save(mut dst: Str <= src, src: Str) { dst = src }\nfn bad() -> Str { let local = text(\"local\") catch _ => trap(); var dst = \"static\"; save(mut dst, local.str()); return dst }",
            "returned view would escape",
        ),
        (
            "fn save(mut dst: Str <= src, src: Str) { dst = src }\nfn bad() { let cb: fn(mut Str, Str) -> void = save }",
            "erase a writeback dependency",
        ),
        (
            r#"fn bad(mut a: view mut [int] <= src, mut b: view mut [int] <= src, mut src: [int]) {
            a = mut src[..]
            b = mut src[..]
        }"#,
            "conflicts with a live loan",
        ),
    ] {
        f.reject(program, diagnostic);
    }
}

#[test]
fn imported_trait_writeback_preserves_the_public_contract() {
    let f = Fixture::new();
    let root = f.0.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'writeback'\nentry = 'src'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("src/helper")).unwrap();
    fs::write(
        root.join("src/helper/write.vro"),
        r#"
pub trait Writer { fn write(self, mut dst: Str <= src, src: Str) }
pub struct Replace {}
impl Writer for Replace {
    fn write(self, mut dst: Str, src: Str) { dst = src }
}
pub fn forward[W: Writer](w: W, mut dst: Str <= src, src: Str) { w.write(mut dst, src) }
"#,
    )
    .unwrap();
    let caller = r#"
import .helper.{forward, Replace}
fn main() {
    let owner = text("retained")?
    var dst = "static"
    forward(Replace {}, mut dst, owner.str())
    assert(dst == "retained")
}
"#;
    fs::write(root.join("src/main.vro"), caller).unwrap();
    f.success(&["check", "--manifest", "vero.toml"]);
    f.success(&["run", "--manifest", "vero.toml"]);
    let api = f.success(&["inspect", "src/helper", "--api"]);
    assert!(api.contains("mut dst: Str <= src"), "{api}");
    let bad = caller.replace(
        "assert(dst == \"retained\")",
        "drop(take owner); assert(dst == \"retained\")",
    );
    fs::write(root.join("src/main.vro"), bad).unwrap();
    let out = f.vero(&["check", "--manifest", "vero.toml"]);
    assert!(
        !out.status.success()
            && String::from_utf8_lossy(&out.stderr).contains("conflicts with a live loan"),
        "{out:?}"
    );
}

#[test]
fn incremental_insertion_owns_inputs_and_drops_overwrites() {
    let f = Fixture::new();
    f.source(
        r#"
import std.collections.Hasher
import std.sync.{Arc, Mutex}
fn log_pair(log: Arc[Mutex[TextBuilder]], tag: Str, n: int) {
    with m = log.inspect() {
        if let Some(lk) = m.try_lock() {
            var guard = take lk
            with mut out = guard.access() { print(tag, n, to: mut out) catch _ => assert(false) }
        }
    }
}
struct Item { id: int, log: Arc[Mutex[TextBuilder]] }
impl Drop for Item { fn drop(mut self) { log_pair(self.log, "item", self.id) } }
struct Key { id: int, log: Arc[Mutex[TextBuilder]] }
impl Drop for Key { fn drop(mut self) { log_pair(self.log, "key", self.id) } }
impl Equal for Key { fn eq(self, other: Self) -> bool { return self.id / 10 == other.id / 10 } }
impl Hash for Key { fn hash[H: Hasher](self, mut h: H) { (self.id / 10).hash(mut h) } }
fn item(log: Arc[Mutex[TextBuilder]], id: int) -> Item { log_pair(log, "make", id); return Item { id, log: log.share() } }
fn stop() -> Item ! int { fail 99 }
fn partial(log: Arc[Mutex[TextBuilder]]) -> void ! int {
    var xs = List.[Item].new()
    xs.push(item(log, 30)) catch _ => fail 98
    xs.push(stop()?) catch _ => fail 98
}
fn partial_map(log: Arc[Mutex[TextBuilder]]) -> void ! int {
    var entries = Map.[Key, Item].new()
    entries.insert(Key { id: 40, log: log.share() }, item(log, 40)) catch _ => fail 98
    entries.insert(Key { id: 50, log: log.share() }, stop()?) catch _ => fail 98
}
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => { assert(false); return }
    {
        let pending: Result[List[u8], AllocationError] = List.from([1, 2, 255])
        let nums = (take pending)?
        let exit = for {
            var prefix = List.[int].new()
            prefix.push(1)?
            prefix.push(if nums[0] == 1 { break 7 } else { 2 })?
            break 8
        }
        assert(exit == 7)
        assert(nums[2] == 255)
        var m = Map.[int, int].new()
        m.insert(1, 2)?
        m.insert(1, 3)?
        assert(m.len() == 1 and m.get(1) == Some(3))
        var s = Set.[int].new()
        assert(s.insert(1)? and s.insert(2)? and not s.insert(1)?)
        assert(s.len() == 2 and s.contains(2))
        let owned = item(log, 1)
        var xs = List.[Item].new()
        xs.push(take owned)?
        xs.push(item(log, 2))?
        assert(xs[0].id == 1 and xs[1].id == 2)
        drop(take xs)
        let pair = (Key { id: 10, log: log.share() }, item(log, 3))
        var entries = Map.[Key, Item].new()
        let (key, value) = take pair
        entries.insert(take key, take value)?
        entries.insert(Key { id: 11, log: log.share() }, item(log, 4))?
        entries.insert(Key { id: 20, log: log.share() }, item(log, 5))?
        assert(entries.len() == 2)
        let query = Key { id: 12, log: log.share() }
        if let v = entries.inspect(query) { assert(v.id == 4) } else { assert(false) }
        drop(take query)
        drop(take entries)
        let k = Key { id: 30, log: log.share() }
        var keys = Set.[Key].new()
        assert(keys.insert(take k)?)
        assert(not keys.insert(Key { id: 31, log: log.share() })?)
        assert(keys.len() == 1)
        drop(take keys)
        partial(log) catch e => { assert(e == 99) }
        partial_map(log) catch e => { assert(e == 99) }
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
    let output = f.run();
    let lines: Vec<_> = output.lines().collect();
    assert_eq!(
        &lines[..10],
        &[
            "make 1", "make 2", "item 2", "item 1", "make 3", "make 4", "item 3", "key 10",
            "make 5", "key 12"
        ]
    );
    let mut final_map_drops = lines[10..14].to_vec();
    final_map_drops.sort_unstable();
    assert_eq!(final_map_drops, ["item 4", "item 5", "key 11", "key 20"]);
    assert_eq!(
        &lines[14..],
        &[
            "key 30", "key 31", "make 30", "item 30", "make 40", "key 50", "item 40", "key 40"
        ]
    );
    f.reject(
        "fn f() { let x = List.[view mut [int]].new() }",
        "dependent view",
    );
}

#[test]
fn collections_have_no_staged_constructors() {
    let f = Fixture::new();
    for call in [
        "List.of(1)",
        "List.[int].of()",
        "Bytes.of(1)",
        "Map.of((1, 2))",
        "Map.[int, int].of()",
        "Set.of(1)",
        "Set.[int].of()",
    ] {
        f.reject(&format!("fn f() {{ let x = {call} }}"), "V1010");
    }
}

#[test]
fn table_exclusive_columns_infer_mutable_spans() {
    let f = Fixture::new();
    f.source(
        r#"
struct Row { x: int, y: int }
fn main() {
    var table = Table.[Row].new()
    table.push(Row { x: 1, y: 2 })?
    var x = mut table.x
    x[0] = 3
    var rows = mut table.span()
    var xs = mut rows.x
    var ys = mut rows.y
    xs[0] += 1
    ys[0] += xs[0]
    assert(xs[0] == 4 and ys[0] == 6)
    let shared: view [int] = rows.x
    assert(shared[0] == 4 and table.y[0] == 6)
}
"#,
    );
    f.run();
    f.reject(
        r#"
struct Row { x: int, y: int }
fn bad(mut table: Table[Row]) {
    var rows = mut table.span()
    var x1 = mut rows.x
    var x2 = mut rows.x
    x1[0] = x2[0]
}
"#,
        "conflicts with a live loan",
    );
    f.reject(
        r#"
struct Row { x: int }
fn bad(table: Table[Row]) {
    var x = table.span().x
    x[0] = 2
}
"#,
        "cannot mutate an immutable place",
    );
}

#[test]
fn sequence_swap_transfers_affine_slots_and_checks_both_indices() {
    let f = Fixture::new();
    f.source(
        r#"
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
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => { assert(false); return }
    {
        var xs = List.[Item].new()
        xs.push(item(log, 1))?
        xs.push(item(log, 2))?
        xs.push(item(log, 3))?
        xs.swap(0, 2)
        assert(xs[0].id == 3 and xs[2].id == 1)
        xs.swap(1, 1)
        var s = mut xs[..]
        s.swap(0, 1)
        s.swap(2, 2)
        assert(s[0].id == 2 and s[1].id == 3 and s[2].id == 1)
        drop(take xs)
        var a = [item(log, 4), item(log, 5)]
        a.swap(0, 1)
        assert(a[0].id == 5 and a[1].id == 4)
        drop(take a)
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
    assert_eq!(f.run(), "1\n3\n2\n4\n5\n");
    for body in [
        "var a = List.from([1])?; a.swap(0, -1)",
        "var a = [1]; var s = mut a[..]; s.swap(1, 1)",
        "var a = [1]; a.swap(-1, 0)",
    ] {
        f.source(&format!("fn main() {{ {body} }}"));
        f.success(&["check", "main.vro"]);
        let out = f.vero(&["run", "main.vro"]);
        assert!(!out.status.success());
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("swap index out of bounds"),
            "{out:?}"
        );
    }
}

#[test]
fn text_whitespace_iteration_borrows_unicode_words() {
    let f = Fixture::new();
    f.source(
        r#"
fn fields(sep: Str?) -> int {
    var n = 0
    for part in " a  b ".split(sep: sep) {
        if let Some(_) = sep { assert(part == ["", "a", "", "b", ""][n]) }
        else { assert(part == ["a", "b"][n]) }
        n += 1
    }
    return n
}
fn main() {
    let space = text(" ")?
    assert(fields(None) == 2 and fields(space) == 5)
    let source = text("  α\tβ γ delta\r\n ")?
    var count = 0
    for word in source.split() {
        assert(word == ["α", "β", "γ", "delta"][count])
        count += 1
    }
    assert(count == 4)
    for word in " done".split() { assert(word == "done"); count += 1; break }
    for _ in "\t  ".split() { assert(false) }
    for _ in "".split() { assert(false) }
    assert(count == 5)
}
"#,
    );
    f.run();
    f.reject(
        r#"
fn bad() {
    var sep = text(",") catch _ => trap()
    let parts = "a,b".split(sep)
    sep = text(":") catch _ => trap()
    for part in take parts { print(part) catch _ => assert(false) }
}
"#,
        "conflicts with a live loan",
    );
    f.reject(
        r#"
fn bad() {
    let words = (text("temporary words") catch _ => trap()).split()
    for word in take words { print(word) catch _ => assert(false) }
}
"#,
        "temporary storage",
    );
}

#[test]
fn large_stable_sort_keeps_affine_drop_owners() {
    let f = Fixture::new();
    f.source(
        r#"
import std.sync.{Arc, Mutex}
struct Item { key: int, ordinal: int, log: Arc[Mutex[TextBuilder]] }
impl Drop for Item {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(lk) = m.try_lock() {
                var guard = take lk
                with mut out = guard.access() { print(self.ordinal, to: mut out) catch _ => assert(false) }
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
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => { assert(false); return }
    {
        var items = List.[Item].new()
        var numbers = List.[int].new()
        for i in 0..2048 {
            items.push(Item { key: (2047 - i) % 16, ordinal: i, log: log.share() })?
            numbers.push(2047 - i)?
        }
        # Leave a single owner in the unpaired run until the final merge.
        items.push(Item { key: 16, ordinal: 2048, log: log.share() })?
        var rows = mut items[..]
        rows.sort(by: |a, b| { log_str(log, "compare"); return Order.cmp(a.key, b.key) })?
        log_str(log, "sorted")
        var ints = mut numbers[..]
        ints.sort()?
        for i in 0..2048 {
            assert(rows[i].key == i / 128)
            assert(rows[i].ordinal == (15 - i / 128) + (i % 128) * 16)
            assert(ints[i] == i)
        }
        assert(rows[2048].ordinal == 2048)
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
    let output = f.run();
    let (comparisons, drops) = output.split_once("sorted\n").unwrap();
    assert!(comparisons.lines().all(|line| line == "compare"));
    assert!((1..=2049 * 12).contains(&comparisons.lines().count()));
    let drops: Vec<i32> = drops.lines().map(|line| line.parse().unwrap()).collect();
    let expected: Vec<_> = std::iter::once(2048)
        .chain((0..2048).rev().map(|i| (15 - i / 128) + (i % 128) * 16))
        .collect();
    assert_eq!(drops, expected);
}
