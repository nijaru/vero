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

fn ok(output: Output) {
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn arena_point_and_request_work() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let specimen = include_str!("specimens/request-arena/main.vro");
    let request = specimen.split_once("struct Node").unwrap().0;
    let work = specimen.split_once("@derive(Debug)").unwrap().1;
    let work = work.split_once("fn node(").unwrap().0;
    fs::write(
        dir.path().join("main.vro"),
        format!(
            r#"import std.mem.{{Arena as Region, ArenaVal as Allocated}}
{request}
@derive(Debug){work}
struct Point {{ x: int }}
fn use_then_reset(mut arena: Arena) -> int ! AllocationError {{
    let point = arena.alloc(Point {{ x: 7 }})?
    let x = point.x
    arena.reset()
    return x
}}
fn make(arena: Region) -> Allocated[Point] ! AllocationError from arena {{
    return arena.alloc.[Point](Point {{ x: 2 }})?
}}
fn read_with(f: () -> int) -> int {{ return f() }}
fn main() -> ! RequestError {{
    assert(request_work()? == 10)
    var arena = (Region.new(16) catch e => fail .Storage(e))
    assert((use_then_reset(mut arena) catch e => fail .Storage(e)) == 7)
    var a = (make(arena) catch e => fail .Storage(e))
    let b = (make(arena) catch e => fail .Storage(e))
    a.x = 9
    assert(read_with(|| a.x + b.x) == 11)
    arena.reset()
    assert((make(arena) catch e => fail .Storage(e)).x == 2)
    arena.reset()
    let byte = (arena.alloc(1u8) catch e => fail .Storage(e))
    let aligned = (make(arena) catch e => fail .Storage(e))
    assert(aligned.x == 2)
    drop(take byte)
    arena.reset()
    let Err(.Refused) = Arena.new(int.max) else {{ trap() }}
    let tight = (Arena.new(2) catch e => fail .Storage(e))
    let first = (tight.alloc(1u8) catch e => fail .Storage(e))
    let Err(.Refused) = tight.alloc(10) else {{ trap() }}
    let last = (tight.alloc(2u8) catch e => fail .Storage(e))
    drop(take last)
    drop(take first)
    var empty = (Arena.new(0) catch e => fail .Storage(e))
    let Err(.Refused) = empty.alloc(1) else {{ trap() }}
    match empty.alloc_recover(Point {{ x: 4 }}) {{
        Ok(_) => assert(false),
        Err((.Refused, point)) => {{ empty.reset(); let retry = (arena.alloc(take point) catch e => fail .Storage(e)); assert(retry.x == 4) }},
    }}
}}
"#
        ),
    )
    .unwrap();
    ok(vero(dir.path(), &["check", "main.vro"]));
    ok(vero(dir.path(), &["run", "main.vro"]));
}

#[test]
fn native_list_operations_and_traversal() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(
        dir.path().join("main.vro"),
        r#"
import std.collections.List as Items

fn add_first(mut span: [int]) { span[0] += 1 }
fn first(span: [int]) -> int { return span[0] }
fn size[T](span: [T]) -> int { return span.len() }
fn split(mut xs: List[int], mid: int) -> (view mut [int], view mut [int]) from xs {
    return mut xs.split_at(mid)
}
fn make_view(xs: List[int]) -> view [int] from xs { return xs[..] }

fn exercise() -> ! AllocationError {
    var xs: Items[int] = Items.new()
    assert(xs.is_empty())
    assert(xs.pop() == None)
    let (empty_a, empty_b) = xs.split_at(0)
    assert(empty_a.is_empty() and empty_b.is_empty())
    for i in 0..25 { xs.push(i)? }
    assert(xs.len() == 25 and size(xs) == 25)
    xs[0] = 40
    let shared = make_view(xs)
    assert(shared[1] == 1 and first(xs) == 40)
    add_first(mut xs)
    var ms = mut xs[..]
    ms[1] = 42
    var (left, right) = split(mut xs, 2)
    left[0] = 0
    right[0] = 2
    assert(left[1] == 42)
    xs[1] = 1
    var total = 0
    for i in xs { total += i }
    assert(total == 300)
    for mut i in xs { i += 1 }
    assert(xs.pop() == Some(25))
    xs.push(80)?
    assert(xs[24] == 80)
    total = 0
    for i in take xs { total += i; if i == 3 { break } }
    assert(total == 6)
}

fn main() { exercise()? }
test "list operations" -> ! AllocationError { exercise()? }
"#,
    )
    .unwrap();
    ok(vero(dir.path(), &["check", "main.vro"]));
    ok(vero(dir.path(), &["run", "main.vro"]));
    ok(vero(dir.path(), &["test", "main.vro"]));
}

#[test]
fn copied_list_elements_outlive_source_and_destination_buffers() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(
        dir.path().join("main.vro"),
        r#"
fn main() {
    let a = text("a")?
    let b = text("bb")?
    let c = text("ccc")?
    let d = text("dddd")?
    let e = text("eeeee")?
    let f = text("ffffff")?
    var xs = List.from([c.str()])?
    var tail = List.filled(1, b.str())?
    xs.append(mut tail)?
    assert(tail.is_empty())
    drop(take tail)
    var source = List.[Str].with_capacity(2)?
    source.push(d.str())?
    source.extend_reserved([a.str()])
    let copy = List.from(source[..])?
    drop(take source)
    xs.extend(copy[..])?
    drop(take copy)
    xs.resize(5, f.str())?
    xs.insert(1, e.str())?
    xs.reverse()
    assert(xs[0] == "ffffff" and xs[5] == "ccc")
    xs.sort(by: |x, y| Order.cmp(x.len(), y.len()))?
    let Some(first) = xs.first() else { trap() }
    let Some(last) = xs.last() else { trap() }
    let Some(middle) = xs.get(2) else { trap() }
    let removed = xs.remove(1)
    let swapped = xs.swap_remove(2)
    let Some(popped) = xs.pop() else { trap() }
    drop(take xs)
    assert(first == "a" and last == "ffffff" and middle == "ccc")
    assert(removed == "bb" and swapped == "dddd" and popped == "eeeee")
}
"#,
    )
    .unwrap();
    ok(vero(dir.path(), &["run", "main.vro"]));
}

#[test]
fn container_interfaces_across_modules() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("src/helper")).unwrap();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'regions'\nentry = 'src'\n",
    )
    .unwrap();
    fs::write(
        root.join("src/helper/storage.vro"),
        r#"
pub struct Record { pub items: Array[int, 1], secret: int }
pub fn put(arena: Arena) -> ArenaVal[Record] ! AllocationError from arena {
    return arena.alloc(Record { items: [9], secret: 10 })?
}
pub fn split(mut items: List[int], mid: int) -> (view mut [int], view mut [int]) from items {
    return mut items.split_at(mid)
}
"#,
    )
    .unwrap();
    let main = r#"import .helper.{put, split}
fn main() {
    var arena = Arena.new(16)?
    let record = put(arena)?
    let span = record.items[..]
    var items = List.[int].new()
    items.push(span[0])?
    items.push(10)?
    arena.reset()
    var (left, right) = split(mut items, 1)
    left[0] += right[0]
    assert(items[0] == 19)
}
"#;
    let path = root.join("src/main.vro");
    fs::write(&path, main).unwrap();
    ok(vero(root, &["check"]));
    let inspect = vero(
        root,
        &[
            "inspect",
            "src/helper/storage.vro",
            "--decl",
            "put",
            "--json",
        ],
    );
    assert!(
        String::from_utf8_lossy(&inspect.stdout).contains("ArenaVal[Record]"),
        "{inspect:?}"
    );
    ok(inspect);
    ok(vero(root, &["build", "-o", "app"]));
    ok(Command::new(root.join("app")).output().unwrap());

    // Split siblings are disjoint. A temporary read of the same child
    // also ends before writeback, but a retained view still conflicts.
    for rhs in ["right[..][0]", "left[0]"] {
        fs::write(&path, main.replace("right[0]", rhs)).unwrap();
        ok(vero(root, &["check"]));
    }
    for (edit, line) in [
        (main.replace("right[0]", "items[1]"), 11),
        (
            main.replace(
                "left[0] += right[0]",
                "let saved = left[..]\n    left[0] += saved[0]\n    assert(saved[0] == 9)",
            ),
            12,
        ),
    ] {
        fs::write(&path, &edit).unwrap();
        let out = vero(root, &["check", "--message-format", "json"]);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success()
                && err.contains("V1004")
                && err.contains(&format!("\"line\":{line}")),
            "{edit}: {err}"
        );
    }

    fs::write(&path, main.replace("record.items[..]", "record.secret")).unwrap();
    let private = vero(root, &["check"]);
    assert!(
        !private.status.success()
            && String::from_utf8_lossy(&private.stderr).contains("field secret is private"),
        "{private:?}"
    );
}

#[test]
fn invalid_dependencies_are_rejected_by_check() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let types = r#"
struct Point { x: int, items: Array[int, 1] }
struct Tracked { id: int }
impl Drop for Tracked { fn drop(mut self) { assert(self.id > 0) } }
view struct Window { items: view [int] }
fn main() {}
"#;
    for (body, code) in [
        (
            "fn bad(mut arena: Arena) { let p = arena.alloc(Point { x: 7, items: [0] }) catch _ => trap(); arena.reset(); assert(p.x == 7) }",
            "V1004",
        ),
        (
            "fn bad(mut arena: Arena) { let p = arena.alloc(Point { x: 7, items: [0] }) catch _ => trap(); let v = p.items[..]; arena.reset(); assert(v[0] == 0) }",
            "V1004",
        ),
        (
            "fn bad(mut arena: Arena) { let p = arena.alloc(Point { x: 7, items: [0] }) catch _ => trap(); defer assert(p.x == 7); arena.reset() }",
            "V1004",
        ),
        (
            "fn bad(mut arena: Arena) { var p = arena.alloc(Point { x: 7, items: [0] }) catch _ => trap(); arena.reset(); p.x = 8 }",
            "V1004",
        ),
        (
            "fn bad(arena: Arena) { var p = arena.alloc(Point { x: 7, items: [0] }) catch _ => trap(); let moved = take p; p.x = 8 }",
            "V1001",
        ),
        (
            "fn bad(arena: Arena) { let span = (arena.alloc(Point { x: 7, items: [0] }) catch _ => trap()).items[..]; assert(span[0] == 0) }",
            "V1005",
        ),
        (
            "fn bad(mut arena: Arena) { let a = arena.alloc(Tracked { id: 1 }) catch _ => trap(); let moved = take a; assert(moved.id == 1); arena.reset() }",
            "V1004",
        ),
        (
            "fn bad(arena: Arena) { let a = arena.alloc(1) catch _ => trap(); let b = a; drop(take a); drop(take b) }",
            "V1001",
        ),
        (
            "fn bad() -> ArenaVal[int] { let arena = Arena.new(8) catch _ => trap(); return arena.alloc(1) catch _ => trap() }",
            "V1005",
        ),
        (
            "fn bad(mut xs: List[int]) { let span = xs[..]; xs.push(7) catch _ => assert(false); assert(span[0] == 7) }",
            "V1004",
        ),
        (
            "fn bad(mut xs: List[int]) { let (a, b) = xs.split_at(1); xs.push(7) catch _ => assert(false); assert(a[0] == b[0]) }",
            "V1004",
        ),
        (
            "fn bad() -> ! AllocationError { let s = text(\"held\")?; var xs = List.[Str].new(); var tail = List.filled(1, s.str())?; xs.append(mut tail)?; drop(take tail); drop(take s); assert(xs[0] == \"held\") }",
            "V1004",
        ),
        (
            "fn bad() -> ! AllocationError { let s = text(\"held\")?; var xs = List.[Str].new(); xs.resize(1, s.str())?; let item = xs.remove(0); drop(take xs); drop(take s); assert(item == \"held\") }",
            "V1004",
        ),
        (
            "fn bad() -> ! AllocationError { let s = text(\"held\")?; let src = List.from([s.str()])?; var xs = List.[Str].new(); xs.extend(src[..])?; drop(take src); drop(take s); assert(xs[0] == \"held\") }",
            "V1004",
        ),
        (
            "fn bad() -> ! AllocationError { let s = text(\"held\")?; var xs = List.[Str].new(); xs.insert(0, s.str())?; xs.reverse(); let item = xs.swap_remove(0); drop(take xs); drop(take s); assert(item == \"held\") }",
            "V1004",
        ),
        ("fn bad(mut xs: List[int]) { xs.push(1) }", "V1010"),
        ("fn bad() { let xs = List.[Option[Window]].new() }", "V1006"),
        ("fn bad[T]() { let xs = List.[T].new() }", "V1006"),
        (
            "fn bad(arena: Arena, slice: [int]) { let x = arena.alloc(slice) catch _ => trap() }",
            "view [int] does not implement Storable",
        ),
        (
            "fn bad(arena: Arena, slice: [int]) { let x = arena.alloc_recover(slice) }",
            "V1006",
        ),
    ] {
        fs::write(dir.path().join("bad.vro"), format!("{types}\n{body}\n")).unwrap();
        let out = vero(
            dir.path(),
            &["check", "bad.vro", "--message-format", "json"],
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && stderr.contains(code),
            "{body}\n{stderr}"
        );
    }
}

#[test]
fn arena_capacity_and_list_bounds_trap() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    for (body, message) in [
        ("let arena = Arena.new(-1)?", "negative arena capacity"),
        (
            "let xs = List.[int].new(); assert(xs[0] == 0)",
            "index out of bounds",
        ),
        (
            "var xs = List.[int].new(); let halves = xs.split_at(-1)",
            "split index out of bounds",
        ),
    ] {
        fs::write(
            dir.path().join("main.vro"),
            format!("fn main() {{ {body} }}\n"),
        )
        .unwrap();
        ok(vero(dir.path(), &["check", "main.vro"]));
        let out = vero(dir.path(), &["run", "main.vro"]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && stderr.contains(message),
            "{body}\n{stderr}"
        );
    }
}
