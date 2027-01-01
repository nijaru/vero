use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use vero::util::TempDir;

fn fixture() -> TempDir {
    TempDir::new(&std::env::temp_dir()).unwrap()
}

fn cli(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(root)
        .args(args)
        .output()
        .unwrap()
}

fn success(out: Output) -> String {
    assert!(
        out.status.success(),
        "{out:?}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn reject(root: &Path, source: &str, message: &str, line: &str) {
    fs::write(root.join("main.vro"), source).unwrap();
    let out = cli(root, &["check", "main.vro", "--message-format", "json"]);
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(!out.status.success(), "accepted: {source}");
    assert!(
        stderr.lines().any(|entry| {
            let entry: Value = serde_json::from_str(entry).unwrap();
            entry["class"] == "invalid_source"
                && entry["message"].as_str().unwrap().contains(message)
                && entry["primary"]["line"].as_u64().is_some_and(|n| {
                    source
                        .lines()
                        .nth(n as usize - 1)
                        .is_some_and(|s| s.contains(line))
                })
        }),
        "expected {message:?} at {line:?}\n{stderr}"
    );
}

#[test]
fn boxed_callbacks_cross_modules_and_share_one_collection_type() {
    let dir = fixture();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'callbacks'\nentry = 'src'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("src/rules")).unwrap();
    fs::write(
        root.join("src/rules/lib.vro"),
        r#"fn inc(x: int) -> int { return x + 1 }
pub fn apply[T](f: Box[own (int) -> T]) -> T { return f(3) }
pub fn finish[T, R](x: T, take f: Box[own once (item: T) -> R from item]) -> R from x { return f(x) }
pub fn choose(n: int) -> Box[own (int) -> int] ! AllocationError {
    return if n == 0 { Box.new(inc)? } else { Box.new(own |x| x + n)? }
}
pub fn counter(n: int) -> Box[own mut (int) -> int] ! AllocationError {
    var total = n
    return Box.new(own mut |x| { total += x; return total })?
}
pub fn descending() -> Box[own (int, int) -> Ordering] ! AllocationError {
    return Box.new(own |a, b| Order.cmp(b, a))?
}
"#,
    )
    .unwrap();
    fs::write(
        root.join("src/main.vro"),
        r#"import .rules.{apply, choose, counter, descending, finish}
import std.collections.Control
import std.mem.Box as Heap
fn forward[A, B: Copy](ignored: A, x: B) -> B ! AllocationError from x {
    let result = finish(x, Heap.new(own once |y| y)?)
    return result
}
fn positive(x: int) -> bool { return x > 0 }
fn consume(take f: Box[own (int) -> int]) -> int { return f(4) }
fn read(f: Box[own (int) -> int]) -> int { return f(4) }
fn main() {
    var fs = List.[Box[own (int) -> int]].new()
    fs.push(choose(0)?)?
    fs.push(choose(7)?)?
    assert(apply(fs[0]) == 4 and (fs[1])(3) == 10)
    let doubled = apply(Box.new(own |x| x * 2) catch _ => trap())
    let negated = finish(4u8, Box.new(own once |n| -n.widen.[int]())?)
    assert(forward(3, true)?)
    let ok = apply(Box.new(positive)?)
    let job = Box.new(own once |x: u8| x.widen.[int]())?
    let widened = finish(7, take job)
    assert(doubled == 6 and ok and widened == 7 and negated == -4)
    var add = counter(4)?
    assert(add(2) == 6 and add(3) == 9)
    assert(consume(Box.new(own |x| x + 1)?) == 5)
    assert(read(Box.new(own |x| x + 2)?) == 6)
    assert(read(if add(1) == 10 { Box.new(own |x| x * 2)? } else { choose(0)? }) == 8)
    let thin = Box.new(own |x: int| x + 3)?
    assert(consume(take thin) == 7)
    var xs = List.from([1, 3, 2])?
    xs.sort(by: descending()?)?
    assert(xs[0] == 3 and xs[2] == 1)
    let first: Box[own (int) -> Control] = Box.new(own |x| { print(x) catch _ => assert(false); return .Stop })?
    for x in xs { if first(x) == .Stop { break } }
}
"#,
    )
    .unwrap();
    assert_eq!(success(cli(root, &["run"])), "3\n");
}

#[test]
fn boxed_callbacks_drop_once_on_call_abandonment_and_argument_failure() {
    let dir = fixture();
    fs::write(
        dir.path().join("main.vro"),
        r#"import std.sync.{Arc, Mutex}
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
fn get(t: Token) -> int { return t.n }
fn consume(take x: Token) -> int { return x.n }
fn finish(f: own once () -> int) -> int { return f() }
fn read(f: (int) -> int) -> int { return f(1) + f(2) }
fn make(n: int, log: Arc[Mutex[TextBuilder]]) -> Box[own (int) -> int] ! AllocationError {
    let t = Token { n, log: log.share() }
    return if n > 0 { Box.new(own |x| get(t) + x)? } else { Box.new(own |x| x - get(t))? }
}
fn cancel() -> int ! int { fail 8 }
fn early(log: Arc[Mutex[TextBuilder]]) -> ! int {
    let t = Token { n: 4, log: log.share() }
    let f: Box[own once (int) -> int] = Box.new(own once |x| consume(take t) + x) catch _ => fail 9
    let _ = f(cancel()?)
}
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => trap()
    {
        let a = Token { n: 1, log: log.share() }
        let f: Box[own once () -> int] = Box.new(own once || consume(take a))?
        assert(f() == 1)
        let b = Token { n: 2, log: log.share() }
        let g: Box[own once () -> int] = Box.new(own once || consume(take b))?
        let c = Token { n: 3, log: log.share() }
        let h: Box[own () -> int] = Box.new(own || get(c))?
        assert(finish(take h) == 3)
        assert(early(log) == Err(8))
        assert(read(make(5, log)?) == 13)
        assert(make(-1, log)?(3) == 4)
        with m = log.inspect() {
            if let Some(lk) = m.try_lock() {
                var guard = take lk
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
    assert_eq!(
        success(cli(dir.path(), &["run", "main.vro"])),
        "drop 1\ndrop 3\ndrop 4\ndrop 5\ndrop -1\ndone\ndrop 2\n"
    );
}

#[test]
fn erasing_a_callback_preserves_access_and_backing_requirements() {
    let dir = fixture();
    for (source, message, site) in [
        (
            "fn read(f: Box[own () -> int]) -> int { return f() }\nfn bad() -> int { let thin = Box.new(own || 1) catch _ => trap(); return read(thin) }",
            "erasing a named Box owner requires take",
            "read(thin)",
        ),
        (
            "fn bad(f: Box[own once () -> int]) -> int { return f() }",
            "cannot move out of a borrowed parameter",
            "f()",
        ),
        (
            "fn apply[T](f: Box[own (int) -> T]) -> T { return f(3) }\nfn bad() { let n = apply(Box.new(own |x: bool| x) catch _ => trap()) }",
            "cannot erase",
            "Box.new(own |x: bool|",
        ),
        (
            "fn read[T](f: Box[own () -> T]) -> T { return f() }\nfn bad() { let n = read(Box.new(own once || 1) catch _ => trap()) }",
            "cannot erase",
            "Box.new(own once",
        ),
        (
            "fn bad() -> Box[own () -> int] { return Box.new(own once || 1) catch _ => trap() }",
            "found closure own once",
            "own once",
        ),
        (
            "fn bad() -> Box[own () -> int] { let n = 1; return Box.new(|| n) catch _ => trap() }",
            "expected owned callable, found scoped callable",
            "|| n",
        ),
        (
            "fn bad() -> Box[own () -> int] { let f = Box.new(own || 1) catch _ => trap(); return f }",
            "requires take",
            "f }",
        ),
        (
            "fn bad() { let f: Box[own mut () -> int] = Box.new(own mut || 1) catch _ => trap(); let _ = f() }",
            "immutable place",
            "f()",
        ),
        (
            "fn bad() { let f: Box[own once () -> int] = Box.new(own once || 1) catch _ => trap(); let _ = f();\nlet _ = f() }",
            "use of moved",
            "f() }",
        ),
        (
            "fn left(x: Str, y: Str) -> Str from value x { return x }\nfn bad() -> Box[own (x: Str, y: Str) -> Str from value y] { return Box.new(left) catch _ => trap() }",
            "from value arg1",
            "Box.new(left)",
        ),
    ] {
        reject(
            dir.path(),
            &format!("{source}\nfn main() {{}}"),
            message,
            site,
        );
    }
}

const STORAGE: &str = r#"
import std.sync.{Atomic, Arc}

@derive(Debug)
pub enum StoreError { Unavailable, Storage(AllocationError) }
pub trait SizedStore { fn len(self) -> int }
pub trait Store[T]: SizedStore {
    type Error
    fn get(self, key: int) -> T ! Self.Error
    fn put(mut self, take value: T) -> void ! Self.Error
    fn close(take self) -> int
}

pub struct Memory { pub value: int, drops: Arc[Atomic[int]] }
struct Alternate { value: int, drops: Arc[Atomic[int]] }
impl Memory {
    pub fn new(value: int, drops: Arc[Atomic[int]]) -> Memory {
        return Memory { value: value, drops: drops.share() }
    }
    pub fn inc(mut self) { self.value += 1 }
    pub fn boxed(value: int, drops: Arc[Atomic[int]]) -> Box[Memory] ! AllocationError {
        return Box.new(Memory.new(value, drops))?
    }
}
impl Drop for Memory { fn drop(mut self) { with count = self.drops.inspect() { count.fetch_add(1); } } }
impl Drop for Alternate { fn drop(mut self) { with count = self.drops.inspect() { count.fetch_add(1); } } }
impl SizedStore for Memory { fn len(self) { return 1 } }
impl SizedStore for Alternate { fn len(self) { return 2 } }
impl Store[int] for Memory {
    type Error = StoreError
    fn get(self, key) { if key < 0 { fail .Unavailable }; return self.value }
    fn put(mut self, take value) { self.value = value }
    fn close(take self) { return self.value }
}
impl Store[int] for Alternate {
    type Error = StoreError
    fn get(self, key) { return self.value + key }
    fn put(mut self, take value) { self.value = value * 2 }
    fn close(take self) { return self.value }
}

pub fn alternate(drops: Arc[Atomic[int]]) -> Box[dyn Store[int, Error = StoreError] + Send + Share] ! AllocationError {
    let box = Box.new(Alternate { value: 0, drops: drops.share() })?
    return take box
}

pub fn handle(mut store: dyn Store[int, Error = StoreError], value: int) -> int ! StoreError {
    store.put(value)?
    return store.get(0)? + store.len()
}

pub fn forward[T](store: dyn Store[T, Error = StoreError], key: int) -> T ! StoreError from store { return store.get(key)? }
"#;

const FLOW: &str = r#"
import .storage.{StoreError, Store, SizedStore, Memory, alternate, handle, forward}
import std.sync.{Atomic, Arc}
import std.mem.Box

fn exit_early(drops: Arc[Atomic[int]]) -> void ! StoreError {
    let a: Box[dyn Store[int, Error = StoreError]] = (Box.new(Memory.new(11, drops)) catch e => fail .Storage(e))
    a.get(-1)?;
}

fn read_owner(owner: Box[dyn Store[int, Error = StoreError] + Send + Share]) -> int {
    return owner.len()
}
fn flow() -> void ! StoreError {
    let temporary_drops = (Arc.new(Atomic.new(0)) catch e => fail .Storage(e))
    assert((alternate(temporary_drops) catch e => fail .Storage(e)).get(0)? == 0)
    assert(forward.[int]((alternate(temporary_drops) catch e => fail .Storage(e)), 0)? == 0)
    assert(read_owner((alternate(temporary_drops) catch e => fail .Storage(e))) == 2)
    assert(read_owner((Memory.boxed(7, temporary_drops) catch e => fail .Storage(e))) == 1)
    with count = temporary_drops.inspect() { assert(count.load() == 4) }
    let drops = (Arc.new(Atomic.new(0)) catch e => fail .Storage(e))
    {
        var thin = (Memory.boxed(2, drops) catch e => fail .Storage(e))
        thin.inc()
        assert(thin.value == 3)
        thin.value = 5
        assert(thin.len() == 1)
        assert(handle(mut thin, 6)? == 7)
        var concrete = Memory.new(0, drops)
        assert(handle(mut concrete, 1)? == 2)
        let a: Box[dyn Store[int, Error = StoreError] + Send] = take thin
        let alternate_store: Box[dyn Store[int, Error = StoreError] + Send] = (alternate(drops) catch e => fail .Storage(e))
        assert(forward.[int](a, 0)? == 6)
        var list = List.[Box[dyn Store[int, Error = StoreError] + Send]].new()
        (list.push(take a) catch e => fail .Storage(e))
        (list.push(take alternate_store) catch e => fail .Storage(e))
        assert(handle(mut list[1], 8)? == 18)
        let Some(pending) = list.pop() else { assert(false); return }
        scope s {
            let task = s.spawn(own || {
                var b = take pending
                let Ok(result) = handle(mut b, 4) else { assert(false); return }
                assert(result == 10)
                assert((take b).close() == 8)
            }) catch _ => { assert(false); for {} }
            (take task).join()
        }
        with count = drops.inspect() { assert(count.load() == 1) }
    }
    with count = drops.inspect() { assert(count.load() == 3) }
    let Err(.Unavailable) = exit_early(drops) else { assert(false); return }
    with count = drops.inspect() { assert(count.load() == 4) }
}

fn main() -> void ! StoreError { flow()? }
test "erased store" -> void ! StoreError { flow()? }
"#;

#[test]
fn erased_store_all_cli_routes() {
    let dir = fixture();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'erasure'\nroot = '.'\nentry = 'app'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("app/storage")).unwrap();
    fs::write(root.join("app/main.vro"), FLOW).unwrap();
    fs::write(root.join("app/storage/storage.vro"), STORAGE).unwrap();
    success(cli(root, &["check", "--manifest", "vero.toml"]));
    success(cli(root, &["run", "--manifest", "vero.toml"]));
    success(cli(
        root,
        &["build", "--manifest", "vero.toml", "-o", "store"],
    ));
    success(Command::new(root.join("store")).output().unwrap());
    success(cli(root, &["test", "--manifest", "vero.toml"]));
    let api = success(cli(root, &["inspect", "app/storage", "--api"]));
    assert!(
        api.contains("Box[dyn Store[int, Error = StoreError] + Send + Share]"),
        "{api}"
    );
    assert!(
        api.contains("mut store: dyn Store[int, Error = StoreError]"),
        "{api}"
    );
    assert!(api.contains("Box[Memory]"), "{api}");
    let api: Value = serde_json::from_str(&api).unwrap();
    assert!(
        api["declarations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["name"] == "handle" && item["may_suspend"] == true)
    );
}

#[test]
fn concrete_boxes_compare_hash_clone_and_drop() {
    let dir = fixture();
    let root = dir.path();
    fs::write(
        root.join("main.vro"),
        r#"
import std.collections.Box as CollectionBox
import std.mem.Box as MemBox
struct Empty {}
impl Drop for Empty { fn drop(mut self) {} }
fn send[T: Send](v: T) {}
fn share[T: Share](v: T) {}
fn debug[T: Debug](v: T) {}
fn main() {
    let a = Box.new(11)?
    let byte: Box[u8] = (Box.new(255))?
    let from_collections = CollectionBox.[int].new(7)?
    let from_mem = MemBox.[int].new(8)?
    assert(from_collections < from_mem)
    drop(take byte)
    let payload: int = a.clone()
    let b: Box[int] = a.try_clone()?
    assert(payload == 11)
    assert(a == b and a < Box.new(12)?)
    let Ok(c) = Box.new_recover(13) else { assert(false); return }
    assert(c > a)
    var map = Map.[Box[int], int].new()
    map.insert(take a, 5)?
    assert(map.contains(b))
    send(b)
    share(b)
    debug(b)
    let Ok(z) = Box.new_recover(Empty {}) else { assert(false); return }
    drop(take z)
}
"#,
    )
    .unwrap();
    success(cli(root, &["check", "main.vro"]));
    success(cli(root, &["run", "main.vro"]));
}

const FIXTURE: &str = r#"
trait Store { type Error; fn get(self) -> int }
struct S { count: int }
impl Store for S { type Error = int; fn get(self) { return self.count } }
"#;

#[test]
fn rejects_invalid_interfaces_and_access() {
    let dir = fixture();
    let root = dir.path();
    for (line, diagnostic) in [
        (
            "fn bad(take x: Box[Text]) { with v = x.inspect() { drop(take x); assert(v.is_empty()) } }",
            "conflicts with a live loan",
        ),
        (
            "fn bad(x: Box[own (int) -> int]) { with f = x.inspect() { f(3); } }",
            "unknown method inspect",
        ),
        (
            "fn bad(x: Box[Text]) -> Text { with v = x.inspect() { return take v } }",
            "cannot move out of a borrowed pattern binding",
        ),
        (
            "@derive(Clone) struct Snapshot { item: Box[int] }",
            "deriving Clone requires Clone components",
        ),
        (
            "@derive(Clone) struct Snapshot { items: List[int] }",
            "deriving Clone requires Clone components",
        ),
        (
            "fn bad(x: dyn Store) {}",
            "missing associated type binding Error",
        ),
        (
            "fn bad(x: dyn Store[Error = int, Unknown = bool]) {}",
            "unknown associated type binding Unknown",
        ),
        (
            "fn bad(x: dyn Store[Error = int, Error = int]) {}",
            "duplicate associated type binding Error",
        ),
        (
            "fn bad(x: dyn Store[Error = int] + Equal) {}",
            "only Send and Share",
        ),
        (
            "fn bad(take x: dyn Store[Error = int]) {}",
            "cannot use take",
        ),
        (
            "fn bad() -> dyn Store[Error = int] { return for {} }",
            "bare dyn",
        ),
        ("fn bad(x: List[dyn Store[Error = int]]) {}", "bare dyn"),
        ("fn bad(x: dyn Drop) {}", "not dyn-compatible"),
        ("fn bad(x: dyn Send) {}", "not dyn-compatible"),
        (
            "fn bad(x: dyn Store[Error = int]) { let x = take x }",
            "bare dyn place cannot be taken",
        ),
        (
            "fn bad(mut x: dyn Store[Error = int]) { x = S { count: 0 } }",
            "cannot assign to a bare dyn",
        ),
        (
            "fn bad(x: dyn Store[Error = int]) { generic(x) }",
            "requires an explicit dyn parameter",
        ),
        (
            "fn bad(x: Box[dyn Store[Error = int]]) { requires_send(x) }",
            "does not implement Send",
        ),
        (
            "fn bad(x: Box[dyn Store[Error = int] + Send]) { requires_share(x) }",
            "does not implement Share",
        ),
        (
            "fn bad(take x: Box[dyn Store[Error = int]]) { scope s { let _ = s.spawn(own || { x.get(); }) } }",
            "Send",
        ),
        (
            "fn bad(x: Box[dyn Store[Error = int]]) { with_send(x) }",
            "cannot add Send or Share",
        ),
        (
            "fn bad() { let x: Box[dyn Store[Error = bool]] = Box.new(S { count: 0 }) catch _ => trap() }",
            "associated type Error does not match",
        ),
        (
            "fn bad() { let _ = Box.new(\"view\") catch _ => trap() }",
            "type Str does not implement Storable",
        ),
        ("fn bad(x: Box[Str]) {}", "cannot store a dependent view"),
        (
            "fn bad(x: Box[dyn Store[Error = int] + Share]) { requires_send(x) }",
            "does not implement Send",
        ),
        (
            "fn bad() { let x = Box.new(1) catch _ => trap(); debug_erased(x) }",
            "both the box and its payload",
        ),
        (
            "fn bad() { let x: Box[dyn Store[Error = never]] = Box.new(S { count: 0 }) catch _ => trap() }",
            "associated type Error does not match",
        ),
        (
            "fn bad() { let x: Box[dyn Plain + Send] = Box.new(Arena.new(4) catch _ => trap()) catch _ => trap() }",
            "does not implement Send",
        ),
        ("fn bad(x: dyn Extra) {}", "no fixed erased signature"),
        (
            "fn bad(x: dyn Generic) { x.f.[int](0); }",
            "no erased method",
        ),
        ("fn bad(x: dyn Static) { x.f(); }", "no erased method"),
        (
            "fn bad(x: dyn Consume) { x.end(); }",
            "requires an owned Box",
        ),
    ] {
        let source = format!(
            "{FIXTURE}\nfn generic[T](x: T) {{}}\nfn requires_send[T: Send](x: T) {{}}\nfn requires_share[T: Share](x: T) {{}}\nfn with_send(x: dyn Store[Error = int] + Send) {{}}\nfn debug_erased(x: dyn Debug) {{}}\ntrait Plain {{}}\nimpl Plain for Arena {{}}\ntrait Extra {{ fn f(self, other: Self) }}\ntrait Generic {{ fn f[T](self, x: T) }}\ntrait Static {{ fn f() }}\ntrait Consume {{ fn end(take self) }}\n{line}\nfn main() {{}}\n"
        );
        reject(root, &source, diagnostic, line);
    }
}

#[test]
fn dynamic_dispatch_propagates_suspension_and_borrow_conflicts() {
    let dir = fixture();
    let root = dir.path();
    reject(
        root,
        &format!(
            r#"{FIXTURE}
fn through(x: dyn Store[Error = int]) {{ x.get(); }}
impl Drop for S {{ fn drop(mut self) {{ through(self) }} }}
fn main() {{}}
"#
        ),
        "suspend",
        "through(self)",
    );
    reject(
        root,
        &format!(
            r#"{FIXTURE}
fn alias(mut a: dyn Store[Error = int], b: S) {{}}
fn bad(mut x: S) {{ alias(mut x, x) }}
fn main() {{}}
"#
        ),
        "conflicts with a live loan",
        "alias(mut x, x)",
    );
    reject(
        root,
        r#"
trait Read { fn bytes(self) -> view [int] from self }
struct Data { values: Array[int, 2] }
impl Read for Data { fn bytes(self) { return self.values[..] } }
fn lend(x: dyn Read) -> view [int] from x { return x.bytes() }
fn bad() -> view [int] {
    let owner: Box[dyn Read] = Box.new(Data { values: [1, 2] }) catch _ => trap()
    return lend(owner)
}
fn main() {}
"#,
        "escape",
        "return lend(owner)",
    );
    reject(
        root,
        "trait Bad { accessor slot(self) -> read int }\nfn bad(x: dyn Bad) {}\nfn main() {}",
        "accessors cannot be declared as trait methods",
        "accessor slot",
    );
}

#[test]
fn erased_from_and_infallible_specialization_preserve_abi() {
    let dir = fixture();
    let root = dir.path();
    fs::write(
        root.join("main.vro"),
        r#"
trait Read { fn bytes(self) -> view [int] from self }
struct Data { values: Array[int, 2] }
impl Read for Data { fn bytes(self) { return self.values[..] } }
fn lend(x: dyn Read) -> view [int] from x { return x.bytes() }
trait Counter { type Error; fn count(self) -> int ! Self.Error }
impl Counter for int { type Error = never; fn count(self) { return self } }
fn forward[E](v: dyn Counter[Error = E]) -> int ! E from v { return v.count()? }
fn main() {
    let owner: Box[dyn Read] = Box.new(Data { values: [7, 9] })?
    let items = lend(owner)
    assert(items[0] == 7 and items[1] == 9)
    drop(take owner)
    let counter: Box[dyn Counter[Error = never]] = Box.new(14)?
    let result: Result[int, never] = counter.count()
    assert(result? == 14)
    assert(forward.[never](counter)? == 14)
}
"#,
    )
    .unwrap();
    success(cli(root, &["run", "main.vro"]));
}

#[test]
fn boxed_pure_send_share_and_aliased_callables() {
    let dir = fixture();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'rules'\nentry = 'src'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("src/policy")).unwrap();
    fs::write(
        root.join("src/policy/lib.vro"),
        r#"pub enum Lookup { Negative }
pub type Scorer = Box[(pure own (int) -> Result[int, Lookup]) + Send]
pub type SharedScorer = Box[(pure own (int) -> int) + Send + Share]

pub fn make_scorer(limit: int) -> Scorer ! AllocationError {
    return if limit == 0 {
        Box.new(own |x| -> Result[int, Lookup] {
            if x < 0 { fail .Negative }
            return Ok(x)
        })?
    } else {
        Box.new(own |x| -> Result[int, Lookup] {
            if x < 0 { fail .Negative }
            return Ok(if x > limit { limit } else { x })
        })?
    }
}

pub fn make_shared(bias: int) -> SharedScorer ! AllocationError {
    return Box.new(own |x| x + bias)?
}

pub pure fn total(rule: Scorer) -> int ! Lookup {
    return rule(3)? + rule(10)?
}

pub fn run_on_worker(f: (pure own (int) -> int) + Send, x: int) -> int ! SpawnError {
    return scope s {
        let h = s.spawn(take f, |cb| cb(x)) catch (e, _) => fail e
        (take h).join()
    }
}
"#,
    )
    .unwrap();
    fs::write(
        root.join("src/main.vro"),
        r#"import .policy.{Lookup, Scorer, make_scorer, make_shared, total, run_on_worker}

fn main() {
    let rule: Scorer = make_scorer(6) catch _ => trap()
    let Ok(9) = total(rule) else { trap() }
    let Err(.Negative) = rule(-1) else { trap() }
    scope s {
        let h = s.spawn(take rule, |r| total(r)) catch _ => trap()
        let Ok(9) = (take h).join() else { trap() }
    }

    let shared = make_shared(4) catch _ => trap()
    scope s {
        let a = s.spawn(|| shared(1)) catch _ => trap()
        let b = s.spawn(|| shared(2)) catch _ => trap()
        assert((take a).join() + (take b).join() == 11)
    }

    let bias = 5
    let out = run_on_worker(own |n| n + bias, 7) catch _ => trap()
    assert(out == 12)
}
"#,
    )
    .unwrap();
    success(cli(root, &["fmt"]));
    success(cli(root, &["fmt", "--check"]));
    let api = success(cli(root, &["inspect", "--api", "src/policy"]));
    assert!(
        api.contains("Box[(pure own (int) -> Result[int, Lookup]) + Send]"),
        "{api}"
    );
    assert!(
        api.contains("Box[(pure own (int) -> int) + Send + Share]"),
        "{api}"
    );
    assert!(api.contains("f: (pure own (int) -> int) + Send"), "{api}");
    success(cli(root, &["run"]));

    let reject_dir = fixture();
    for (line, diagnostic) in [
        (
            "fn bad() -> Box[(own (int) -> int) + Send] ! AllocationError { let s = Shared.new(1)?; return Box.new(own |x| { var out = x; with v = s.inspect() { out += v }; return out })? }",
            "does not implement Send",
        ),
        (
            "fn bad() -> Box[pure own (int) -> int] ! AllocationError { return Box.new(own |x| { print(x) catch _ => trap(); return x })? }",
            "pure contract",
        ),
        (
            "fn bad(f: Box[(pure (int) -> int) + Share]) {}",
            "a boxed callback must be owned",
        ),
        (
            "fn bad(f: Box[(own mut (int) -> int) + Share]) {}",
            "Share on a callable requires shared serial invocation",
        ),
        (
            "pure fn bad(f: Box[own (int) -> int]) -> int { return f(1) }",
            "pure contract",
        ),
        (
            "pure fn bad(take f: Box[pure own (int) -> int]) -> int { return f(1) }",
            "pure storage and cleanup contract",
        ),
        (
            "fn bad() -> ! AllocationError { let s = Shared.new(1)?; let _ = takes_send(own |x| { var out = x; with v = s.inspect() { out += v }; return out }) }",
            "does not implement Send",
        ),
    ] {
        let source = format!(
            "fn takes_send(f: (own (int) -> int) + Send) -> int {{ return f(1) }}\n{line}\nfn main() {{}}\n"
        );
        reject(reject_dir.path(), &source, diagnostic, line);
    }
    reject(
        reject_dir.path(),
        r#"
struct Job {
    run: Box[own once () -> int],
}
fn main() {
    let f: Box[own once () -> int] = Box.new(own once || 7) catch _ => trap()
    let job = Box.new(Job { run: f }) catch _ => trap()
    assert((job.run)() == 7)
}
"#,
        "cannot move a payload or field out of a Box",
        "job.run",
    );
}
