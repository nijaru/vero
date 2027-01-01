use std::{fs, process::Command};
use vero::util::TempDir;

fn exercise(source: &str) {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(dir.path().join("main.vro"), source).unwrap();
    for command in ["check", "run"] {
        let result = Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(dir.path())
            .args([command, "main.vro"])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{command}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
}

#[test]
fn structural_dispatch() {
    exercise(
        r#"import std.collections.Hasher
struct Count { n: int }
impl Hasher for Count {
    fn write(mut self, bytes: [u8]) { self.n += bytes.len() }
}
fn ordered[T: Order + Hash + Debug](x: T, y: T) {
    assert(x != y and x == x and x < y and x <= y and x <= x)
    assert(x.cmp(y) == .Less and y.cmp(x) == .Greater)
    assert(x.partial_cmp(y) == Some(Ordering.Less))
    var h = Count { n: 0 }
    x.hash(mut h)
    assert(h.n > 0)
    var out = TextBuilder.new()
    x.debug(mut out) catch _ => { assert(false) }
    assert(out.str().len() > 0)
}
fn main() {
    ordered([1, 2], [1, 3])
    assert([1, 2] < [1, 3] and b"a" < b"b")
    ordered(b"ab", b"abc")
    var a = [1, 2]
    var b = [1, 3]
    var left = mut a[..]
    var right = mut b[..]
    ordered(left, right)
    ordered(List.from([1, 2])?, List.from([1, 2, 0])?)
    var by_row = Map.[List[int], int].new()
    by_row.insert(List.from([1, 2])?, 42)?
    assert(by_row.get(List.from([1, 2])?) == Some(42))
    assert(by_row.get(List.from([1, 3])?) == None)
    ordered((1, 2), (1, 3))
    let empty: int? = None
    ordered(empty, Some(9))
    let ok: Result[int, int] = Ok(3)
    let err: Result[int, int] = Err(1)
    ordered(ok, err)
    ordered(Box.new(1)?, Box.new(2)?)
    var rows = List.from([[2, 1], [1, 3], [1, 2]])?
    rows.sort()?
    assert(rows[0] == [1, 2] and rows[2] == [2, 1])
    var nested = [List.from([2])?, List.from([1, 9])?, List.[int].new()]
    nested.sort()?
    assert(nested[0].is_empty() and nested[1] == List.from([1, 9])?)
    let nan = 0.0 / 0.0
    assert([1.0, nan].partial_cmp([1.0, 2.0]) == None)
    assert([1.0, nan] < [2.0, 0.0])
    let source = text("first")?
    var left_map = Map.[int, Str].new()
    left_map.insert(1, source.str())?
    left_map.insert(2, "second")?
    var right_map = Map.[int, Str].new()
    right_map.insert(2, "second")?
    right_map.insert(1, "first")?
    assert(left_map == right_map)
    right_map.insert(1, "changed")?
    assert(left_map != right_map)
    right_map.remove(1)
    right_map.insert(3, "first")?
    assert(left_map != right_map)
    var m = Map.[int, Text].new()
    m.insert(1, text("a")?)?
    m.insert(2, text("b")?)?
    var reversed = Map.[int, Text].new()
    reversed.insert(2, text("b")?)?
    reversed.insert(1, text("a")?)?
    assert(m == reversed)
    reversed.insert(2, text("c")?)?
    assert(m != reversed)
    var ascending = Set.[int].new()
    assert(ascending.insert(1)? and ascending.insert(2)?)
    var descending = Set.[int].new()
    assert(descending.insert(2)? and descending.insert(1)?)
    assert(ascending == descending)
    var sink = TextBuilder.new()
    42.debug(mut sink) catch _ => { assert(false) }
    var labels = Map.[int, Text].new()
    labels.insert(1, text("café\n")?)?
    labels.debug(mut sink) catch _ => { assert(false) }
    var ids = Set.[int].new()
    assert(ids.insert(9)?)
    ids.debug(mut sink) catch _ => { assert(false) }
    assert(sink.str() == "42{1: \"café\\n\"}{9}")
}
"#,
    );
}

#[test]
fn inlining_an_infallible_copy_preserves_the_inner_option() {
    exercise(
        r#"fn copy[T: TryClone](x: T) -> T ! T.Error from x { return x.try_clone()? }

@derive(Copy, Equal)
struct Reading { value: int? }

fn direct(hit: Reading?) -> Reading? {
    let r = hit?
    let value = r.value.try_clone()?
    return Some(Reading { value })
}

fn forwarded(hit: Reading?) -> Reading? {
    let r = hit?
    let value = copy(r.value)?
    return Some(Reading { value })
}

fn main() {
    let missing: Reading? = None
    for hit in [missing, Some(Reading { value: None }), Some(Reading { value: Some(3) })] {
        assert(direct(hit) == hit)
        assert(forwarded(hit) == hit)
    }
    let empty: int? = None
    let result: Result[int?, never] = TryClone.try_clone(empty)
    assert(result? == None)
}
"#,
    );
}

#[test]
fn clone_and_try_clone() {
    exercise(
        r#"import std.ops.TryClone as Fallible
import std.ops.CloneError
import std.text
fn copy[T: Fallible](source: T) -> T ! T.Error from source { return source.try_clone()? }
fn infallible(n: int) -> int { return copy(n)? }
fn copy_items[T: Copy + Storable](source: List[T]) -> List[T] ! CloneError[T.Error] { return source.try_clone()? }
@derive(Copy)
struct Token { value: int }
@derive(Clone)
struct Row { label: Text }
@derive(Clone)
struct Explicit { code: int }
impl TryClone for Explicit {
    type Error = int
    fn try_clone(self) -> Self ! int { fail self.code }
}
fn copy_rows(rows: List[Row]) -> List[Row] ! AllocationError {
    return snapshot(rows) catch .Storage(e) => fail e
}
fn snapshot[T: Clone](rows: List[T]) -> List[T] ! CloneError[T.Error] { return rows.try_clone()? }
struct Refusing { id: int, drops: Arc[Atomic[int]] }
impl Drop for Refusing {
    fn drop(mut self) { with n = self.drops.inspect() { n.fetch_add(1); } }
}
impl TryClone for Refusing {
    type Error = AllocationError
    fn try_clone(self) -> Self ! AllocationError {
        if self.id == 2 { fail .Refused }
        return Refusing { id: self.id, drops: self.drops.share() }
    }
}
fn main() {
    var tokens = List.[Token].new()
    tokens.push(Token { value: 99 })?
    let duplicate = copy_items(tokens)?
    assert(duplicate[0].value == 99)
    let x: int = 42.try_clone()?
    assert(x == 42 and infallible(x) == 42)
    let storage: CloneError[never] = .Storage(.Refused)
    var sink = TextBuilder.new()
    storage.debug(mut sink)?
    assert(sink.str() == "Storage(Refused)")
    let drops = Arc.new(Atomic.new(0))?
    var items = List.[Refusing].new()
    items.push(Refusing { id: 1, drops: drops.share() })?
    items.push(Refusing { id: 2, drops: drops.share() })?
    let Err(.Item(.Refused)) = items.try_clone() else { assert(false); return }
    assert(items.len() == 2 and items[0].id == 1)
    with n = drops.inspect() { assert(n.load() == 1) }
    drop(take items)
    with n = drops.inspect() { assert(n.load() == 3) }
    let bytes = List.from([1u8, 2u8])?
    var other = bytes.try_clone()?
    other.push(3)?
    assert(bytes.len() == 2 and other.len() == 3)
    var words = List.[Text].new()
    words.push(text("yes")?)?
    words.push(text("no")?)?
    let explicit = Explicit { code: 81 }
    let Err(81) = copy(explicit) else { trap() }
    var rejected = List.[Explicit].new()
    rejected.push(take explicit)?
    let Err(.Item(81)) = snapshot(rejected) else { trap() }
    let nested = Box.new(take rejected)?
    let Err(.Item(.Item(81))) = copy(nested) else { trap() }
    with rows = nested.inspect() { assert(rows[0].code == 81) }
    var rows = List.[Row].new()
    rows.push(Row { label: text("row")? })?
    let duplicate_rows = copy_rows(rows)?
    assert(duplicate_rows[0].label.str() == "row")
    var owners = words.try_clone()?
    owners.clear()
    assert(words[0].str() == "yes")
    let boxed = Box.new(take words)?
    let again = copy(boxed)?
    assert(again == boxed)
    let built = text.build(|mut b| b.append("ok"))?
    assert(built.str() == "ok")
    let Err(.Refused) = text.build(|mut b| { b.append("partial") catch e => return Err(e); return Err(.Refused) }) else { assert(false); return }
}
"#,
    );
}

#[test]
fn shadowable_prelude_and_explicit_imports() {
    exercise(
        r#"import std.prelude.{Option as Maybe, Result as Outcome, Array as Row, Range as Interval, SliceError, NumericError, ParseFloatError, swap as exchange, replace as put}
fn accepts(a: Maybe[int], b: Outcome[int, NumericError], row: Row[int, 2], range: Interval[int], s: SliceError?, f: ParseFloatError?) {}
fn check[T: TryClone + PartialOrder](a: T, b: T) { assert(a.partial_cmp(b) == Some(Ordering.Less)) }
fn main() {
    check(1, 2)
    accepts(None, Ok(42), [1, 2], 0..2, None, None)
    let local = Shared.new(7)?
    let weak: Weak[int] = local.downgrade()
    let value = Arc.new(Atomic.new(5))?
    with cell = value.inspect() { assert(cell.load() == 5) }
    let mutex = Mutex.new(1)?
    var s = "left"
    var t = "right"
    swap(mut s, mut t)
    let previous = replace(mut t, "replaced")
    assert(previous == "left" and s == "right" and t == "replaced")
    var a = text("a")?
    var b = text("b")?
    swap(mut a, mut b)
    let old = replace(mut a, text("c")?)
    assert(old.str() == "b" and b.str() == "a" and a.str() == "c")
    exchange(mut a, mut b)
    let prev = put(mut b, take a)
    assert(prev.str() == "c" and b.str() == "a")
}
"#,
    );
}

#[test]
fn debug_sink_failure_and_custom_witness() {
    exercise(
        r#"import std.text.TextSink
struct Limited { calls: int }
impl TextSink for Limited {
    type Error = int
    fn write_str(mut self, text: Str) -> void ! int {
        self.calls += 1
        if self.calls >= 2 { fail 17 }
    }
}
struct Name { label: Text }
impl Debug for Name {
    fn debug[S: TextSink](self, mut sink: S) -> void ! S.Error { sink.write_str(self.label)? }
}
@derive(Debug)
enum Envelope { Named(Name) }
struct RejectName { seen: int }
impl TextSink for RejectName {
    type Error = int
    fn write_str(mut self, text: Str) -> ! int {
        assert(self.seen == 0)
        if text == "custom" { self.seen += 1; fail 23 }
    }
}
fn emit[T: Debug, S: TextSink](x: T, mut sink: S) -> void ! S.Error { x.debug(mut sink)? }
fn main() -> ! AllocationError {
    var sink = Limited { calls: 0 }
    let Err(17) = emit([1, 2], mut sink) else { assert(false); return }
    assert(sink.calls == 2)
    var reject = RejectName { seen: 0 }
    let wrapped = Envelope.Named(Name { label: text("custom")? })
    let Err(23) = emit(wrapped, mut reject) else { assert(false); return }
    assert(reject.seen == 1)
    var b = TextBuilder.new()
    emit(Name { label: text("custom")? }, mut b)?
    Debug.debug(42, mut b)?
    assert(b.str() == "custom42")
}
"#,
    );
}

#[test]
fn exchanging_views_does_not_erase_the_backing() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    for transfer in [
        "swap(mut saved, mut local)",
        "let _ = replace(mut saved, local)",
    ] {
        let source = format!(
            r#"fn escape() -> view [u8] {{
    var saved = b""
    let bytes = [65u8]
    var local = bytes[..]
    {transfer}
    return saved
}}
fn main() {{}}"#
        );
        fs::write(dir.path().join("main.vro"), source).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(dir.path())
            .args(["check", "main.vro"])
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && err.contains("saved") && err.contains("backing"),
            "{transfer}: {err}"
        );
    }
}

#[test]
fn unsupported_operations_are_checker_errors() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    for ty in ["Args", "File", "Mutex[int]", "List[File]"] {
        for (op, required) in [("==", "Equal"), ("<", "PartialOrder")] {
            let source = format!(
                "import std.env.Args\nimport std.fs.File\nfn bad(a: {ty}, b: {ty}) -> bool {{ a {op} b }}\nfn main() {{}}\n"
            );
            fs::write(dir.path().join("main.vro"), source).unwrap();
            let result = Command::new(env!("CARGO_BIN_EXE_vero"))
                .current_dir(dir.path())
                .args(["check", "main.vro"])
                .output()
                .unwrap();
            let err = String::from_utf8_lossy(&result.stderr);
            assert!(
                !result.status.success()
                    && err.contains(&format!("does not implement {required}"))
                    && err.contains(&format!("a {op} b")),
                "{err}"
            );
        }
    }
}
