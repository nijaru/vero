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

fn success(out: Output) -> String {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.stderr.is_empty(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

const GRAPH: &str = r#"
import std.collections.{Pool as Graph, Id as NodeId, PoolView}
import std.mem.PoolError

# No Copy, Equal, or Hash on Node.
struct Node { edges: Array[NodeId[Node]?, 2], visits: int }

fn node(mut graph: Graph[Node]) -> NodeId[Node] ! Stop {
    return graph.insert(Node { edges: [None, None], visits: 0 }) catch _ => fail .Done
}

fn link(mut graph: Graph[Node], id: NodeId[Node], to: NodeId[Node]) {
    if let mut n = graph.entry(id) { n.edges[0] = Some(to) }
    else { assert(false) }
}

@derive(Debug)
enum Stop { Done }
fn stop() -> ! Stop { fail .Done }
fn mark_outer(mut trace: int) { trace = trace * 10 + 2 }
fn update(mut graph: Graph[Node], id: NodeId[Node], mut trace: int) -> ! Stop {
    defer mark_outer(mut trace)
    if let mut n = graph.entry(id) {
        defer { trace = trace * 10 + n.visits }
        n.visits += 1
        stop()?
        assert(false)
    }
}

fn see(graph: Graph[Node], id: NodeId[Node]) -> PoolView[Node]? from graph {
    return graph.get(id)
}

fn edges_of(graph: Graph[Node], id: NodeId[Node]) -> view [NodeId[Node]?]? from graph {
    if let Some(n) = see(graph, id) { return Some(n.edges[..]) }
    return None
}

fn absent(mut graph: Graph[Node], id: NodeId[Node]) {
    if let Some(_) = graph.get(id) { assert(false) }
    if let n = graph.inspect(id) { assert(false) }
    if let mut n = graph.entry(id) { assert(false) }
    if let Some(_) = graph.remove(id) { assert(false) }
}

fn exercise() -> ! Stop {
    var graph: Graph[Node] = Graph.new()
    let a = node(mut graph)?
    let b = node(mut graph)?
    let c = node(mut graph)?
    link(mut graph, a, b)
    link(mut graph, b, c)
    link(mut graph, c, a)

    var visited = Map.[NodeId[Node], int].new()
    var current = a
    for i in 0..3 {
        visited.insert(current, i) catch _ => assert(false)
        let n = see(graph, current) ?? fail .Done
        let copied = n
        let edges = copied.edges[..]
        let next = edges[0] ?? fail .Done
        assert(n.visits == 0)
        if let stored = graph.inspect(current) {
            assert(stored.edges[0] == Some(next))
        } else { assert(false) }
        current = next
    }
    let edges = edges_of(graph, a) ?? fail .Done
    assert(current == a and edges[0] == Some(b))
    assert(visited.get(a) == Some(0) and visited.get(c) == Some(2))

    var trace = 0
    update(mut graph, b, mut trace) catch .Done => {
        assert(trace == 12)
        let n = graph.get(b) ?? fail .Done
        assert(n.visits == 1)
    }
    let removed = graph.remove(b) ?? fail .Done
    assert(removed.visits == 1)
    absent(mut graph, b)
    let replacement = node(mut graph)?
    assert(replacement != b)
    absent(mut graph, b)

    var other = Graph.[Node].new()
    let from_other = node(mut other)?
    absent(mut graph, from_other)
    absent(mut other, a)
    drop(take other)
    var newer = Graph.[Node].new()
    let from_newer = node(mut newer)?
    assert(from_newer != from_other)
    absent(mut newer, from_other)
    var moved = take graph
    moved.reserve(1000) catch _ => fail .Done
    assert(moved.capacity() >= 1000)
    let still_live = moved.get(a) ?? fail .Done
    assert(still_live.edges[0] == Some(b))
    absent(mut moved, b)
    let reason = PoolError.Exhausted
    assert(reason == PoolError.Exhausted and reason != PoolError.Allocation)
}

fn main() -> ! Stop { exercise()? }
test "pool graph" { exercise() catch _ => { assert(false) } }
"#;

#[test]
fn graph_through_cli() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(root.join("graph.vro"), GRAPH).unwrap();
    success(vero(root, &["check", "graph.vro"]));
    success(vero(root, &["run", "graph.vro"]));
    success(vero(root, &["build", "graph.vro", "-o", "graph"]));
    success(Command::new(root.join("graph")).output().unwrap());
    let report = success(vero(
        root,
        &["test", "graph.vro", "--message-format", "json"],
    ));
    assert!(
        report
            .lines()
            .any(|line| serde_json::from_str::<Value>(line).unwrap()["status"] == "pass"),
        "{report}"
    );
    let (index, source) = GRAPH
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains("graph.get(id)"))
        .unwrap();
    let line = index + 1;
    let col = source.find("get(id)").unwrap() + 1;
    let operation: Value = serde_json::from_str(&success(vero(
        root,
        &[
            "inspect",
            "graph.vro",
            "--at",
            &format!("{line}:{col}"),
            "--json",
        ],
    )))
    .unwrap();
    assert_eq!(operation["call"], "get", "{operation}");
    assert_eq!(operation["type_arguments"], serde_json::json!(["Node"]));
}

#[test]
fn token_and_error_debug_do_not_require_debug_on_the_item() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("debug.vro"),
        r#"
struct Item { n: int }
fn main() -> ! (PoolError, Id[Item]) {
    var pool = Pool.[Item].new()
    let id = pool.insert(Item { n: 42 }) catch _ => { assert(false); return }
    fail (PoolError.Exhausted, id)
}
"#,
    )
    .unwrap();
    let out = vero(root, &["run", "debug.vro"]);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(out.stdout.is_empty(), "{out:?}");
    let error = String::from_utf8(out.stderr).unwrap();
    let bits = error
        .strip_prefix("(Exhausted, ")
        .and_then(|s| s.strip_suffix(")\n"))
        .unwrap_or_else(|| panic!("{error}"));
    assert_ne!(bits.parse::<u32>().unwrap(), 0);
}

#[test]
fn slot_and_identity_budgets_never_wrap() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(root.join("limits.vro"), LIMITS).unwrap();
    success(vero(root, &["run", "limits.vro"]));
}

const LIMITS: &str = r#"
fn exhausted(mut p: Pool[int]) {
    let Err(.Exhausted) = p.insert(-123) else { trap() }
    let _ = p.insert_recover(-123) catch (error, returned) => {
        assert(error == PoolError.Exhausted and returned == -123)
        return
    }
    assert(false)
}

fn main() {
    for _ in 0..1024 {
        let Err(.Refused) = Pool.[int].with_capacity(16385) else { assert(false); return }
    }
    var p = Pool.[int].with_capacity(1)?
    let first = p.insert(-1)?
    assert(p.remove(first) == Some(-1))
    for i in 0..260 {
        let id = p.insert(i)?
        assert(id != first)
        if let Some(_) = p.get(first) { assert(false) }
        assert(p.remove(first) == None)
        assert(p.remove(id) == Some(i))
    }

    # One retired slot consumes one of the 16384 slots. Existing tokens
    # must survive growth up to this limit.
    let live = p.insert(42)?
    let Err(.Refused) = p.reserve(16383) else { assert(false); return }
    p.reserve(16382)?
    assert(p.capacity() == 16383)
    for i in 0..16382 { let _ = p.insert(i)? }
    exhausted(mut p)
    if let n = p.inspect(live) { assert(n == 42) } else { assert(false) }
    assert(p.remove(live) == Some(42))
    p.reserve(1)?
    let next = p.insert(43)?
    assert(next != live and p.remove(next) == Some(43))

    # Retain tokens across multiple trips through the identity space,
    # including tokens removed before drop and live higher generations.
    var stale = List.[Id[int]].new()
    for i in 0..5000 {
        var other = Pool.[int].new()
        let fresh = other.insert(i)?
        if let n = other.inspect(fresh) { assert(n == i) } else { assert(false) }
        if let Some(_) = other.get(live) { assert(false) }
        for old in stale[..] {
            assert(old != fresh)
            if let Some(_) = other.get(old) { assert(false) }
        }
        assert(other.remove(fresh) == Some(i))
        stale.push(fresh)?
        stale.push(other.insert(i + 1)?)?
    }
    # Exhaustion is still observable when all identities are held at once.
    var held = List.[Pool[int]].new()
    for _ in 1..1023 { held.push(Pool.[int].with_capacity(1)?)? }
    let Err(.Refused) = Pool.[int].with_capacity(1) else { assert(false); return }
    var no_id = Pool.[int].new()
    let Err(.Refused) = no_id.reserve(1) else { assert(false); return }
    exhausted(mut no_id)
    exhausted(mut no_id)
    drop(take held)
    let kept = p.insert(44)?
    assert(p.remove(kept) == Some(44))
}
"#;

#[test]
fn rejects_pool_loan_storage_and_visibility_violations() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let reject = |source: &str, site: &str, message: &str| {
        fs::write(root.join("bad.vro"), source).unwrap();
        let out = vero(root, &["check", "bad.vro", "--message-format", "json"]);
        assert!(!out.status.success(), "accepted: {source}");
        let diagnostic: Value =
            serde_json::from_slice(&out.stderr).unwrap_or_else(|_| panic!("{out:?}"));
        let line = source.lines().position(|line| line.contains(site)).unwrap() + 1;
        assert_eq!(diagnostic["primary"]["line"], line, "{diagnostic}");
        assert!(
            diagnostic["message"].as_str().unwrap().contains(message),
            "{diagnostic}"
        );
    };
    for (member, pattern) in [("inspect", "v"), ("entry", "mut v")] {
        reject(
            &format!(
                "fn bad(mut p: Pool[int], id: Id[int]) {{\n if let {pattern} = p.{member}(id) {{\n  let _ = p.remove(id)\n }}\n}}"
            ),
            "p.remove",
            "conflicts with a live loan",
        );
    }
    for (setup, use_after) in [
        ("", "assert(v.x[0] == 1)"),
        ("let s = v.x[..]", "assert(s[0] == 1)"),
    ] {
        reject(
            &format!(
                "struct R {{ x: Array[int, 1] }}\nfn bad(mut p: Pool[R], id: Id[R]) {{\n if let Some(v) = p.get(id) {{\n  {setup}\n  let _ = p.remove(id)\n  {use_after}\n }}\n}}"
            ),
            "p.remove",
            "conflicts with a live loan",
        );
    }
    reject(
        "struct R { x: int }\nfn bad(p: Pool[R], id: Id[R]) {\n if let Some(v) = p.get(id) {\n  var copy = v\n  copy.x = 0\n }\n}",
        "copy.x =",
        "read-only PoolView",
    );
    reject(
        "struct R { x: Array[int, 1] }\nfn erase(mut p: Pool[R], id: Id[R]) -> int { let _ = p.remove(id); return 0 }\nfn bad(mut p: Pool[R], id: Id[R]) {\n if let Some(v) = p.get(id) {\n  assert(v.x[erase(mut p, id)] == 1)\n }\n}",
        "v.x[erase",
        "conflicts with a live loan",
    );
    reject(
        "struct R { x: int }\nstruct Owner { value: R }\nfn bad(v: PoolView[Owner]) -> R {\n return v.value\n}",
        "v.value",
        "cannot move out of a read-only PoolView",
    );
    reject(
        "fn bad() -> PoolView[int]? {\n var p = Pool.[int].new()\n let id = p.insert(1) catch _ => return None\n return p.get(id)\n}",
        "p.get",
        "returned view would escape",
    );
    reject(
        "struct A { x: int }\nstruct B { x: int }\nfn bad(p: Pool[B], id: Id[A]) {\n let _ = p.get(id)\n}",
        "p.get",
        "Id[B]",
    );
    reject(
        "fn bad() {\n let p = Pool.[PoolView[int]].new()\n}",
        "let p",
        "Pool cannot store a dependent view",
    );
    reject(
        "fn bad(mut p: Pool[(int, view [int])]) {}",
        "fn bad",
        "Pool cannot store a dependent view",
    );
    reject(
        "fn bad[T]() {\n let p = Pool.[T].new()\n}",
        "let p",
        "Pool cannot store a dependent view",
    );

    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'pool_privacy'\nentry = 'src'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("src/item")).unwrap();
    fs::write(
        root.join("src/item/item.vro"),
        "pub struct Item { hidden: int, pub visible: int }\n",
    )
    .unwrap();
    let path = root.join("src/main.vro");
    fs::write(
        &path,
        "import .item.Item\nfn project(v: PoolView[Item]) -> int { return v.visible }\nfn main() {}\n",
    )
    .unwrap();
    success(vero(root, &["check"]));
    fs::write(
        &path,
        "import .item.Item\nfn project(v: PoolView[Item]) -> int { return v.hidden }\nfn main() {}\n",
    )
    .unwrap();
    let out = vero(root, &["check", "--message-format", "json"]);
    assert!(!out.status.success());
    let diagnostic: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(diagnostic["primary"]["line"], 2, "{diagnostic}");
    assert_eq!(diagnostic["message"], "field hidden is private");
}

#[test]
fn request_arena_specimen_qualifies_and_rejects_early_reset() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let specimen = manifest_dir.join("tests/specimens/request-arena/main.vro");
    let source = fs::read_to_string(&specimen).unwrap();

    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let copy = root.join("main.vro");
    fs::write(&copy, &source).unwrap();

    success(vero(root, &["check", "main.vro"]));
    success(vero(root, &["run", "main.vro"]));
    success(vero(root, &["build", "main.vro", "-o", "request_arena"]));
    success(Command::new(root.join("request_arena")).output().unwrap());

    // README rejection control: inserting `arena.reset()` before reading the
    // three allocated requests must fail with a live loan conflict.
    let anchor = "    let serve = arena.alloc(Request { work: 5, children: [0, 0] }) catch _ => fail .ArenaFull\n";
    assert!(source.contains(anchor));
    let rejected = source.replacen(anchor, &format!("{anchor}    arena.reset()\n"), 1);
    fs::write(root.join("bad_reset.vro"), &rejected).unwrap();
    let out = vero(
        root,
        &["check", "bad_reset.vro", "--message-format", "json"],
    );
    assert!(!out.status.success(), "early arena.reset() was accepted");
    let diagnostic: Value =
        serde_json::from_slice(&out.stderr).unwrap_or_else(|_| panic!("{out:?}"));
    assert!(
        diagnostic["message"]
            .as_str()
            .unwrap()
            .contains("conflicts with a live loan"),
        "{diagnostic}"
    );
}
