use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use vero::util::TempDir;

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn vero(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(root)
        .args(args)
        .output()
        .unwrap()
}

fn success(output: Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn map_and_set_compact_under_sustained_churn() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    write(
        dir.path(),
        "main.vro",
        r#"
fn main() {
    var map = Map.[int, int].with_capacity(4096)?
    var set = Set.[int].with_capacity(4096)?
    let initial = map.capacity()
    assert(initial >= 4096 and initial == set.capacity())
    for i in 0..200000 {
        map.insert(i, i + 1)?
        assert(set.insert(i)?)
        if i >= 512 {
            assert(map.remove(i - 512) == Some(i - 511))
            assert(set.remove(i - 512) == Some(i - 512))
        }
        assert(map.capacity() == initial and set.capacity() == initial)
        assert(map.len() == set.len() and map.len() <= 512)
        assert(not map.contains(i + 1) and not set.contains(i + 1))
    }
    assert(map.len() == 512)
    var expected = 199488
    for (k, v) in map {
        assert(k == expected and v == expected + 1)
        expected += 1
    }
    assert(expected == 200000)
    for i in 0..200000 {
        if i < 199488 {
            assert(map.get(i) == None and not set.contains(i))
        } else {
            assert(map.get(i) == Some(i + 1) and set.contains(i))
        }
    }
    # Retain still retires via tombstones; verify same-size compaction and
    # subsequent backward-shift removes across tombstones preserve capacity and entries.
    var retained = Map.[int, int].with_capacity(64)?
    let retained_initial = retained.capacity()
    var compactions = 0
    for round in 0..40 {
        let base = round * 32
        for j in 0..32 {
            let before = retained.capacity()
            retained.insert(base + j, base + j + 1)?
            if retained.capacity() > before + 1 {
                assert(retained.capacity() == retained_initial)
                compactions += 1
            }
        }
        retained.retain(|k, _| k >= base + 24)
        assert(retained.remove(base + 24) == Some(base + 25))
        assert(retained.capacity() <= retained_initial and retained.len() == 7)
        for j in 25..32 {
            assert(retained.get(base + j) == Some(base + j + 1))
        }
    }
    assert(compactions > 0)
    map.reserve(10000)?
    set.reserve(10000)?
    assert(map.capacity() >= 10512 and set.capacity() >= 10512)
    for i in 199488..200000 {
        assert(map.get(i) == Some(i + 1) and not set.insert(i)?)
    }
}
"#,
    );
    success(vero(dir.path(), &["run", "main.vro"]));
}

#[test]
fn capacity_contract_for_owning_collections() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let mut source = String::from("import std.collections.Deque\nstruct Row { value: Text }\n");
    let mut traps = source.clone();
    for (i, owner) in [
        "List.[Text]",
        "Map.[int, Text]",
        "Set.[Text]",
        "Deque.[Text]",
        "Table.[Row]",
        "Pool.[Text]",
    ]
    .iter()
    .enumerate()
    {
        source.push_str(&format!(
            r#"
test "capacity {i}" -> ! AllocationError {{
    let empty = {owner}.new()
    assert(empty.is_empty() and empty.capacity() == 0)
    var c = {owner}.with_capacity(0)?
    assert(c.capacity() == 0)
    c.reserve(0)?
    assert(c.capacity() == 0)
    c.reserve(17)?
    let cap = c.capacity()
    assert(cap >= 17)
    c.reserve(1)?
    let Err(.Refused) = c.reserve(int.max) else {{ assert(false); return }}
    assert(c.capacity() == cap)
    let Err(.Refused) = {owner}.with_capacity(int.max) else {{ assert(false); return }}
    let Ok(other) = {owner}.with_capacity(13) else {{ assert(false); return }}
    assert(other.capacity() >= 13)
}}
"#
        ));
        traps.push_str(&format!(
            r#"
test "negative constructor {i}" {{ let _ = {owner}.with_capacity(-1) }}
test "negative reserve {i}" {{ var c = {owner}.new(); let _ = c.reserve(int.min) }}
"#
        ));
    }
    write(dir.path(), "main.vro", &source);
    success(vero(dir.path(), &["test", "main.vro"]));
    write(dir.path(), "traps.vro", &traps);
    let out = vero(dir.path(), &["test", "traps.vro"]);
    let report = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.status.code(), Some(1), "{report}");
    assert_eq!(
        report.matches("negative collection capacity").count(),
        10,
        "{report}"
    );
    assert_eq!(report.matches("negative List size").count(), 2, "{report}");
}

const HELPER: &str = r#"import std.collections.Hasher
import std.ops.Hash

@derive(Equal, Hash)
pub enum Derived { Empty, Number(int), Data { code: int, active: bool } }

pub struct Key { pub code: int, pub stamp: int }
impl Equal for Key { fn eq(self, other: Self) -> bool { return self.code == other.code } }
impl Hash for Key {
    fn hash[H: Hasher](self, mut hasher: H) { hasher.write(b"all keys collide") }
}

@derive(Debug)
pub enum CountError { Refused(int, int) }

pub fn check_total(n: int) -> void ! CountError {
    if n == 2 { fail .Refused(n, n + 90) }
}

fn record_attempt(mut trace: int) { trace = trace * 10 + 7 }
fn record_total(mut trace: int, n: int) { trace = trace * 10 + n }

# Carry the observer explicitly: Vero has no mutable globals.
pub fn update_derived(mut map: Map[Derived, int], k: Derived, mut trace: int) -> void ! CountError {
    defer record_attempt(mut trace)
    if let mut v = map.entry(k) {
        defer record_total(mut trace, v)
        v += 1
        check_total(v)?
    }
}

pub fn update_custom(mut map: Map[Key, int], k: Key, mut trace: int) -> void ! CountError {
    defer record_attempt(mut trace)
    if let mut v = map.entry(k) {
        defer record_total(mut trace, v)
        v += 1
        check_total(v)?
    }
}

pub struct Slot { enabled: bool, value: int }
fn record_release(mut n: int) { n = n * 10 + 5 }
impl Slot {
    pub fn new(enabled: bool) -> Slot { return Slot { enabled: enabled, value: 1 } }
    pub accessor entry(mut self) -> mut int {
        if self.enabled {
            defer record_release(mut self.value)
            yield mut self.value
        }
    }
    pub fn attempt(mut self) { record_attempt(mut self.value) }
    pub fn total(self) -> int { return self.value }
}

pub struct Index { counts: Map[int, int] }
impl Index {
    pub fn new() -> Index ! AllocationError {
        var counts = Map.[int, int].new()
        counts.insert(0, 1)?
        return Index { counts: take counts }
    }
    pub accessor entry(mut self, key: int) -> mut int {
        if let mut v = self.counts.entry(key) {
            defer record_release(mut v)
            yield mut v
        }
    }
    pub fn attempt(mut self) {
        if let mut v = self.counts.entry(0) { record_attempt(mut v) }
    }
    pub fn total(self) -> int { return self.counts.get(0) ?? 0 }
}
"#;

// Also compile the literal witness, without the explicit trace parameter. The
// traced version above checks the observer's ordering from the caller.
const EXACT_UPDATE: &str = r#"
fn record_attempt() {}
fn record_total(v: int) { assert(v == 2) }
pub fn update(mut map: Map[Key, int], k: Key) -> void ! CountError {
    defer record_attempt()
    if let mut v = map.entry(k) {
        defer record_total(v)
        v += 1
        check_total(v)?
    }
}
"#;

const CALLER: &str = r#"import .helper.{Derived, Key, CountError, check_total, update_derived, update_custom, Slot, Index}
import .exact_derived.update as exact_derived
import .exact_custom.update as exact_custom
import std.collections.Map as Table

fn update_slot(mut slot: Slot) -> void ! CountError {
    defer slot.attempt()
    if let mut v = slot.entry() {
        defer { v = v * 10 + 3 }
        v += 1
        check_total(v)?
    }
}

fn update_index(mut index: Index, key: int) -> void ! CountError {
    defer index.attempt()
    if let mut v = index.entry(key) {
        defer { v = v * 10 + 3 }
        v += 1
        check_total(v)?
    }
}

fn tombstones() -> ! AllocationError {
    var table = Map.[u8, int].new()
    # Reuse distinct home slots, then clear a mix of live and deleted entries.
    for i in 0..8 {
        let key = i.exact.[u8]().or_trap()
        table.insert(key, i)?
        assert(table.remove(key) == Some(i))
    }
    assert(not table.contains(8u8) and table.get(8u8) == None)
    assert(table.remove(8u8) == None)
    if let v = table.inspect(8u8) { assert(false) }
    if let mut v = table.entry(8u8) { assert(false) }
    table.insert(8u8, 42)?
    assert(table.len() == 1 and table.get(8u8) == Some(42))
    table.insert(9u8, 17)?
    table.retain(|k, _| k == 9u8)
    assert(table.get(8u8) == None)
    # Reset both live and deleted slots before reusing the allocation.
    table.clear()
    assert(not table.contains(9u8))
    table.insert(8u8, 10)?
    table.insert(9u8, 11)?
    assert(table.len() == 2 and table.remove(9u8) == Some(11))
    table.retain(|_, _| false)
    table.clear()
    assert(table.is_empty() and not table.contains(8u8))
}

fn exercise() -> ! AllocationError {
    tombstones()?
    var derived: Table[Derived, int] = Table.new()
    let key = Derived.Data { active: true, code: 4 }
    derived.insert(Derived.Data { code: 4, active: true }, 1)?
    var trace = 0
    var caught = false
    update_derived(mut derived, key, mut trace) catch .Refused(total, saved) => {
        assert(total == 2 and saved == 92)
        assert(derived.get(key) == Some(2))
        assert(trace == 27)
        caught = true
    }
    assert(caught)
    trace = 0
    update_derived(mut derived, Derived.Empty, mut trace) catch _ => { assert(false) }
    assert(trace == 7 and derived.len() == 1)
    trace = 0
    update_derived(mut derived, key, mut trace) catch _ => { assert(false) }
    assert(trace == 37 and derived.get(key) == Some(3))

    var colliding = Table.[Key, int].new()
    for i in 0..128 { colliding.insert(Key { code: i, stamp: i }, i)? }
    for i in 0..128 {
        assert(colliding.contains(Key { code: i, stamp: -1 }))
        assert(colliding.get(Key { code: i, stamp: -1 }) == Some(i))
    }
    for i in 0..64 { assert(colliding.remove(Key { code: i * 2, stamp: 0 }) == Some(i * 2)) }
    for i in 0..64 { assert(not colliding.contains(Key { code: i * 2, stamp: 0 })) }
    for i in 128..260 { colliding.insert(Key { code: i, stamp: 0 }, 1)? }
    assert(colliding.len() == 196)
    trace = 0
    caught = false
    let hit = Key { code: 1, stamp: 999 }
    var seen = Set.[Key].new()
    assert(seen.insert(Key { code: 1, stamp: 1 })?)
    assert(not seen.insert(Key { code: 1, stamp: 999 })?)
    let Some(stored) = seen.remove(hit) else { assert(false); return }
    assert(stored.stamp == 999)
    update_custom(mut colliding, hit, mut trace) catch .Refused(total, saved) => {
        assert(total == 2 and saved == 92)
        assert(trace == 27 and colliding.get(hit) == Some(2))
        caught = true
    }
    assert(caught)
    trace = 0
    update_custom(mut colliding, Key { code: 0, stamp: 999 }, mut trace) catch _ => { assert(false) }
    assert(trace == 7)

    for i in 0..4 {
        defer { assert(colliding.len() == 196) }
        if let mut v = colliding.entry(hit) {
            defer { v += 10 }
            v += 1
            if i == 0 { continue }
            break
        }
        assert(false)
    }
    assert(colliding.get(hit) == Some(24))

    var enabled = Slot.new(true)
    caught = false
    update_slot(mut enabled) catch .Refused(total, saved) => {
        assert(total == 2 and saved == 92)
        assert(enabled.total() == 2357)
        caught = true
    }
    assert(caught)
    var disabled = Slot.new(false)
    update_slot(mut disabled) catch _ => { assert(false) }
    assert(disabled.total() == 17)

    var index = Index.new()?
    caught = false
    update_index(mut index, 0) catch .Refused(total, saved) => {
        assert(total == 2 and saved == 92 and index.total() == 2357)
        caught = true
    }
    assert(caught)
    update_index(mut index, 1) catch _ => { assert(false) }
    assert(index.total() == 23577)

    derived.insert(Derived.Data { code: 4, active: true }, 1)?
    colliding.insert(Key { code: 1, stamp: 0 }, 1)?
    caught = false
    exact_derived(mut derived, key) catch .Refused(total, saved) => {
        assert(total == 2 and saved == 92 and derived.get(key) == Some(2))
        caught = true
    }
    assert(caught)
    caught = false
    exact_custom(mut colliding, hit) catch .Refused(total, saved) => {
        assert(total == 2 and saved == 92 and colliding.get(hit) == Some(2))
        caught = true
    }
    assert(caught)
}

fn main() { exercise()?; hash_bytes(); ownership(false)? }
"#;

const HASH_BYTES: &str = r#"import std.collections.Hasher

struct Bytes { count: int, digest: int }
impl Hasher for Bytes {
    fn write(mut self, bytes: [u8]) {
        for i in 0..bytes.len() {
            self.count += 1
            self.digest = self.digest * 7 + bytes[i].widen.[int]()
        }
    }
}

@derive(Equal, Hash)
struct Product[T] { first: T, second: u8 }
@derive(Equal, Hash)
enum Variant { Empty, Single(Product[u8]), Record { left: u8, right: u8 } }

fn feed[T: Hash, H: Hasher](value: T, mut dest: H) { value.hash(mut dest) }
fn hash_bytes() {
    var bytes = Bytes { count: 0, digest: 0 }
    feed((true, [2u8, 3u8]), mut bytes)
    assert(bytes.count == 3 and bytes.digest == 66)
    bytes = Bytes { count: 0, digest: 0 }
    feed(Variant.Single(Product { second: 6u8, first: 5u8 }), mut bytes)
    assert(bytes.count == 6 and bytes.digest == 16848)
    bytes = Bytes { count: 0, digest: 0 }
    feed(Variant.Record { right: 6u8, left: 5u8 }, mut bytes)
    assert(bytes.count == 6 and bytes.digest == 33655)
    bytes = Bytes { count: 0, digest: 0 }
    feed("AZ", mut bytes)
    assert(bytes.count == 2 and bytes.digest == 545)
    bytes = Bytes { count: 0, digest: 0 }
    feed((0i8, 0i16, 0i32, 0i64, 0u8, 0u16, 0u32, 0u64, 0, 0uint), mut bytes)
    assert(bytes.count == 46 and bytes.digest == 0)
}
"#;

const OWNERS: &str = include_str!("fixtures/map_owners.vro");

#[test]
fn colliding_map_matches_an_ordered_list_after_every_edit() {
    // Key equality ignores stamp. Insertion replaces the resident key;
    // entry updates preserve it. Neither moves the row to the end.
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    write(root, "vero.toml", "[package]\nname='trace'\nentry='src'\n");
    write(root, "src/helper/lib.vro", HELPER);
    let mut seed = 0x5645_524fu32;
    let edits: Vec<_> = (0..384)
        .map(|_| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 16) % (32 * 8)
        })
        .collect();
    write(
        root,
        "src/main.vro",
        &r#"import .helper.Key
fn main() {
    var rows = Map.[Key, int].new()
    var step = 0
    for edit in EDITS {
        let op = edit % 8
        let key = Key { code: edit / 8, stamp: step }
        if op < 3 {
            rows.insert(take key, step)?
        } else if op < 5 {
            with mut n = rows.entry_or_insert(take key, 0) { n += 1 }?
        } else if op < 7 {
            let _ = rows.remove(key)
        } else {
            rows.retain(|k, v| k.code % 4 != key.code % 4)
        }
        for (k, v) in rows { print(k.code, k.stamp, v, end: ";")? }
        print()?
        step += 1
    }
}
"#
        .replace("EDITS", &format!("{edits:?}")),
    );
    for level in ["0", "2"] {
        success(vero(root, &["build", "--opt", level, "-o", "app"]));
        let trace = success(Command::new(root.join("app")).output().unwrap());
        let mut snapshots = trace.lines();
        let mut rows: Vec<(u32, usize, usize)> = Vec::new();
        for (step, &edit) in edits.iter().enumerate() {
            let key = edit / 8;
            let index = rows.iter().position(|row| row.0 == key);
            match (edit % 8, index) {
                (0..=2, Some(i)) => rows[i] = (key, step, step),
                (0..=2, None) => rows.push((key, step, step)),
                (3..=4, Some(i)) => rows[i].2 += 1,
                (3..=4, None) => rows.push((key, step, 1)),
                (5..=6, _) => rows.retain(|row| row.0 != key),
                _ => rows.retain(|row| row.0 % 4 != key % 4),
            }
            let expected: String = rows
                .iter()
                .map(|(k, s, v)| format!("{k} {s} {v};"))
                .collect();
            assert_eq!(
                snapshots.next(),
                Some(expected.as_str()),
                "opt={level}, step {step}, op {}, key {key}",
                edit % 8
            );
        }
        assert_eq!(snapshots.next(), None);
    }
}

#[test]
fn gate_two_through_check_run_build_and_test() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'map_gate2'\nentry = 'src'\n",
    );
    write(root, "src/helper/helper.vro", HELPER);
    write(
        root,
        "src/exact_derived/update.vro",
        &format!("import ..helper.{{Derived as Key, CountError, check_total}}\n{EXACT_UPDATE}"),
    );
    write(
        root,
        "src/exact_custom/update.vro",
        &format!("import ..helper.{{Key, CountError, check_total}}\n{EXACT_UPDATE}"),
    );
    write(root, "src/main.vro", CALLER);
    write(root, "src/hash.vro", HASH_BYTES);
    write(root, "src/owners.vro", OWNERS);
    write(
        root,
        "src/map_test.vro",
        "test \"gate two\" -> ! AllocationError { exercise()?; hash_bytes(); ownership(false)? }\n",
    );
    success(vero(root, &["check"]));
    let (line, col) = CALLER
        .lines()
        .enumerate()
        .find_map(|(line, text)| text.find(".entry(hit)").map(|col| (line + 1, col + 1)))
        .unwrap();
    let operation: Value = serde_json::from_str(&success(vero(
        root,
        &[
            "inspect",
            "src/main.vro",
            "--at",
            &format!("{line}:{col}"),
            "--json",
        ],
    )))
    .unwrap();
    assert_eq!(operation["call"], "entry");
    assert_eq!(operation["arguments"], serde_json::json!(["mut", "read"]));
    assert_eq!(
        operation["type_arguments"],
        serde_json::json!(["Key", "int"])
    );
    success(vero(root, &["run"]));
    success(vero(root, &["build", "-o", "map-app"]));
    success(Command::new(root.join("map-app")).output().unwrap());
    let report = success(vero(root, &["test", "--message-format", "json"]));
    assert!(
        report
            .lines()
            .any(|line| serde_json::from_str::<Value>(line).unwrap()["status"] == "pass"),
        "{report}"
    );
}

#[test]
fn borrowed_routes_survive_updates_but_not_expired_configuration() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'router'\nentry = 'src'\n",
    );
    write(root, "routes.txt", "east=orders\nwest=billing\n");
    let provider = "src/routes/routes.vro";
    let routes = r#"import std.map.Key
pub fn record[K: Key](mut routes: Map[K, Str] <= value service, host: K.Query, service: Str) -> ! AllocationError {
    routes.set(host, service)?
}
pub fn same[K: Key](a: Map[K, Str], b: Map[K, Str]) -> bool { return a == b }
pub fn resolve[K: Key](routes: Map[K, Str], host: K.Query) -> Str? from value routes {
    return routes.get(host)
}
"#;
    let caller = r#"import .routes.{record, resolve, same}
import std.fs
fn main() {
    var config = fs.read("routes.txt")?
    var routes = Map.[Text, Str].new()
    var rest = config.str()
    for let Some(line) = rest.next_line() {
        let (host, service) = line.split_once("=") ?? continue
        record(mut routes, host, service)?
    }
    let old = resolve(routes, "east") ?? return
    record(mut routes, "east", "maintenance")?
    let current = routes.remove("east") ?? return
    let west = resolve(routes, "west") ?? return
    assert(resolve(routes, "east") == None and routes.len() == 1)
    assert(not routes.is_empty())
    var expected = Map.[Text, Str].new()
    expected.insert(text("west")?, west)?
    assert(same(routes, expected))
    drop(take expected)
    drop(take routes)
    print(old, current, west)?
    config = text("")?
}
"#;
    write(root, "src/main.vro", caller);
    let undeclared = routes.replace(" <= value service", "");
    let immediate = undeclared.replace(
        "routes.set(host, service)?",
        "assert(service != \"\")\n    routes.set(host, \"checked\")?",
    );
    write(root, provider, &immediate);
    assert_eq!(success(vero(root, &["run"])), "checked checked checked\n");

    write(root, provider, &undeclared);
    let out = vero(root, &["check"]);
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && error.contains("include 'value service'"),
        "{error}"
    );

    write(root, provider, routes);
    assert_eq!(
        success(vero(root, &["run"])),
        "orders maintenance billing\n"
    );
    // The provider commits the change before reporting a failed follow-up.
    // The copied value must retain the new backing even after map teardown.
    let edit = r#"import std.map.Key
pub fn update[K: Key](mut routes: Map[K, Str] <= value service, host: K.Query, service: Str, policy: (s: Str) -> Str from value s) -> ! int {
    if let mut slot = routes.entry(host) {
        slot = policy(service)
        fail 7
    }
}
pub fn read[K: Key](routes: Map[K, Str], host: K.Query) -> Str from value routes {
    return if let slot = routes.inspect(host) { slot } else { "" }
}
"#;
    let client = r#"import .routes.{read, update}
fn keep(s: Str) -> Str from value s { return s }
fn main() {
    var config = text("new")?
    var routes = Map.[Text, Str].new()
    with mut slot = routes.entry_or_insert(text("east")?, "old") { assert(slot == "old") }?
    let Err(7) = update(mut routes, "east", config.str(), keep) else { assert(false); return }
    let service = read(routes, "east")
    var ids = Map.[int, Str].new()
    ids.insert(1, "old")?
    let Err(7) = update(mut ids, 1, config.str(), |s| s) else { assert(false); return }
    assert(read(ids, 1) == service)
    drop(take ids)
    drop(take routes)
    assert(service == "new")
}
"#;
    write(root, provider, edit);
    write(root, "src/main.vro", client);
    success(vero(root, &["run"]));
    write(root, provider, &edit.replace(" <= value service", ""));
    let out = vero(root, &["check"]);
    assert!(
        !out.status.success()
            && String::from_utf8_lossy(&out.stderr).contains("include 'value service'"),
        "{out:?}"
    );
    write(root, provider, edit);
    write(
        root,
        "src/main.vro",
        &client.replace(
            "drop(take routes)",
            "drop(take routes); config = text(\"expired\")?",
        ),
    );
    let out = vero(root, &["check"]);
    assert!(
        !out.status.success() && String::from_utf8_lossy(&out.stderr).contains("live loan"),
        "{out:?}"
    );

    let escaped = client.replace(
        "|s| s",
        "|s| { let tmp = text(s) catch _ => trap(); return tmp.str() }",
    );
    write(root, "src/main.vro", &escaped);
    let out = vero(root, &["check", "--message-format", "json"]);
    assert!(!out.status.success());
    let diagnostic: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(diagnostic["code"], "V1005", "{diagnostic}");
    assert_eq!(
        diagnostic["primary"]["byte_start"],
        escaped.find("return tmp.str()").unwrap(),
        "{diagnostic}"
    );

    let sharded = r#"pub fn update(mut shards: [Map[int, Str]] <= value service, index: int, service: Str) -> ! int {
    if let mut slot = shards[index].entry(1) {
        slot = service
        fail 7
    }
}
"#;
    let client = r#"import .routes.update
fn main() {
    var config = text("new")?
    var shards = [Map.[int, Str].new(), Map.[int, Str].new()]
    with mut v = shards[1].entry_or_insert(1, "old") { assert(v == "old") }?
    var window = mut shards[..]
    let Err(7) = update(mut window, 1, config.str()) else { assert(false); return }
    let rows = shards[..]
    var result = ""
    if let v = rows[1].inspect(1) { result = v }
    drop(take shards)
    assert(result == "new")
}
"#;
    write(root, provider, sharded);
    write(root, "src/main.vro", client);
    success(vero(root, &["run"]));
    for (module, caller, message) in [
        (
            sharded.replace(" <= value service", ""),
            client.to_owned(),
            "include 'value service'",
        ),
        (
            sharded.to_owned(),
            client.replace(
                "drop(take shards)",
                "drop(take shards); config = text(\"expired\")?",
            ),
            "live loan",
        ),
        (
            sharded.replace("slot = service", "shards[index].remove(1); slot = service"),
            client.to_owned(),
            "live loan",
        ),
    ] {
        write(root, provider, &module);
        write(root, "src/main.vro", &caller);
        let out = vero(root, &["check"]);
        assert!(
            !out.status.success() && String::from_utf8_lossy(&out.stderr).contains(message),
            "{out:?}"
        );
    }

    write(root, provider, routes);
    for before in ["let old", "print(old"] {
        let invalid = caller.replace(before, &format!("config = text(\"\")?\n    {before}"));
        write(root, "src/main.vro", &invalid);
        let out = vero(root, &["check", "--message-format", "json"]);
        assert!(!out.status.success());
        let diag: Value = serde_json::from_slice(&out.stderr).unwrap();
        let line = invalid
            .lines()
            .position(|s| s.contains("config = text(\"\")"))
            .unwrap()
            + 1;
        assert_eq!(diag["primary"]["line"], line, "{diag}");
        assert!(
            diag["message"].as_str().unwrap().contains("live loan"),
            "{diag}"
        );
    }
}

#[test]
fn borrowed_entries_preserve_residents_and_order() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let names = (0..128)
        .map(|i| format!("\"key{i}\""))
        .collect::<Vec<_>>()
        .join(", ");
    write(
        dir.path(),
        "main.vro",
        &r#"import std.collections.Hasher
@derive(Copy)
view struct Key { name: Str, stamp: int }
impl Equal for Key { fn eq(self, other: Self) -> bool { return self.name == other.name } }
impl Hash for Key { fn hash[H: Hasher](self, mut hasher: H) { hasher.write(b"collision") } }

fn lookup(m: Map[Str, Str], q: Str) -> Str? from value m { return m.get(q) }
fn has[K: Copy + Hash](m: Map[K, Str], q: K) -> bool { return m.contains(q) }
fn main() {
    let names = [NAMES]
    var ids = Map.[Str, int].new()
    var m = Map.[Str, Str].new()
    var collisions = Map.[Key, int].new()
    for i in 0..128 {
        let name = names[i]
        ids.insert(name, i)?
        m.insert(name, names[127 - i])?
        collisions.insert(Key { name: name, stamp: i }, i)?
    }
    assert(ids.remove("key0") == Some(0))
    ids.insert("key0", 0)?
    ids.insert_recover("key1", 100) catch _ => trap()
    if let mut v = ids.entry("key1") { v += 1 }
    with mut v = ids.entry_or_insert("key1", -1) { assert(v == 101) }?
    with mut v = ids.entry_or_insert_with("extra", || 128) { v += 1 }?
    ids.retain(|k, v| k != "extra" and v >= 0)
    var index = 1
    for (k, mut v) in mut ids {
        assert(k == names[index % 128])
        v += 1
        index += 1
    }
    assert(index == 129 and ids.get("key1") == Some(102))
    assert(has(m, "key1") and lookup(m, "key1") == Some("key126"))
    assert(m.remove("key0") == Some("key127"))
    m.insert_recover("key0", "last") catch _ => trap()
    m.each_entry(|k, mut v| { v = k; return Control.More })
    for (k, v) in take m { assert(k == v) }
    let probe = Key { name: "key1", stamp: -1 }
    if let mut v = collisions.entry(probe) { v += 1 }
    with mut v = collisions.entry_or_insert(probe, -1) { assert(v == 2) }?
    with mut v = collisions.entry_or_insert_with(probe, || -1) { assert(v == 2) }?
    collisions.insert(Key { name: "key2", stamp: 22 }, 2)?
    collisions.insert_recover(Key { name: "key3", stamp: 33 }, 3) catch _ => trap()
    assert(collisions.remove(Key { name: "key0", stamp: -1 }) == Some(0))
    collisions.insert(Key { name: "key0", stamp: 0 }, 0)?
    index = 1
    for (k, v) in collisions {
        let i = index % 128
        assert(k.name == names[i])
        if i == 2 or i == 3 { assert(k.stamp == i * 11) } else { assert(k.stamp == i) }
        if i == 1 { assert(v == 2) } else { assert(v == i) }
        index += 1
    }
    assert(index == 129)
}
"#
        .replace("NAMES", &names),
    );
    success(vero(dir.path(), &["run", "main.vro"]));
}

#[test]
fn borrowed_queries_and_resident_keys_are_not_value_backing() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    write(
        dir.path(),
        "main.vro",
        r#"fn first(take rows: Map[Str, int]) -> Str from value rows {
    for (k, v) in take rows { return k }
    return ""
}
fn main() {
    var key = text("key")?
    let owner = text("value")?
    var m = Map.[Str, Str].new()
    var calls = 0
    with mut v = m.entry_or_insert_with(key.str(), || { calls += 1; return owner.str() }) { assert(v == "value") }?
    assert(calls == 1)
    var q = text("key")?
    let got = m.get(q.str())
    q = text("key")?
    assert(m.contains(q.str()))
    q = text("key")?
    var seen = ""
    if let v = m.inspect(q.str()) { seen = v }
    q = text("key")?
    if let mut v = m.entry(q.str()) { v = owner.str() }
    q = text("key")?
    var visited = ""
    m.retain(|k, v| { visited = v; return k == "key" })
    m.each_entry(|k, mut v| { assert(k != v); return Control.More })
    for (k, mut v) in mut m { assert(k != v) }
    let removed = m.remove(q.str())
    q = text("other")?
    drop(take m)
    key = text("other")?
    assert(got == Some("value") and removed == got and seen == "value" and visited == seen)
    var rows = Map.[Str, Str].new()
    rows.insert(key.str(), owner.str())?
    for (k, v) in take rows { visited = v }
    key = text("changed")?
    assert(visited == "value")
    var ids = Map.[Str, int].new()
    ids.insert(key.str(), 1)?
    assert(first(take ids) == "changed")
}"#,
    );
    success(vero(dir.path(), &["run", "main.vro"]));
}

#[test]
fn refused_keys_and_values_retain_only_their_own_input() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    for (pattern, backing) in [("(_, lost, _)", "key"), ("(_, _, lost)", "val")] {
        for changed in ["key", "val"] {
            let source = format!(
                r#"fn main() {{
    var key = text("k")?
    var val = text("v")?
    var m = Map.[Str, Str].new()
    let Err({pattern}) = m.insert_recover(key.str(), val.str()) else {{ return }}
    drop(take m)
    {changed} = text("other")?
    assert(lost != "")
}}"#
            );
            write(dir.path(), "main.vro", &source);
            let out = vero(
                dir.path(),
                &["check", "main.vro", "--message-format", "json"],
            );
            if changed == backing {
                assert!(!out.status.success(), "accepted: {source}");
                let diag: Value = serde_json::from_slice(&out.stderr).unwrap();
                assert_eq!(diag["code"], "V1004", "{diag}");
                assert_eq!(diag["primary"]["line"], 7, "{diag}");
            } else {
                success(out);
            }
        }
    }
}

#[test]
fn checker_rejects_map_loan_and_storage_violations() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let reject = |source: &str, site: &str, message: &str| {
        write(root, "bad.vro", source);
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
        diagnostic
    };
    for action in [
        "with mut v = map.entry_or_insert(1, config.str()) { assert(v != \"\") } catch _ => trap()",
        "if let mut v = map.entry(1) { v = config.str() }",
    ] {
        reject(
            &format!(
                "fn bad() {{\n    var config = text(\"east\") catch _ => trap()\n    var map = Map.[int, Str].new()\n    {action}\n    config = text(\"west\") catch _ => trap()\n    assert(map.get(1) != None)\n}}"
            ),
            "config = text(\"west\") catch _ => trap()",
            "conflicts with a live loan",
        );
    }
    reject(
        r#"fn bad(mut map: Map[int, Str]) {
    if let mut v = map.entry(1) {
        map.remove(1)
        v = "other"
    }
}"#,
        "map.remove(1)",
        "conflicts with a live loan",
    );
    for (binding, op, effect) in [
        (
            "mut v",
            "entry",
            "map.insert(2, 3) catch _ => assert(false)",
        ),
        ("mut v", "entry", "map.remove(2)"),
        ("v", "inspect", "map.remove(2)"),
    ] {
        reject(
            &format!(
                "fn bad(mut map: Map[int, int]) {{\n    if let {binding} = map.{op}(1) {{\n        assert(v == 1)\n        {effect}\n        assert(true)\n    }}\n}}"
            ),
            effect,
            "conflicts with a live loan",
        );
    }
    for (intent, accessor) in [("mut ", "entry"), ("", "inspect")] {
        reject(
            &format!(
                "fn bad({intent}map: Map[int, Array[u8, 1]]) -> view [u8] from map {{\n    if let {intent}v = map.{accessor}(1) {{\n        return v[..]\n    }}\n    return b\"\"\n}}"
            ),
            "return v[..]",
            "yielded place would escape",
        );
    }
    let error = reject(
        "struct Affine { a: int }\nfn bad(map: Map[int, Affine]) {\n    map.get(0)\n}",
        "map.get",
        "does not implement Copy",
    );
    let hint = error["hint"].as_str().unwrap();
    for operation in ["inspect", "entry", "remove"] {
        assert!(hint.contains(operation), "{error}");
    }
    reject(
        "fn bad() -> Map[int, Str] {\n    let config = text(\"a\") catch _ => trap()\n    var map = Map.[int, Str].new()\n    map.insert(1, config.str()) catch _ => trap()\n    return take map\n}",
        "take map",
        "returned view would escape",
    );
    reject(
        "struct Bad {\n    m: Map[int, (int, view [u8])]\n}",
        "m: Map",
        "an owning struct cannot store a dependent view",
    );
    reject(
        "struct Bad { m: Map[Str, int] }",
        "m: Map",
        "an owning struct cannot store a dependent view",
    );
    reject(
        "fn bad(m: Set[Str]) {}",
        "fn bad",
        "cannot store a dependent view",
    );
    reject(
        "fn bad(m: Map[view mut [u8], int]) {}",
        "fn bad",
        "Map keys must be Copy or Storable",
    );
    for action in [
        "let f = own || m.len()",
        "scope s { s.spawn(|| { assert(m.len() == 0) }) catch _ => trap(); }",
        "scope s { s.spawn(take m, |items| { assert(items.len() == 0) }) catch _ => trap(); }",
    ] {
        let diag = reject(
            &format!("fn bad() {{ var m = Map.[Str, int].new()\n    {action}\n}}"),
            action,
            "map with borrowed entries",
        );
        assert_eq!(diag["code"], "V1005");
    }
    reject(
        "fn bad(mut m: Map[Str, int]) { for (k, mut v) in mut m { k = \"new\" } }",
        "k =",
        "immutable place",
    );
    let err = reject(
        r#"fn bad() {
    var key = text("k") catch _ => trap()
    var m = Map.[Str, int].new()
    m.insert(key.str(), 1) catch _ => trap()
    key = text("other") catch _ => trap()
    assert(m.contains("k"))
}"#,
        "other",
        "conflicts with a live loan",
    );
    assert_eq!(err["code"], "V1004");
    for deposit in [
        "m.insert(key.str(), val.str()) catch _ => trap()",
        "m.insert_recover(key.str(), val.str()) catch _ => trap()",
        "with mut v = m.entry_or_insert(key.str(), val.str()) {} catch _ => trap()",
        "with mut v = m.entry_or_insert_with(key.str(), || val.str()) {} catch _ => trap()",
    ] {
        for (visit, owner, read) in [
            ("", "key", "assert(m.contains(\"k\"))"),
            (
                "let copy = m.get(\"k\"); drop(take m)",
                "val",
                "assert(copy != None)",
            ),
            (
                "let copy = m.remove(\"k\"); drop(take m)",
                "val",
                "assert(copy != None)",
            ),
            (
                "m.each_entry(|k, mut v| { v = k; return Control.More }); let copy = m.get(\"k\"); drop(take m)",
                "key",
                "assert(copy != None)",
            ),
            (
                "for (k, mut v) in mut m { v = k }; let copy = m.get(\"k\"); drop(take m)",
                "key",
                "assert(copy != None)",
            ),
            (
                "var copy = \"\"; m.each_entry(|k, mut v| { copy = k; return Control.More }); drop(take m)",
                "key",
                "assert(copy != \"\")",
            ),
            (
                "var copy = \"\"; for (k, v) in take m { copy = k }",
                "key",
                "assert(copy != \"\")",
            ),
        ] {
            let src = format!(
                r#"fn bad() {{
    var key = text("k") catch _ => trap()
    var val = text("v") catch _ => trap()
    var m = Map.[Str, Str].new()
    {deposit}
    {visit}
    {owner} = text("changed") catch _ => trap()
    {read}
}}"#
            );
            let diag = reject(&src, "changed", "conflicts with a live loan");
            assert_eq!(diag["code"], "V1004", "{src}");
        }
    }
    reject(
        "fn bad(map: Map[int, view mut [u8]]) {}",
        "fn bad",
        "Map values must be Copy or Storable",
    );
    reject(
        "@derive(Equal)\nstruct Key { n: int }\nfn bad(map: Map[Key, int]) {}",
        "fn bad",
        "does not implement Hash",
    );
    reject(
        "@derive(Hash)\nstruct Key { n: int }",
        "@derive(Hash)",
        "deriving Hash requires Equal",
    );
    reject(
        "@derive(Equal)\nstruct Inner { n: int }\n@derive(Equal, Hash)\nstruct Key { n: Inner }",
        "@derive(Equal, Hash)",
        "deriving Hash requires Hash and Equal components",
    );
}
