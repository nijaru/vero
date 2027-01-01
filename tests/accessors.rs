use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use vero::util::TempDir;

const SLOT: &str = r#"pub struct Slot {
    enabled: bool,
    value: int,
    bytes: Array[u8, 2],
}

impl Slot {
    pub fn new(enabled: bool) -> Slot {
        return Slot { enabled: enabled, value: 1, bytes: [2, 3] }
    }

    pub fn mark(mut self, digit: int) { self.value = self.value * 10 + digit }

    pub accessor entry(mut self) -> mut int {
        if not self.enabled { return }
        let digit = self.value + 4
        defer self.mark(digit)
        if self.enabled {
            yield mut self.value
            defer self.mark(4)
        }
    }

    pub accessor whole(mut self) -> mut Slot { yield mut self }

    pub accessor empty(mut self) -> mut int {
        defer self.mark(9)
        return
    }

    pub accessor read_entry(read self) -> read int {
        if self.enabled { yield self.value }
    }

    pub accessor buffer(mut self) -> mut Array[u8, 2] {
        yield mut self.bytes
    }

    pub fn current(self) -> int { return self.value }
}
"#;

const CALLER: &str = r#"import .storage.{Slot}

@derive(Debug)
enum CountError { Refused(int, int) }

fn check_total(n: int, refuse: bool) -> void ! CountError {
    if refuse { fail .Refused(n, n + 90) }
}

fn update(mut slot: Slot, refuse: bool) -> void ! CountError {
    defer slot.mark(6)
    if let mut v = slot.entry() {
        defer { v = v * 10 + 3 }
        v += 1
        check_total(v, refuse)?
    } else {
        slot.mark(8)
    }
}

fn exercise() {
    var hit = Slot.new(true)
    update(mut hit, false) catch _ => { assert(false) }
    if let v = hit.read_entry() {
        assert(v == 23456)
        assert(hit.current() == v)
    } else { assert(false) }

    var failed = Slot.new(true)
    var caught = false
    update(mut failed, true) catch .Refused(n, witness) => {
        assert(n == 2 and witness == 92)
        assert(failed.current() == 23456)
        caught = true
    }
    assert(caught)

    var miss = Slot.new(false)
    update(mut miss, true) catch _ => { assert(false) }
    if let v = miss.read_entry() { assert(false) } else { assert(miss.current() == 186) }

    var empty = Slot.new(true)
    if let mut v = empty.empty() { assert(false) } else { assert(empty.current() == 19) }
    if let mut v = empty.whole() { v.mark(0) } else { assert(false) }
    assert(empty.current() == 190)
}

fn exercise_loop() {
    var slot = Slot.new(true)
    var retry = true
    let captured = for {
        defer slot.mark(6)
        if let mut v = slot.entry() {
            defer { v = v * 10 + 3 }
            v = 2
            if retry {
                retry = false
                continue
            }
            break v
        }
    }
    assert(captured == 2)
    assert(slot.current() == 258006)
}

fn main() { exercise(); exercise_loop() }
"#;

fn write(root: &Path, path: &str, source: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, source).unwrap();
}

fn package(storage: &str, caller: &str) -> TempDir {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    write(
        dir.path(),
        "vero.toml",
        "[package]\nname = 'slots'\nentry = 'src'\n",
    );
    write(dir.path(), "src/storage/slot.vro", storage);
    write(dir.path(), "src/main.vro", caller);
    dir
}

fn vero(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(root)
        .arg(args[0])
        .arg("--manifest")
        .arg(root.join("vero.toml"))
        .args(&args[1..])
        .output()
        .unwrap()
}

fn success(output: Output) -> String {
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn line(source: &str, phrase: &str) -> usize {
    source
        .lines()
        .position(|line| line.contains(phrase))
        .unwrap()
        + 1
}

fn reject(dir: &TempDir, code: &str, msg: &str, line: usize) -> Value {
    let output = vero(dir.path(), &["check", "--message-format", "json"]);
    assert!(!output.status.success(), "{output:?}");
    let diagnostic: Value =
        serde_json::from_slice(&output.stderr).unwrap_or_else(|e| panic!("{e}: {output:?}"));
    let class = if code == "V0501" {
        "unsupported"
    } else {
        "invalid_source"
    };
    assert_eq!(diagnostic["class"], class, "{diagnostic}");
    assert_eq!(diagnostic["code"], code, "{diagnostic}");
    assert_eq!(diagnostic["primary"]["line"], line, "{diagnostic}");
    assert!(
        diagnostic["message"].as_str().unwrap().contains(msg),
        "{diagnostic}"
    );
    diagnostic
}

#[test]
fn pending_cleanup_keeps_hit_miss_and_return_separate() {
    let dir = package(
        r#"pub struct C { n: int }
impl C {
    pub accessor maybe(mut self) -> mut int { if self.n > 0 { yield mut self.n } }
    pub accessor always value(mut self) -> mut int { yield mut self.n }
}"#,
        r#"import .storage.C
fn hit(mut c: C, take x: Text) {
    if let mut v = c.maybe() { let a = take x } else { let y = take x }
}
fn early(mut c: C, take x: Text, b: bool) {
    with mut v = c.value() { if b { let a = take x; return } }
    let y = take x
}
fn loan(mut c: C, take x: Text) {
    let text = x.str()
    if let mut v = c.maybe() { let a = take x } else { assert(text == "") }
}
fn main() {}"#,
    );
    success(vero(dir.path(), &["check"]));
}

const COUNTER: &str = r#"pub struct Counter { n: int }
impl Counter {
    pub fn new() -> Counter { return Counter { n: 1 } }
    pub fn mark(mut self, digit: int) { self.n = self.n * 10 + digit }
    pub accessor always read_value(self) -> read int { yield self.n }
    pub accessor always forwarded(mut self) -> mut int {
        with mut x = self.value() { yield mut x }
    }
    pub accessor always value(mut self) -> mut int {
        defer self.mark(5)
        yield mut self.n
        defer self.mark(4)
    }
}
"#;

#[test]
fn indexed_receiver_suspends_once_and_deferred_access_uses_the_final_index() {
    let caller = r#"import .storage.Counter
import std.collections.{List, Map}
import std.sync.{Arc, Mutex}
fn refuse() -> void ! int { fail 7 }
fn note(log: Arc[Mutex[TextBuilder]], msg: Str) {
    with m = log.inspect() {
        if let Some(g) = m.try_lock() {
            var guard = take g
            with mut out = guard.access() { print(msg, to: mut out) catch _ => assert(false) }
        }
    }
}
struct IndexOwner { i: int, log: Arc[Mutex[TextBuilder]] }
impl Drop for IndexOwner { fn drop(mut self) { note(self.log, "index") } }
fn index(mut count: int, log: Arc[Mutex[TextBuilder]]) -> IndexOwner { count += 1; return IndexOwner { i: 0, log: log.share() } }
fn update(mut records: List[Counter], mut count: int, log: Arc[Mutex[TextBuilder]]) -> void ! int {
    defer { records[0].mark(6); note(log, "outer") }
    with mut n = records[index(mut count, log).i].value() {
        defer { n = n * 10 + 3; note(log, "caller") }
        n += 1
        refuse()?
    }
}
fn late(mut records: List[Counter], mut maps: List[Map[int, int]], log: Arc[Mutex[TextBuilder]]) {
    var i = 0
    defer {
        with mut n = records[i].value() { n += 2 }
        if let mut v = maps[i].entry(3) { v += 4 } else { assert(false) }
        if let _v = maps[i].inspect(2) { assert(false) } else { note(log, "miss") }
    }
    i = 1
    records[i].mark(2)
    maps[i].insert(3, 5) catch _ => assert(false)
}
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => trap()
    var records = List.[Counter].new()
    records.push(Counter.new())?
    records.push(Counter.new())?
    var count = 0
    let Err(7) = update(mut records, mut count, log) else { assert(false); return }
    assert(count == 1)
    var maps = List.[Map[int, int]].new()
    maps.push(Map.[int, int].new())?
    maps.push(Map.[int, int].new())?
    late(mut records, mut maps, log)
    with n = records[0].read_value() { assert(n == 23456) }
    with n = records[1].read_value() { assert(n == 1445) }
    assert(maps[1].get(3) == Some(9))
    with m = log.inspect() {
        if let Some(g) = m.try_lock() {
            var guard = take g
            with out = guard.inspect() { print(out.str(), end: "") catch _ => assert(false) }
        }
    }
}
"#;
    let dir = package(COUNTER, caller);
    success(vero(dir.path(), &["check"]));
    assert_eq!(
        success(vero(dir.path(), &["run"])),
        "caller\nindex\nouter\nmiss\n"
    );
}

#[test]
fn yielded_receiver_forwards_only_its_own_loan_and_resumes_inside_out() {
    let storage = format!(
        r#"{SLOT}
impl Slot {{
    pub accessor always lend(mut self) -> mut Slot {{
        defer self.mark(6)
        yield mut self
    }}
    pub accessor nested(mut self) -> mut int {{
        with mut slot = self.lend() {{
            if let mut n = slot.entry() {{ yield mut n }}
        }}
    }}
}}
"#
    );
    let caller = r#"import .storage.Slot
fn refuse() -> void ! int { fail 7 }
fn update(mut slot: Slot) -> void ! int {
    if let mut n = slot.nested() {
        defer { n = n * 10 + 3 }
        n += 1
        refuse()?
    }
}
fn main() {
    var hit = Slot.new(true)
    let Err(7) = update(mut hit) else { assert(false); return }
    assert(hit.current() == 23456)
    if let mut parent = hit.whole() {
        if let n = parent.read_entry() { assert(parent.current() == n) }
        parent.mark(7)
    }
    assert(hit.current() == 234567)
    var miss = Slot.new(false)
    with mut parent = miss.lend() {
        if let mut n = parent.entry() { assert(false) } else { parent.mark(8) }
    }
    assert(miss.current() == 186)
}
"#;
    success(vero(package(&storage, caller).path(), &["run"]));
}

#[test]
fn nested_accessor_freezes_both_the_yielded_receiver_and_its_owner() {
    for access in [
        "parent.mark(1)",
        "assert(parent.current() == 1)",
        "slot.mark(1)",
        "defer { parent.mark(2) }",
    ] {
        let caller = format!(
            r#"import .storage.Slot
fn main() {{
    var slot = Slot.new(true)
    if let mut parent = slot.whole() {{
        if let mut n = parent.entry() {{
            n += 1
            {access}
        }}
    }}
}}
"#
        );
        reject(
            &package(SLOT, &caller),
            "V1004",
            "conflicts with a live loan",
            line(&caller, access),
        );
    }
}

#[test]
fn boxed_receiver_resumes_after_failure_and_preserves_disjoint_access() {
    let caller = r#"import .storage.Counter
struct Pair { left: Box[Counter], right: Box[Counter] }
fn refuse() -> void ! int { fail 7 }
fn update(mut pair: Pair) -> void ! int {
    with mut n = pair.left.forwarded() {
        defer { n = n * 10 + 3 }
        pair.right.mark(8)
        n += 1
        refuse()?
    }
}
fn main() {
    var pair = Pair { left: Box.new(Counter.new())?, right: Box.new(Counter.new())? }
    let Err(7) = update(mut pair) else { assert(false); return }
    with n = pair.left.read_value() { assert(n == 2345) }
    with n = pair.right.read_value() { assert(n == 18) }
    var rows = List.[Box[Counter]].new()
    rows.push(take pair.left)?
    with mut n = rows[0].value() { n = 6 }
    with n = rows[0].read_value() { assert(n == 645) }
}
"#;
    success(vero(package(COUNTER, caller).path(), &["run"]));
}

#[test]
fn boxed_receiver_keeps_the_owner_live_through_cleanup() {
    for access in [
        "slot = Box.new(Slot.new(false))?",
        "defer { slot.mark(1) }",
        "let moved = take slot",
    ] {
        let caller = format!(
            r#"import .storage.Slot
fn main() {{
    var slot = Box.new(Slot.new(true))?
    if let mut n = slot.entry() {{
        n += 1
        {access}
    }}
}}
"#
        );
        reject(
            &package(SLOT, &caller),
            "V1004",
            "conflicts with a live loan",
            line(&caller, access),
        );
    }
}

#[test]
fn indexed_receiver_checks_bounds_before_activation() {
    let caller = r#"import .storage.Counter
fn read(xs: Array[Counter, 1], i: int) {
    defer print("cleanup") catch _ => assert(false)
    with n = xs[i].read_value() { print(n) catch _ => assert(false) }
}
fn main() { read([Counter.new()], 1) }
"#;
    let dir = package(COUNTER, caller);
    success(vero(dir.path(), &["check"]));
    let out = vero(dir.path(), &["run"]);
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && out.stdout.is_empty(), "{out:?}");
    assert!(error.contains("index out of bounds"), "{error}");
}

#[test]
fn indexed_receiver_freezes_parent_through_body_and_deferred_cleanup() {
    for conflict in [
        "maps.push(Map.[int, int].new()) catch _ => assert(false)",
        "maps[j].insert(4, 1) catch _ => assert(false)",
        "let _ = maps[j].len()",
        "defer { if let mut other = maps[j].entry(3) { other += 1 } }",
    ] {
        let caller = format!(
            r#"import .storage.Counter
import std.collections.{{List, Map}}
fn bad(mut maps: List[Map[int, int]], i: int, j: int) {{
    if let mut v = maps[i].entry(3) {{
        {conflict}
        v += 1
    }}
}}
fn main() {{}}
"#
        );
        reject(
            &package(COUNTER, &caller),
            "V1004",
            "conflicts with a live loan",
            line(&caller, conflict),
        );
    }
    let caller = r#"import .storage.Counter
fn bad(mut records: Array[Counter, 2]) -> view [Counter] from records {
    defer { with mut n = records[0].value() { n += 1 } }
    return records[..]
}
fn main() {}
"#;
    reject(
        &package(COUNTER, caller),
        "V1004",
        "conflicts with a live loan",
        line(caller, "defer"),
    );
}

#[test]
fn replaced_descriptor_reaches_private_storage_after_both_cleanups() {
    let storage = r#"pub view struct Route {
    primary: Str,
    backup: Str,
}
impl Route {
    pub fn new(name: Str) -> Route from value name {
        return Route { primary: name, backup: "" }
    }
    pub accessor always target(mut self) -> mut Str {
        defer { self.backup = self.primary }
        yield mut self.primary
    }
    pub fn saved(self) -> Str from value self { return self.backup }
}
"#;
    let caller = r#"import .storage.Route
enum Stop { Done }
fn replace[T: Copy](mut dst: T <= value src, src: T) { dst = src }
fn change(mut route: Route <= value name, name: Str) -> ! Stop {
    with mut slot = route.target() {
        defer { replace(mut slot, name) }
        fail .Done
    }
}
fn main() {
    let owner = text("new")?
    var route = Route.new("old")
    change(mut route, owner.str()) catch _ => {}
    assert(route.saved() == "new")
    with mut slot = route.target() { slot = slot.slice(1..) }
    assert(route.saved() == "ew")
}
"#;
    let dir = package(storage, caller);
    success(vero(dir.path(), &["run"]));

    // Neither the caller nor its writeback contract names the field.
    let swapped = storage
        .replace("self.backup = self.primary", "self.primary = self.backup")
        .replace("yield mut self.primary", "yield mut self.backup")
        .replace("{ self.backup }", "{ self.primary }");
    write(dir.path(), "src/storage/slot.vro", &swapped);
    success(vero(dir.path(), &["run"]));

    let undeclared = caller.replace("Route <= value name", "Route");
    write(dir.path(), "src/main.vro", &undeclared);
    reject(&dir, "V1005", "undeclared", line(caller, "with mut slot"));

    let local = caller.replace(
        "defer { replace(mut slot, name) }",
        "let temp = text(name) catch _ => trap(); slot = temp.str()",
    );
    write(dir.path(), "src/main.vro", &local);
    reject(&dir, "V1004", "live loan", line(&local, "let temp"));

    let dangling = caller
        .replace(
            "change(mut route, owner.str())",
            "change(mut route, \"new\")",
        )
        .replace(
            "slot = slot.slice(1..)",
            "slot = owner.str(); slot = slot.slice(0..)",
        )
        .replace(
            "    assert(route.saved() == \"ew\")",
            "    drop(take owner); assert(route.saved() == \"new\")",
        );
    write(dir.path(), "src/main.vro", &dangling);
    reject(
        &dir,
        "V1004",
        "live loan",
        line(&dangling, "drop(take owner)"),
    );

    write(dir.path(), "src/main.vro", caller);
    let exclusive = storage.replace("primary: Str,", "primary: Str, scratch: view mut [u8],");
    write(dir.path(), "src/storage/slot.vro", &exclusive);
    reject(
        &dir,
        "V0501",
        "mutable accessors",
        line(storage, "pub accessor"),
    );
}

#[test]
fn descriptor_writeback_stays_in_the_granted_region() {
    let storage = r#"pub view struct Pair {
    pub left: Str,
    pub right: Str,
    region first { left }
    region second { right }
}
impl Pair {
    pub accessor always edit(mut(first) self) -> mut Str {
        yield mut self.left
    }
}
"#;
    let caller = r#"import .storage.Pair
fn main() {
    let owner = text("new")?
    var pair = Pair { left: "old", right: "fixed" }
    with mut item = pair.edit() { item = owner.str() }
    assert(pair.left == "new")
    drop(take owner)
    assert(pair.right == "fixed")
}
"#;
    let dir = package(storage, caller);
    success(vero(dir.path(), &["run"]));

    let retained = caller.replace("pair.right == \"fixed\"", "pair.left == \"new\"");
    write(dir.path(), "src/main.vro", &retained);
    reject(&dir, "V1004", "live loan", line(caller, "drop(take owner)"));

    write(dir.path(), "src/main.vro", caller);
    let cross = storage.replace(
        "yield mut self.left",
        "defer { self.right = self.left }; yield mut self.left",
    );
    write(dir.path(), "src/storage/slot.vro", &cross);
    reject(&dir, "V1003", "requires mut(second)", line(&cross, "defer"));
}

#[test]
fn replaced_span_reaches_the_indexed_receiver_not_just_its_descriptor() {
    let storage = r#"pub view struct Route {
    primary: view [u8],
    backup: view [u8],
}
impl Route {
    pub fn new(name: [u8]) -> Route from value name {
        return Route { primary: name, backup: b"" }
    }
    pub accessor always target(mut self) -> mut view [u8] {
        defer { self.backup = self.primary }
        yield mut self.primary
    }
    pub fn saved(self) -> view [u8] from value self { return self.backup }
}
"#;
    let caller = r#"import .storage.Route
fn main() {
    var bytes: Array[u8, 2] = [65, 66]
    var routes = [Route.new(b"old")]
    var entries = mut routes[..]
    with mut slot = entries[0].target() { slot = bytes[..] }
    assert(routes[0].saved()[1] == b'B')
}
"#;
    let dir = package(storage, caller);
    success(vero(dir.path(), &["run"]));
    let dangling = caller.replace("    assert", "    bytes[0] = 0\n    assert");
    write(dir.path(), "src/main.vro", &dangling);
    reject(&dir, "V1004", "live loan", line(&dangling, "bytes[0] ="));
}

#[test]
fn mutable_projection_borrows_only_the_independent_region_across_callbacks() {
    let storage = r#"pub view struct Page {
    pub bytes: view [u8],
    pub count: int,
    region stats { count }
    region data { bytes }
}
impl Page {
    pub accessor always hits(mut(stats) self) -> mut int {
        defer { self.count *= 2 }
        yield mut self.count
    }
    pub fn size(read(data) self) -> int { return self.bytes.len() }
}
"#;
    let caller = r#"import .storage.Page
enum Stop { Done }
fn apply[T](mut slot: T, edit: (mut T) -> void) { edit(mut slot) }
fn update(mut page: Page) -> ! Stop {
    with mut n = page.hits() {
        defer { n += 1 }
        apply(mut n, |mut value| { value += page.size() })
        fail .Done
    }
}
fn main() {
    var bytes: Array[u8, 2] = [65, 66]
    var page = Page { bytes: bytes[..], count: 0 }
    update(mut page) catch _ => {}
    assert(page.count == 6)
    with mut n = page.hits() {
        page.bytes = b""
        bytes[0] = 0
        n += 1
    }
    assert(page.count == 14)
}
"#;
    let dir = package(storage, caller);
    success(vero(dir.path(), &["run"]));

    let retained = caller.replace("page.bytes = b\"\"", "assert(page.bytes.len() == 2)");
    write(dir.path(), "src/main.vro", &retained);
    reject(&dir, "V1004", "live loan", line(caller, "bytes[0] = 0"));

    let conflict = caller.replace("page.size()", "page.count");
    write(dir.path(), "src/main.vro", &conflict);
    reject(
        &dir,
        "V1004",
        "live loan on region stats",
        line(caller, "page.size()"),
    );

    write(dir.path(), "src/main.vro", caller);
    let cleanup = storage.replace("self.count *= 2", "self.bytes = b\"\"");
    write(dir.path(), "src/storage/slot.vro", &cleanup);
    reject(&dir, "V1003", "requires mut(data)", line(storage, "defer"));

    let expanded = storage
        .replace("pub count: int,", "pub count: int, hidden: Str,")
        .replace("stats { count }", "stats { count, hidden }");
    write(dir.path(), "src/storage/slot.vro", &expanded);
    reject(
        &dir,
        "V0501",
        "view-bearing receiver grants",
        line(storage, "pub accessor"),
    );
}

#[test]
fn read_accessor_through_a_pattern_keeps_the_original_list_borrowed() {
    let storage = r#"pub enum Item { Saved(Shared[Text]), Empty }
pub fn make() -> Item ! AllocationError { return .Saved(Shared.new(text("abc")?)?) }"#;
    let caller = r#"import .storage.{Item, make}
fn main() {
    var items = List.[Item].new()
    items.push(make()?)?
    let .Saved(owner) = items[0] else { trap() }
    var saved: Str = ""
    with s = owner.inspect() {
        print(s)?
    }
    items.clear()
}"#;
    let dir = package(storage, caller);
    assert_eq!(success(vero(dir.path(), &["run"])), "abc\n");

    for operation in ["items.clear(); print(s)?", "print(s)?; items.clear()"] {
        let conflict = caller.replace("print(s)?", operation);
        write(dir.path(), "src/main.vro", &conflict);
        reject(&dir, "V1004", "live loan", line(&conflict, operation));
    }
    let escape = caller
        .replace("print(s)?", "saved = s.str()")
        .replace("items.clear()", "print(saved)?");
    write(dir.path(), "src/main.vro", &escape);
    reject(
        &dir,
        "V1005",
        "view of a yielded place",
        line(&escape, "saved = s.str()"),
    );
}

#[test]
fn imported_read_accessors_scope_every_view_in_the_yielded_value() {
    let storage = r#"pub view struct Field[T] { pub value: T }

impl[T] Field[T] {
    pub accessor always inspect(self) -> read T { yield self.value }
}

pub view struct Page {
    pub payload: view [u8],
    pub label: Str,
}
impl Page {
    pub accessor name(self) -> read Str {
        if not self.label.is_empty() { yield self.label }
    }
    pub fn bytes(self) -> view [u8] from value self.payload { return self.payload }
}
"#;
    let caller = r#"import .storage.{Field, Page}
fn snapshot[T: Display](field: Field[T]) -> Text ! AllocationError {
    with value = field.inspect() { return text(value)? }
}
fn main() {
    var bytes: Array[u8, 2] = [65, 66]
    let owner = text("head")?
    let field = Field.[Page] { value: Page { payload: bytes[..], label: owner.str() } }
    with page = field.inspect() {
        let payload = page.bytes()
        assert(payload[0] == b'A')
        if let name = page.name() { print(name)? } else { assert(false) }
    }
    let saved = snapshot(Field.[Str] { value: owner.str() })?
    drop(take owner)
    bytes[0] = 0
    assert(saved.str() == "head")
}
"#;
    let dir = package(storage, caller);
    assert_eq!(success(vero(dir.path(), &["run"])), "head\n");

    for body in [
        r#"fn escape[T: Copy](field: Field[T]) -> T from value field {
    return with item = field.inspect() { item }
}"#,
        r#"fn escape(page: Page) -> Str from page {
    return if let name = page.name() { name } else { "" }
}"#,
        r#"fn escape[T: Copy](field: Field[T]) -> T from value field {
    with item = field.inspect() { return item }
}"#,
        r#"fn escape(field: Field[Page]) -> view [u8] from field {
    with page = field.inspect() { return page.bytes() }
}"#,
        r#"fn escape(field: Field[view [Str]]) -> Str from field {
    with item = field.inspect() { let copy = item; return copy[0] }
}"#,
        r#"fn escape(page: Page) -> ! Str from page {
    if let name = page.name() { fail name }
}"#,
    ] {
        let program = format!("import .storage.{{Field, Page}}\n{body}\nfn main() {{}}\n");
        write(dir.path(), "src/main.vro", &program);
        reject(&dir, "V1005", "view of a yielded place", 3);
    }

    let retained = r#"import .storage.Page
fn escape(page: Page) {
    var saved = ""
    if let name = page.name() { saved = name }
    assert(saved.len() == 1)
}
fn main() {}
"#;
    write(dir.path(), "src/main.vro", retained);
    reject(&dir, "V1005", "view of a yielded place", 4);

    let conflict = caller.replace(
        "let payload = page.bytes()",
        "drop(take owner); let payload = page.bytes()",
    );
    write(dir.path(), "src/main.vro", &conflict);
    reject(
        &dir,
        "V1004",
        "live loan",
        line(&conflict, "drop(take owner)"),
    );

    write(dir.path(), "src/main.vro", caller);
    let mutable = storage.replace(
        "inspect(self) -> read T { yield self.value",
        "inspect(mut self) -> mut T { yield mut self.value",
    );
    write(dir.path(), "src/storage/slot.vro", &mutable);
    reject(
        &dir,
        "V0501",
        "mutable accessors with view-bearing",
        line(&mutable, "pub accessor always"),
    );
}

#[test]
fn projection_results_cross_cleanup_without_extending_the_loan() {
    let storage = format!(
        r#"{COUNTER}
impl Counter {{
    pub accessor peek(self, enabled: bool) -> read int {{
        if enabled {{ yield self.n }}
    }}
    pub accessor always checked(mut self, deny: bool) -> mut int ! Text {{
        if deny {{ fail text("closed") catch _ => trap() }}
        with mut n = self.value() {{ yield mut n }}
    }}
}}
pub fn pass[T](c: Counter, take x: T) -> T from value x {{
    return with n = c.read_value() {{ take x }}
}}
"#
    );
    let caller = r#"import .storage.{Counter, pass}
fn change(mut c: Counter, early: bool) -> int ! Text {
    let old = with mut n = c.checked(false) {
        defer { n = n * 10 + 3 }
        if early { return n }
        n += 1
        n
    }?
    return old + 10
}
fn main() {
    var c = Counter.new()
    assert(change(mut c, false) == Ok(12))
    let saved = with v = c.read_value() { text(f"saved={v}")? }
    assert(change(mut c, true) == Ok(2345))
    assert(saved.str() == "saved=2345")
    assert(pass(c, take saved).str() == "saved=2345")
    pass(c, ())
    let x = if let n = c.peek(true) { Some(n) } else { None }
    assert(x == Some(2345345))
    let y = if let n = c.peek(false) { None } else { Some(7u8) }
    assert(y == Some(7u8))
    let z = if let n = c.peek(false) { trap(); } else { 9 }
    assert(z == 9)
    let denied: u8 = with mut n = c.checked(true) { 1 } catch e => {
        assert(e.str() == "closed")
        2u8
    }
    assert(denied == 2u8)
    let skipped: int = with mut n = c.checked(true) { trap(); } catch _ => 4
    assert(skipped == 4)
    var d = Counter.new()
    let nested = with mut m = d.value() { with n = c.read_value() { m + n } }
    assert(nested == 2345346)
}
"#;
    let dir = package(&storage, caller);
    for opt in ["0", "2"] {
        success(vero(dir.path(), &["run", "--opt", opt]));
    }
    let forwarded = format!(
        r#"{storage}
impl Counter {{
    pub accessor always bad(mut self, flag: bool) -> mut int {{
        with mut n = self.value() {{
            if flag {{ yield mut n; return }}
            1
        }};
        yield mut self.n
    }}
}}
"#
    );
    write(dir.path(), "src/storage/slot.vro", &forwarded);
    reject(
        &dir,
        "V0501",
        "yield outside a structured accessor block",
        line(&forwarded, "if flag"),
    );
}

#[test]
fn fallible_projection_separates_acquisition_from_caller_exits() {
    let storage = format!(
        r#"{COUNTER}
@derive(Debug)
pub enum OpenError {{ Denied(Text) }}
impl Counter {{
    pub accessor always open(mut self, bad: bool) -> mut int ! Text {{
        defer self.mark(6)
        if bad {{ fail text("closed") catch _ => trap() }}
        with mut v = self.value() {{ yield mut v }}
    }}
    pub accessor always checked(mut self, bad: bool) -> mut int ! OpenError {{
        with mut v = self.open(bad) {{ yield mut v }} catch e => fail .Denied(take e)
    }}
}}
"#
    );
    let caller = r#"import .storage.Counter
fn update(mut c: Counter) -> ! int {
    with mut n = c.checked(false) {
        defer { n = n * 10 + 3 }
        n += 1
        fail 7
    } catch _ => fail 8
}
fn main() {
    var a = Counter.new()
    with mut n = a.checked(true) { trap() } catch .Denied(e) => {
        assert(e.str() == "closed")
        with v = a.read_value() { assert(v == 16) }
    }
    var b = Counter.new()
    let Err(7) = update(mut b) else { trap() }
    with v = b.read_value() { assert(v == 23456) }
    var c = Counter.new()
    with mut n = c.checked(false) { n += 1 }?
    with v = c.read_value() { assert(v == 2456) }
}
"#;
    let dir = package(&storage, caller);
    success(vero(dir.path(), &["run"]));
    let api = success(vero(dir.path(), &["inspect", "src/storage", "--api"]));
    assert!(
        api.contains("accessor always Counter.checked(mut self, bad: bool) -> mut int ! OpenError"),
        "{api}"
    );
    let ignored = caller.replace("n += 1 }?", "n += 1 }");
    write(dir.path(), "src/main.vro", &ignored);
    reject(
        &dir,
        "V1010",
        "Result must be used",
        line(&ignored, "c.checked(false) { n"),
    );
}

#[test]
fn fallible_accessors_cannot_skip_success_fail_after_yield_or_lend_an_error() {
    for (decl, body, code, message, site) in [
        (
            "always open(mut self) -> mut int ! int",
            "return",
            "V1010",
            "exits without yielding",
            "return",
        ),
        (
            "always open(mut self) -> mut int ! int",
            "yield mut self.n; fail 1",
            "V0501",
            "resumption other than cleanup",
            "fail 1",
        ),
        (
            "open(mut self) -> mut int ! int",
            "fail 1",
            "V1010",
            "must use accessor always",
            "accessor open",
        ),
        (
            "always open(self) -> read int ! Str",
            "fail self.label.str()",
            "V1010",
            "error cannot carry a view",
            "accessor always",
        ),
    ] {
        let storage = format!(
            "pub struct Slot {{ n: int, label: Text }}\nimpl Slot {{\n    pub accessor {decl} {{\n        {body}\n    }}\n}}"
        );
        let dir = package(&storage, "import .storage.Slot\nfn main() {}");
        reject(&dir, code, message, line(&storage, site));
    }
}

#[test]
fn guaranteed_projection_preserves_transfers_and_publishes_its_contract() {
    let caller = r#"import .storage.Counter
fn get(c: Counter) -> int { with v = c.read_value() { return v } }
fn check(refuse: bool) -> void ! int { if refuse { fail 7 } }
fn update(mut c: Counter, refuse: bool) -> void ! int {
    defer c.mark(6)
    with mut n = c.forwarded() {
        defer { n = n * 10 + 3 }
        n += 1
        check(refuse)?
    }
}
fn main() {
    var a = Counter.new()
    update(mut a, false) catch _ => { assert(false) }
    assert(get(a) == 23456)
    var b = Counter.new()
    let Err(7) = update(mut b, true) else { assert(false); return }
    assert(get(b) == 23456)
}
"#;
    let dir = package(COUNTER, caller);
    let root = dir.path();
    success(vero(root, &["check"]));
    let api: Value =
        serde_json::from_str(&success(vero(root, &["inspect", "src/storage", "--api"]))).unwrap();
    let contract = api["declarations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["name"] == "Counter.forwarded")
        .unwrap();
    assert_eq!(contract["yield"]["always"], true);
    assert_eq!(
        contract["signature"],
        "pub accessor always Counter.forwarded(mut self) -> mut int"
    );
    success(vero(root, &["run"]));

    // Identical implementation, weaker published guarantee.
    write(
        root,
        "src/storage/slot.vro",
        &COUNTER.replace("always forwarded", "forwarded"),
    );
    reject(&dir, "V1010", "can skip", line(caller, "c.forwarded()"));
}

#[test]
fn guaranteed_bindings_preserve_contextual_names_and_loop_exits() {
    let source = r#"pub struct Count { n: int }
impl Count {
    pub fn new() -> Count { return Count { n: 0 } }
    pub accessor always next(mut self) -> mut int {
        if self.n == 0 { yield mut self.n; return }
        yield mut self.n
    }
    pub accessor always(self) -> read int { yield self.n }
}"#;
    let caller = r#"import .storage.Count
fn main() {
    var c = Count.new()
    for i in 0..4 {
        with mut n = c.next() {
            defer { n += 10 }
            if i == 0 { continue }
            n += 1
            if i == 2 { break }
        }
    }
    let with = 32
    if let always = c.always() { assert(always == with) } else { assert(false) }
}"#;
    let dir = package(source, caller);
    success(vero(dir.path(), &["run"]));
}

#[test]
fn guarded_match_resumes_only_the_selected_arm_before_dropping_its_binding() {
    let storage = r#"import std.sync.{Arc, Mutex}
pub fn note(log: Arc[Mutex[TextBuilder]], msg: Str) {
    with m = log.inspect() {
        if let Some(g) = m.try_lock() {
            var guard = take g
            with mut out = guard.access() { print(msg, to: mut out) catch _ => assert(false) }
        }
    }
}
pub struct Pair { left: int, right: int }
struct Choice { left: bool, log: Arc[Mutex[TextBuilder]] }
impl Drop for Choice { fn drop(mut self) { note(self.log, "drop") } }
impl Pair {
    pub fn new() -> Pair { return Pair { left: 1, right: 2 } }
    pub fn values(self) -> (int, int) { return (self.left, self.right) }
    pub accessor choose(mut self, side: Option[bool]) -> mut int {
        match side {
            Some(true) => { yield mut self.left; return },
            Some(false) => {},
            None => { return },
        }
        yield mut self.right
    }
    pub accessor always select(mut self, side: Option[bool], log: Arc[Mutex[TextBuilder]]) -> mut int {
        defer { note(log, "outer") }
        let choice = match side {
            Some(left) => Some(Choice { left: left, log: log.share() }),
            None => None,
        }
        match take choice {
            Some(c) if c.left => {
                defer { note(log, "left") }
                yield mut self.left
            },
            Some(c) => {
                yield mut self.right
                defer { assert(not c.left); note(log, "right") }
            },
            None => { yield mut self.left },
        }
    }
}
"#;
    let caller = r#"import .storage.{Pair, note}
import std.sync.{Arc, Mutex}
fn update(mut pair: Pair, side: Option[bool], log: Arc[Mutex[TextBuilder]]) {
    with mut n = pair.select(side, log) {
        defer { note(log, "caller") }
        n += 10
        return
    }
}
fn main() {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => trap()
    var pair = Pair.new()
    update(mut pair, Some(true), log)
    update(mut pair, Some(false), log)
    update(mut pair, None, log)
    assert(pair.values() == (21, 12))
    if let mut n = pair.choose(Some(true)) { n += 1 }
    if let mut n = pair.choose(Some(false)) { n += 2 }
    if let mut n = pair.choose(None) { assert(false) } else { assert(pair.values() == (22, 14)) }
    with m = log.inspect() {
        if let Some(g) = m.try_lock() {
            var guard = take g
            with out = guard.inspect() { print(out.str(), end: "") catch _ => assert(false) }
        }
    }
}
"#;
    assert_eq!(
        success(vero(package(storage, caller).path(), &["run"])),
        "caller\nleft\ndrop\nouter\ncaller\nright\ndrop\nouter\ncaller\nouter\n"
    );
}

#[test]
fn every_normal_exit_must_cross_a_yield() {
    for body in [
        "if self.n > 0 { yield mut self.n }",
        "if self.n == 0 { return }; yield mut self.n",
        "let x = if self.n > 0 { return } else { 1 }; yield mut self.n",
        "for i in 0..self.n { yield mut self.n; return }",
        "if let mut n = self.maybe() { yield mut n }",
        "match self.n { 0 => { yield mut self.n }, _ => { return } }",
    ] {
        let source = format!(
            "pub struct S {{ n: int }}\nimpl S {{\n    accessor maybe(mut self) -> mut int {{ if self.n > 0 {{ yield mut self.n }} }}\n    accessor always value(mut self) -> mut int {{ {body} }}\n}}"
        );
        let dir = package(&source, "import .storage.S\nfn main() {}");
        reject(&dir, "V1010", "exits without yielding", 4);
    }
}

#[test]
fn projection_syntax_must_match_the_published_guarantee() {
    for (body, code, message) in [
        (
            "if let mut n = c.value() { n += 1 }",
            "V1010",
            "always yields",
        ),
        (
            "with n = c.value() { assert(n == 1) }",
            "V1010",
            "binding intent",
        ),
        (
            "with n = Counter.new() {}",
            "V1010",
            "requires an accessor call",
        ),
        (
            "with mut n = c.value() { c.mark(1); n += 1 }",
            "V1004",
            "conflicts with a live loan",
        ),
    ] {
        let caller = format!(
            "import .storage.Counter\nfn main() {{\n    var c = Counter.new()\n    {body}\n}}"
        );
        let dir = package(COUNTER, &caller);
        reject(&dir, code, message, 4);
    }
}

#[test]
fn cross_module_slot_runs_and_exposes_only_its_checked_contract() {
    let dir = package(SLOT, CALLER);
    let root = dir.path();
    write(
        root,
        "src/accessors_test.vro",
        "test \"projection cleanup\" { exercise(); exercise_loop() }\n",
    );
    success(vero(root, &["check"]));
    let api: Value =
        serde_json::from_str(&success(vero(root, &["inspect", "src/storage", "--api"]))).unwrap();
    let declarations = api["declarations"].as_array().unwrap();
    let slot = declarations.iter().find(|d| d["name"] == "Slot").unwrap();
    assert_eq!(slot["fields"], serde_json::json!([]));
    for (accessor, intent) in [("Slot.entry", "mut"), ("Slot.read_entry", "read")] {
        let contract = declarations.iter().find(|d| d["name"] == accessor).unwrap();
        assert_eq!(contract["kind"], "accessor");
        assert_eq!(
            contract["receiver"],
            serde_json::json!({"intent": intent, "footprint": "whole"})
        );
        assert_eq!(
            contract["yield"],
            serde_json::json!({"intent": intent, "type": "int", "always": false})
        );
    }
    let call_line = line(CALLER, "slot.entry()");
    let method_col = CALLER
        .lines()
        .nth(call_line - 1)
        .unwrap()
        .find("entry()")
        .unwrap()
        + 1;
    let site = format!("{call_line}:{method_col}");
    let operation: Value = serde_json::from_str(&success(vero(
        root,
        &["inspect", "src/main.vro", "--at", &site, "--json"],
    )))
    .unwrap();
    assert_eq!(operation["call"], "entry");
    assert_eq!(operation["arguments"], serde_json::json!(["mut"]));
    success(vero(root, &["build", "-o", "slot-app"]));
    assert!(root.join("slot-app").is_file());
    success(vero(root, &["build", "src/storage", "-o", "slot-lib"]));
    assert!(root.join("slot-lib").is_file());
    success(vero(root, &["run"]));
    success(vero(root, &["test"]));
}

#[test]
fn scoped_callback_mutates_the_yielded_alias_in_place() {
    let caller = r#"import .storage.{Slot}
fn visit_twice(visit: () -> void) { visit(); visit() }
fn main() {
    var slot = Slot.new(true)
    if let mut value = slot.entry() {
        visit_twice(|| { value += 2 })
        assert(value == 5)
    } else { assert(false) }
    assert(slot.current() == 545)
}
"#;
    let dir = package(SLOT, caller);
    success(vero(dir.path(), &["run"]));

    let caller = caller.replace(
        "visit_twice(|| { value += 2 })",
        "visit_twice(|| { value += slot.current() })",
    );
    let diagnostic = reject(
        &package(SLOT, &caller),
        "V1004",
        "conflicts with a live loan",
        line(&caller, "visit_twice(||"),
    );
    assert_eq!(diagnostic["related"][0]["line"], line(&caller, "if let"));
}

#[test]
fn whole_receiver_loans_reject_overlapping_access() {
    for (call, access, pattern) in [
        ("entry", "assert(slot.current() == 1)", "mut v"),
        ("read_entry", "slot.mark(0)", "v"),
    ] {
        let source = format!(
            "import .storage.{{Slot}}\nfn main() {{\n    var slot = Slot.new(true)\n    if let {pattern} = slot.{call}() {{\n        {access}\n        assert(v == 1)\n    }}\n}}\n"
        );
        let dir = package(SLOT, &source);
        let diagnostic = reject(
            &dir,
            "V1004",
            "conflicts with a live loan",
            line(&source, access),
        );
        assert_eq!(diagnostic["related"][0]["line"], line(&source, "if let"));
    }

    let caller = r#"import .storage.{Slot}
fn main() {
    var slot = Slot.new(true)
    if let mut bytes = slot.buffer() {
        bytes = [4, 5]
        let child = bytes[..]
        bytes[0] = 6
        assert(child[0] == 4)
    }
}
"#;
    let diagnostic = reject(
        &package(SLOT, caller),
        "V1004",
        "conflicts with a live loan",
        line(caller, "bytes[0] = 6"),
    );
    assert_eq!(diagnostic["related"][0]["line"], line(caller, "let child"));
}

#[test]
fn checker_rejects_bad_yields_and_non_cleanup_resumption() {
    let caller = "import .storage.{Slot}\nfn main() { let slot = Slot.new(true) }\n";
    let original = "    pub accessor buffer(mut self) -> mut Array[u8, 2] {\n        yield mut self.bytes\n    }";
    for (header, body, site, code, message) in [
        (
            "mut self",
            "var other = 0\n        yield mut other",
            "yield mut other",
            "V1010",
            "direct place in the receiver footprint",
        ),
        (
            "mut self, mut other: Slot",
            "if let mut parent = other.whole() {\n            if let mut child = parent.entry() { yield mut child }\n        }",
            "yield mut child",
            "V1010",
            "direct place in the receiver footprint",
        ),
        (
            "read self",
            "yield mut self.value",
            "pub accessor buffer",
            "V1010",
            "requires a mut receiver footprint",
        ),
        (
            "mut self",
            "yield (self.value)",
            "yield (self.value)",
            "V1010",
            "yield intent does not match",
        ),
        (
            "mut self",
            "yield mut self.value\n        yield mut (self.value)",
            "yield mut (self.value)",
            "V1010",
            "yield a second time",
        ),
        (
            "mut self",
            "match self.enabled { true => {}, false => { yield mut self.value } }\n        yield mut (self.value)",
            "yield mut (self.value)",
            "V1010",
            "yield a second time",
        ),
        (
            "mut self",
            "match self.enabled { true if { yield mut self.value; true } => {}, _ => {} }",
            "true if { yield",
            "V0501",
            "yield outside a structured accessor block",
        ),
        (
            "mut self",
            "for { yield mut self.value }",
            "for { yield",
            "V0501",
            "yield outside a structured accessor block",
        ),
        (
            "mut self",
            "yield mut self.value\n        self.mark(7)",
            "self.mark(7)",
            "V0501",
            "resumption other than cleanup",
        ),
    ] {
        let storage = SLOT.replace(
            original,
            &format!("    pub accessor buffer({header}) -> mut int {{\n        {body}\n    }}"),
        );
        let diagnostic = reject(
            &package(&storage, caller),
            code,
            message,
            line(&storage, site),
        );
        if site == "yield mut (self.value)" {
            assert_eq!(diagnostic["related"][0]["line"], line(&storage, site) - 1);
        }
    }
}

#[test]
fn requires_a_lexical_continuation_and_read_bindings_stay_read_only() {
    for (body, site, code, msg) in [
        (
            "slot.entry()",
            "slot.entry()",
            "V1010",
            "must be invoked by a yielding if let",
        ),
        (
            "if let v = slot.read_entry() { v = 0 }",
            "v = 0",
            "V1003",
            "immutable place",
        ),
    ] {
        let caller = format!(
            "import .storage.{{Slot}}\nfn main() {{\n    var slot = Slot.new(true)\n    {body}\n}}\n"
        );
        reject(&package(SLOT, &caller), code, msg, line(&caller, site));
    }
}

#[test]
fn yielded_backing_cannot_escape_even_when_receiver_is_a_declared_origin() {
    let caller = r#"import .storage.{Slot}
fn leak(mut slot: Slot) -> view [u8] from slot {
    if let mut bytes = slot.buffer() {
        return bytes[..]
    }
    return b""
}
fn main() {}
"#;
    let diagnostic = reject(
        &package(SLOT, caller),
        "V1005",
        "yielded place would escape",
        line(caller, "return bytes[..]"),
    );
    assert_eq!(diagnostic["related"][0]["line"], line(caller, "if let"));

    let caller = r#"import .storage.{Slot}
fn reject(bytes: [u8]) -> void ! view [u8] from bytes { fail bytes }
fn leak(mut slot: Slot) -> void ! view [u8] from slot {
    if let mut bytes = slot.buffer() {
        reject(bytes)?
    }
}
fn main() {}
"#;
    let diagnostic = reject(
        &package(SLOT, caller),
        "V1005",
        "yielded place would escape",
        line(caller, "reject(bytes)?"),
    );
    assert_eq!(diagnostic["related"][0]["line"], line(caller, "if let"));

    for body in [
        "if let mut bytes = slot.buffer() { escaped = bytes[..] }",
        "if let mut parent = slot.whole() {
            if let mut bytes = parent.buffer() { escaped = bytes[..] }
            assert(escaped.len() == 2)
        }",
    ] {
        let caller = format!(
            r#"import .storage.Slot
fn main() {{
    var slot = Slot.new(true)
    var escaped: view [u8] = b""
    {body}
    assert(escaped.len() == 2)
}}
"#
        );
        reject(
            &package(SLOT, &caller),
            "V1005",
            "yielded place would escape",
            line(&caller, "escaped = bytes[..]"),
        );
    }
}

#[test]
fn span_inspect_and_mut_span_entry_accessors_enforce_bounds_and_loans() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(
        dir.path().join("main.vro"),
        r#"
import std.collections.List

struct Unit {}

enum Err { Stop }

fn update(mut xs: List[Text], i: int, suffix: Str) -> bool ! Err {
    var sp = mut xs[..]
    if let mut slot = sp.entry(i) {
        if suffix == "bad" {
            fail .Stop
        }
        slot = text(suffix) catch _ => trap()
        return true
    }
    return false
}

fn read_len(sp: [Text], i: int) -> int {
    var out = -2
    if let item = sp.inspect(i) {
        out = item.len()
    } else {
        out = -1
    }
    return out
}

fn main() {
    var xs = List.[Text].new()
    xs.push(text("alpha")?)?
    xs.push(text("beta")?)?
    let sp = xs[..]
    assert(read_len(sp, 0) == 5)
    assert(read_len(sp, 1) == 4)
    assert(read_len(sp, -1) == -1)
    assert(read_len(sp, 2) == -1)

    var ms = mut xs[..]
    if let item = ms.inspect(1) {
        assert(item.str() == "beta")
    } else {
        assert(false)
    }

    let Ok(hit) = update(mut xs, 1, "gamma") else {
        assert(false)
        return
    }
    assert(hit and xs[1].str() == "gamma")
    let Ok(miss) = update(mut xs, 5, "delta") else {
        assert(false)
        return
    }
    assert(not miss)
    let Err(.Stop) = update(mut xs, 0, "bad") else {
        assert(false)
        return
    }
    assert(xs[0].str() == "alpha")

    var units = List.[Unit].new()
    units.push(Unit {})?
    units.push(Unit {})?
    let usp = units[..]
    var hits = 0
    if let _u = usp.inspect(1) { hits += 1 }
    if let _u = usp.inspect(2) { hits += 10 }
    if let _u = usp.inspect(-1) { hits += 100 }
    assert(hits == 1)
}
"#,
    )
    .unwrap();
    let run = Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(dir.path())
        .args(["run", "main.vro"])
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );

    for (source, code, msg, site) in [
        (
            "fn main() {\n    var xs = [text(\"a\")?, text(\"b\")?]\n    let sp = xs[..]\n    if let item = sp.inspect(0) {\n        xs[0] = text(\"freed\")?\n        assert(item.str() == \"a\")\n    }\n}\n",
            "V1004",
            "conflicts with a live loan",
            "xs[0] = text(\"freed\")?",
        ),
        (
            "fn main() {\n    var xs = [text(\"a\")?, text(\"b\")?]\n    var sp = mut xs[..]\n    if let mut item = sp.entry(0) {\n        let _ = xs[1].len()\n        item = text(\"c\")?\n    }\n}\n",
            "V1004",
            "conflicts with a live loan",
            "let _ = xs[1].len()",
        ),
        (
            "fn bad(sp: [Text]) -> Str? from sp {\n    if let item = sp.inspect(0) {\n        return Some(item.str())\n    }\n    return None\n}\nfn main() {}\n",
            "V1005",
            "yielded place would escape",
            "return Some(item.str())",
        ),
        (
            "fn main() {\n    var xs = [text(\"a\")?]\n    let sp = xs[..]\n    if let mut item = sp.inspect(0) {\n        item = text(\"b\")?\n    }\n}\n",
            "V1010",
            "projection binding intent",
            "if let mut item",
        ),
        (
            "fn main() {\n    let xs = [text(\"a\")?]\n    let sp = xs[..]\n    if let mut item = sp.entry(0) {\n        item = text(\"b\")?\n    }\n}\n",
            "V1010",
            "unknown method entry",
            "sp.entry(0)",
        ),
        (
            "fn main() {\n    var xs = [text(\"a\")?]\n    var sp = mut xs[..]\n    if let mut item = sp.entry(0) {\n        drop(take item)\n    }\n}\n",
            "V1002",
            "cannot move out of a borrowed pattern binding",
            "drop(take item)",
        ),
        (
            "fn main() {\n    let xs = [text(\"a\")?]\n    let sp = xs[..]\n    with item = sp.inspect(0) {\n        assert(item.len() == 1)\n    }\n}\n",
            "V1010",
            "accessor can skip the body; use if let",
            "sp.inspect(0)",
        ),
    ] {
        let dir = TempDir::new(&std::env::temp_dir()).unwrap();
        fs::write(dir.path().join("main.vro"), source).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(dir.path())
            .args(["check", "main.vro", "--message-format", "json"])
            .output()
            .unwrap();
        assert!(!out.status.success(), "accepted:\n{source}");
        let diag: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(diag["code"], code, "{diag}");
        assert!(
            diag["message"].as_str().unwrap_or("").contains(msg),
            "{msg}: {diag}"
        );
        assert_eq!(diag["primary"]["line"], line(source, site), "{diag}");
    }
}
