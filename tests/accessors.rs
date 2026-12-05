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
        Slot { enabled: enabled, value: 1, bytes: [2, 3] }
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

    pub fn current(self) -> int { self.value }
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
    let captured = loop {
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
            serde_json::json!({"intent": intent, "type": "int"})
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
        let child = bytes.span()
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
            "loop { yield mut self.value }",
            "loop { yield",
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
        (
            "var other = Slot.new(true)\n    if let mut v = slot.entry() {\n        if let mut inner = other.entry() { inner += v }\n    }",
            "other.entry()",
            "V0501",
            "nested accessor continuations",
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
fn leak(mut slot: Slot) -> Span[u8] from slot {
    if let mut bytes = slot.buffer() {
        return bytes.span()
    }
    b""
}
fn main() {}
"#;
    let diagnostic = reject(
        &package(SLOT, caller),
        "V1005",
        "yielded place would escape",
        line(caller, "return bytes.span()"),
    );
    assert_eq!(diagnostic["related"][0]["line"], line(caller, "if let"));

    let caller = r#"import .storage.{Slot}
fn reject(bytes: Span[u8]) -> void ! Span[u8] from bytes { fail bytes }
fn leak(mut slot: Slot) -> void ! Span[u8] from slot {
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

    let caller = r#"import .storage.{Slot}
fn main() {
    var slot = Slot.new(true)
    var escaped: Span[u8] = b""
    if let mut bytes = slot.buffer() { escaped = bytes.span() }
    assert(escaped.len() == 2)
}
"#;
    reject(
        &package(SLOT, caller),
        "V1005",
        "yielded place would escape",
        line(caller, "escaped = bytes.span()"),
    );
}
