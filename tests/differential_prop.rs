//! Cross each storage strategy with each consumer. The seed varies the data
//! and expression tree, never the coverage of the cross product.
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use vero::util::TempDir;

// Each body sums value(i) for i in 0..n. Keep a separate Rust oracle so an
// identical miscompile in both optimization profiles can still fail the test.
const STORAGE: [&str; 6] = [
    r#"var xs = List[int].new()
    for i in 0..n { xs.push(value(i)) }
    let parts = xs.span()
    for x in parts { total += x }"#,
    r#"var map = Map[int, int].new()
    var seen = Set[int].new()
    for i in 0..n {
        let k = i % 4
        if seen.insert(k) { map.insert(k, value(i)) }
        else if let mut cell = map.entry(k) { cell += value(i) }
    }
    for k in 0..5 { total += map.get(k) ?? 0 }"#,
    r#"var rows = Table[Row].new()
    for i in 0..n { rows.push(Row { x: value(i), offset: i }) }
    var parts = rows.span_mut()
    for i in 0..parts.len() {
        parts.x[i] += parts.offset[i]
        total += parts.x[i] - i
    }"#,
    r#"var pool = Pool[Row].new()
    for i in 0..n {
        let id = pool.try_insert(Row { x: value(i), offset: i }) catch _ => return -1
        if let mut row = pool.entry(id) { let delta = row.offset; row.x += delta }
        let removed = pool.remove(id) ?? return -1
        total += removed.x - i
        if let Some(_) = pool.get(id) { return -1 }
    }"#,
    r#"var arena = Arena.new(64)
    for i in 0..n {
        let row = arena.alloc(Row { x: value(i), offset: i })
        total += row.x
        arena.reset()
    }"#,
    r#"var i = 0
    while i < n {
        defer { i += 1 }
        if i % 2 == 0 { total += value(i); continue }
        let text = Text.from("é:odd")
        let (prefix, _) = text.str().split_once(":") ?? return -1
        total += value(i) + prefix.len() - 2
    }"#,
];

const CONSUMERS: [&str; 6] = [
    r#"enum Step { Add(int), Sub(int) }
fn consume(x: int) {
    var result = x
    for step in [Step.Add(x), Step.Sub(3), Step.Add(7)] {
        match step {
            .Add(n) => { result += n },
            .Sub(n) => { result -= n },
        }
    }
    print(result)
}"#,
    r#"fn require(x: int) -> int ! int { if x < 0 { fail x }; x * 2 }
fn checked(x: int) -> int ! int {
    defer print("leave", x)
    let y = require(x)?
    y + 1
}
fn consume(x: int) {
    for i in [x, -x] {
        let result = checked(i) catch code => code - 1
        print(result)
    }
}"#,
    r#"fn apply[T, R: Storable](x: T, f: (T) -> R) -> R { f(x) }
fn consume(x: int) {
    var bias = 1
    for i in 0..4 {
        let result = apply(i, |k| { bias += k; x * bias })
        print(result, bias)
    }
}"#,
    r#"trait Weight { fn weight(self) -> int }
struct Scale { factor: int }
impl Weight for Row { fn weight(self) -> int { self.x + self.offset } }
impl Weight for Scale { fn weight(self) -> int { self.factor * 3 } }
fn weigh[...T: Weight](items: ...T) {
    var result = 0
    comptime for item in items { result += item.weight() }
    print(result)
}
fn consume(x: int) {
    weigh()
    weigh(Scale { factor: x }, Row { x: x, offset: 3 })
}"#,
    r#"impl Row {
    accessor always cell(mut self) -> mut int {
        defer { self.offset += 1 }
        yield mut self.x
    }
}
fn consume(x: int) {
    var row = Row { x: x, offset: 0 }
    for i in 0..5 {
        with mut v = row.cell() {
            defer { v += 3 }
            if i == 2 { break }
            v += i
        }
    }
    print(row.x, row.offset)
}"#,
    r#"struct Token { id: int }
impl Drop for Token { fn drop(mut self) { print("drop", self.id) } }
fn consume(x: int) {
    var tokens = List[Token].new()
    for i in 0..4 { tokens.push(Token { id: x + i }) }
    defer print("leaving")
    for t in take tokens { if t.id == x + 2 { break }; print(t.id) }
}"#,
];

fn program(mut seed: u32, storage: &str, consumer: &str) -> String {
    let mut next = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed >> 16
    };
    let n = 5 + next() % 19;
    let mut values: Vec<_> = (1..=n).collect();
    let mut expr = String::from("i + 1");
    for _ in 0..5 {
        let rhs = 2 + next() % 9;
        let op = ["+", "*", "%"][next() as usize % 3];
        expr = format!("({expr}) {op} {rhs}");
        for v in &mut values {
            *v = match op {
                "+" => *v + rhs,
                "*" => *v * rhs,
                _ => *v % rhs,
            };
        }
    }
    let expected = values.iter().sum::<u32>() + n;
    format!(
        r#"import std.mem.Arena
struct Row {{ x: int, offset: int }}
fn value(i:int)->int {{ ({expr}) + 1 }}
fn collect(n:int)->int {{
    var total=0
    {storage}
    total
}}
{consumer}
fn main(){{ let x=collect({n}); assert(x == {expected}); consume(x) }}
"#
    )
}

fn vero(root: &Path, args: &[&str], expected: i32) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert_ne!(
        output.status.code(),
        Some(101),
        "panic: {args:?} {output:?}"
    );
    assert_eq!(output.status.code(), Some(expected), "{args:?} {output:?}");
    output
}

fn build_and_run(root: &Path, level: &str) -> Output {
    vero(root, &["build", "main.vro", "--opt", level, "-o", "app"], 0);
    let result = Command::new(root.join("app"))
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        result.status.success() && !result.stdout.is_empty(),
        "{result:?}"
    );
    result
}

#[test]
fn optimization_and_formatting_preserve_behavior() {
    for (a, storage) in STORAGE.iter().enumerate() {
        for (b, consumer) in CONSUMERS.iter().enumerate() {
            let seed = 0x5645_524f + (a * CONSUMERS.len() + b) as u32;
            let source = program(seed, storage, consumer);
            eprintln!("seed={seed:#x} storage={a} consumer={b}\n{source}");
            let dir = TempDir::new(&std::env::temp_dir()).unwrap();
            let root = dir.path();
            let path = root.join("main.vro");
            fs::write(&path, &source).unwrap();
            vero(root, &["check", "main.vro"], 0);
            let baseline = build_and_run(root, "0");
            // Output equality includes the status and both raw byte streams.
            assert_eq!(baseline, build_and_run(root, "2"));
            vero(root, &["fmt", "main.vro"], 0);
            let formatted = fs::read(&path).unwrap();
            assert_ne!(formatted, source.as_bytes());
            vero(root, &["fmt", "main.vro"], 0);
            assert_eq!(formatted, fs::read(&path).unwrap());
            assert_eq!(baseline, build_and_run(root, "2"));
        }
    }
}

#[test]
fn malformed_programs_report_source_errors_without_panicking() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    for (source, code, token) in [
        ("fn main( {", "V0301", "{"),
        (
            "fn main() { print(\"unfinished) }",
            "V0201",
            "\"unfinished) }",
        ),
        (
            r#"fn main() { let s = "\u{110000}" }"#,
            "V0201",
            r"\u{110000}",
        ),
        ("fn main() { let x = (1 + ) }", "V0301", ")"),
        ("fn main() { let x: int = true }", "V1010", "true"),
        ("fn main() { let n = 1; n += 1 }", "V1003", "n"),
        ("fn main() { let x: u8 = 256 }", "V1010", "256"),
        ("fn main() { print(missing) }", "V1010", "missing"),
        ("fn main() { if 7 { print(1) } }", "V1010", "7"),
        ("fn main() { let x = 1; let y = x[0] }", "V1010", "x[0]"),
    ] {
        fs::write(dir.path().join("main.vro"), source).unwrap();
        let result = vero(
            dir.path(),
            &["check", "main.vro", "--message-format", "json"],
            1,
        );
        let error: serde_json::Value = serde_json::from_slice(&result.stderr).unwrap();
        assert_eq!(error["class"], "invalid_source", "{source}: {error}");
        assert_eq!(error["code"], code, "{source}: {error}");
        let start = source.rfind(token).unwrap();
        assert_eq!(error["primary"]["byte_start"], start, "{source}: {error}");
        assert_eq!(
            error["primary"]["byte_end"],
            start + token.len(),
            "{source}: {error}"
        );
    }
}
