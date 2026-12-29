use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use vero::util::TempDir;

const MINI_MAP: &str = r#"pub struct MiniMap[K, V] {
    keys: Array[K, 2],
    values: Array[V, 2],
}

impl[K: Equal, V] MiniMap[K, V] {
    pub fn new(take keys: Array[K, 2], take values: Array[V, 2]) -> Self {
        return MiniMap { keys: take keys, values: take values }
    }

    pub accessor entry(mut self, key: K, mark: (mut V, int) -> void) -> mut V {
        defer mark(mut self.values[1], 5)
        for i in 0..2 {
            if self.keys[i] == key {
                yield mut self.values[i]
                return
            }
        }
    }

    pub accessor last(read self) -> read V { yield self.values[1] }

    pub fn mark_last(mut self, digit: int, mark: (mut V, int) -> void) {
        mark(mut self.values[1], digit)
    }
}
"#;

const TALLY: &str = r#"import .minimap.{MiniMap}

pub struct Tally[K] {
    inner: MiniMap[K, int],
    fallback: int,
    direct: bool,
}

fn append(mut v: int, digit: int) { v = v * 10 + digit }

impl[K: Equal] Tally[K] {
    pub fn new(take keys: Array[K, 2], direct: bool) -> Self {
        return Tally { inner: MiniMap.[K, int].new(take keys, [0, 1]), fallback: 9, direct: direct }
    }

    pub fn mark(mut self, digit: int) { self.inner.mark_last(digit, append) }

    pub accessor entry(mut self, key: K) -> mut int {
        defer self.mark(6)
        if self.direct {
            yield mut self.fallback
        } else {
            for attempt in 0..1 {
                if let mut v = self.inner.entry(mark: append, key: key) {
                    defer append(mut v, 4)
                    yield mut v
                    return
                }
            }
        }
    }

    pub fn current(self) -> int {
        if let v = self.inner.last() { return v }
        return 0
    }
}
"#;

const CALLER: &str = r#"import .tally.{Tally}

@derive(Equal)
struct Key { code: int }

@derive(Debug)
enum CountError { Refused(int, int) }

fn check_total(n: int, refuse: bool) -> void ! CountError {
    if refuse { fail .Refused(n, n + 90) }
}

fn update[K: Equal](mut tally: Tally[K], key: K, refuse: bool) -> void ! CountError {
    defer tally.mark(7)
    if let mut v = tally.entry(key: key) {
        defer { v = v * 10 + 3 }
        v += 1
        check_total(v, refuse)?
    }
}

fn exercise() {
    let key = Key { code: 2 }
    var hit = Tally.[Key].new([Key { code: 1 }, Key { code: 2 }], false)
    update(mut hit, key, false) catch _ => { assert(false) }
    assert(hit.current() == 234567)

    var failed = Tally.[Key].new([Key { code: 1 }, Key { code: 2 }], false)
    var caught = false
    update(mut failed, key, true) catch .Refused(n, witness) => {
        assert(n == 2 and witness == 92)
        assert(failed.current() == 234567)
        caught = true
    }
    assert(caught)

    var miss = Tally.[int].new([1, 2], false)
    update(mut miss, 3, true) catch _ => { assert(false) }
    assert(miss.current() == 1567)

    var direct = Tally.[int].new([1, 2], true)
    if let mut n = direct.entry(3) { assert(n == 9); n = 10 } else { assert(false) }
    assert(direct.current() == 16)
    if let mut n = direct.entry(3) { assert(n == 10) } else { assert(false) }
}

fn disjoint() {
    var a = Tally.[int].new([1, 2], false)
    var b = Tally.[int].new([1, 2], false)
    var retry = true
    let captured = for {
        defer a.mark(7)
        defer b.mark(8)
        if let mut av = a.entry(2) {
            defer { av = av * 10 + 3 }
            if let mut bv = b.entry(2) {
                defer { bv = bv * 10 + 9 }
                if not retry { assert(av == 234567 and bv == 394568) }
                av = 2
                bv = av + 1
                if retry {
                    retry = false
                    continue
                }
                break (av, bv)
            }
        }
    }
    assert(captured == (2, 3))
    assert(a.current() == 234567)
    assert(b.current() == 394568)
}

fn find_key(refuse: bool) -> int ! CountError {
    if refuse { fail .Refused(40, 50) }
    return 2
}

fn update_both(mut a: Tally[int], mut b: Tally[int], fail_acquisition: bool) -> void ! CountError {
    defer a.mark(7)
    defer b.mark(8)
    if let mut av = a.entry(2) {
        defer { av = av * 10 + 3 }
        if let mut bv = b.entry(find_key(fail_acquisition)?) {
            defer { bv = bv * 10 + 9 }
            av = 2
            bv = 3
            check_total(av + bv, true)?
        }
    }
}

fn stacked_failures() {
    var a = Tally.[int].new([1, 2], false)
    var b = Tally.[int].new([1, 2], false)
    var caught = 0
    update_both(mut a, mut b, true) catch .Refused(n, witness) => {
        assert(n == 40 and witness == 50)
        assert(a.current() == 134567 and b.current() == 18)
        caught += 1
    }
    update_both(mut a, mut b, false) catch .Refused(n, witness) => {
        assert(n == 5 and witness == 95)
        assert(a.current() == 234567 and b.current() == 394568)
        caught += 1
    }
    assert(caught == 2)
}

fn main() { exercise(); disjoint(); stacked_failures() }
"#;

fn write(root: &Path, path: &str, source: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, source).unwrap();
}

fn package(caller: &str) -> TempDir {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'tallies'\nentry = 'src'\n",
    );
    write(root, "src/main.vro", caller);
    write(root, "src/tally/tally.vro", TALLY);
    write(root, "src/tally/minimap/map.vro", MINI_MAP);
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

fn success(root: &Path, args: &[&str]) -> String {
    let output = vero(root, args);
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn site(source: &str, phrase: &str) -> (usize, usize) {
    source
        .lines()
        .enumerate()
        .find_map(|(line, text)| text.find(phrase).map(|col| (line + 1, col + 1)))
        .unwrap()
}

#[test]
fn gate_two_nested_generic_accessors_through_the_cli() {
    let dir = package(CALLER);
    let root = dir.path();
    write(
        root,
        "src/nested_test.vro",
        "test \"nested cleanup\" { exercise(); disjoint(); stacked_failures() }\n",
    );
    success(root, &["check"]);
    success(root, &["build", "-o", "tally-app"]);
    assert!(root.join("tally-app").is_file());
    success(root, &["run"]);
    success(root, &["test"]);

    let api: Value =
        serde_json::from_str(&success(root, &["inspect", "src/tally", "--api"])).unwrap();
    let declarations = api["declarations"].as_array().unwrap();
    assert!(!declarations.iter().any(|d| d["name"] == "MiniMap"));
    let entry = declarations
        .iter()
        .find(|d| d["name"] == "Tally.entry")
        .unwrap();
    assert_eq!(
        entry["signature"],
        "pub accessor Tally.entry[K: Equal](mut self, key: K) -> mut int where K: Storable"
    );
    assert_eq!(
        entry["receiver"],
        json!({"intent": "mut", "footprint": "whole"})
    );
    assert_eq!(
        entry["params"],
        json!([{"name": "key", "intent": "read", "type": "K"}])
    );
    assert_eq!(
        entry["yield"],
        json!({"intent": "mut", "type": "int", "always": false})
    );
    let api: Value =
        serde_json::from_str(&success(root, &["inspect", "src/tally/minimap", "--api"])).unwrap();
    let entry = api["declarations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["name"] == "MiniMap.entry")
        .unwrap();
    assert_eq!(
        entry["yield"],
        json!({"intent": "mut", "type": "V", "always": false})
    );
    let (line, col) = site(TALLY, "entry(mark:");
    let op: Value = serde_json::from_str(&success(
        root,
        &[
            "inspect",
            "src/tally/tally.vro",
            "--at",
            &format!("{line}:{col}"),
            "--json",
        ],
    ))
    .unwrap();
    assert_eq!(op["call"], "entry");
    assert_eq!(op["arguments"], json!(["mut", "read", "read"]));
    assert_eq!(op["type_arguments"], json!(["K", "int"]));
}

fn reject(root: &Path, source: &str, phrase: &str, code: &str, message: &str) -> Value {
    let output = vero(root, &["check", "--message-format", "json"]);
    assert!(!output.status.success(), "{output:?}");
    let diagnostic: Value =
        serde_json::from_slice(&output.stderr).unwrap_or_else(|e| panic!("{e}: {output:?}"));
    assert_eq!(diagnostic["code"], code, "{diagnostic}");
    assert_eq!(
        diagnostic["primary"]["line"],
        site(source, phrase).0,
        "{diagnostic}"
    );
    assert!(
        diagnostic["message"].as_str().unwrap().contains(message),
        "{diagnostic}"
    );
    diagnostic
}

#[test]
fn nested_projection_rejections_point_at_the_cause() {
    let overlapping = CALLER.replace("bv = b.entry(2)", "bv = a.entry(1)");
    let dir = package(&overlapping);
    let diagnostic = reject(
        dir.path(),
        &overlapping,
        "bv = a.entry",
        "V1004",
        "conflicts with a live loan",
    );
    assert_eq!(
        diagnostic["related"][0]["line"],
        site(&overlapping, "av = a.entry").0
    );

    let bad_intent = CALLER.replace("entry(key: key)", "entry(key: mut key)");
    let dir = package(&bad_intent);
    reject(
        dir.path(),
        &bad_intent,
        "entry(key: mut",
        "V1003",
        "argument intent does not match",
    );

    let double = TALLY.replace(
        "yield mut v\n",
        "yield mut v\n                    yield mut (v)\n",
    );
    let dir = package("fn main() {}\nimport .tally.{Tally}\n");
    write(dir.path(), "src/tally/tally.vro", &double);
    let diagnostic = reject(
        dir.path(),
        &double,
        "yield mut (v)",
        "V1010",
        "yield a second time",
    );
    assert_eq!(
        diagnostic["related"][0]["line"],
        site(&double, "yield mut v").0
    );

    let post_yield_loop = MINI_MAP.replace("                return\n", "");
    write(dir.path(), "src/tally/tally.vro", TALLY);
    write(dir.path(), "src/tally/minimap/map.vro", &post_yield_loop);
    reject(
        dir.path(),
        &post_yield_loop,
        "yield mut self.values[i]",
        "V1010",
        "loop back edge",
    );

    let cycle = r#"struct Cell { value: int }
impl Cell {
    accessor a(mut self) -> mut int {
        if let mut v = self.b() { yield mut v }
    }
    accessor b(mut self) -> mut int {
        if let mut v = self.a() { yield mut v }
    }
}
fn main() {}
"#;
    let dir = package(cycle);
    reject(
        dir.path(),
        cycle,
        "v = self.a()",
        "V0501",
        "recursive accessor continuations",
    );

    let escape = r#"import .tally.minimap.{MiniMap}
struct Buffer { inner: MiniMap[int, Array[u8, 2]] }
impl Buffer {
    accessor buffer(self) -> read Array[u8, 2] {
        if let bytes = self.inner.last() { yield bytes }
    }
}
fn leak(buffer: Buffer) -> view [u8] from buffer {
    if let bytes = buffer.buffer() {
        return bytes[..]
    }
    return b""
}
fn main() {}
"#;
    let dir = package(escape);
    let diagnostic = reject(
        dir.path(),
        escape,
        "return bytes[..]",
        "V1005",
        "yielded place would escape",
    );
    assert_eq!(
        diagnostic["related"][0]["line"],
        site(escape, "bytes = buffer.buffer()").0
    );
}

#[test]
fn nested_multi_site_selectors_resume_the_matching_provider() {
    let dir = package(include_str!("fixtures/nested_selectors.vro"));
    success(dir.path(), &["run"]);
}

#[test]
fn propagated_nested_yield_preserves_caller_exits() {
    let source = r#"
struct Cell { n: int }
impl Cell {
    accessor always open(mut self) -> mut int ! int {
        if self.n < 0 { fail 1 }
        defer { self.n += 10 }
        yield mut self.n
    }
    accessor always checked(mut self, enabled: bool) -> mut int ! int {
        if enabled { with mut x = self.open() { yield mut x }? } else { fail 2 }
    }
}
fn update(mut c: Cell, enabled: bool, bad: bool) -> int ! int {
    with mut x = c.checked(enabled) {
        x += 1
        if bad { fail 3 }
        return 7
    }?
    return 0
}
fn main() {
    var c = Cell { n: 0 }
    let Ok(7) = update(mut c, true, false) else { trap() }
    let Err(3) = update(mut c, true, true) else { trap() }
    let Err(2) = update(mut c, false, false) else { trap() }
    assert(c.n == 22)
    c.n = -1
    let Err(1) = update(mut c, true, false) else { trap() }
}
"#;
    for body in ["yield mut x", "yield mut x; return"] {
        let dir = package(&source.replace("yield mut x", body));
        success(dir.path(), &["run"]);
    }
}

#[test]
fn fallible_accessor_catch_excludes_the_successful_body() {
    for (hit, miss) in [
        ("let a = take x", "let y = take x"),
        ("x = text(\"new\")?", "assert(saved == \"old\")"),
    ] {
        let dir = package(&format!(
            r#"
struct Cell {{ n: int }}
impl Cell {{
    accessor always value(mut self) -> mut int ! int {{
        if self.n < 0 {{ fail 1 }}
        yield mut self.n
    }}
}}
fn main() {{
    var c = Cell {{ n: 0 }}
    var x = text("old")?
    let saved = x.str()
    with mut v = c.value() {{ {hit} }} catch _ => {{ {miss} }}
}}
"#
        ));
        success(dir.path(), &["check"]);
    }
}

#[test]
fn method_type_arguments_and_parameter_acquisition() {
    let source = r#"struct Pair { first: int, second: int }
impl Pair {
    accessor select[T: Equal](mut self, a: T, b: T, mut attempts: int) -> mut int {
        defer { attempts += 1 }
        if a == b { yield mut self.first } else { yield mut self.second }
    }
}
fn main() {
    var pair = Pair { first: 1, second: 2 }
    var attempts = 0
    if let mut v = pair.select.[int](b: 2, attempts: mut attempts, a: 2) {
        assert(v == 1)
        v += 3
    } else { assert(false) }
    if let mut v = pair.select(2, 3, mut attempts) {
        assert(v == 2)
        v += 7
    } else { assert(false) }
    assert(pair.first == 4 and pair.second == 9 and attempts == 2)
}
"#;
    let dir = package(source);
    success(dir.path(), &["run"]);
    let overlapping = source.replace("v += 3", "attempts += 3");
    let dir = package(&overlapping);
    reject(
        dir.path(),
        &overlapping,
        "attempts += 3",
        "V1004",
        "conflicts with a live loan",
    );
}
