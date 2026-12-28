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

fn success(out: Output) {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

const SUPPLIER: &str = r#"
pub enum Control { More }
pub enum ScanError { Refused }

pub trait Visit[Item] {
    fn step(mut self, visit: (Item) -> Result[Control, ScanError]) -> Result[Control, ScanError]

    fn relay(mut self, visit: (Item) -> Result[Control, ScanError]) -> Result[Control, ScanError] {
        return self.step(visit)
    }
}

pub struct Supplier { next: int }
impl Supplier {
    pub fn new() -> Supplier { return Supplier { next: 0 } }
    pub fn current(self) -> int { return self.next }
    pub fn report(self, visit: (int) -> void) { visit(self.next) }
}

pub fn advance(mut self: Supplier, amount: int) {
    self.next += amount
}
pub fn sample(self: Supplier, visit: (int) -> void) { visit(self.next) }

impl Visit[int] for Supplier {
    fn step(mut self, callback) {
        self.next += 1
        return callback(self.next)
    }
}
"#;

const FORWARD: &str = r#"
fn forward[Item, S: Visit[Item]](mut source: S, visit: (Item) -> Result[Control, ScanError])
    -> Result[Control, ScanError] {
    return source.relay(visit)
}
"#;

fn project(main: &str) -> TempDir {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'callback_methods'\nroot = '.'\nentry = 'app'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("app/supply")).unwrap();
    fs::write(root.join("app/supply/supplier.vro"), SUPPLIER).unwrap();
    fs::write(
        root.join("app/main.vro"),
        format!("import .supply.{{Control, ScanError, Supplier, Visit}}\n{FORWARD}{main}"),
    )
    .unwrap();
    dir
}

#[test]
fn module_receivers_follow_the_type_not_the_imported_function_name() {
    let dir = project(
        r#"
import .supply.advance as bump
fn advance(mut supplier: Supplier, amount: int) { assert(false) }
fn main() {
    var source = Supplier.new()
    source.advance(2)
    bump(mut source, 3)
    source.sample(|n| assert(n == 5))
}
"#,
    );
    success(vero(dir.path(), &["run"]));

    for (body, reason) in [
        ("fn extra(self: Supplier) {}", "declaring module"),
        ("fn bad(s: Supplier) { s.advance(1) }", "cannot mutate"),
        ("fn bad(mut s: Supplier) { bump(s, 1) }", "argument intent"),
        (
            "fn bad(s: Supplier) { sample(s, |_| {}) }",
            "unresolved callable",
        ),
    ] {
        fs::write(
            dir.path().join("app/main.vro"),
            format!(
                "import .supply.Supplier\nimport .supply.advance as bump\n{body}\nfn main() {{}}"
            ),
        )
        .unwrap();
        let out = vero(dir.path(), &["check"]);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && err.contains(reason),
            "{body}: {err}"
        );
    }
}

#[test]
fn scoped_methods_specialize_callbacks_through_imported_impls_and_defaults() {
    let dir = project(
        r#"
struct State { supplier: Supplier, total: int }
fn main() {
    var state = State { supplier: Supplier.new(), total: 0 }
    let .Ok(_) = state.supplier.step(|n| { state.total += n; return Ok(.More) }) else { assert(false); return }
    let .Ok(_) = Visit.[int].step(mut state.supplier, visit: |n| { state.total += n; return Ok(.More) }) else { assert(false); return }
    let .Ok(_) = forward.[int, Supplier](mut state.supplier, |n| { state.total += n * 2; return Ok(.More) }) else { assert(false); return }
    let .Err(.Refused) = forward.[int, Supplier](mut state.supplier, |n| { state.total += n * 3; return Err(.Refused) }) else { assert(false); return }
    assert(state.supplier.current() == 4)
    assert(state.total == 21)
    state.supplier.report(|n| { state.total += n })
    Supplier.report(state.supplier, |n| { state.total *= n })
    assert(state.total == 100)
}
"#,
    );
    let root = dir.path();
    success(vero(root, &["check", "--manifest", "vero.toml"]));
    success(vero(root, &["run", "--manifest", "vero.toml"]));
}

#[test]
fn scoped_method_captures_cannot_overlap_receivers() {
    for call in [
        "source.report(|_| { source = Supplier.new() })",
        "source.sample(|_| { source = Supplier.new() })",
        "let _ = source.step(|_| { let _ = source.current(); return Ok(.More) })",
        "let _ = Visit.[int].step(mut source, |_| { let _ = source.current(); return Ok(.More) })",
        "let _ = forward.[int, Supplier](mut source, |_| { let _ = source.current(); return Ok(.More) })",
    ] {
        let dir = project(&format!(
            "fn main() {{\n    var source = Supplier.new()\n    {call}\n}}\n"
        ));
        let out = vero(
            dir.path(),
            &[
                "check",
                "--manifest",
                "vero.toml",
                "--message-format",
                "json",
            ],
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{call}");
        let diag: serde_json::Value = serde_json::from_str(&stderr).unwrap();
        assert_eq!(diag["code"], "V1004", "{call}: {stderr}");
        assert_eq!(diag["message"], "access conflicts with a live loan");
        let capture = call.rfind("source").unwrap();
        let receiver = call.find("source").unwrap();
        // Four leading spaces in the fixture, and JSON reports one-based columns.
        assert_eq!(diag["primary"]["col"], capture + 5, "{call}: {stderr}");
        assert_eq!(diag["related"][0]["col"], receiver + 5, "{call}: {stderr}");
    }
}
