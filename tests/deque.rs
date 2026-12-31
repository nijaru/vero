use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use vero::util::TempDir;

fn vero(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(root)
        .args(args)
        .output()
        .unwrap()
}

fn ok(output: Output) -> Vec<u8> {
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout),
    );
    output.stdout
}

#[test]
fn deque_native_wrap_growth_and_ownership() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("src/visits")).unwrap();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'queue'\nentry = 'src'\n",
    )
    .unwrap();
    fs::write(
        root.join("src/visits/visits.vro"),
        r#"
import std.collections.Deque
pub import std.collections.Deque as Queue

pub fn checksum(source: Deque[int]) -> int {
    var result = 0
    for x in source { result = result * 10 + x }
    return result
}
pub fn bump(mut source: Deque[int]) {
    for mut x in source { x += 1 }
}
pub fn take_first(take source: Deque[int]) -> int {
    for x in take source { return x }
    return -1
}
"#,
    )
    .unwrap();
    fs::write(
        root.join("src/main.vro"),
        r#"
import .visits.{Queue, checksum, bump, take_first}
import std.sync.{Arc, Mutex}

fn ints() -> ! AllocationError {
    var q: Queue[int] = Queue.new()
    assert(q.is_empty() and q.len() == 0)
    assert(q.pop_front() == None and q.pop_back() == None)
    assert(q.front() == None and q.back() == None)
    for i in 0..4 { q.push_back(i)? }
    assert(q.pop_front() == Some(0) and q.pop_front() == Some(1))
    q.push_back(4)?
    q.push_back(5)?
    assert(q.front() == Some(2) and q.back() == Some(5))
    assert(checksum(q) == 2345)
    bump(mut q)
    assert(checksum(q) == 3456)
    q.push_back(7)?
    q.push_front(2)?
    assert(q.len() == 6 and q.pop_back() == Some(7))
    assert(checksum(q) == 23456)
    assert(take_first(take q) == 2)
}

fn texts() -> ! AllocationError {
    var q = Queue.[Text].with_capacity(4)?
    assert(q.capacity() >= 4)
    if let item = q.inspect_front() { assert(false) }
    for i in 0..4 { q.push_back(text(f"item {i}")?)? }
    let Some(a) = q.pop_front() else { assert(false); return }
    let Some(b) = q.pop_front() else { assert(false); return }
    assert(a.str() == "item 0" and b.str() == "item 1")
    q.push_back(text("item 4")?)?
    q.push_back(text("item 5")?)?
    let before = q.capacity()
    let Err(.Refused) = q.reserve(int.max) else { assert(false); return }
    assert(q.capacity() == before and q.len() == 4)
    q.reserve(17)?
    assert(q.capacity() >= 21)
    q.push_front(text("first")?)?
    if let first = q.inspect_front() {
        if let last = q.inspect_back() {
            let held = first.str()
            assert(q.len() == 5 and last.str() == "item 5" and held == "first")
        } else { assert(false) }
    } else { assert(false) }
    let Some(tail) = q.pop_back() else { assert(false); return }
    assert(tail.str() == "item 5")
    let expected = ["first", "item 2", "item 3", "item 4"]
    var i = 0
    for item in q { assert(item.str() == expected[i]); i += 1 }
    assert(i == 4)
    for mut item in q { item = text("replacement")? }
    for item in q { assert(item.str() == "replacement") }
    q.clear()
    q.clear()
    assert(q.len() == 0 and q.is_empty())
    if let item = q.inspect_back() { assert(false) }
    q.push_front(take tail)?
    let Some(left) = q.pop_front() else { assert(false); return }
    assert(q.is_empty() and left.str() == "item 5")
}

struct Tracked { id: int, text: Text, log: Arc[Mutex[TextBuilder]] }
impl Drop for Tracked {
    fn drop(mut self) {
        assert(self.text.str() == "owned")
        with m = self.log.inspect() {
            if let Some(g) = m.try_lock() {
                var guard = take g
                with mut out = guard.access() { print(self.id, end: ",", to: mut out) catch _ => assert(false) }
            }
        }
    }
}
fn item(id: int, take log: Arc[Mutex[TextBuilder]]) -> Tracked { return Tracked { id: id, text: text("owned") catch _ => trap(), log: take log } }

fn destruction() -> ! AllocationError {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => trap()
    {
        var q = Queue.[Tracked].new()
        for i in 1..5 { q.push_back(item(i, log.share()))? }
        let Some(a) = q.pop_front() else { assert(false); return }
        drop(take a)
        q.push_back(item(5, log.share()))?
        q.clear()
        q.push_back(item(6, log.share()))?
        q.push_front(item(7, log.share()))?
        q.push_back(item(8, log.share()))?
        q.push_front(item(11, log.share()))?
        for owned in take q { assert(owned.id == 11); break }
        var tail = Queue.[Tracked].new()
        tail.push_front(item(9, log.share()))?
        tail.push_front(item(10, log.share()))?
    }
    with m = log.inspect() {
        if let Some(g) = m.try_lock() {
            var guard = take g
            with out = guard.inspect() { print(out.str(), end: "") catch _ => assert(false) }
        }
    }
}

fn exercise() -> ! AllocationError { ints()?; texts()?; destruction()? }
fn main() { exercise()? }
test "deque ring and owners" -> ! AllocationError { exercise()? }
"#,
    )
    .unwrap();
    ok(vero(root, &["fmt", "src"]));
    ok(vero(root, &["check"]));
    let api = ok(vero(
        root,
        &["inspect", "src/visits", "--decl", "Queue", "--json"],
    ));
    assert!(String::from_utf8(api).unwrap().contains("Queue[T]"));
    let expected = b"1,5,4,3,2,11,8,6,7,9,10,";
    assert_eq!(ok(vero(root, &["run"])), expected);
    ok(vero(root, &["test"]));
    ok(vero(root, &["build", "-o", "queue"]));
    assert_eq!(
        ok(Command::new(root.join("queue")).output().unwrap()),
        expected
    );
}

#[test]
fn copied_deque_ends_survive_growth_and_receiver_drop() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(
        dir.path().join("main.vro"),
        r#"
import std.collections.Deque
fn main() {
    let a = text("front")?
    let b = text("back")?
    var q = Deque.[Str].with_capacity(2)?
    q.push_back(b.str())?
    q.push_front(a.str())?
    let Some(first) = q.front() else { trap() }
    let Some(last) = q.back() else { trap() }
    var seen = ""
    if let item = q.inspect_front() { seen = item }
    let capacity = q.capacity()
    q.reserve(capacity)?
    assert(q.capacity() > capacity)
    let Some(left) = q.pop_front() else { trap() }
    let Some(right) = q.pop_back() else { trap() }
    drop(take q)
    assert(first == "front" and last == "back" and seen == first)
    assert(left == "front" and right == "back")
}
"#,
    )
    .unwrap();
    ok(vero(dir.path(), &["run", "main.vro"]));
}

#[test]
fn deque_rejects_invalid_storage_and_element_access() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    for (body, diagnostic) in [
        ("let _ = Deque.[view mut [int]].new()", "V1006"),
        (
            "let s = text(\"held\")?; var q = Deque.[Str].new(); q.push_front(s.str())?; drop(take s); assert(q.front() == Some(\"held\"))",
            "V1004",
        ),
        (
            "let s = text(\"held\")?; var q = Deque.[Str].new(); q.push_back(s.str())?; let Some(item) = q.pop_back() else { trap() }; drop(take q); drop(take s); assert(item == \"held\")",
            "V1004",
        ),
        (
            "let q = Deque.[Text].new(); let _ = q.front()",
            "method front requires Text to implement Copy",
        ),
        (
            "let q = Deque.[int].new(); let _ = q[..]",
            "type does not support indexing",
        ),
        (
            "var result = \"safe\"; { let q = Deque.[Text].new(); if let item = q.inspect_front() { result = item.str() } }; assert(result == \"safe\")",
            "V1005",
        ),
    ] {
        fs::write(
            root.join("main.vro"),
            format!("import std.collections.Deque\nfn main() {{ {body} }}\n"),
        )
        .unwrap();
        let output = vero(root, &["check", "main.vro", "--message-format", "json"]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && stderr.contains(diagnostic),
            "{body}\n{stderr}"
        );
    }
}

#[test]
fn deque_rejects_structural_changes_during_end_loans() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    for (accessor, mutation) in [
        (
            "inspect_front",
            "q.push_back(text(\"extra\") catch _ => trap())?",
        ),
        ("inspect_back", "let _ = q.pop_front()"),
        ("inspect_back", "q.clear()"),
    ] {
        let source = format!(
            "import std.collections.Deque\nfn main() {{\n    var q = Deque.[Text].new()\n    q.push_back(text(\"held\") catch _ => trap())?\n    if let item = q.{accessor}() {{\n        let held = item.str()\n        {mutation}\n        assert(held == \"held\")\n    }}\n}}\n"
        );
        fs::write(root.join("main.vro"), source).unwrap();
        let out = vero(root, &["check", "main.vro", "--message-format", "json"]);
        assert!(!out.status.success(), "{accessor}: {mutation}");
        let diagnostic: Value =
            serde_json::from_slice(&out.stderr).unwrap_or_else(|err| panic!("{err}: {out:?}"));
        assert_eq!(diagnostic["code"], "V1004", "{diagnostic}");
        assert_eq!(diagnostic["primary"]["line"], 7, "{diagnostic}");
        assert_eq!(diagnostic["related"][0]["line"], 6, "{diagnostic}");
    }
}
