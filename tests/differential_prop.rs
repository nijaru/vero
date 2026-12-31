//! Cross each storage strategy with each consumer. The seed varies the data
//! and expression tree, never the coverage of the cross product.
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use vero::util::TempDir;

// Each body sums value(i) for i in 0..n. Keep a separate Rust oracle so an
// identical miscompile in both optimization profiles can still fail the test.
const STORAGE: [&str; 6] = [
    r#"var xs = List.[int].new()
    for i in 0..n { xs.push(value(i)) catch _ => assert(false) }
    let parts = xs[..]
    for x in parts { total += x }"#,
    r#"var map = Map.[int, int].new()
    var seen = Set.[int].new()
    for i in 0..n {
        let k = i % 4
        if (seen.insert(k) catch _ => return -1) { map.insert(k, value(i)) catch _ => return -1 }
        else if let mut cell = map.entry(k) { cell += value(i) }
    }
    for k in 0..5 { total += map.get(k) ?? 0 }"#,
    r#"var rows = Table.[Row].new()
    for i in 0..n { rows.push(Row { x: value(i), offset: i }) catch _ => assert(false) }
    var parts = mut rows.span()
    for i in 0..parts.len() {
        parts.x[i] += parts.offset[i]
        total += parts.x[i] - i
    }"#,
    r#"var pool = Pool.[Row].new()
    for i in 0..n {
        let id = pool.insert(Row { x: value(i), offset: i }) catch _ => return -1
        if let mut row = pool.entry(id) { let delta = row.offset; row.x += delta }
        let removed = pool.remove(id) ?? return -1
        total += removed.x - i
        if let Some(_) = pool.get(id) { return -1 }
    }"#,
    r#"var arena = Arena.new(64) catch _ => trap()
    for i in 0..n {
        let row = arena.alloc(Row { x: value(i), offset: i }) catch _ => trap()
        total += row.x
        arena.reset()
    }"#,
    r#"var i = 0
    for i < n {
        defer { i += 1 }
        if i % 2 == 0 { total += value(i); continue }
        let text = text("é:odd") catch _ => return -1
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
    print(result) catch _ => assert(false)
}"#,
    r#"fn require(x: int) -> int ! int { if x < 0 { fail x }; return x * 2 }
fn checked(x: int) -> int ! int {
    defer print("leave", x) catch _ => assert(false)
    let y = require(x)?
    return y + 1
}
fn consume(x: int) {
    for i in [x, -x] {
        let result = checked(i) catch code => code - 1
        print(result) catch _ => assert(false)
    }
}"#,
    r#"fn apply[T, R: Storable](x: T, f: (T) -> R) -> R { return f(x) }
fn consume(x: int) {
    var bias = 1
    for i in 0..4 {
        let result = apply(i, |k| { bias += k; return x * bias })
        print(result, bias) catch _ => assert(false)
    }
}"#,
    r#"trait Weight { fn weight(self) -> int }
struct Scale { factor: int }
impl Weight for Row { fn weight(self) -> int { return self.x + self.offset } }
impl Weight for Scale { fn weight(self) -> int { return self.factor * 3 } }
fn weigh[...T: Weight](items: ...T) {
    var result = 0
    comptime for item in items { result += item.weight() }
    print(result) catch _ => assert(false)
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
    print(row.x, row.offset) catch _ => assert(false)
}"#,
    r#"import std.sync.{Arc, Mutex}
struct Token { id: int, log: Arc[Mutex[TextBuilder]] }
impl Drop for Token {
    fn drop(mut self) {
        with m = self.log.inspect() {
            if let Some(g) = m.try_lock() {
                var guard = take g
                with mut out = guard.access() { print("drop", self.id, to: mut out) catch _ => assert(false) }
            }
        }
    }
}
fn log_text(log: Arc[Mutex[TextBuilder]], msg: Str) {
    with m = log.inspect() {
        if let Some(g) = m.try_lock() {
            var guard = take g
            with mut out = guard.access() { print(msg, to: mut out) catch _ => assert(false) }
        }
    }
}
fn log_int(log: Arc[Mutex[TextBuilder]], n: int) {
    with m = log.inspect() {
        if let Some(g) = m.try_lock() {
            var guard = take g
            with mut out = guard.access() { print(n, to: mut out) catch _ => assert(false) }
        }
    }
}
fn run_tokens(x: int, log: Arc[Mutex[TextBuilder]]) {
    var tokens = List.[Token].new()
    for i in 0..4 { tokens.push(Token { id: x + i, log: log.share() }) catch _ => assert(false) }
    defer log_text(log, "leaving")
    for t in take tokens { if t.id == x + 2 { break }; log_int(log, t.id) }
}
fn consume(x: int) {
    let log = Arc.new(Mutex.new(TextBuilder.new()) catch _ => trap()) catch _ => trap()
    run_tokens(x, log)
    with m = log.inspect() {
        if let Some(g) = m.try_lock() {
            var guard = take g
            with out = guard.inspect() { print(out.str(), end: "") catch _ => assert(false) }
        }
    }
}"#,
];

fn case(mut seed: u32, storage: &str, index: usize) -> (String, String) {
    let consumer = CONSUMERS[index];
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
    let x = i64::from(values.iter().sum::<u32>() + n);
    // Check the whole trace independently, including cleanup on early exit.
    let expected = match index {
        0 => format!("{}\n", 2 * x + 4),
        1 => format!("leave {x}\n{}\nleave -{x}\n{}\n", 2 * x + 1, -x - 1),
        2 => format!("{x} 1\n{} 2\n{} 4\n{} 7\n", 2 * x, 4 * x, 7 * x),
        3 => format!("0\n{}\n", 4 * x + 3),
        4 => format!("{} 3\n", x + 10),
        5 => format!(
            "{x}\ndrop {x}\n{0}\ndrop {0}\ndrop {1}\ndrop {2}\nleaving\n",
            x + 1,
            x + 2,
            x + 3
        ),
        _ => unreachable!(),
    };
    let source = format!(
        r#"import std.mem.Arena
struct Row {{ x: int, offset: int }}
fn value(i:int)->int {{ return ({expr}) + 1 }}
fn collect(n:int)->int {{
    var total=0
    {storage}
    return total
}}
{consumer}
pub fn run(){{ let x=collect({n}); assert(x == {x}); consume(x) }}
"#
    );
    (source, expected)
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

#[test]
fn optimization_and_formatting_preserve_behavior() {
    // Share compiler and linker startup, not runtime state. Each case has
    // private declarations in its own module and runs in a new process.
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'matrix'\nroot = 'src'\nentry = 'src'\n",
    )
    .unwrap();
    let src = root.join("src");
    let mut main = String::from("import std.env.args\n");
    let mut dispatch = String::from(
        "fn main() {\n    let argv = args()\n    let Ok(Some(name)) = argv.get(0) else { assert(false); return }\n",
    );
    let mut cases = Vec::new();
    for storage in STORAGE {
        for index in 0..CONSUMERS.len() {
            let seed = 0x5645_524f + cases.len() as u32;
            let name = format!("case_{seed:x}");
            let (source, expected) = case(seed, storage, index);
            let module = src.join(&name);
            fs::create_dir_all(&module).unwrap();
            fs::write(module.join("lib.vro"), &source).unwrap();
            main.push_str(&format!("import .{name}\n"));
            dispatch.push_str(&format!(
                "    if name == \"{name}\" {{ {name}.run(); return }}\n"
            ));
            cases.push((name, source, expected));
        }
    }
    fs::write(
        src.join("main.vro"),
        format!("{main}{dispatch}    assert(false)\n}}\n"),
    )
    .unwrap();
    vero(root, &["check", "--all"], 0);
    for (level, format) in [("0", false), ("2", false), ("2", true)] {
        if format {
            vero(root, &["fmt"], 0);
            for (name, source, _) in &cases {
                let path = src.join(name).join("lib.vro");
                assert_ne!(&fs::read_to_string(path).unwrap(), source, "{name}");
            }
            vero(root, &["fmt", "--check"], 0);
        }
        vero(root, &["build", "--opt", level, "-o", "app"], 0);
        for (name, source, expected) in &cases {
            let result = Command::new(root.join("app"))
                .current_dir(root)
                .arg(name)
                .output()
                .unwrap();
            assert!(
                result.status.success()
                    && result.stdout == expected.as_bytes()
                    && result.stderr.is_empty(),
                "{name} opt={level} formatted={format}\n{source}\nexpected {expected:?}, got {result:?}"
            );
        }
    }
}

#[test]
fn indirect_call_spills_mixed_arguments_and_returns_an_owner() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    // Exceed both register banks on arm64 and x86-64. A runtime choice
    // keeps the indirect call live even in the optimized build.
    let params = "a: int, b: f64, c: int, d: f64, e: int, f: f64, g: int, h: f64,
                  i: int, j: f64, k: int, l: f64, m: int, n: f64, o: int, p: f64,
                  q: int, r: f64, s: int, t: f64, take label: Text";
    let source = format!(
        r#"import std.env.args
fn weighted({params}) -> (Text, int, f64) {{
    defer {{ print("leaving") catch _ => trap() }}
    let x = a + c*2 + e*3 + g*4 + i*5 + k*6 + m*7 + o*8 + q*9 + s*10
    let y = b + d*2.0 + f*3.0 + h*4.0 + j*5.0 + l*6.0 + n*7.0 + p*8.0 + r*9.0 + t*10.0
    return (take label, x, y)
}}
fn ends({params}) -> (Text, int, f64) {{ return (take label, a, t) }}
fn main() {{
    let call = if args().len() == 0 {{ weighted }} else {{ ends }}
    let (label, x, y) = call(1, 1.5, 2, 2.5, 3, 3.5, 4, 4.5, 5, 5.5,
                             6, 6.5, 7, 7.5, 8, 8.5, 9, 9.5, 10, 10.5, text("returned")?)
    print(label.str(), x, y)?
}}
"#
    );
    fs::write(root.join("main.vro"), source).unwrap();
    for opt in ["0", "2"] {
        vero(root, &["build", "main.vro", "--opt", opt, "-o", "app"], 0);
        for (args, expected) in [
            (&[][..], "leaving\nreturned 385 412.5\n"),
            (&["ends"][..], "returned 1 10.5\n"),
        ] {
            let out = Command::new(root.join("app")).args(args).output().unwrap();
            assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
            assert_eq!(out.stdout, expected.as_bytes(), "opt={opt}");
        }
    }
}

#[test]
fn fallible_call_drops_the_packet_at_the_owning_scope() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    // Event digits: callee defer (1), caller defer (2), drop (3), use (4).
    // Failure in argument two drops the staged packet before the caller's
    // defer; failure inside deliver drops it after the callee's defer.
    let source = r#"import std.sync.{Arc, Atomic}
struct Packet { body: Text, log: Arc[Atomic[int]] }
fn record(log: Arc[Atomic[int]], digit: int) {
    with events = log.inspect() { events.store(events.load() * 10 + digit) }
}
impl Drop for Packet {
    fn drop(mut self) { record(self.log, 3) }
}
fn second(n: int) -> int ! int { if n == 1 { fail 11 }; return n }
fn deliver(take packet: Packet, n: int) -> Packet ! int {
    let log = packet.log.share()
    defer record(log, 1)
    if n == 2 { fail 22 }
    return take packet
}
fn send(log: Arc[Atomic[int]], n: int) -> Packet ! int {
    defer record(log, 2)
    return deliver(Packet { body: text("payload") catch _ => trap(), log: log.share() }, second(n)?)?
}
fn main() {
    for n in 0..3 {
        let log = Arc.new(Atomic.new(0))?
        match send(log, n) {
            Ok(packet) => { print(packet.body.str())?; record(log, 4) }
            Err(code) => print(code)?
        }
        with events = log.inspect() { print(events.load())? }
    }
}
"#;
    fs::write(root.join("main.vro"), source).unwrap();
    for opt in ["0", "2"] {
        let out = vero(root, &["run", "main.vro", "--opt", opt], 0);
        assert!(out.stderr.is_empty(), "{out:?}");
        assert_eq!(out.stdout, b"payload\n1243\n11\n32\n22\n132\n", "opt={opt}");
    }
}

#[test]
fn nested_traversal_protects_the_selected_owner_and_snapshots_the_counter() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let source = r#"import std.sync.{Arc, Atomic}

struct Token { id: int, label: Text, log: Arc[Atomic[int]] }
fn mark(log: Arc[Atomic[int]], digit: int) {
    with events = log.inspect() { events.store(events.load() * 10 + digit) }
}
impl Drop for Token {
    fn drop(mut self) { mark(self.log, self.id) }
}
fn choose[T: Storable](take source: List[T], visit: (T) -> Result[int, int], mark: (int) -> void) -> (T, int)? ! int {
    var at = 0
    defer mark(8)
    'scan: for item in take source {
        at += 1
        defer mark(6)
        for _ in [1] {
            defer { mark(7); at += 10 }
            let code = visit(item)?
            if code == 0 { continue 'scan }
            if code == 1 { break 'scan }
            if code == 2 { return Some((item, at)) }
            if code == 3 { fail 33 }
        }
    }
    return None
}
fn main() {
    for stop in 1..5 {
        for op in 0..6 {
            let log = Arc.new(Atomic.new(0))?
            var items = List.[Token].new()
            for id in 1..4 {
                items.push(Token { id, label: text(f"n{id}")?, log: log.share() })?
            }
            var seen = 0
            let outcome = choose(take items, |item: Token| -> int ! int {
                seen = seen * 10 + item.id
                if item.id != stop { return 0 }
                if op == 4 { fail 44 }
                return op
            }, |digit| mark(log, digit))
            match take outcome {
                Ok(Some((token, at))) => { print(token.label.str(), at)?; mark(log, 9) },
                Ok(None) => print("none")?,
                Err(e) => print(e)?
            }
            with events = log.inspect() { print(stop, op, seen, events.load())? }
        }
    }
}
"#;
    fs::write(root.join("main.vro"), source).unwrap();

    // Simulate the two loop scopes, including the suffix still owned by the
    // list. A returned token is used (9) and destroyed only after dispatch.
    let mut expected = String::new();
    for stop in 1..=4 {
        for op in 0..6 {
            let exits = stop <= 3 && (1..=4).contains(&op);
            let visited = if exits { stop } else { 3 };
            let selected = exits && op == 2;
            let result = match op {
                2 if selected => format!("n{stop} {}", 1 + 11 * (stop - 1)),
                3 | 4 if exits => (op * 11).to_string(),
                _ => "none".into(),
            };
            let mut events = String::new();
            let mut seen = 0;
            for id in 1..=visited {
                seen = seen * 10 + id;
                events.push_str("76");
                if !selected || id != stop {
                    events.push_str(&id.to_string());
                }
            }
            for id in (visited + 1..=3).rev() {
                events.push_str(&id.to_string());
            }
            events.push('8');
            if selected {
                events.push_str(&format!("9{stop}"));
            }
            expected.push_str(&format!("{result}\n{stop} {op} {seen} {events}\n"));
        }
    }
    for opt in ["0", "1", "2", "3"] {
        let out = vero(root, &["run", "main.vro", "--opt", opt], 0);
        assert!(out.stderr.is_empty(), "{out:?}");
        assert_eq!(out.stdout, expected.as_bytes(), "opt={opt}");
    }
}

#[test]
fn nested_visitors_share_drop_readiness_for_conditional_replacements() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let source = r#"import std.sync.{Arc, Atomic}

struct Token { id: int, label: Text, log: Arc[Atomic[int]] }
struct Pair { left: Token, right: Token }
fn mark(log: Arc[Atomic[int]], digit: int) {
    with events = log.inspect() { events.store(events.load() * 10 + digit) }
}
impl Drop for Token {
    fn drop(mut self) { mark(self.log, self.id) }
}
fn make(log: Arc[Atomic[int]], id: int) -> Token {
    return Token { id, label: text(f"n{id}") catch _ => trap(), log: log.share() }
}
fn pick(log: Arc[Atomic[int]], n: int, restore: bool) -> Token? {
    var pair = Pair { left: make(log, 1), right: make(log, 2) }
    defer mark(log, 8)
    for i in [1, 2] {
        defer mark(log, 7)
        for _ in [1] {
            defer {
                if restore {
                    pair.left = make(log, 3 + i)
                    mark(log, pair.left.id)
                }
            }
            if i == n { return Some(take pair.left) }
        }
    }
    return None
}
fn main() {
    for n in 0..3 {
        for r in 0..2 {
            let log = Arc.new(Atomic.new(0))?
            if let Some(token) = pick(log, n, r == 1) {
                print(token.label.str())?
                mark(log, 9)
            }
            with events = log.inspect() { print(events.load())? }
        }
    }
}
"#;
    fs::write(root.join("main.vro"), source).unwrap();
    // Replacement of a live field drops its previous owner immediately.
    // A hole has nothing to drop. Outer defers (7,8) precede right/left
    // destruction, then the caller uses (9) and drops the selected token.
    let expected = concat!(
        "77821\n147457825\n",
        "n1\n78291\nn1\n4782491\n",
        "n1\n778291\nn4\n1475782594\n",
    );
    for opt in ["0", "1", "2", "3"] {
        let out = vero(root, &["run", "main.vro", "--opt", opt], 0);
        assert!(out.stderr.is_empty(), "{out:?}");
        assert_eq!(out.stdout, expected.as_bytes(), "opt={opt}");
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
        (
            "fn main() { print(missing) catch _ => assert(false) }",
            "V1010",
            "missing",
        ),
        (
            "fn main() { if 7 { print(1) catch _ => assert(false) } }",
            "V1010",
            "7",
        ),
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
