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
    pub fn new() -> Self { return Ledger { balance: 0, limit: 9, events: 0, marker: 1 } }
    pub fn charge(mut(accounting) read(policy) self) {
        if self.balance < self.ceiling() { self.balance += 1 }
    }
    fn ceiling(read(policy) self) -> int { return self.limit }
    pub fn record(read(policy) mut(audit) self) { self.events += self.ceiling() }
    pub fn set_limit(mut(policy) self, n: int) { self.limit = n }
    pub fn policy_limit(read(policy) self) -> int { return self.ceiling() }
    pub fn reset_all(mut self) { self = Ledger.new() }
    pub fn totals(self) -> (int, int, int) { return (self.balance, self.events, self.marker) }
    pub accessor entry(mut(accounting) read(policy) self) -> mut int {
        if self.ceiling() > 0 { yield mut self.balance }
    }
    pub accessor limit_entry(read(policy) self) -> read int { yield self.limit }
}

pub fn run_two(a: () -> void, b: () -> void) { a(); b() }
fn touch(mut n: int) { n += 1 }
fn read_ledger(ledger: Ledger) -> int { return ledger.limit }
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

fn diag_json(source: &str) -> Value {
    let dir = temp();
    write(dir.path(), "main.vro", source);
    let output = vero(
        dir.path(),
        &["check", "main.vro", "--message-format", "json"],
    );
    assert!(!output.status.success(), "{source}");
    serde_json::from_slice(&output.stderr).unwrap()
}

fn line_of(source: &str, fragment: &str) -> usize {
    source
        .lines()
        .position(|line| line.contains(fragment))
        .unwrap()
        + 1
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
            "fn bad(mut(accounting) self) { return; self.set_limit(5) }",
            "requires mut(policy)",
        ),
        (
            "fn bad(mut(accounting) self) { run_two(|| { return; self.limit = 5 }, || {}) }",
            "requires mut(policy)",
        ),
        (
            "fn bad(mut(accounting) self) { run_two(|| { defer { self.balance += self.limit }; trap() }, || {}) }",
            "requires read(policy)",
        ),
        (
            "fn bad(mut(accounting) self) { return; self.limit = 5 }",
            "requires mut(policy)",
        ),
        (
            "fn bad(mut(accounting) self) { return; self.balance += self.limit }",
            "requires read(policy)",
        ),
        (
            "fn bad(mut(accounting) self) { defer { self.balance += self.limit }; trap() }",
            "requires read(policy)",
        ),
        (
            "fn bad(mut(accounting) self) -> int { return self.limit }",
            "requires read(policy)",
        ),
        (
            "fn bad(mut(accounting) self) -> int { return self.ceiling() }",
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
            "fn bad(mut(accounting) read(policy) self) -> int { return self.marker }",
            "field marker is outside",
        ),
        (
            "fn bad(mut(accounting, audit) read(policy) self) -> (int, int, int) { return self.totals() }",
            "whole self access",
        ),
        (
            "fn bad(mut(accounting) self) -> Ledger { return self }",
            "whole self access",
        ),
        (
            "fn bad(mut(accounting) self) -> int { return read_ledger(self) }",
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
        "var b = Box.new(take ledger)?; if let mut v = b.entry() { b.set_limit(2); v += 1 }",
        "var b = Box.new(take ledger)?; if let n = b.limit_entry() { b = Box.new(Ledger.new())?; print(n) catch _ => assert(false) }",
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
    fn count(read(input) self) -> int { return self.input.size }
    fn charge(mut(accounting) self) { self.total += 1 }
    fn totals(self) -> (int, int) { return (self.input.size, self.total) }
    fn all(read(input, accounting) self) -> (int, int) { return self.totals() }
}

fn main() {
    var processor = Processor.[int] { input: Input { size: 5 }, total: 0, tag: 42 }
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
    fn scan(read(input) self) -> view [int] from self { return self.bytes[..] }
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
fn scoped_exits_keep_the_result_region_not_the_visit_counter() {
    let record = r#"
pub struct Record {
    row: Text,
    count: int,
    region data { row }
    region stats { count }
}
impl Record {
    pub fn new() -> Record { return Record { row: text(" result ") catch _ => trap(), count: 0 } }
    pub fn text(read(data) self) -> Str from self { return self.row.str() }
    pub fn hits(read(stats) self) -> int { return self.count }
    pub fn charge(mut(stats) self) { self.count += 1 }
    pub fn replace(mut(data) self) { self.row = text("changed") catch _ => trap() }
    pub fn find(read(data) self, keys: Str) -> Str? from self {
        for key in keys.lines() {
            if key == "yes" { return Some(self.text().trim()) }
        }
        return None
    }
}
"#;
    let main = r#"
fn main() {
    var r = Record.new()
    let keys = "no\nyes"
    let saved: Str? = 'found: for {
        for key in keys.lines() {
            defer { r.charge() }
            if key == "yes" { break 'found Some(r.text().trim()) }
        }
        break None
    }
    r.charge()
    assert(r.text().trim() == (saved ?? ""))
    assert((saved ?? "") == "result")
    assert(r.hits() == 3)
    let again = r.find(keys)
    r.charge()
    assert((again ?? "") == "result")
    r.replace()
}
"#;
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'regional'\nentry = 'src'\n",
    );
    write(root, "src/rows/lib.vro", record);
    let refreshed = main
        .replace("defer { r.charge() }", "r.replace(); defer { r.charge() }")
        .replace("== \"result\"", "== \"changed\"");
    for caller in [
        main.to_owned(),
        refreshed.clone(),
        main.replace("defer { r.charge() }", "assert(r.hits() == 0)")
            .replace("hits() == 3", "hits() == 1"),
    ] {
        write(
            root,
            "src/main.vro",
            &format!("import .rows.Record\n{caller}"),
        );
        success(vero(root, &["run", "--no-cache"]));
        reject(
            &format!(
                "{record}{}",
                caller.replacen("    r.charge()\n", "    r.replace()\n", 1)
            ),
            "V1004",
            "live loan on region data",
        );
    }
    // The capture is still exclusive during traversal, even though the
    // loan that survives it is shared.
    let borrowed = refreshed
        .replace("let keys =", "let prior = r.text(); let keys =")
        .replace("assert(r.hits() == 3)", "assert(prior == \" result \")");
    write(
        root,
        "src/main.vro",
        &format!("import .rows.Record\n{borrowed}"),
    );
    let output = vero(root, &["check"]);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success() && stderr.contains("live loan on region data"),
        "{stderr}"
    );
    // An unrelated borrowed field doesn't change ownership of the data region.
    let labeled = record
        .replace(
            "pub struct Record {",
            "pub view struct Record { label: Str,",
        )
        .replace("Record { row: text", "Record { label: \"label\", row: text");
    write(root, "src/rows/lib.vro", &labeled);
    write(
        root,
        "src/main.vro",
        &format!("import .rows.Record\n{refreshed}"),
    );
    success(vero(root, &["run", "--no-cache"]));
    let shared = labeled.replace("region data { row }", "region data { row, label }");
    write(root, "src/rows/lib.vro", &shared);
    success(vero(root, &["run", "--no-cache"]));
    reject(
        &format!(
            "{shared}{}",
            refreshed.replacen("    r.charge()\n", "    r.replace()\n", 1)
        ),
        "V1004",
        "live loan on region data",
    );
    for caller in [main, &refreshed] {
        reject(
            &format!(
                "{record}{}",
                caller.replace("defer { r.charge() }", "defer { r.replace() }")
            ),
            "V1004",
            "live loan on region data",
        );
    }
    reject(
        &format!(
            "{record}{}",
            refreshed.replace(
                "break 'found Some(r.text().trim())",
                "let row = r.text(); r.replace(); break 'found Some(row.trim())"
            )
        ),
        "V1004",
        "live loan on region data",
    );
}

#[test]
fn regional_capture_also_protects_direct_reads_outside_named_regions() {
    reject(
        r#"
struct Row {
    text: Text,
    count: int,
    region stats { count }
}
impl Row {
    fn hits(read(stats) self) -> int { return self.count }
}
fn main() {
    var r = Row { text: text("saved")?, count: 0 }
    let saved: Str? = 'found: for {
        for key in "yes".lines() {
            if r.hits() == 0 { break 'found Some(r.text.str()) }
        }
        break None
    }
    r.text = text("changed")?
    assert((saved ?? "") == "saved")
}"#,
        "V1004",
        "conflicts with a live loan",
    );
}

#[test]
fn getter_liveness_follows_the_receiver_grant_not_the_result_selector() {
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'regional'\nentry = 'src'\n",
    );
    let library = r#"pub view struct Row {
    pub key: Str,
    pub tag: Str,
    pub value: Str,
    region header { key, tag }
    region body { value }
}
impl Row {
    pub fn name(read(header) self) -> Str from value self.key { return self.key }
}
"#;
    let main = r#"import .rows.Row
fn main() {
    var tag = text("tag")?
    var body = text("body")?
    let row = Row { key: "key", tag: tag.str(), value: body.str() }
    body = text("reuse")?
    for _ in [1, 2] { assert(row.name() == "key") }
}
"#;
    write(root, "src/rows/lib.vro", library);
    write(root, "src/main.vro", main);
    success(vero(root, &["run"]));

    // Keep the getter body and result source identical. A second region or
    // whole receiver can read body. Even the original grant can read tag.
    for (receiver, owner) in [
        ("read(header, body) self", "body"),
        ("self", "body"),
        ("read(header) self", "tag"),
    ] {
        let caller = main.replace(
            "body = text(\"reuse\")?",
            &format!("{owner} = text(\"reuse\")?"),
        );
        write(
            root,
            "src/rows/lib.vro",
            &library.replace("read(header) self", receiver),
        );
        write(root, "src/main.vro", &caller);
        let out = vero(root, &["check", "--message-format", "json"]);
        assert!(!out.status.success(), "{receiver}: {owner}");
        let diag: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(diag["code"], "V1004", "{diag}");
        assert_eq!(diag["primary"]["line"], line_of(&caller, "reuse"));
    }
}

#[test]
fn regional_value_source_forwards_private_views_not_receiver_storage() {
    let library = r#"pub view struct Row {
    name: Str,
    note: Str,
    region data { name }
    region diagnostics { note }
}
impl Row {
    pub fn new(name: Str) -> Self from value name { return Row { name, note: "" } }
    pub fn record(mut(diagnostics) self <= value note, note: Str) { self.note = note }
    pub fn name(read(data) self) -> Str from value self { return self.name }
}
"#;
    let caller = r#"import .rows.Row
fn main() {
    var name = text("first")?
    var note = text("old")?
    var row = Row.new(name.str())
    row.record(note.str())
    let saved = row.name()
    row = Row.new("second")
    note = text("reuse")?
    assert(saved == "first")
}
"#;
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'regional'\nentry = 'src'\n",
    );
    write(root, "src/rows/lib.vro", library);
    write(root, "src/main.vro", caller);
    success(vero(root, &["run", "--no-cache"]));
    for (api, main, conflict) in [
        (
            library.to_owned(),
            caller.replace("note = text(\"reuse", "name = text(\"reuse"),
            "reuse",
        ),
        (
            library.replace("read(data)", "read(data, diagnostics)"),
            caller.to_owned(),
            "reuse",
        ),
        (
            library.replace("from value self", "from self"),
            caller.to_owned(),
            "second",
        ),
    ] {
        write(root, "src/rows/lib.vro", &api);
        write(root, "src/main.vro", &main);
        let out = vero(root, &["check", "--message-format", "json"]);
        assert!(!out.status.success(), "{api}\n{main}");
        let diag: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(diag["code"], "V1004", "{diag}");
        assert_eq!(diag["primary"]["line"], line_of(&main, conflict), "{diag}");
    }
}

#[test]
fn regional_result_selectors_retain_the_stored_view_after_last_receiver_use() {
    let record = r#"
view struct Record {
    row: Str,
    count: int,
    region data { row }
    region stats { count }
}
impl Record {
    fn text(read(data) self) -> Str from value self.row { return self.row }
    fn hits(read(stats) self) -> int { return self.count }
}
"#;
    for lookup in [
        "Some(r.text().trim())",
        r#"'found: for {
            for key in "yes".lines() { break 'found Some(r.text().trim()) }
            break None
        }"#,
        r#"'found: for {
            for key in "yes".lines() {
                if r.hits() == 0 { break 'found Some(r.row.trim()) }
            }
            break None
        }"#,
    ] {
        // Do not touch r after the lookup: its liveness would hide a missing
        // dependency on the returned value.
        let source = format!(
            r#"{record}
fn main() {{
    var storage = text(" result ")?
    let r = Record {{ row: storage.str(), count: 0 }}
    let saved: Str? = {lookup}
    storage = text("changed")?
    assert((saved ?? "") == "result")
}}"#
        );
        reject(&source, "V1004", "conflicts with a live loan");
    }
}

const REGIONAL_ROWS: &str = r#"
view struct Row {
    pub tag: Str,
    pub vals: view [Str],
    region data { vals }
    region other { tag }
}
impl Row {
    fn get(read(data) self) -> Str from value self.vals[*] { return self.vals[0] }
    fn label(read(other) self) -> Str from value self.tag { return self.tag }
    fn opaque_label(read(other) self) -> Str from value self { return self.tag }
    fn values(read(data) self) -> view [Str] from value self.vals { return self.vals }
}
view struct Entry { row: Row }
"#;

#[test]
fn regional_receivers_keep_symbolic_span_selectors() {
    let dir = temp();
    for (setup, receiver) in [("", "rows[0]"), ("let alias = rows[..]", "alias[0]")] {
        let wrap = |source: &str, method: &str| {
            format!(
                r#"{REGIONAL_ROWS}
fn wrap(rows: view [Row]) -> Str from value rows[*].{source} {{
    {setup}
    return {receiver}.{method}()
}}
fn main() {{}}"#
            )
        };
        for (source, method) in [("vals[*]", "get"), ("tag", "opaque_label")] {
            write(dir.path(), "main.vro", &wrap(source, method));
            success(vero(dir.path(), &["check", "main.vro"]));
        }
        for (source, method) in [("tag", "get"), ("vals[*]", "label")] {
            reject(&wrap(source, method), "V1005", "returned view would escape");
        }
    }
}

#[test]
fn mutable_span_projections_keep_only_selected_backing() {
    let dir = temp();
    for setup in [
        "var alias = mut rows[..]",
        "var whole = mut rows[..]; var alias = mut whole[..1]",
    ] {
        let program = |projection: &str, mutation: &str, result: &str| {
            format!(
                r#"{REGIONAL_ROWS}
impl Row {{
    fn values_mut(mut(data) self) -> view [Str] from value self.vals {{ return self.vals }}
}}
fn main() {{
    var a = text("a")?
    var xs = ["ok"]
    var rows = [Row {{ tag: a.str(), vals: xs[..] }}]
    {setup}
    let saved = {projection}
    {mutation}
    print({result})?
}}"#
            )
        };
        let change = r#"a = text("changed")?"#;
        for projection in [
            "alias[0].vals",
            "alias[0].values()",
            "alias[0].values_mut()",
        ] {
            let valid = program(projection, change, "saved[0]");
            write(dir.path(), "main.vro", &valid);
            success(vero(dir.path(), &["check", "main.vro"]));
            let edit = r#"xs[0] = "changed""#;
            reject(&program(projection, edit, "saved[0]"), "V1004", edit);
        }
        reject(&program("alias[0].tag", change, "saved"), "V1004", change);
        // Unlike a copied vals descriptor, a slice of alias borrows rows itself.
        let edit = r#"rows[0].tag = "changed""#;
        reject(&program("alias[..]", edit, "saved[0].tag"), "V1004", edit);
        reject(
            &program("alias[0].vals", edit, "alias[0].tag"),
            "V1004",
            edit,
        );
    }
}

#[test]
fn mutable_span_traversal_tracks_sibling_backing() {
    let dir = temp();
    for setup in [
        "var alias = mut rows[..]",
        "var whole = mut rows[..]; var alias = mut whole[..1]",
    ] {
        let program = |visit: &str| {
            format!(
                r#"view struct Pair {{ tag: Str, val: Str }}
fn main() {{
    var a = text("a")?
    var rows = [Pair {{ tag: a.str(), val: "ok" }}]
    {setup}
    {visit}
    let saved = alias[0].val
    a = text("changed")?
    print(saved)?
}}"#
            )
        };
        let valid = program("for p in alias { print(p.tag)? }");
        write(dir.path(), "main.vro", &valid);
        success(vero(dir.path(), &["check", "main.vro"]));
        reject(
            &program("for mut p in alias { p.val = p.tag }"),
            "V1004",
            r#"a = text("changed")?"#,
        );
    }
}

#[test]
fn mutable_span_call_can_redistribute_sibling_backing() {
    let source = r#"view struct Pair { tag: Str, val: Str }
fn swap(mut pairs: [Pair]) {
    let tag = pairs[0].tag
    pairs[0].tag = pairs[0].val
    pairs[0].val = tag
}
fn main() {
    var a = text("a")?
    var rows = [Pair { tag: a.str(), val: "ok" }]
    var alias = mut rows[..]
    swap(mut alias)
    let saved = alias[0].val
    a = text("changed")?
    print(saved)?
}"#;
    reject(source, "V1004", "a = text(\"changed\")?");
    let dir = temp();
    write(
        dir.path(),
        "main.vro",
        &source.replace("swap(mut alias)", ""),
    );
    success(vero(dir.path(), &["check", "main.vro"]));
}

#[test]
fn regional_receivers_through_spans_keep_only_selected_backing() {
    let row = "Row { tag: a.str(), vals: xs[..] }";
    let entry = format!("Entry {{ row: {row} }}");
    let dir = temp();
    for (element, slice, receiver) in [
        (row, "", "alias[0]"),
        (row, "let sub = alias[..]", "sub[0]"),
        (&entry, "let sub = alias[..]", "sub[0].row"),
    ] {
        let program = |setup: &str, method: &str, mutation: &str, result: &str| {
            format!(
                r#"{REGIONAL_ROWS}
fn main() {{
    var a = text("a")?
    {setup}
    let rows = [{element}]
    let alias = rows[..]
    {slice}
    let saved = {receiver}.{method}()
    {mutation}
    print({result})?
}}"#
            )
        };
        let literal = r#"let xs = ["ok"]"#;
        let change = r#"a = text("changed")?"#;
        let valid = program(literal, "get", change, "saved");
        write(dir.path(), "main.vro", &valid);
        success(vero(dir.path(), &["check", "main.vro"]));
        let conflict = |setup, method, mutation, result| {
            reject(&program(setup, method, mutation, result), "V1004", mutation);
        };
        conflict(literal, "label", change, "saved");
        conflict("let xs = [a.str()]", "get", change, "saved");

        // Selecting [*] inherits the string's backing, not its array slot.
        // Returning the span itself must additionally keep xs borrowed.
        conflict(
            r#"var b = text("ok")?; let xs = [b.str()]"#,
            "get",
            r#"b = text("changed")?"#,
            "saved",
        );
        conflict(
            r#"var xs = ["ok"]"#,
            "values",
            r#"xs[0] = "changed""#,
            "saved[0]",
        );
    }
}

#[test]
fn regional_loop_exits_keep_every_possible_incoming_backing() {
    let library = r#"
pub view struct Cursor {
    pub row: Str,
    pub next: Str,
    region data { row }
    region pending { next }
}
impl Cursor {
    pub fn advance(mut(data) read(pending) self) { self.row = self.next }
    pub fn text(read(data) self) -> Str from value self.row { return self.row }
    pub fn reset(mut(data) self) { self.row = "reset" }
}
pub fn lookup(mut r: Cursor, keys: Str) -> Str? from value r {
    for key in keys.lines() {
        if key == "skip" { r.advance(); continue }
        return Some(r.text().trim())
    }
    return None
}
"#;
    let main = r#"import .rows.{Cursor, lookup}
fn main() {
    var a = text(" alpha ")?
    var b = text(" beta ")?
    var r = Cursor { row: a.str(), next: b.str() }
    let saved = lookup(mut r, "skip\nyes")
    r.reset()
    assert((saved ?? "") == "beta")
}"#;
    let inline = main.replace(
        r#"lookup(mut r, "skip\nyes")"#,
        r#"'found: for {
        for key in "skip\nyes".lines() {
            if key == "skip" { r.advance(); continue }
            defer { r.reset() }
            break 'found Some(r.text().trim())
        }
        break None
    }"#,
    );
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'regional'\nentry = 'src'\n",
    );
    write(root, "src/rows/lib.vro", library);
    for caller in [main, &inline] {
        write(root, "src/main.vro", caller);
        success(vero(root, &["run", "--no-cache"]));
        // Replace the receiver before touching either owner, so its own
        // liveness cannot hide a missing loan on the saved result.
        for owner in ["a", "b"] {
            let bad = caller.replace(
                "    r.reset()\n",
                &format!("    r = Cursor {{ row: \"x\", next: \"y\" }}\n    {owner} = text(\"changed\")?\n"),
            );
            write(root, "src/main.vro", &bad);
            let out = vero(root, &["check"]);
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                !out.status.success() && stderr.contains("conflicts with a live loan"),
                "{stderr}"
            );
        }
    }
    for field in ["row", "next"] {
        reject(
            &library.replace("from value r {", &format!("from value r.{field} {{")),
            "V1005",
            "returned view would escape",
        );
    }
    reject(
        &library.replace(
            "r.advance(); continue",
            "r.advance(); r.row = key; continue",
        ),
        "V1004",
        "conflicting loan acquired here and still held by 'r'",
    );
    // A broad result must still retain the receiver itself through cleanup.
    let broad = library
        .replace("from value self.row", "from self")
        .replace("from value r {", "from r {")
        .replace(
            "return Some(r.text()",
            "defer { r.reset() }; return Some(r.text()",
        );
    reject(&broad, "V1004", "live loan on region data");
}

#[test]
fn regional_cursor_can_leave_exclusive_scratch_outside_the_grant() {
    let library = r#"
pub view struct Cursor {
    pub row: Str,
    pub next: Str,
    pub scratch: view mut [int],
    region work { scratch }
    region data { row }
    region pending { next }
}
impl Cursor {
    pub fn advance(mut(data) read(pending) self) { self.row = self.next }
    pub fn text(read(data) self) -> Str from value self.row { return self.row }
    pub fn reset(mut(data) self) { self.row = "reset" }
    pub fn lookup(mut(data) read(pending) self, keys: Str) -> Str? from (value self.row, value self.next) {
        for key in keys.lines() {
            if key == "skip" { self.advance(); continue }
            return Some(self.text().trim())
        }
        return None
    }
}
"#;
    let main = r#"import .rows.Cursor
fn main() {
    var a = text(" alpha ")?
    var b = text(" beta ")?
    var nums = [1]
    var r = Cursor { row: a.str(), next: b.str(), scratch: mut nums[..] }
    let saved = r.lookup("skip\nyes")
    r.reset()
    r.scratch[0] = 2
    assert(r.scratch[0] == 2)
    assert(a.str() == " alpha ")
    assert(b.str() == " beta ")
    assert((saved ?? "") == "beta")
}"#;
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'regional'\nentry = 'src'\n",
    );
    write(root, "src/rows/lib.vro", library);
    write(root, "src/main.vro", main);
    success(vero(root, &["run", "--no-cache"]));

    // Neither owner may be replaced even after the last receiver use.
    for owner in ["a", "b"] {
        let bad = main.replace(
            "    assert((saved",
            &format!("    {owner} = text(\"new\")?\n    assert((saved"),
        );
        write(root, "src/main.vro", &bad);
        let out = vero(root, &["check"]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success()
                && stderr.contains("V1004")
                && stderr.contains(&format!("{owner} = text")),
            "{stderr}"
        );
    }
    reject(
        &library
            .replace("region work { scratch }", "")
            .replace("region data { row }", "region data { row, scratch }"),
        "V1005",
        "returned view would escape",
    );
}

#[test]
fn regional_exit_keeps_the_read_field_not_the_cleanup_scratch() {
    let library = r#"
pub view struct Cursor {
    pub row: Str,
    pub next: Str,
    pub scratch: view mut [int],
    region work { scratch }
    region data { row }
    region pending { next }
}
impl Cursor {
    pub fn text(read(data) self) -> Str from value self.row { return self.row }
    pub fn reset(mut(data) self) { self.row = "reset" }
    pub fn charge(mut(work) self) { self.scratch[0] += 1 }
    pub fn lookup(read(data) mut(work) self, keys: Str) -> Str? from value self.row {
        for key in keys.lines() {
            if key == "skip" { self.charge(); continue }
            defer { self.charge() }
            return Some(self.text().trim())
        }
        return None
    }
}
"#;
    let main = r#"import .rows.Cursor
fn main() {
    var a = text(" alpha ")?
    var b = text(" beta ")?
    var nums = [1]
    var r = Cursor { row: a.str(), next: b.str(), scratch: mut nums[..] }
    let saved = r.lookup("skip\nyes")
    r.reset()
    assert(r.scratch[0] == 3)
    nums[0] = 9
    b = text("new")?
    assert((saved ?? "") == "alpha")
}"#;
    let inline = main.replace(
        r#"r.lookup("skip\nyes")"#,
        r#"'found: for {
        for key in "skip\nyes".lines() {
            if key == "skip" { r.charge(); continue }
            defer { r.charge() }
            break 'found Some(r.text().trim())
        }
        break None
    }"#,
    );
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'regional'\nentry = 'src'\n",
    );
    write(root, "src/rows/lib.vro", library);
    for caller in [main, &inline] {
        write(root, "src/main.vro", caller);
        success(vero(root, &["run", "--no-cache"]));
        let bad = caller.replace("b = text(\"new\")?", "a = text(\"new\")?");
        write(root, "src/main.vro", &bad);
        let out = vero(root, &["check"]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success()
                && stderr.contains("V1004")
                && stderr.contains("a = text(\"new\")?"),
            "{stderr}"
        );
    }
    // Reading a stable field inside the loop does not imply it still
    // contains its original input at loop entry.
    let replaced = library
        .replace("read(data) mut(work)", "mut(data) read(pending) mut(work)")
        .replace(
            "        for key in keys.lines()",
            "        self.row = self.next\n        for key in keys.lines()",
        );
    reject(&replaced, "V1005", "returned view would escape");
    for load in ["self.row", "self.text()"] {
        let direct = format!(
            "{}        return Some({load})\n    }}\n}}",
            replaced.split_once("        for key").unwrap().0
        );
        reject(&direct, "V1005", "returned view would escape");
    }
    let corrected = replaced.replace("Str? from value self.row", "Str? from value self.next");
    write(root, "src/rows/lib.vro", &corrected);
    write(
        root,
        "src/main.vro",
        &main
            .replace("b = text(\"new\")?", "a = text(\"new\")?")
            .replace("== \"alpha\"", "== \"beta\""),
    );
    success(vero(root, &["run", "--no-cache"]));

    reject(
        &library.replace("Str? from value self.row", "Str? from value self.next"),
        "V1005",
        "returned view would escape",
    );
    let reset = library
        .replace("read(data) mut(work)", "mut(data) mut(work)")
        .replace("self.charge(); continue", "self.reset(); continue");
    write(root, "src/rows/lib.vro", &reset);
    write(
        root,
        "src/main.vro",
        &main
            .replace("== 3", "== 2")
            .replace("== \"alpha\"", "== \"reset\""),
    );
    success(vero(root, &["run", "--no-cache"]));
}

#[test]
fn regional_rebinding_keeps_independent_scratch_out_of_the_result() {
    let library = r#"
pub view struct Cursor {
    pub row: Str,
    pub next: Str,
    pub scratch: view mut [int],
    region work { scratch }
    region data { row }
    region pending { next }
}
impl Cursor {
    pub fn advance(mut(data) read(pending) self) { self.row = self.next }
    pub fn text(read(data) self) -> Str from value self.row { return self.row }
    pub fn reset(mut(data) self) { self.row = "reset" }
    pub fn charge(mut(work) self) { self.scratch[0] += 1 }
    pub fn lookup(mut(data) read(pending) mut(work) self, keys: Str) -> Str? from (value self.row, value self.next) {
        for key in keys.lines() {
            if key == "skip" { self.advance(); self.charge(); continue }
            defer { self.charge() }
            return Some(self.text().trim())
        }
        return None
    }
}
"#;
    let main = r#"import .rows.Cursor
fn main() {
    var a = text(" alpha ")?
    var b = text(" beta ")?
    var nums = [1]
    var r = Cursor { row: a.str(), next: b.str(), scratch: mut nums[..] }
    let saved = r.lookup("skip\nyes")
    r.reset()
    assert(r.scratch[0] == 3)
    nums[0] = 9
    assert((saved ?? "") == "beta")
}"#;
    let inline = main.replace(
        r#"r.lookup("skip\nyes")"#,
        r#"'found: for {
        for key in "skip\nyes".lines() {
            if key == "skip" { r.advance(); r.charge(); continue }
            defer { r.charge() }
            break 'found Some(r.text().trim())
        }
        break None
    }"#,
    );
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'regional'\nentry = 'src'\n",
    );
    write(root, "src/rows/lib.vro", library);
    for caller in [main, &inline] {
        write(root, "src/main.vro", caller);
        success(vero(root, &["run", "--no-cache"]));
        for owner in ["a", "b"] {
            let mutation = format!("{owner} = text(\"new\")?");
            write(
                root,
                "src/main.vro",
                &caller.replace("nums[0] = 9", &mutation),
            );
            let out = vero(root, &["check"]);
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                !out.status.success() && stderr.contains("V1004") && stderr.contains(&mutation),
                "{stderr}"
            );
        }
    }
    reject(
        &library.replace("(value self.row, value self.next)", "value self.row"),
        "V1005",
        "returned view would escape",
    );
    // A previous visit can now copy a view from scratch into the result.
    let linked = library
        .replace("view mut [int]", "view mut [Str]")
        .replace(
            "advance(mut(data) read(pending)",
            "advance(mut(data) read(work)",
        )
        .replace("self.row = self.next", "self.row = self.scratch[0]")
        .replace("self.scratch[0] += 1", "self.scratch[0] = \"done\"");
    reject(&linked, "V1005", "returned view would escape");
}

#[test]
fn regional_indirect_stores_preserve_closure_and_disjoint_regions() {
    let library = r#"
pub view struct Wrap { pub sp: view mut [Str] }
pub fn put(mut w: Wrap <= s, s: Str) { w.sp[0] = s }

pub view struct Cursor {
    pub rows: Array[Str, 2],
    pub row: Str,
    pub next: Str,
    pub label: Str,
    pub scratch: view mut [Str],
    region work { scratch }
    region data { rows, row }
    region pending { next }
    region meta { label }
}
impl Cursor {
    pub fn rows_mut(mut(data) self) -> view mut [Str] from self { return mut self.rows[..] }
    pub fn wrap_mut(mut(data) self) -> Wrap from self { return Wrap { sp: mut self.rows[..] } }
    pub fn peek(read(work) self) -> Str from value self.scratch[*] { return self.scratch[0] }
    pub fn text(read(data) self) -> Str from value self.row { return self.row }
    pub fn from_rows(mut(data) self) { self.row = self.rows[0] }
    pub fn charge(mut(work) self) { self.scratch[0] = "done" }
}
"#;
    let valid_main = r#"import .rows.Cursor
fn main() {
    var a = text("alpha")?
    var evil = text("evil")?
    var buf = ["init"]
    var r = Cursor {
        rows: ["x", "y"],
        row: "r",
        next: "n",
        label: a.str(),
        scratch: mut buf[..],
    }
    var sp = r.rows_mut()
    sp[0] = evil.str()
    let saved = r.label
    evil = text("freed")?
    assert(saved == "alpha")
}
"#;
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'regional'\nentry = 'src'\n",
    );
    write(root, "src/rows/lib.vro", library);
    write(root, "src/main.vro", valid_main);
    success(vero(root, &["run", "--no-cache"]));

    // Reading back from the mutated region retains the indirectly stored owner.
    write(
        root,
        "src/main.vro",
        &valid_main.replace("let saved = r.label", "let saved = r.rows[0]"),
    );
    let out = vero(root, &["check"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && stderr.contains("V1004") && stderr.contains("evil = text"),
        "{stderr}"
    );

    // An indirect store through a regional span cannot be hidden behind an
    // incoming `value self.rows[*]` return contract.
    let sneaky_method = format!(
        "{library}\nimpl Cursor {{\n    pub fn sneaky(mut(data) read(work) self) -> Str from value self.rows[*] {{\n        var sp = self.rows_mut()\n        sp[0] = self.peek()\n        return self.rows[0]\n    }}\n}}\n"
    );
    reject(&sneaky_method, "V1005", "returned view would escape");

    // Across loop visits, neither a derived MutSpan nor a wrapped MutSpan may
    // smuggle scratch backing into the shared regions.
    for body in [
        "var sp = self.rows_mut(); sp[0] = self.peek()",
        "var w = self.wrap_mut(); put(mut w, self.peek())",
    ] {
        let loop_lib = format!(
            "{library}
impl Cursor {{
    pub fn lookup(mut(data) read(pending) mut(work) self, keys: Str) -> Str? from (value self.row, value self.rows[*], value self.next) {{
        for key in keys.lines() {{
            if key == \"a\" {{ {body}; self.charge(); continue }}
            if key == \"b\" {{ self.from_rows(); continue }}
            return Some(self.text().trim())
        }}
        return None
    }}
}}
"
        );
        reject(&loop_lib, "V1005", "returned view would escape");
    }
}

#[test]
fn overwritten_visitor_stores_still_require_the_destination_region_grant() {
    let dir = temp();
    for body in [
        r#"self.text = path; self.text = """#,
        r#"for _ in [1] { self.text = path; self.text = ""; return }"#,
    ] {
        let source = format!(
            r#"
view struct Entry {{
    text: Str, file: Str,
    region content {{ text }}
    region origin {{ file }}
}}
impl Entry {{
    fn set(mut(content <= value line) mut(origin <= value path) self, line: Str, path: Str) {{
        for _ in [1] {{ {body} }}
    }}
}}
fn main() {{
    var entry = Entry {{ text: "old", file: "name" }}
    entry.set("new", "file")
    assert(entry.text == "")
}}
"#
        );
        reject(&source, "V1005", "writeback to region 'content'");
        write(
            dir.path(),
            "main.vro",
            &source.replace("self.text = path", "self.text = line"),
        );
        success(vero(dir.path(), &["run", "main.vro"]));
    }
}

#[test]
fn paired_writebacks_keep_region_sources_separate_on_both_exits() {
    let library = r#"pub view struct Entry {
    text: Str,
    file: Str,
    region content { text }
    region origin { file }
}
fn store(mut dst: Str <= value src, src: Str) { dst = src }
impl Entry {
    pub fn empty() -> Self { return Entry { text: "", file: "" } }
    pub fn text(read(content) self) -> Str from value self { return self.text }
    pub fn file(read(origin) self) -> Str from value self { return self.file }
    pub fn set(mut(content <= value line) mut(origin <= value path) self, line: Str, path: Str, stop: bool) -> ! int {
        if line.is_empty() { fail 1 }
        store(mut self.text, line)
        self.file = path
        if stop { fail 2 }
    }
}
"#;
    let caller = r#"import .rows.Entry
fn main() {
    var old = text("first")?
    var line = text("second")?
    var path = text("file")?
    var entry = Entry.empty()
    assert(entry.set(old.str(), "old", false) == Ok(()))
    assert(entry.set("", path.str(), false) == Err(1))
    assert(entry.text() == "first" and entry.file() == "old")
    assert(entry.set(line.str(), path.str(), true) == Err(2))
    assert(entry.file() == "file")
    let saved = entry.text()
    entry = Entry.empty()
    path = text("reuse")?
    assert(saved == "second")
}
"#;
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'regional'\nentry = 'src'\n",
    );
    write(root, "src/rows/lib.vro", library);
    write(root, "src/main.vro", caller);
    success(vero(root, &["fmt"]));
    success(vero(root, &["fmt", "--check"]));
    success(vero(root, &["run"]));
    let output = success(vero(root, &["inspect", "src/rows", "--api"]));
    let api: Value = serde_json::from_str(&output).unwrap();
    let set = api["declarations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["name"] == "Entry.set")
        .unwrap();
    let grants = "mut(content <= value line) mut(origin <= value path) self";
    assert!(set["signature"].as_str().unwrap().contains(grants));
    assert_eq!(
        set["receiver"]["regions"],
        json!([
            {"name": "content", "intent": "mut", "writeback_from": ["value line"]},
            {"name": "origin", "intent": "mut", "writeback_from": ["value path"]}
        ])
    );

    let reverse = caller
        .replace("saved = entry.text()", "saved = entry.file()")
        .replace("path = text(\"reuse", "line = text(\"reuse")
        .replace("saved == \"second\"", "saved == \"file\"");
    write(root, "src/main.vro", &reverse);
    success(vero(root, &["run"]));
    // After a call through a span, the same grants apply to its backing cell.
    let indirect = caller
        .replace(
            "var entry = Entry.empty()",
            "var entries = [Entry.empty()]\n    var rows = mut entries[..]",
        )
        .replace("entry.", "rows[0].")
        .replace("saved = rows[0]", "saved = entries[0]")
        .replace("    entry = Entry.empty()\n", "");
    write(root, "src/main.vro", &indirect);
    success(vero(root, &["run"]));
    let broad = library.replace(
        grants,
        "mut(content, origin) self <= (value line, value path)",
    );
    for (api, main) in [
        (
            library,
            caller.replace("path = text(\"reuse", "line = text(\"reuse"),
        ),
        (
            library,
            caller.replace("path = text(\"reuse", "old = text(\"reuse"),
        ),
        (
            library,
            reverse.replace("line = text(\"reuse", "path = text(\"reuse"),
        ),
        (
            library,
            indirect.replace("path = text(\"reuse", "line = text(\"reuse"),
        ),
        (&broad, caller.to_owned()),
    ] {
        write(root, "src/rows/lib.vro", api);
        write(root, "src/main.vro", &main);
        let out = vero(root, &["check", "--message-format", "json"]);
        assert!(!out.status.success(), "{main}");
        let diag: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(diag["code"], "V1004", "{diag}");
        assert_eq!(diag["primary"]["line"], line_of(&main, "reuse"));
    }

    for bad in [
        "self.text = path",
        "store(mut self.text, self.file)",
        "self.text = self.file",
    ] {
        reject(
            &library.replace("store(mut self.text, line)", bad),
            "V1005",
            "writeback to region 'content'",
        );
    }
    let wrapper = format!(
        "{library}\nimpl Entry {{ fn forward({grants}, line: Str, path: Str) -> ! int {{ self.set(line, path, true)? }} }}"
    );
    write(root, "src/rows/lib.vro", &wrapper);
    success(vero(root, &["check"]));
    reject(
        &wrapper.replacen(
            grants,
            "mut(content, origin) self <= (value line, value path)",
            1,
        ),
        "V1005",
        "writeback to region",
    );
}

#[test]
fn unbounded_grants_can_copy_incoming_but_not_newly_published_views() {
    let source = r#"view struct Pair {
    current: Str,
    prior: Str,
    region live { current }
    region history { prior }
}
impl Pair {
    fn rotate(mut(live <= value next) mut(history) self, next: Str) {
        self.prior = self.current
        self.current = next
    }
}
fn main() {
    var old = text("old")?
    var next = text("new")?
    var pair = Pair { current: old.str(), prior: "" }
    pair.rotate(next.str())
    let saved = pair.prior
    next = text("reuse")?
    assert(saved == "old")
}
"#;
    let dir = temp();
    write(dir.path(), "main.vro", source);
    success(vero(dir.path(), &["run", "main.vro"]));
    reject(
        &source.replace("next = text(\"reuse", "old = text(\"reuse"),
        "V1004",
        "conflicts with a live loan",
    );
    reject(
        &source.replace(
            "self.current = next",
            "self.current = next; self.prior = self.current",
        ),
        "V1005",
        "writeback to region 'history'",
    );
}

#[test]
fn bounded_region_checks_reachable_cells_and_copied_views() {
    let library = r#"pub view struct Cursor {
    pub scratch: view mut [Str],
    pub file: Str,
    region work { scratch }
    region origin { file }
}
impl Cursor {
    pub fn advance(mut(work <= value line) mut(origin <= value path) self, line: Str, path: Str) -> ! int {
        self.scratch[0] = line
        self.file = path
        fail 1
    }
}
"#;
    let caller = r#"fn main() {
    var line = text("first")?
    var path = text("file")?
    var old = text("old")?
    var buf = ["empty"]
    var cursor = Cursor { scratch: mut buf[..], file: old.str() }
    cursor.advance(line.str(), path.str()) catch _ => {};
    let saved = cursor.scratch[0]
    cursor.scratch[0] = "cleared"
    path = text("reuse")?
    old = text("reuse")?
    assert(saved == "first")
}
"#;
    let source = format!("{library}\n{caller}");
    let dir = temp();
    write(dir.path(), "main.vro", &source);
    success(vero(dir.path(), &["run", "main.vro"]));
    reject(
        &source.replace("path = text(\"reuse", "line = text(\"reuse"),
        "V1004",
        "conflicts with a live loan",
    );
    for bad in ["path", "self.file"] {
        reject(
            &library.replace("[0] = line", &format!("[0] = {bad}")),
            "V1005",
            "writeback to region 'work'",
        );
    }
    // A branch can select either region. Both must authorize the write.
    let either = library
        .replace("file: Str", "file: view mut [Str]")
        .replace("self.file = path", "self.file[0] = path")
        .replace("self.scratch[0] = line", "var dest = if line.is_empty() { mut self.file[..] } else { mut self.scratch[..] }\n        dest[0] = line");
    reject(&either, "V1005", "writeback to region 'origin'");
    write(
        dir.path(),
        "main.vro",
        &either.replace("origin <= value path", "origin <= (value line, value path)"),
    );
    success(vero(dir.path(), &["check", "main.vro"]));
}

#[test]
fn regional_bounds_require_a_single_writable_view_region() {
    for (grant, code, message) in [
        (
            "read(data <= value line) self",
            "V1010",
            "view-bearing mut region",
        ),
        (
            "mut(count <= value line) self",
            "V1010",
            "view-bearing mut region",
        ),
        (
            "mut(data <= value self) self",
            "V1010",
            "invalid writeback dependency",
        ),
        (
            "mut(data <= value line) self <= line",
            "V1010",
            "cannot combine",
        ),
        (
            "mut(data, count <= line) self",
            "V0301",
            "exactly one region",
        ),
        (
            "mut(data <= ()) self",
            "V0301",
            "at least one writeback origin",
        ),
    ] {
        reject(
            &format!(
                "view struct Row {{ text: Str, n: int, region data {{ text }} region count {{ n }} }}\nimpl Row {{ fn set({grant}, line: Str) {{}} }}"
            ),
            code,
            message,
        );
    }
}

#[test]
fn regional_writeback_preserves_receiver_view_dependencies() {
    let source = r#"
view struct Windows {
    input: view [int],
    output: view [int],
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
    var windows = Windows { input: backing[..], output: other[..] }
    windows.sync()
    windows.input = other[..]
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
fn regional_writeback_keeps_views_copied_out_of_scratch() {
    let library = r#"pub view struct Cursor {
    pub row: Str,
    pub scratch: view mut [Str],
    region result { row }
    region work { scratch }
}
impl Cursor {
    pub fn advance(mut(result) read(work) self, stop: bool) -> ! int {
        self.row = self.scratch[0]
        if stop { fail 1 }
    }
}
"#;
    let caller = r#"import .rows.Cursor
fn main() {
    var backing = text("first")?
    var buf = ["old"]
    var cursor = Cursor { row: "old", scratch: mut buf[..] }
    cursor.scratch[0] = backing.str()
    cursor.advance(true) catch _ => {};
    let saved = cursor.row
    cursor.scratch[0] = "cleared"
    assert(saved == "first")
    backing = text("released")?
}
"#;
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'regional'\nentry = 'src'\n",
    );
    write(root, "src/rows/lib.vro", library);
    for caller in [
        caller.to_owned(),
        caller.replace("advance(true)", "advance(false)"),
    ] {
        write(root, "src/main.vro", &caller);
        success(vero(root, &["run", "--no-cache"]));
        let bad = caller
            .replace("    assert(saved == \"first\")\n", "")
            .replace(
                "    backing = text(\"released\")?",
                "    backing = text(\"released\")?\n    print(saved) catch _ => assert(false)",
            );
        write(root, "src/main.vro", &bad);
        let out = vero(root, &["check", "--no-cache"]);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && stderr.contains("V1004") && stderr.contains("released"),
            "{stderr}"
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

fn main() { exercise() }
fn exercise() {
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

    var boxed = Box.new(take ledger) catch _ => trap()
    if let mut balance = boxed.entry() {
        boxed.record()
        if let limit = boxed.limit_entry() { balance += limit }
    }
    assert(boxed.totals() == (24, 38, 1))
    boxed.set_limit(0)
    if let mut balance = boxed.entry() { assert(false) } else { boxed.reset_all() }
    assert(boxed.totals() == (0, 0, 1))
}
"#,
    );
    write(
        root,
        "src/regions_test.vro",
        "test \"regional receiver loans\" { exercise() }\n",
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

#[test]
fn regional_receiver_diagnostics_point_to_receiver_and_region() {
    // Missing read grant: receiver first, then the region declaration.
    let source = format!(
        "{LEDGER}\nimpl Ledger {{ fn bad(mut(accounting) self) -> int {{ return self.limit }} }}"
    );
    let diag = diag_json(&source);
    assert_eq!(diag["code"], "V1003", "{diag}");
    assert_eq!(
        diag["message"], "regional receiver access requires read(policy)",
        "{diag}"
    );
    assert_eq!(
        diag["primary"]["line"],
        line_of(&source, "fn bad(mut(accounting) self) -> int"),
        "{diag}"
    );
    assert_eq!(diag["related"].as_array().unwrap().len(), 2, "{diag}");
    assert_eq!(
        diag["related"][0]["line"],
        line_of(&source, "fn bad(mut(accounting) self) -> int"),
        "{diag}"
    );
    assert_eq!(
        diag["related"][0]["label"], "regional receiver declared here",
        "{diag}"
    );
    assert_eq!(
        diag["related"][1]["line"],
        line_of(&source, "region policy"),
        "{diag}"
    );
    assert_eq!(
        diag["related"][1]["label"], "region 'policy' declared here",
        "{diag}"
    );

    // Insufficient mut grant for the same region.
    let source = format!(
        "{LEDGER}\nimpl Ledger {{ fn bad(mut(accounting) read(policy) self) {{ self.limit += 1 }} }}"
    );
    let diag = diag_json(&source);
    assert_eq!(diag["code"], "V1003", "{diag}");
    assert_eq!(
        diag["message"], "regional receiver access requires mut(policy)",
        "{diag}"
    );
    assert_eq!(diag["related"].as_array().unwrap().len(), 2, "{diag}");
    assert_eq!(
        diag["related"][0]["label"], "regional receiver declared here",
        "{diag}"
    );
    assert_eq!(
        diag["related"][1]["line"],
        line_of(&source, "region policy"),
        "{diag}"
    );
    assert_eq!(
        diag["related"][1]["label"], "region 'policy' declared here",
        "{diag}"
    );

    // Whole-self access: only the receiver declaration is cited.
    let source = format!(
        "{LEDGER}\nimpl Ledger {{ fn bad(mut(accounting) self) -> (int, int, int) {{ return self.totals() }} }}"
    );
    let diag = diag_json(&source);
    assert_eq!(diag["code"], "V1003", "{diag}");
    assert_eq!(
        diag["message"], "whole self access is not permitted by this regional receiver footprint",
        "{diag}"
    );
    assert_eq!(diag["related"].as_array().unwrap().len(), 1, "{diag}");
    assert_eq!(
        diag["related"][0]["line"],
        line_of(&source, "fn bad(mut(accounting) self) -> (int, int, int)"),
        "{diag}"
    );
    assert_eq!(
        diag["related"][0]["label"], "regional receiver declared here",
        "{diag}"
    );
}

#[test]
fn regional_read_only_capture_writebacks_pin_only_the_read_region() {
    let dir = temp();
    let root = dir.path();
    let shared = r#"
struct Store {
    pub name: Text,
    pub total: int,
    region meta { name }
    region stats { total }
}
impl Store {
    fn name_str(read(meta) self) -> Str from self { return self.name.str() }
    fn set_name(mut(meta) self, take t: Text) { self.name = take t }
    fn bump(mut(stats) self) { self.total += 1 }
}

view struct ViewStore {
    pub row: Str,
    pub count: int,
    region data { row }
    region stats { count }
}
impl ViewStore {
    fn current(read(data) self) -> Str from value self.row { return self.row }
    fn bump(mut(stats) self) { self.count += 1 }
}
"#;
    write(
        root,
        "main.vro",
        &format!(
            "{shared}\n{}",
            r#"
fn via_view_store(input: Str) -> Str? from value input {
    var vs = ViewStore { row: input, count: 0 }
    var saved: Str? = None
    for _ in [1, 2] {
        vs.bump()
        saved = Some(vs.current())
    }
    vs.bump()
    assert(vs.count == 3)
    return saved
}

fn main() {
    var store = Store { name: text("ok")?, total: 0 }
    var saved: Str? = None
    for _ in [1, 2] {
        store.bump()
        saved = Some(store.name_str())
    }
    store.bump()
    assert(saved == Some("ok") and store.total == 3)

    let text = text("hello")?
    assert(via_view_store(text.str()) == Some("hello"))
}
"#
        ),
    );
    success(vero(root, &["run", "main.vro"]));

    for (body, code, msg) in [
        (
            r#"
fn main() {
    var store = Store { name: text("ok")?, total: 0 }
    var saved: Str? = None
    for _ in [1, 2] {
        store.bump()
        saved = Some(store.name_str())
    }
    store.set_name(text("freed")?)
    assert(saved == Some("ok"))
}
"#,
            "V1004",
            "conflicts with a live loan on region meta",
        ),
        (
            r#"
fn main() {
    var store = Store { name: text("ok")?, total: 0 }
    var saved: Str? = None
    var step = 0
    for _ in [1, 2] {
        if step == 0 { saved = Some(store.name_str()) } else { store.set_name(text("freed")?) }
        step += 1
    }
    assert(saved == Some("ok"))
}
"#,
            "V1005",
            "undeclared or self-referential view dependency",
        ),
        (
            r#"
fn main() {
    var store = Store { name: text("ok")?, total: 0 }
    var saved: Str? = None
    var step = 0
    for _ in [1, 2] {
        if step == 0 {
            saved = Some(store.name_str())
        } else {
            store = Store { name: text("freed")?, total: 0 }
        }
        step += 1
    }
    assert(saved == Some("ok"))
}
"#,
            "V1005",
            "undeclared or self-referential view dependency",
        ),
        (
            r#"
fn bad() -> Str? {
    var store = Store { name: text("dead") catch _ => trap(), total: 0 }
    var saved: Str? = None
    for _ in [1] {
        store.bump()
        saved = Some(store.name_str())
    }
    return saved
}
fn main() {}
"#,
            "V1005",
            "returned view would escape its permitted backing storage",
        ),
        (
            r#"
fn bad(input: Str) -> Str? from value input {
    let local = text("dead") catch _ => trap()
    var vs = ViewStore { row: local.str(), count: 0 }
    var saved: Str? = None
    for _ in [1] {
        vs.bump()
        saved = Some(vs.current())
    }
    return saved
}
fn main() {}
"#,
            "V1005",
            "returned view would escape its permitted backing storage",
        ),
    ] {
        let dir = temp();
        write(dir.path(), "main.vro", &format!("{shared}\n{body}"));
        let out = vero(
            dir.path(),
            &["check", "main.vro", "--message-format", "json"],
        );
        assert!(!out.status.success(), "accepted:\n{body}");
        let diag: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(diag["code"], code, "{diag}");
        assert!(
            diag["message"].as_str().unwrap_or("").contains(msg),
            "{msg}: {diag}"
        );
    }
}
