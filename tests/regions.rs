use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use vero::util::TempDir;

const LEDGER: &str = r#"
pub struct Ledger {
    balance: int,
    limit: int,
    events: int,
    marker: int,

    region accounting { balance }
    region policy { limit }
    region audit { events }
}

impl Ledger {
    pub fn new() -> Self { Ledger { balance: 0, limit: 9, events: 0, marker: 1 } }
    pub fn charge(mut(accounting) read(policy) self) {
        if self.balance < self.ceiling() { self.balance += 1 }
    }
    fn ceiling(read(policy) self) -> int { self.limit }
    pub fn record(read(policy) mut(audit) self) { self.events += self.ceiling() }
    pub fn set_limit(mut(policy) self, n: int) { self.limit = n }
    pub fn policy_limit(read(policy) self) -> int { self.ceiling() }
    pub fn reset_all(mut self) { self = Ledger.new() }
    pub fn totals(self) -> (int, int, int) { (self.balance, self.events, self.marker) }
    pub accessor entry(mut(accounting) read(policy) self) -> mut int {
        if self.ceiling() > 0 { yield mut self.balance }
    }
    pub accessor limit_entry(read(policy) self) -> read int { yield self.limit }
}

pub fn run_two(a: () -> void, b: () -> void) { a(); b() }
fn touch(mut n: int) { n += 1 }
fn read_ledger(ledger: Ledger) -> int { ledger.limit }
"#;

fn temp() -> TempDir {
    TempDir::new(&std::env::temp_dir()).unwrap()
}

fn write(root: &Path, path: &str, source: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, source).unwrap();
}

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
    String::from_utf8(out.stdout).unwrap()
}

fn reject(source: &str, code: &str, diagnostic: &str) {
    let dir = temp();
    write(dir.path(), "main.vro", source);
    let output = vero(dir.path(), &["check", "main.vro"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success() && stderr.contains(code) && stderr.contains(diagnostic),
        "wanted {code}: {diagnostic}\n{stderr}\n{source}"
    );
}

#[test]
fn rejects_invalid_region_declarations_and_signatures() {
    for (decl, message) in [
        ("region r { x } region r { y }", "duplicate region r"),
        ("region r { absent }", "unknown field absent in region r"),
        ("region r { x, x }", "duplicate field x in region r"),
        (
            "region r { x } region s { x }",
            "field x overlaps regions r and s",
        ),
    ] {
        reject(
            &format!("struct S {{ x: int, y: int, {decl} }}"),
            "V1003",
            message,
        );
    }
    for (param, message) in [
        ("read(missing) self", "unknown receiver region missing"),
        (
            "mut(policy) read(policy) self",
            "duplicate receiver region policy",
        ),
        (
            "mut(policy, policy) self",
            "duplicate receiver region policy",
        ),
        (
            "take(policy) self",
            "take self cannot have a regional footprint",
        ),
        (
            "take read(policy) self",
            "take self cannot have a regional footprint",
        ),
        (
            "mut read(policy) self",
            "cannot mix whole and regional receiver access",
        ),
        (
            "read(policy) x: Ledger",
            "regional footprints require an inherent self receiver",
        ),
    ] {
        reject(
            &format!("{LEDGER}\nimpl Ledger {{ fn bad({param}) {{}} }}"),
            "V1003",
            message,
        );
    }
    reject(
        "enum E { A }\nimpl E { fn bad(read(r) self) {} }",
        "V1003",
        "require a struct self receiver",
    );
    reject(
        "struct S { x: int }\nimpl S { fn bad(read(r) self) {} }",
        "V1003",
        "unknown receiver region r",
    );
}

#[test]
fn regional_self_checks_direct_transitive_and_captured_access() {
    for (method, message) in [
        (
            "fn bad(mut(accounting) self) -> int { self.limit }",
            "requires read(policy)",
        ),
        (
            "fn bad(mut(accounting) self) -> int { self.ceiling() }",
            "requires read(policy)",
        ),
        (
            "fn bad(mut(accounting) read(policy) self) { self.limit += 1 }",
            "requires mut(policy)",
        ),
        (
            "fn bad(mut(accounting) read(policy) self) { touch(mut self.limit) }",
            "requires mut(policy)",
        ),
        (
            "fn bad(mut(accounting) read(policy) self) { self.set_limit(5) }",
            "requires mut(policy)",
        ),
        (
            "fn bad(mut(accounting) read(policy) self) -> int { self.marker }",
            "field marker is outside",
        ),
        (
            "fn bad(mut(accounting, audit) read(policy) self) -> (int, int, int) { self.totals() }",
            "whole self access",
        ),
        (
            "fn bad(mut(accounting) self) -> Ledger { self }",
            "whole self access",
        ),
        (
            "fn bad(mut(accounting) self) -> int { read_ledger(self) }",
            "whole self access",
        ),
        (
            "fn bad(mut(accounting) self) { run_two(|| { let _ = read_ledger(self) }, || {}) }",
            "whole self access",
        ),
        (
            "fn bad(mut(accounting) self) { run_two(|| { let _ = self.ceiling() }, || {}) }",
            "requires read(policy)",
        ),
        (
            "accessor bad(mut(accounting) read(policy) self) -> mut int { yield mut self.limit }",
            "requires mut(policy)",
        ),
    ] {
        reject(
            &format!("{LEDGER}\nimpl Ledger {{ {method} }}"),
            "V1003",
            message,
        );
    }
}

#[test]
fn rejects_overlapping_loan_footprints_but_not_disjoint_fields() {
    for expr in [
        "run_two(|| { ledger.charge() }, || { ledger.set_limit(5) })",
        "run_two(|| { ledger.charge() }, || { ledger.reset_all() })",
        "run_two(|| { let _ = ledger.totals() }, || { ledger.record() })",
        "run_two(|| { ledger.charge() }, || { touch(mut ledger.limit) })",
        "run_two(|| { ledger.charge() }, || { let _ = ledger.balance })",
        "run_two(|| { touch(mut ledger.balance) }, || { ledger.charge() })",
        "if let mut value = ledger.entry() { ledger.charge(); value += 2 }",
        "if let mut value = ledger.entry() { ledger.set_limit(2); value += 2 }",
        "if let mut value = ledger.entry() { let _ = ledger.totals(); value += 2 }",
    ] {
        reject(
            &format!("{LEDGER}\nfn main() {{ var ledger = Ledger.new(); {expr} }}"),
            "V1004",
            "conflicts with a live loan",
        );
    }
    let dir = temp();
    let source = format!(
        r#"{LEDGER}
impl Ledger {{
    fn composite(mut(accounting, audit) read(policy) self) {{
        run_two(|| {{ self.charge(); self.balance += 1 }}, || {{ self.record() }})
    }}
}}
struct Wrapper {{ ledger: Ledger, spare: int }}
fn main() {{
    var wrapped = Wrapper {{ ledger: Ledger.new(), spare: 0 }}
    wrapped.ledger.composite()
    run_two(|| {{ wrapped.ledger.charge() }}, || {{ wrapped.ledger.marker += 1; wrapped.spare += 1 }})
    run_two(|| {{ wrapped.ledger.record() }}, || {{ let _ = wrapped.ledger.limit }})
    run_two(|| {{ let _ = wrapped.ledger.totals() }}, || {{ let _ = wrapped.ledger.policy_limit() }})
    assert(wrapped.ledger.totals() == (3, 18, 2))
    assert(wrapped.spare == 1)
}}
"#
    );
    write(dir.path(), "main.vro", &source);
    success(vero(dir.path(), &["run", "main.vro"]));
}

#[test]
fn readiness_and_full_receiver_authority() {
    let source = r#"
struct Input { size: int }

struct Processor[T] {
    input: Input,
    total: int,
    tag: T,
    region input { input }
    region accounting { total, tag }
}

impl[T] Processor[T] {
    fn count(read(input) self) -> int { self.input.size }
    fn charge(mut(accounting) self) { self.total += 1 }
    fn totals(self) -> (int, int) { (self.input.size, self.total) }
    fn all(read(input, accounting) self) -> (int, int) { self.totals() }
}

fn main() {
    var processor = Processor[int] { input: Input { size: 5 }, total: 0, tag: 42 }
    assert(processor.all() == (5, 0))
    let gone = take processor.input
    processor.charge()
    processor.input = Input { size: 7 }
    assert(processor.all() == (7, 1))
    assert(gone.size == 5)
}
"#;
    let dir = temp();
    write(dir.path(), "main.vro", source);
    success(vero(dir.path(), &["run", "main.vro"]));
    reject(
        &source.replace("processor.charge()", "let _ = processor.count()"),
        "V1001",
        "partially moved place processor",
    );
    reject(
        &source.replace("processor.charge()", "let _ = processor.totals()"),
        "V1001",
        "partially moved place processor",
    );
}

#[test]
fn returned_view_keeps_only_the_declared_regional_loan() {
    let source = r#"
struct Processor {
    bytes: Array[int, 1],
    total: int,
    region input { bytes }
    region accounting { total }
}

impl Processor {
    fn scan(read(input) self) -> Span[int] from self { self.bytes.span() }
    fn clear(mut(input) self) { self.bytes[0] = 0 }
    fn charge(mut(accounting) self) { self.total += 1 }
}

fn main() {
    var processor = Processor { bytes: [42], total: 0 }
    let bytes = processor.scan()
    processor.charge()
    assert(bytes[0] == 42)
    processor.clear()
    assert(processor.total == 1)
}
"#;
    let dir = temp();
    write(dir.path(), "main.vro", source);
    success(vero(dir.path(), &["run", "main.vro"]));
    reject(
        &source.replace("processor.charge()", "processor.clear()"),
        "V1004",
        "live loan on region input",
    );
}

#[test]
fn regional_writeback_preserves_receiver_view_dependencies() {
    let source = r#"
view struct Windows {
    input: Span[int],
    output: Span[int],
    region input { input }
    region output { output }
}

impl Windows {
    fn sync(mut(output) read(input) self) { self.output = self.input }
}

fn invoke(cb: () -> void) { cb() }

fn main() {
    var backing = [42]
    let other = [0]
    var windows = Windows { input: backing.span(), output: other.span() }
    windows.sync()
    windows.input = other.span()
    assert(windows.output[0] == 42)
    backing[0] = 1
}
"#;
    let dir = temp();
    for source in [
        source.into(),
        source.replace("windows.sync()", "invoke(|| { windows.sync() })"),
    ] {
        write(dir.path(), "main.vro", &source);
        success(vero(dir.path(), &["run", "main.vro"]));
        reject(
            &source.replace(
                "    assert(windows.output[0] == 42)\n    backing[0] = 1",
                "    backing[0] = 1\n    assert(windows.output[0] == 42)",
            ),
            "V1004",
            "conflicts with a live loan",
        );
    }
}

#[test]
fn native_cross_module_regional_methods_and_accessors() {
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'regional'\nentry = 'src'\n",
    );
    write(root, "src/processor/lib.vro", LEDGER);
    write(
        root,
        "src/main.vro",
        r#"
import .processor.{Ledger, run_two}

fn main() {
    var ledger = Ledger.new()
    run_two(|| { run_two(|| { ledger.charge() }, || { assert(ledger.policy_limit() == 9) }) },
            || { ledger.record() })
    if let mut balance = ledger.entry() {
        ledger.record()
        if let limit = ledger.limit_entry() {
            balance += 2
            assert(limit == 9)
        } else { assert(false) }
    } else { assert(false) }
    ledger.set_limit(20)
    ledger.charge()
    assert(ledger.totals() == (4, 18, 1))
}
"#,
    );
    write(
        root,
        "src/regions_test.vro",
        "test \"regional receiver loans\" { main() }\n",
    );
    for args in [
        &["check"][..],
        &["run"],
        &["build", "-o", "regional-app"],
        &["test"],
    ] {
        success(vero(root, args));
    }
    success(Command::new(root.join("regional-app")).output().unwrap());
    let output = success(vero(root, &["inspect", "src/processor", "--api"]));
    let api: Value = serde_json::from_str(&output).unwrap();
    let declarations = api["declarations"].as_array().unwrap();
    let decl = |name: &str| declarations.iter().find(|d| d["name"] == name).unwrap();
    assert_eq!(
        decl("Ledger")["regions"],
        json!(["accounting", "policy", "audit"])
    );
    assert_eq!(decl("Ledger")["fields"], json!([]));
    let footprint = json!({ "intent": "mut", "footprint": "regional", "regions": [
        { "name": "accounting", "intent": "mut" }, { "name": "policy", "intent": "read" }
    ]});
    assert_eq!(decl("Ledger.charge")["receiver"], footprint);
    assert_eq!(decl("Ledger.entry")["receiver"], footprint);
    assert!(
        decl("Ledger.charge")["signature"]
            .as_str()
            .unwrap()
            .contains("mut(accounting) read(policy) self")
    );
    for private in ["balance", "limit", "events", "marker", "ceiling"] {
        assert!(!output.contains(&format!("\"{private}\"")), "{output}");
    }

    write(
        root,
        "src/main.vro",
        r#"import .processor.{Ledger, run_two}
fn main() {
    var ledger = Ledger.new()
    run_two(|| { ledger.charge() },
            || { ledger.set_limit(5) })
}
"#,
    );
    let rejected = vero(root, &["check", "--message-format", "json"]);
    assert!(!rejected.status.success());
    let diag: Value = serde_json::from_slice(&rejected.stderr).unwrap();
    assert_eq!(diag["class"], "invalid_source");
    assert_eq!(diag["code"], "V1004");
    assert_eq!(
        diag["message"],
        "access conflicts with a live loan on region policy"
    );
    assert_eq!(diag["primary"]["line"], 5);
    assert_eq!(diag["related"][0]["line"], 4);
}
