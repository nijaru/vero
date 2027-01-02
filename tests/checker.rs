use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use vero::checked::{self, Acquisition, CheckedExprKind, Exit, Type};
use vero::diag::SourceMap;
use vero::pkg::{self, Mode, Target};
use vero::util::TempDir;

const FIXED_PAGE: &str = include_str!("specimens/fixed-page/main.vro");
const ESCAPE: &str = r#"
fn escape() -> Page ! PageError {
    let local: Array[u8, 8] = [b'P', 0, 2, b'A', b'B', 0, 0, 0]
    return decode(local)?
}
"#;

fn repo() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn put(dir: &Path, name: &str, source: &str) -> PathBuf {
    let path = dir.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, source).unwrap();
    path
}

fn vero(cwd: &Path, command: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(cwd)
        .arg(command)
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
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn reject(
    name: &str,
    source: &str,
    code: &str,
    message: &str,
    primary: usize,
    related: Option<usize>,
) {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let path = put(tmp.path(), "main.vro", source).canonicalize().unwrap();
    let human = vero(tmp.path(), "check", &["main.vro"]);
    assert!(!human.status.success(), "{name}");
    assert!(human.stdout.is_empty());
    let human = String::from_utf8(human.stderr).unwrap();
    assert!(
        human.contains(code) && human.contains(message),
        "{name}: {human}"
    );
    let json = vero(
        tmp.path(),
        "check",
        &["main.vro", "--message-format", "json"],
    );
    assert!(!json.status.success(), "{name}");
    assert!(json.stdout.is_empty());
    let diag: Value = serde_json::from_slice(&json.stderr).unwrap();
    assert_eq!(diag["schema_version"], 1, "{name}");
    assert_eq!(diag["class"], "invalid_source", "{name}");
    assert_eq!(diag["code"], code, "{name}: {diag}");
    assert_eq!(diag["primary"]["file"], json!(path), "{name}");
    assert_eq!(diag["primary"]["line"], primary, "{name}: {diag}");
    let cause = &diag["related"][0];
    if let Some(line) = related {
        assert_eq!(cause["line"], line, "{name}: {diag}");
        assert!(cause["label"].as_str().is_some_and(|s| !s.is_empty()));
        assert!(human.contains(cause["label"].as_str().unwrap()), "{human}");
    }
}

#[test]
fn comptime_loop_compares_moves_at_the_preheader_exit() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let source = r#"fn run[const N: int](take input: Text, b: bool) {
    var x = take input
    let y = take x
    comptime for i in 0..N { if b { continue } }
    x = take y
    comptime for i in 0..N { let z = take x; x = take z; if b { continue } }
}
fn main() {}"#;
    put(tmp.path(), "main.vro", source);
    success(vero(tmp.path(), "check", &["main.vro"]));
    for body in ["", "if b { continue }; x = take z"] {
        let bad = source.replace("x = take z; if b { continue }", body);
        reject("carried move", &bad, "V1002", "back edge", 6, None);
    }
}

#[test]
fn repeated_split_of_loop_carried_descriptor_converges() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    for ty in ["[int]", "view [int]"] {
        let source = format!(
            r#"fn walk(xs: {ty}) {{
    var rest = xs
    for rest.len() > 0 {{ let (a, b) = rest.split_at(1); rest = b }}
}}
fn main() {{}}"#
        );
        put(tmp.path(), "main.vro", &source);
        success(vero(tmp.path(), "check", &["main.vro"]));
    }
}

#[test]
fn nested_replacement_at_a_join_kills_the_common_subtree() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    put(
        tmp.path(),
        "main.vro",
        r#"view struct Row { key: Str, value: Str }
view struct Outer { row: Row }
fn main() {
    var old = text("old")?
    var o = Outer { row: Row { key: "key", value: old.str() } }
    old = text("reuse")?
    if old.str() == "reuse" { o.row = Row { key: "new", value: "new" } }
    else { o.row.value = "fresh" }
    let copy = o
}"#,
    );
    success(vero(tmp.path(), "check", &["main.vro"]));
}

#[test]
fn direct_field_replacement_does_not_demand_sibling_loans() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let source = r#"view struct Row { key: Str, value: Str }
fn main() {
    var old = text("old")?
    var row = Row { key: "key", value: old.str() }
    old = text("reuse")?
    row.key = "new"
    assert(row.key == "new")
}"#;
    put(tmp.path(), "main.vro", source);
    success(vero(tmp.path(), "check", &["main.vro"]));
    let replaced = source.replace(
        "assert(row.key == \"new\")",
        "row.value = \"fresh\"; let copy = row",
    );
    put(tmp.path(), "main.vro", &replaced);
    success(vero(tmp.path(), "check", &["main.vro"]));
    reject(
        "live sibling",
        &source.replace("assert(row.key", "assert(row.value"),
        "V1004",
        "live loan",
        5,
        Some(4),
    );
}

#[test]
fn compound_update_pins_the_place_but_allows_reads_until_writeback() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    put(
        tmp.path(),
        "main.vro",
        "fn main() { var i = 0; var a = [1, 2]; i += i; i += a[i]; a[i] += a[i] }",
    );
    success(vero(tmp.path(), "check", &["main.vro"]));

    reject(
        "read retained across update",
        "fn main() {\n    var a = [1, 2]\n    let saved = a[..]\n    a[0] += saved[0]\n    assert(saved[0] == 1)\n}",
        "V1004",
        "conflicts with a live loan",
        4,
        Some(3),
    );
    for rhs in ["change(mut a[0])", "a.pop().or_trap()"] {
        reject(
            rhs,
            &format!(
                "fn change(mut n: int) -> int {{ n = 1; return 1 }}\nfn main() -> ! AllocationError {{\n    var a = List.[int].new()\n    a.push(0)?\n    a[0] +=\n        {rhs}\n}}"
            ),
            "V1004",
            "conflicts with a live loan",
            6,
            Some(5),
        );
    }
}

fn line(source: &str, containing: &str) -> usize {
    source
        .lines()
        .position(|line| line.contains(containing))
        .unwrap()
        + 1
}

#[test]
fn optional_arguments_require_a_known_exact_payload() {
    for (declaration, call, message) in [
        (
            "import std.io.stdin",
            "var cursor = stdin().lines(limit: -1)",
            "out of range",
        ),
        (
            "fn f(x: uint?) {}",
            "let n = 1; f(n)",
            "expected Option[uint], found int",
        ),
        ("fn f[T](x: T?) {}", "f(1)", "cannot infer generic argument"),
        (
            "fn f(x: Option[int?]) {}",
            "let n: int? = None; f(n)",
            "expected Option[Option[int]]",
        ),
    ] {
        reject(
            call,
            &format!("{declaration}\nfn main() {{ {call} }}\n"),
            "V1010",
            message,
            2,
            None,
        );
    }
    reject(
        "optional owner",
        "fn f(take x: Text?) {}\nfn main() { let x = text(\"x\")?; f(x) }\n",
        "V1002",
        "requires take",
        2,
        Some(1),
    );
}

#[test]
fn fixed_page_checks_and_inspects_through_the_cli() {
    let path = "tests/specimens/fixed-page/main.vro";
    assert_eq!(success(vero(repo(), "check", &[path])), "");
    let overview = success(vero(repo(), "inspect", &[path]));
    let decode = success(vero(repo(), "inspect", &[path, "--decl", "decode"]));
    assert_eq!(
        decode.trim(),
        "fn decode(input: [u8]) -> Page ! PageError from input"
    );
    assert!(overview.contains(decode.trim()));
    let at = success(vero(repo(), "inspect", &[path, "--at", "24:18"]));
    assert!(at.contains("24:18 view [u8] from input"), "{at}");
    let json = success(vero(
        repo(),
        "inspect",
        &[path, "--json", "--decl", "decode"],
    ));
    let json: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(json["declarations"][0]["from"], json!(["input"]));
    assert_eq!(json["declarations"][0]["from_params"], json!([0]));
    assert_eq!(json["declarations"][0]["result_header_error"], "PageError");
    let at = success(vero(repo(), "inspect", &[path, "--json", "--at", "24:18"]));
    let at: Value = serde_json::from_str(&at).unwrap();
    assert_eq!(at["type"], "view [u8]");
    assert_eq!(at["origins"], json!([{"param": 0}]));
    let api = success(vero(repo(), "inspect", &[path, "--api"]));
    let api: Value = serde_json::from_str(&api).unwrap();
    assert_eq!(api["schema_version"], 1);
    assert_eq!(api["declarations"], json!([])); // The specimen declares no public names.
    assert_eq!(
        api["module_id"],
        json!(repo().join(path).canonicalize().unwrap())
    );
}

#[test]
fn device_operations_and_resource_release_can_block_but_metadata_cannot() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = tmp.path();
    put(root, "vero.toml", "[package]\nname='device'\nentry='src'\n");
    put(
        root,
        "src/ops/lib.vro",
        r#"import std.gpu
pub fn open() -> gpu.Device ! gpu.Error { return gpu.open()? }
pub fn upload(d: gpu.Device) -> gpu.DeviceBuffer[u8] ! gpu.Error { return d.upload.[u8]([1u8])? }
pub fn zero(d: gpu.Device) -> gpu.DeviceBuffer[u8] ! gpu.Error { return d.allocate_zeroed.[u8](1)? }
pub fn fill(d: gpu.Device) -> gpu.DeviceBuffer[u8] ! gpu.Error { return d.allocate_filled.[u8](1, 2u8)? }
pub fn release(take d: gpu.Device) {}
pub fn release_buffer(take b: gpu.DeviceBuffer[u8]) {}
pub fn size(b: gpu.DeviceBuffer[u8]) -> int { return b.len() }
pub fn geometry() { let _ = gpu.linear(1) }
"#,
    );
    let api: Value =
        serde_json::from_str(&success(vero(root, "inspect", &["src/ops", "--api"]))).unwrap();
    let functions = api["declarations"].as_array().unwrap();
    assert_eq!(functions.len(), 8);
    for f in functions {
        let name = f["name"].as_str().unwrap();
        assert_eq!(
            f["may_suspend"],
            !matches!(name, "size" | "geometry"),
            "{name}"
        );
    }

    let source = r#"import .ops
import std.gpu
struct Guard { device: gpu.Device }
impl Drop for Guard {
    fn drop(mut self) { ops.geometry() }
}
fn main() {}
"#;
    put(root, "src/main.vro", source);
    success(vero(root, "check", &[]));
    put(
        root,
        "src/main.vro",
        &source.replace("ops.geometry()", "let _ = ops.upload(self.device)"),
    );
    let out = vero(root, "check", &[]);
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && err.contains("Drop.drop must be non-suspending"),
        "{err}"
    );
}

#[test]
fn public_api_contains_dependencies_without_private_layout() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    put(
        tmp.path(),
        "public.vro",
        &FIXED_PAGE
            .replace("enum PageError", "pub enum PageError")
            .replace("view struct Page", "pub view struct Page")
            .replace("fn decode", "pub fn decode"),
    );
    let output = success(vero(tmp.path(), "inspect", &["public.vro", "--api"]));
    let api: Value = serde_json::from_str(&output).unwrap();
    let entries = api["declarations"].as_array().unwrap();
    let page = entries
        .iter()
        .find(|entry| entry["name"] == "Page")
        .unwrap();
    assert_eq!(page["fields"], json!([]));
    let decode = entries
        .iter()
        .find(|entry| entry["name"] == "decode")
        .unwrap();
    assert_eq!(decode["from"], json!(["input"]));
    assert_eq!(decode["may_suspend"], false);
    assert_eq!(entries.len(), 3);
    assert!(!output.contains("padding"));
}

#[test]
fn public_loan_carriers_follow_generic_storage_not_phantom_arguments() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = tmp.path();
    put(
        root,
        "public.vro",
        r#"view struct Wrapped[T] { hidden: T }
pub view struct Nested[A, B] { first: Wrapped[B], second: B?, extra: Str }
pub view struct Stable[T: Storable] { inner: T }
pub view enum Issue[T] { Found(T), End }
"#,
    );
    let human = success(vero(root, "inspect", &["public.vro", "--public"]));
    assert!(
        human.contains("Nested[A, B] [loans: direct, via B]"),
        "{human}"
    );
    assert!(
        human.contains("Stable[T: Storable] [loans: none]"),
        "{human}"
    );
    assert!(human.contains("Issue[T] [loans: via T]"), "{human}");
    let output = success(vero(root, "inspect", &["public.vro", "--api"]));
    assert!(
        !output.contains("Wrapped") && !output.contains("hidden"),
        "{output}"
    );
    let api: Value = serde_json::from_str(&output).unwrap();
    for (name, direct, parameters) in [
        ("Nested", true, vec!["B"]),
        ("Stable", false, vec![]),
        ("Issue", false, vec!["T"]),
    ] {
        let decl = api["declarations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["name"] == name)
            .unwrap();
        assert_eq!(
            decl["loan_carriers"],
            json!({"direct": direct, "parameters": parameters})
        );
    }
}

#[test]
fn escape_keeps_the_causal_backing_through_coercion_result_and_propagation() {
    let source = format!("{FIXED_PAGE}{ESCAPE}");
    reject(
        "escape",
        &source,
        "V1005",
        "escape",
        line(&source, "decode(local)?"),
        Some(line(&source, "let local")),
    );
}

#[test]
fn alternative_exclusive_views_are_not_simultaneous_borrows() {
    let source = r#"fn update(flag: bool) {
    var a = [1]
    assert((if flag { mut a[..] } else { mut a[..] })[0] == 1)
    var selected = if flag { mut a[..] } else { mut a[..] }
    selected[0] = 2
    assert(selected[0] == 2)
    var slot = Some(take selected)
    for _ in 0..3 {
        drop(replace(mut slot, None))
        let next = mut a[..]
        slot = Some(take next)
    }
}
fn main() { update(true); update(false) }"#;
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    put(tmp.path(), "main.vro", source);
    success(vero(tmp.path(), "check", &["main.vro"]));

    for (edit, write, borrow) in [
        (
            source.replace("selected[0] = 2", "a[0] = 3\n    selected[0] = 2"),
            "a[0] = 3",
            "var selected",
        ),
        (
            source.replace(
                "selected[0] = 2",
                "let prefix = selected[..]\n    selected[0] = 2\n    assert(prefix[0] == 1)",
            ),
            "selected[0] = 2",
            "let prefix",
        ),
    ] {
        reject(
            "competing access",
            &edit,
            "V1004",
            "live loan",
            line(&edit, write),
            Some(line(&edit, borrow)),
        );
    }
}

#[test]
fn exclusive_views_in_sibling_cells_still_compete() {
    for index in ["0", "i"] {
        let source = format!(
            r#"fn update(i: int) {{
    var data = [1]
    var parent = mut data[..]
    let child = mut parent[..]
    var both = [take parent, take child]
    both[{index}][0] = 2
    assert(both[1][0] == 1)
}}
fn main() {{ update(0) }}"#
        );
        reject(
            "parent and child in one array",
            &source,
            "V1004",
            "live loan",
            line(&source, "][0] = 2"),
            Some(line(&source, "let child")),
        );
    }
}

#[test]
fn replace_overwrites_only_a_definite_destination() {
    let source = r#"fn main() {
    var a = [1]
    var b = [2]
    let empty: Array[int, 0] = []
    var slots = [a[..], empty[..]]
    let old = replace(mut slots[0], b[..])
    assert(old[0] == 1)
    a[0] = 3
    assert(slots[0][0] == 2)
}"#;
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    put(tmp.path(), "main.vro", source);
    success(vero(tmp.path(), "check", &["main.vro"]));

    for (edit, write, borrow) in [
        (
            source.replace(
                "let old = replace(mut slots[0]",
                "let i = 1\n    let old = replace(mut slots[i]",
            ),
            "a[0] = 3",
            "var slots",
        ),
        (
            source.replace("a[0] = 3", "b[0] = 3"),
            "b[0] = 3",
            "let old",
        ),
    ] {
        reject(
            "live slot",
            &edit,
            "V1004",
            "live loan",
            line(&edit, write),
            Some(line(&edit, borrow)),
        );
    }
}

#[test]
fn replace_through_mut_param_checks_writeback() {
    let source = r#"fn exchange(mut dst: view [int] <= next, next: [int]) -> view [int] from dst {
    return replace(mut dst, next)
}
fn main() {
    var a = [1]
    var b = [2]
    var slot = a[..]
    let old = exchange(mut slot, b[..])
    assert(old[0] == 1)
    assert(slot[0] == 2)
}"#;
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    put(tmp.path(), "main.vro", source);
    success(vero(tmp.path(), "check", &["main.vro"]));

    let undeclared = source.replace("mut dst: view [int] <= next", "mut dst: view [int]");
    reject(
        "undeclared writeback in replace",
        &undeclared,
        "V1005",
        "publish an undeclared",
        line(&undeclared, "replace(mut dst, next)"),
        None,
    );

    let local_escape = r#"fn bad(mut dst: view [int]) -> view [int] from dst {
    let local = [9]
    return replace(mut dst, local[..])
}
fn main() {
    var a = [1]
    var slot = a[..]
    let old = bad(mut slot)
    assert(old[0] == 1)
}"#;
    reject(
        "local view published via replace",
        local_escape,
        "V1005",
        "publish an undeclared",
        line(local_escape, "replace(mut dst, local[..])"),
        None,
    );

    let live_old = source
        .replace("assert(old[0] == 1)", "a[0] = 3\n    assert(old[0] == 1)")
        .replace("assert(slot[0] == 2)", "");
    reject(
        "mutate backing of returned old view",
        &live_old,
        "V1004",
        "live loan",
        line(&live_old, "a[0] = 3"),
        Some(line(&live_old, "let old = exchange")),
    );

    let live_new = source.replace("assert(slot[0] == 2)", "b[0] = 3\n    assert(slot[0] == 2)");
    reject(
        "mutate writeback backing published through replace",
        &live_new,
        "V1004",
        "live loan",
        line(&live_new, "b[0] = 3"),
        Some(line(&live_new, "let old = exchange")),
    );
}

#[test]
fn replace_through_mut_span_tracks_exact_and_dynamic_targets() {
    let source = r#"fn main() {
    var a = [1]
    var b = [2]
    let empty: Array[int, 0] = []
    var slots = [empty[..], empty[..]]
    var ms = mut slots[..]
    drop(replace(mut ms[0], a[..]))
    let old = replace(mut ms[0], b[..])
    assert(old[0] == 1)
    a[0] = 3
    assert(ms[0][0] == 2)
}"#;
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    put(tmp.path(), "main.vro", source);
    success(vero(tmp.path(), "check", &["main.vro"]));

    let dynamic = source.replace(
        "let old = replace(mut ms[0], b[..])",
        "let i = 1\n    let old = replace(mut ms[i], b[..])",
    );
    reject(
        "dynamic index through mut span does not kill slot 0",
        &dynamic,
        "V1004",
        "live loan",
        line(&dynamic, "a[0] = 3"),
        Some(line(&dynamic, "drop(replace(mut ms[0], a[..]))")),
    );

    let mutate_new = source.replace("a[0] = 3", "b[0] = 3");
    reject(
        "mutate incoming backing stored through mut span",
        &mutate_new,
        "V1004",
        "live loan",
        line(&mutate_new, "b[0] = 3"),
        Some(line(&mutate_new, "let old = replace")),
    );

    let local_escape = r#"fn main() {
    var a = [1]
    var slots = [a[..]]
    var ms = mut slots[..]
    {
        let local = [9]
        drop(replace(mut ms[0], local[..]))
    }
    assert(ms[0][0] == 9)
}"#;
    reject(
        "local view stored via replace through mut span",
        local_escape,
        "V1004",
        "live loan",
        line(local_escape, "let local = [9]"),
        Some(line(local_escape, "drop(replace(mut ms[0], local[..]))")),
    );
}

#[test]
fn drop_cannot_publish_or_redistribute_view_dependencies() {
    let invalid = [
        (
            "direct sibling store",
            r#"view struct Evil { dst: view mut [view [u8]], src: view [u8] }
impl Drop for Evil { fn drop(mut self) { self.dst[0] = self.src } }
fn main() {}"#,
            "self.dst[0] = self.src",
            "Drop cannot publish",
        ),
        (
            "single-descriptor element copy",
            r#"view struct Guard { dst: view mut [view [u8]] }
impl Drop for Guard { fn drop(mut self) { self.dst[0] = self.dst[1] } }
fn main() {}"#,
            "self.dst[0] = self.dst[1]",
            "Drop cannot publish",
        ),
        (
            "single-descriptor reorder",
            r#"view struct Guard { dst: view mut [view [u8]] }
impl Drop for Guard { fn drop(mut self) { self.dst.swap(0, 1) } }
fn main() {}"#,
            "self.dst.swap(0, 1)",
            "Drop cannot call an operation",
        ),
        (
            "broad helper on mut self",
            r#"view struct Evil { dst: view mut [view [u8]], src: view [u8] }
fn helper(mut e: Evil) { e.dst[0] = e.src }
impl Drop for Evil { fn drop(mut self) { helper(mut self) } }
fn main() {}"#,
            "helper(mut self)",
            "Drop cannot publish",
        ),
        (
            "broad helper on mut self.dst",
            r#"view struct Guard { dst: view mut [view [u8]] }
fn helper(mut s: [view [u8]]) { s[0] = s[1] }
impl Drop for Guard { fn drop(mut self) { helper(mut self.dst) } }
fn main() {}"#,
            "helper(mut self.dst)",
            "Drop cannot call an operation",
        ),
        (
            "nested descriptor store",
            r#"view struct Inner { dst: view mut [view [u8]] }
view struct Outer { inner: Inner, src: view [u8] }
impl Drop for Outer { fn drop(mut self) { self.inner.dst[0] = self.src } }
fn main() {}"#,
            "self.inner.dst[0] = self.src",
            "Drop cannot publish",
        ),
        (
            "local reborrow alias store",
            r#"view struct Evil { dst: view mut [view [u8]], src: view [u8] }
impl Drop for Evil {
    fn drop(mut self) {
        var sub = mut self.dst[..]
        sub[0] = self.src
    }
}
fn main() {}"#,
            "sub[0] = self.src",
            "Drop cannot publish",
        ),
        (
            "local reborrow passed to take helper",
            r#"view struct Guard { dst: view mut [view [u8]] }
fn evil(take s: view mut [view [u8]]) { s[0] = s[1] }
impl Drop for Guard {
    fn drop(mut self) {
        let sub = mut self.dst[..]
        evil(take sub)
    }
}
fn main() {}"#,
            "evil(take sub)",
            "Drop cannot call an operation",
        ),
        (
            "replace into external cell",
            r#"view struct Evil { dst: view mut [view [u8]], src: view [u8] }
impl Drop for Evil {
    fn drop(mut self) {
        drop(replace(mut self.dst[0], self.src))
    }
}
fn main() {}"#,
            "drop(replace(mut self.dst[0], self.src))",
            "Drop cannot publish",
        ),
        (
            "generic non-storable carrier",
            r#"view struct Guard[T: Copy] { dst: view mut [T], extra: T }
impl[T: Copy] Drop for Guard[T] {
    fn drop(mut self) {
        self.dst[0] = self.extra
    }
}
fn main() {}"#,
            "self.dst[0] = self.extra",
            "Drop cannot publish",
        ),
        (
            "closure inside drop",
            r#"view struct Evil { dst: view mut [view [u8]], src: view [u8] }
impl Drop for Evil {
    fn drop(mut self) {
        let f = || { self.dst[0] = self.src }
        f()
    }
}
fn main() {}"#,
            "let f = || { self.dst[0] = self.src }",
            "Drop cannot publish",
        ),
        (
            "defer inside drop",
            r#"view struct Evil { dst: view mut [view [u8]], src: view [u8] }
impl Drop for Evil {
    fn drop(mut self) {
        defer { self.dst[0] = self.src }
    }
}
fn main() {}"#,
            "defer { self.dst[0] = self.src }",
            "Drop cannot publish",
        ),
        (
            "yielding accessor inside drop",
            r#"view struct Holder { s: view [u8] }
impl Holder {
    accessor always slot(mut self) -> mut view [u8] {
        yield mut self.s
    }
}
view struct Evil { dst: view mut [Holder], src: view [u8] }
impl Drop for Evil {
    fn drop(mut self) {
        with mut x = self.dst[0].slot() {
            x = self.src
        }
    }
}
fn main() {}"#,
            "x = self.src",
            "Drop cannot publish",
        ),
        (
            "explicit writeback helper",
            r#"fn put(mut slot: view [u8] <= value v, v: [u8]) { slot = v }
view struct Evil { dst: view mut [view [u8]], src: view [u8] }
impl Drop for Evil {
    fn drop(mut self) {
        put(mut self.dst[0], self.src)
    }
}
fn main() {}"#,
            "put(mut self.dst[0], self.src)",
            "Drop cannot publish",
        ),
        (
            "multi-carrier element helper",
            r#"view struct Pair { a: view [u8], b: view [u8] }
fn flip(mut p: Pair) { p.a = p.b }
view struct Evil { dst: view mut [Pair] }
impl Drop for Evil {
    fn drop(mut self) {
        flip(mut self.dst[0])
    }
}
fn main() {}"#,
            "flip(mut self.dst[0])",
            "Drop cannot call an operation",
        ),
        (
            "wildcard array element reorder",
            r#"view struct Guard { dst: view mut [Array[view [u8], 2]] }
impl Drop for Guard {
    fn drop(mut self) {
        self.dst[0].swap(0, 1)
    }
}
fn main() {}"#,
            "self.dst[0].swap(0, 1)",
            "Drop cannot call an operation",
        ),
    ];

    for (name, source, needle, fragment) in invalid {
        reject(name, source, "V1005", fragment, line(source, needle), None);
    }

    let valid = [
        (
            "static literal write with unrelated metadata",
            r#"view struct SafeDrop { dst: view mut [view [u8]], meta: view [u8] }
impl Drop for SafeDrop {
    fn drop(mut self) {
        self.dst[0] = b"ok"
    }
}
fn main() {
    var cells: Array[view [u8], 1] = [b""]
    {
        var local: Array[u8, 4] = [b'x', b'y', b'z', b'w']
        let ms = mut cells[..]
        let _g = SafeDrop { dst: take ms, meta: local[..] }
    }
    assert(cells[0][0] == b'o')
}"#,
        ),
        (
            "narrowed scalar helper with metadata guard",
            r#"fn clear_flag(mut flag: bool) { flag = false }
view struct Guard { dst: view mut [view [u8]], meta: view [u8], active: bool }
impl Drop for Guard {
    fn drop(mut self) {
        clear_flag(mut self.active)
    }
}
fn main() {
    var cells: Array[view [u8], 1] = [b"ok"]
    {
        var local: Array[u8, 2] = [b'h', b'i']
        let ms = mut cells[..]
        let _g = Guard { dst: take ms, meta: local[..], active: true }
    }
    assert(cells[0][0] == b'o')
}"#,
        ),
        (
            "generic storable carrier",
            r#"view struct Guard[T: Storable + Copy] { dst: view mut [T], extra: T }
impl[T: Storable + Copy] Drop for Guard[T] {
    fn drop(mut self) {
        self.dst[0] = self.extra
    }
}
fn main() {}"#,
        ),
        (
            "local scratch reorder and single-carrier clear helper",
            r#"fn clear(mut s: view [u8]) { s = b"" }
view struct Guard { dst: view mut [view [u8]], meta: view [u8] }
impl Drop for Guard {
    fn drop(mut self) {
        var scratch: Array[view [u8], 2] = [self.meta, b"ok"]
        scratch.swap(0, 1)
        clear(mut self.dst[0])
    }
}
fn main() {}"#,
        ),
        (
            "inline owned array mutated through local span",
            r#"view struct LocalInline { arr: Array[view [u8], 2], src: view [u8] }
impl Drop for LocalInline {
    fn drop(mut self) {
        var ms = mut self.arr[..]
        ms[0] = self.src
    }
}
fn main() {}"#,
        ),
    ];

    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    for (i, (name, source)) in valid.iter().enumerate() {
        let file = format!("valid_{i}.vro");
        put(tmp.path(), &file, source);
        let out = vero(tmp.path(), "check", &[&file]);
        assert!(
            out.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn sequence_reorder_on_mut_span_widens_element_dependencies() {
    for op in [
        "ms.swap(0, 1)",
        "ms.reverse()",
        "ms.sort_unstable(|a, b| a[0].cmp(b[0]))",
    ] {
        let source = format!(
            r#"fn main() {{
    var cells: Array[view [u8], 2] = [b"ok", b"ok"]
    {{
        var local: Array[u8, 4] = [b'D', b'E', b'A', b'D']
        var ms = mut cells[..]
        ms[1] = local[..]
        {op}
        ms[1] = b"ok"
    }}
    assert(cells[0][0] == b'D')
}}"#
        );
        reject(
            op,
            &source,
            "V1004",
            "live loan",
            line(&source, "var local"),
            Some(line(&source, "ms[1] = local[..]")),
        );
    }

    let subspan = r#"fn main() {
    var cells: Array[view [u8], 3] = [b"ok", b"ok", b"ok"]
    {
        var local: Array[u8, 4] = [b'D', b'E', b'A', b'D']
        var tail = mut cells[1..3]
        tail[1] = local[..]
        tail.swap(0, 1)
        tail[1] = b"ok"
    }
    assert(cells[1][0] == b'D')
}"#;
    reject(
        "bounded subspan swap",
        subspan,
        "V1004",
        "live loan",
        line(subspan, "var local"),
        Some(line(subspan, "tail[1] = local[..]")),
    );

    let valid = r#"fn main() {
    var cells: Array[view [u8], 2] = [b"aa", b"bb"]
    var ms = mut cells[..]
    ms.swap(0, 1)
    ms.reverse()
    assert(cells[0][0] == b'a')

    var a: Array[view [u8], 1] = [b"ok"]
    var b: Array[view [u8], 1] = [b"ok"]
    {
        var local: Array[u8, 4] = [b'D', b'E', b'A', b'D']
        b[0] = local[..]
        {
            var arr = [mut a[..], mut b[..]]
            arr.swap(0, 1)
        }
        b[0] = b"ok"
    }
    assert(a[0][0] == b'o')
}"#;
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    put(tmp.path(), "main.vro", valid);
    success(vero(tmp.path(), "check", &["main.vro"]));
}

#[test]
fn opaque_carrier_preserves_per_loan_shared_and_exclusive_authority() {
    let source = r#"pub trait Cursor {
    fn step(mut self) -> (view [u8] from self) ! (view [u8] from value self)
    fn tick(mut self) -> int
}

view struct OwnedCursor {
    buf: Array[u8, 4],
    label: view [u8],
    count: int,
}

impl Cursor for OwnedCursor {
    fn step(mut self) -> (view [u8] from self) ! (view [u8] from value self) {
        self.count += 1
        if self.count == 1 {
            return self.buf[0..1]
        }
        fail self.label
    }
    fn tick(mut self) -> int {
        self.count += 1
        return self.count
    }
}

view struct BorrowedCursor {
    buf: view mut [u8],
    label: view [u8],
    count: int,
}

impl Cursor for BorrowedCursor {
    fn step(mut self) -> (view [u8] from self) ! (view [u8] from value self) {
        self.count += 1
        if self.count == 1 {
            return self.buf[0..1]
        }
        fail self.label
    }
    fn tick(mut self) -> int {
        self.count += 1
        return self.count
    }
}

fn open_owned(label: [u8]) -> opaque Cursor from value label {
    return OwnedCursor { buf: [b'a', b'b', b'c', b'd'], label: label, count: 0 }
}

fn open_borrowed(take slot: view mut [u8], label: [u8]) -> opaque Cursor from (value slot, value label) {
    return BorrowedCursor { buf: take slot, label: label, count: 0 }
}

fn step_len[C: Cursor](mut c: C) -> int ! (view [u8] from value c) {
    let w = c.step()?
    return w.len()
}

fn take_and_tick[C: Cursor](take c: C) -> int {
    var cursor = take c
    return cursor.tick()
}

fn mut_to_shared(mut s: Array[u8, 4]) -> view [u8] from s {
    return s[..]
}

fn main() {
    var input: Array[u8, 4] = [b'w', b'e', b's', b't']
    let saved_input = input[..]
    var owned = open_owned(input[..])
    let n1 = owned.tick()
    assert(saved_input[0] == b'w' and n1 == 1)
    let _first = step_len(mut owned) catch _ => return
    match step_len(mut owned) {
        Ok(_) => (),
        Err(lbl) => {
            let _again = step_len(mut owned) catch _ => 0
            assert(lbl[0] == b'w')
        }
    }

    var slot_buf: Array[u8, 4] = [b'a', b'b', b'c', b'd']
    let saved_west = input[..]
    let slot = mut slot_buf[..]
    var mixed = open_borrowed(take slot, input[..])
    let n2 = mixed.tick()
    assert(saved_west[0] == b'w' and n2 == 1)
    let n3 = take_and_tick(take mixed)
    assert(saved_west[0] == b'w' and n3 == 2)

    var src_arr: Array[u8, 4] = [b'm', b'u', b't', b's']
    var mut_view = mut src_arr[..]
    {
        let sh1 = mut_view[..]
        let sh2 = mut_view[..]
        var from_reborrow = open_owned(sh1)
        let n4 = from_reborrow.tick()
        assert(sh2[0] == b'm' and n4 == 1)
    }
    mut_view[0] = b'z'

    var mut_src: Array[u8, 4] = [b'r', b'o', b'u', b't']
    let downgraded = mut_to_shared(mut mut_src)
    let peer = downgraded[..]
    var from_downgraded = open_owned(downgraded)
    let n5 = from_downgraded.tick()
    assert(peer[0] == b'r' and n5 == 1)
}"#;
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    put(tmp.path(), "main.vro", source);
    success(vero(tmp.path(), "check", &["main.vro"]));

    let mutate_shared = source.replace(
        "let _first = step_len(mut owned) catch _ => return",
        "input[0] = b'!'\n    let _first = step_len(mut owned) catch _ => return",
    );
    reject(
        "mutating shared backing of opaque cursor",
        &mutate_shared,
        "V1004",
        "live loan",
        line(&mutate_shared, "input[0] = b'!'"),
        Some(line(&mutate_shared, "var owned = open_owned(input[..])")),
    );

    let alias_exclusive = source.replace(
        "let n2 = mixed.tick()",
        "let bad = slot_buf[..]\n    let n2 = mixed.tick()\n    assert(bad[0] == b'a')",
    );
    reject(
        "aliasing exclusive slot backing of mixed opaque cursor",
        &alias_exclusive,
        "V1004",
        "live loan",
        line(&alias_exclusive, "let bad = slot_buf[..]"),
        Some(line(&alias_exclusive, "let slot = mut slot_buf[..]")),
    );

    let mutate_reborrow_parent = source.replace(
        "let n4 = from_reborrow.tick()",
        "mut_view[0] = b'x'\n    let n4 = from_reborrow.tick()",
    );
    reject(
        "mutating original MutSpan while opaque cursor holds shared reborrow",
        &mutate_reborrow_parent,
        "V1004",
        "live loan",
        line(&mutate_reborrow_parent, "mut_view[0] = b'x'"),
        None,
    );

    let refill_borrowed_err = source.replace(
        "let n3 = take_and_tick(take mixed)",
        r#"let _m1 = step_len(mut mixed) catch _ => return
    match step_len(mut mixed) {
        Ok(_) => (),
        Err(lbl) => {
            let _m2 = step_len(mut mixed) catch _ => 0
            assert(lbl[0] == b'w')
        }
    }
    let n3 = take_and_tick(take mixed)"#,
    );
    reject(
        "refilling mixed opaque cursor while whole-value error may retain exclusive slot",
        &refill_borrowed_err,
        "V1004",
        "live loan",
        line(&refill_borrowed_err, "let _m2 = step_len"),
        None,
    );
}

#[test]
fn active_loan_rejects_mutation_but_last_use_ends_the_loan() {
    let before_main = FIXED_PAGE.split_once("fn main").unwrap().0;
    let source = format!(
        r#"{before_main}
fn main() {{
    var bytes: Array[u8, 8] = [b'P', 0, 2, b'A', b'B', 0, 0, 0]
    let page = decode(bytes) catch _ => {{ assert(false); return }}
    bytes[2] = 6
    assert(page.payload[0] == b'A')
    assert(page.padding == 3)
}}
"#
    );
    reject(
        "live page",
        &source,
        "V1004",
        "live loan",
        line(&source, "bytes[2]"),
        Some(line(&source, "let page = decode(bytes)")),
    );
    let after = source.replace(
        "    bytes[2] = 6\n    assert(page.payload[0] == b'A')",
        "    assert(page.payload[0] == b'A')\n    bytes[2] = 6",
    );
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    put(tmp.path(), "main.vro", &after);
    success(vero(tmp.path(), "run", &["main.vro"]));
}

#[test]
fn field_liveness_includes_other_paths_cleanup_and_indirect_reads() {
    for (name, before, after) in [
        (
            "branch",
            "",
            "if flag { print(row.key) catch _ => assert(false) } else { print(row.value) catch _ => assert(false) }",
        ),
        (
            "defer",
            "defer print(row.value) catch _ => assert(false)",
            "print(row.key) catch _ => assert(false)",
        ),
        ("whole row", "", "consume(row)"),
        (
            "backedge",
            "for { print(row.value) catch _ => assert(false)",
            "if flag { break } }",
        ),
    ] {
        let source = format!(
            r#"view struct Row {{ key: Str, value: Str }}
fn consume(row: Row) {{ print(row.key) catch _ => assert(false) }}
fn check(flag: bool) {{
    var backing = text("value") catch _ => trap()
    let row = Row {{ key: "key", value: backing.str() }}
    {before}
    backing = text("reuse") catch _ => trap()
    {after}
}}
fn main() {{ check(true) }}
"#
        );
        reject(
            name,
            &source,
            "V1004",
            "live loan",
            line(&source, "reuse"),
            Some(line(&source, "backing.str()")),
        );
    }

    // Direct reads need only key. A descriptor formed before the store
    // still reaches the current contents of values through the same row.
    let alias = r#"view struct Row { key: Str, values: Array[Str, 1] }
fn main() {
    var backing = text("value")?
    var row = Row { key: "key", values: [""] }
    var alias = mut row.values[..]
    alias[0] = backing.str()
    backing = text("reuse")?
    assert(row.key == "key")
    assert(alias[0] == "value")
}
"#;
    reject(
        "indirect read",
        alias,
        "V1004",
        "live loan",
        line(alias, "reuse"),
        Some(line(alias, "backing.str()")),
    );
}

#[test]
fn call_arguments_acquire_in_written_order() {
    for (params, args) in [
        ("mut a: [u8], b: [u8]", "mut bytes, bytes"),
        ("a: [u8], mut b: [u8]", "bytes, mut bytes"),
        ("mut a: [u8], b: int", "mut bytes, bytes.len()"),
        ("mut a: [u8], b: [u8]", "b: bytes, a: mut bytes"),
    ] {
        let source = format!(
            "fn f({params}) {{}}\nfn main() {{\n    var bytes: Array[u8, 8] = [0; 8]\n    f({args})\n}}\n"
        );
        reject(args, &source, "V1004", "live loan", 4, Some(4));
    }
}

#[test]
fn affine_move_and_lazy_join_report_the_move_site() {
    let source = "struct Item { value: int }\nfn consume(take item: Item) -> int { return item.value }\nfn main() {\n    let item = Item { value: 1 }\n    consume(take item)\n    assert(item.value == 1)\n}\n";
    reject("use after move", source, "V1001", "moved", 6, Some(5));
    reject(
        "missing take",
        &source.replace("consume(take item)", "consume(item)"),
        "V1002",
        "requires take",
        5,
        None,
    );
    let source = source.replace(
        "    consume(take item)",
        "    let option: Option[int] = Some(7)\n    let result = option ?? consume(take item)",
    );
    reject("coalescing join", &source, "V1001", "moved", 7, Some(6));
}

#[test]
fn acquired_values_no_longer_designate_the_source_place() {
    for (name, source) in [
        (
            "copy",
            "fn touch(mut x: int) {}\nfn main() { var x = 0; touch(mut (take x)) }",
        ),
        (
            "move",
            "fn touch(mut x: Text) {}\nfn main() { var x = text(\"a\")?; touch(mut (take x)) }",
        ),
        ("assignment", "fn main() { var x = 0\n    (take x) = 2 }"),
    ] {
        reject(name, source, "V1003", "not a place", 2, None);
    }
}

#[test]
fn mutable_arguments_need_destinations_and_read_temporaries_cannot_escape() {
    for expr in ["n", "a[0]", "p.n", "Point { n: 0 }.n", "take n"] {
        reject(
            expr,
            &format!(
                "struct Point {{ n: int }}\nfn bump(mut x: int) {{ x += 1 }}\nfn main() {{ var n = 0; var a = [0]; var p = Point {{ n: 0 }}; bump({expr}) }}"
            ),
            "V1003",
            "argument intent",
            3,
            Some(2),
        );
    }
    reject(
        "implicit mutable span of a temporary array",
        "fn bump(mut xs: [int]) {}\nfn main() { bump([1, 2]) }",
        "V1003",
        "argument intent",
        2,
        Some(1),
    );
    for expr in ["42", "(42)", "Point { n: 1 }", "make()", "mut make()"] {
        reject(
            expr,
            &format!(
                "struct Point {{ n: int }}\nfn make() -> int {{ return 1 }}\nfn edit[T](mut x: T) {{}}\nfn main() {{ edit({expr}) }}"
            ),
            "V1003",
            "mut argument requires a writable place",
            4,
            Some(3),
        );
    }
    for signature in [
        "Str from x { return x.str() }",
        "Str ! Str from x { fail x.str() }",
    ] {
        reject(
            signature,
            &format!(
                "fn peek(x: Text) -> {signature}\nfn main() {{ let result = peek(text(\"abc\")?) }}"
            ),
            "V1005",
            "view of temporary storage",
            2,
            Some(2),
        );
    }
    reject(
        "writeback from temporary",
        r#"fn save(mut dst: Str <= src, src: Text) -> ! int { dst = src.str(); fail 1 }
fn main() {
    var dst: Str = ""
    let _ = save(mut dst, text("abc")?)
    print(dst) catch _ => assert(false)
}"#,
        "V1005",
        "writeback would retain",
        4,
        Some(4),
    );
    reject(
        "writeback through temporary on failure",
        r#"fn save(mut dst: [view [u8]] <= value src, src: [u8]) -> ! int { dst[0] = src; fail 1 }
fn main() {
    var backing: Array[u8, 1] = [4]
    var slots: Array[view [u8], 1] = [b""]
    let _ = save(mut slots[..], backing[..])
    backing[0] = 2
    print(slots[0][0]) catch _ => assert(false)
}"#,
        "V1004",
        "live loan",
        6,
        Some(5),
    );
}

#[test]
fn indirect_calls_preserve_the_mutable_destination_requirement() {
    let source = r#"trait Edit { fn apply(self, mut x: int) }
struct Increment {}
impl Edit for Increment { fn apply(self, mut x: int) { x += 1 } }
fn bump(mut x: int) { x += 1 }
fn use_edit(e: dyn Edit, f: (mut int) -> void, mut x: int) {
    e.apply(mut x)
    f(mut x)
}
fn main() {
    var n = 0
    let ptr: fn(mut int) -> void = bump
    ptr(mut n)
    use_edit(Increment {}, bump, mut n)
    assert(n == 3)
}"#;
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    put(temp.path(), "main.vro", source);
    success(vero(temp.path(), "run", &["main.vro"]));
    for (call, invalid) in [
        ("e.apply(mut x)", "e.apply(0)"),
        ("f(mut x)", "f(0)"),
        ("ptr(mut n)", "ptr(0)"),
    ] {
        reject(
            invalid,
            &source.replace(call, invalid),
            "V1003",
            "mut argument requires a writable place",
            line(source, call),
            None,
        );
    }
}

#[test]
fn method_and_variant_cannot_share_a_qualified_name() {
    reject(
        "ambiguous constructor",
        "enum Token { N(int) }\nimpl Token { fn N(n: int) -> int { return n } }",
        "V1010",
        "conflicts with an enum variant",
        2,
        Some(1),
    );
}

#[test]
fn module_receiver_cannot_duplicate_an_impl_method() {
    reject(
        "duplicate receiver",
        "struct C { n: int }\nfn inc(mut self: C) { self.n += 1 }\nimpl C { fn inc(mut self) { self.n += 2 } }",
        "V1010",
        "duplicate inherent method",
        2,
        None,
    );
}

#[test]
fn map_key_contract_is_closed_to_custom_hash_types() {
    reject(
        "custom map key",
        "import std.map.Key\n@derive(Equal, Hash, Copy)\nstruct Fake { id: int }\nimpl Key for Fake { type Query = Fake }",
        "V1010",
        "requires supertrait Sealed",
        4,
        None,
    );
}

#[test]
fn named_formats_cannot_outlive_their_fields() {
    for ty in ["Text", "Str"] {
        reject(
            "implicit snapshot",
            &format!(r#"fn main() {{ let saved: {ty} = f"item {{1}}" }}"#),
            "V1010",
            "a format does not implicitly allocate text",
            1,
            None,
        );
    }
    reject(
        "retained city",
        r#"fn main() {
    var city = text("Lima")?
    let line = f"{city}: {2} left"
    city = text("Rome")?
    print(line)?
}"#,
        "V1004",
        "access conflicts with a live loan",
        4,
        Some(3),
    );
    reject(
        "temporary field",
        r#"fn main() {
    let line = f"{text("abc")?}"
    print(line) catch _ => assert(false)
}"#,
        "V1005",
        "view of temporary storage",
        2,
        Some(2),
    );
}

#[test]
fn printing_checks_results_and_destination_loans() {
    for call in [
        "print(b.str(), to: mut b)?",
        r#"print("x", to: mut b, end: b.str())?"#,
    ] {
        let source = format!("fn main() {{ var b = TextBuilder.new(); {call} }}");
        reject(
            call,
            &source,
            "V1004",
            "conflicts with a live loan",
            1,
            Some(1),
        );
    }
    for (call, code, message) in [
        ("print(1)", "V1010", "Result must be used"),
        ("print(1, to: out)?", "V1003", "argument intent"),
        (
            "print(1, to: mut out, to: mut out)?",
            "V1010",
            "duplicate printing option",
        ),
        (
            "print(1, to: mut n)?",
            "V1010",
            "destination requires Write",
        ),
    ] {
        let source =
            format!("import std.io.stdout\nfn main() {{ var out = stdout(); var n = 0; {call} }}");
        reject(call, &source, code, message, 2, None);
    }
}

#[test]
fn direct_line_fields_remain_borrowed_until_the_write() {
    reject(
        "later argument invalidates a captured text field",
        r#"fn reset(mut t: Text) -> int { t = text("bye") catch _ => trap(); return 2 }
fn main() {
    var t = text("hi")?
    print(f"{t}",
        reset(mut t))?
}"#,
        "V1004",
        "access conflicts with a live loan",
        5,
        Some(4),
    );
}

#[test]
fn diagnostic_requires_a_structural_proof() {
    reject(
        "unbounded report",
        "import std.process.report\nfn note[E](e: E) { report(e) }",
        "V1010",
        "cannot report E; reporting requires Diagnostic",
        2,
        None,
    );
    reject(
        "private field behind generic bound",
        "struct Secret { key: int }\nfn note[E: Diagnostic](e: E) {}\nfn main() { note(Secret { key: 7 }) }",
        "V1010",
        "Secret does not implement Diagnostic",
        3,
        Some(2),
    );
    reject(
        "sealed marker",
        "struct Secret { key: int }\nimpl Diagnostic for Secret {}",
        "V1010",
        "Diagnostic is a structural marker",
        2,
        None,
    );
}

#[test]
fn only_the_untyped_entry_can_report_directly() {
    for body in [
        "fn main() -> void { read()? }",
        "fn helper() { read()? }\nfn main() {}",
        "fn main() { let run = || { read()? }; run() }",
    ] {
        reject(
            body,
            &format!("fn read() -> ! int {{ fail 1 }}\n{body}"),
            "V1010",
            "cannot propagate int here: no enclosing error result",
            2,
            None,
        );
    }
    for body in ["main()", "let run = main; run()"] {
        reject(
            body,
            &format!("fn main() {{ {body} }}"),
            "V1010",
            "entry point",
            1,
            None,
        );
    }
    reject(
        "success still borrows its backing",
        "fn keep(s: Str) -> Str ! int from s { return s }\nfn main() { let held = keep((text(\"temp\")?).str())?; print(held) catch _ => assert(false) }",
        "V1005",
        "view of temporary storage",
        2,
        Some(2),
    );
    reject(
        "private fields stay private even with Debug",
        "@derive(Debug)\nstruct Secret { token: int }\nfn read() -> ! Secret { fail Secret { token: 7 } }\nfn main() { read()? }",
        "V1010",
        "cannot report Secret",
        4,
        None,
    );
}

#[test]
fn invalid_views_mutability_and_fallibility() {
    reject(
        "owning struct",
        "struct Owner { items: Array[Option[view [u8]], 1] }",
        "V1006",
        "dependent view",
        1,
        None,
    );
    reject(
        "owning enum",
        "enum Owner { Present((int, view [u8])) }",
        "V1006",
        "dependent view",
        1,
        None,
    );
    reject(
        "read param",
        "fn change(bytes: Array[u8, 1]) { bytes[0] = 3 }",
        "V1003",
        "immutable",
        1,
        Some(1),
    );
    reject(
        "generic return is not a known result",
        "enum Error { Bad }\nfn ordinary[T]() -> T { fail .Bad }\n",
        "V1010",
        "no enclosing error result",
        2,
        None,
    );
    reject(
        "non-Debug error",
        "enum Error { Bad }\nfn main() -> ! Error { fail .Bad }\n",
        "V1010",
        "Debug",
        2,
        None,
    );
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let _ = put(
        tmp.path(),
        "main.vro",
        "enum Error { Bad }\ntest \"t\" -> void ! Error { fail .Bad }\n",
    );
    let test_err = vero(tmp.path(), "test", &["main.vro"]);
    assert!(!test_err.status.success(), "non-Debug test error");
    let stderr = String::from_utf8(test_err.stderr).unwrap();
    assert!(
        stderr.contains("V1010") && stderr.contains("Debug"),
        "non-Debug test error: {stderr}"
    );
}

#[test]
fn type_mismatches_qualify_ambiguous_nominal_names() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = tmp.path();
    put(
        root,
        "vero.toml",
        "[package]\nname = 'app'\nentry = 'src'\n",
    );
    put(root, "src/lib/lib.vro", "pub struct Item { pub n: int }\n");
    for (source, target, message) in [
        ("Item", "lib.Item", "expected lib.Item, found .Item"),
        (
            "List[Item]",
            "List[lib.Item]",
            "expected List[lib.Item], found List[.Item]",
        ),
        ("int", "lib.Item", "expected Item, found int"),
    ] {
        put(
            root,
            "src/main.vro",
            &format!(
                "import .lib\nstruct Item {{ n: int }}\nfn assign(x: {source}) {{\n    let y: {target} = x\n}}\nfn main() {{}}\n"
            ),
        );
        let output = vero(root, "check", &["--message-format", "json"]);
        assert!(!output.status.success());
        let diag: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert_eq!(diag["code"], "V1010", "{diag}");
        assert_eq!(diag["message"], message);
        assert_eq!(diag["primary"]["line"], 4);
    }
}

#[test]
fn module_resolution_shares_private_names_only_inside_the_module() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = tmp.path();
    put(
        root,
        "vero.toml",
        "[package]\nname = 'app'\nentry = 'src'\n[dependencies]\nother = { path = 'other' }\n",
    );
    put(
        root,
        "src/main.vro",
        "import other\nfn main() { assert(keep() == other.expose()) }\n",
    );
    put(root, "src/helpers.vro", "fn keep() -> int { return 42 }\n");
    put(
        root,
        "other/vero.toml",
        "[package]\nname = 'other'\nroot = 'src'\n",
    );
    put(
        root,
        "other/src/api.vro",
        "fn secret() -> int { return 42 }\npub fn expose() -> int { return secret() }\n",
    );
    success(vero(
        root,
        "check",
        &["--manifest", "vero.toml", "src/main.vro"],
    ));
    put(
        root,
        "src/main.vro",
        "import other\nfn main() { assert(keep() == other.secret()) }\n",
    );
    let human = vero(root, "check", &[]);
    assert!(!human.status.success());
    assert!(String::from_utf8_lossy(&human.stderr).contains("secret is private"));
    let output = vero(root, "check", &["--message-format", "json"]);
    assert!(!output.status.success());
    let diag: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(diag["class"], "invalid_source");
    assert_eq!(diag["primary"]["package"], "app");
    assert_eq!(diag["primary"]["line"], 2);
}

#[test]
fn typed_program_keeps_tests_coercions_and_exits() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let path = put(
        tmp.path(),
        "ir.vro",
        r#"
@derive(Debug)
enum Error { Bad }
fn len(input: [u8]) -> int { return input.len() }
fn main() -> i64 ! Error {
    var bytes: Array[u8, 2] = [0; 2]
    defer assert(len(bytes) == 2)
    if len(bytes) == 0 { fail .Bad }
    return 0
}
test "é" -> ! Error {}
"#,
    );
    let graph = pkg::load(tmp.path(), Some(&path), None, Target::host(), Mode::Test).unwrap();
    let hir = vero::hir::build(&graph, &mut SourceMap::default()).unwrap();
    let checked = checked::check_package(&hir, &graph).unwrap();
    let f = &checked.functions[checked.entry.unwrap().0];
    assert_eq!(f.return_ty, Type::I64);
    assert_eq!(f.body.exit, Some(Exit::ReturnOk));
    assert!(matches!(
        f.body.statements[1],
        checked::CheckedStmt::Defer(checked::DeferId(0), _)
    ));
    let test = &checked.tests[0];
    let canonical = path.canonicalize().unwrap();
    assert_eq!(test.id_json, json!([canonical, canonical, "é"]).to_string());
    assert!(
        checked
            .inspected_exprs
            .iter()
            .any(|e| e.acquisition == Some(Acquisition::Span) && !e.origins.is_empty())
    );
    assert!(matches!(
        &f.body.tail.as_ref().unwrap().kind,
        CheckedExprKind::Transfer { exit: Exit::ReturnOk, value: Some(value), .. } if matches!(value.kind, CheckedExprKind::Literal(_))
    ));
}

#[test]
fn typed_builtins_and_control_paths_check_together() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    put(
        tmp.path(),
        "control.vro",
        r#"
const width: int = 8u8.widen.[int]()
const label: Str = "é"
const ready: bool = true
@derive(Debug)
enum Error { Lost }

fn header(input: [u8]) -> (u16, u32, u64) ! SliceError {
    let a = input.read_le.[u16](0).or_trap()
    let _ = input.read_be.[u16](0).or_trap()
    let b = input.read_be.[u32](0).or_trap()
    let _ = input.read_le.[u32](0).or_trap()
    let c = input.read_le.[u64](0).or_trap()
    let _ = input.read_be.[u64](0).or_trap()
    let _ = input.read_le.[u16](0)?
    let _ = input.read_be.[u16](0)?
    let _ = input.read_le.[u32](0)?
    let _ = input.read_be.[u32](0)?
    let _ = input.read_le.[u64](0)?
    let _ = input.read_be.[u64](0)?
    return (a, b, c)
}

fn choose(item: Option[u8]) -> u8? {
    let value = item?
    return Some(value)
}

fn number(input: Option[int]) -> int ! Error {
    let value = input ?? fail .Lost
    return value
}

fn ordinary(take input: Result[u8, Error]) -> Result[u8, Error] {
    return Ok((take input)?)
}

fn exits(input: Option[int]) {
    let _ = input ?? return
    for let Some(n) = input {
        let _ = input ?? break
        if n == 0 { break }
        let _ = input ?? continue
        break
    }
    for { break }
}

fn main() {
    let bytes: Array[u8, width] = [0; width]
    let _ = header(bytes) catch _ => (0, 0, 0)
    let text = label.slice(0..)
    assert((not false) == ready)
    assert(text.bytes().len() == 2)
    let prefix = bytes[..].try_slice(0..=2) catch _ => return
    let byte = prefix.get(0) ?? return
    let _ = byte.widen.[int]()
    let narrowed = 200.exact.[u8]() catch _ => return
    let Some(value) = choose(Some(narrowed)) else { return }
    let _ = match ordinary(.Ok(value)) {
        Ok(v) => v,
        Err(_) => 0,
    }
    if let Some(first) = prefix.get(0) { assert(first == 0) }
    let _ = number(Some(3)) catch _ => 0
    var total = 0
    for i in 0..3 { total += i }
    assert(min(total, 2) == 2)
    assert(max(total, 2) == 3)
}
"#,
    );
    success(vero(tmp.path(), "check", &["control.vro"]));
}

#[test]
fn disjoint_splits_and_partial_reinitialization_keep_places_independent() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    put(
        tmp.path(),
        "places.vro",
        r#"
struct Part { value: int }
struct Pair { left: Part, right: Part }
impl Part {
    fn finish(take self) -> int { return self.value }
}
fn finish(take pair: Pair) {}

fn suffix(mut bytes: [u8]) -> view mut [u8] from bytes {
    return mut bytes[1..]
}

fn forward(take bytes: view mut [u8]) -> view mut [u8] { return bytes }

fn main() {
    var pair = Pair { left: Part { value: 1 }, right: Part { value: 2 } }
    assert((take pair.left).finish() == 1)
    assert(pair.right.value == 2)
    pair.left = Part { value: 3 }
    finish(take pair)
    pair.left = Part { value: 4 }
    pair.right = Part { value: 5 }
    finish(take pair)

    var bytes: Array[u8, 8] = [0; 8]
    var span = suffix(mut bytes)
    var (left, right) = mut span.split_at(3)
    left[0] = 1
    right[0] = 2
    assert(left[0] == 1)
    assert(right[0] == 2)
    bytes[0] = 3
}
"#,
    );
    success(vero(tmp.path(), "check", &["places.vro"]));
}

#[test]
fn assigning_through_a_box_requires_a_live_owner() {
    let source = "struct Row { value: int }\nfn bad() {\n    var owner = Box.new(Row { value: 1 }) catch _ => trap()\n    drop(take owner)\n    owner.value = 2\n}\n";
    reject(
        "assignment requires box storage",
        source,
        "V1001",
        "moved",
        5,
        Some(4),
    );
}

#[test]
fn an_index_cannot_exclusively_borrow_its_already_projected_owner() {
    let source = "struct Row { cells: Array[int, 1] }\nfn index(mut owner: Box[Row]) -> int { return 0 }\nfn main() {\n    var owner = Box.new(Row { cells: [1] })?\n    owner.cells[index(mut owner)] = 2\n}\n";
    reject(
        "prepared box projection",
        source,
        "V1004",
        "live loan",
        5,
        Some(5),
    );
    let conditional = source.replace(
        "index(mut owner)",
        "if true { index(mut owner) } else { 0 }",
    );
    reject(
        "prepared box projection across a branch",
        &conditional,
        "V1004",
        "live loan",
        5,
        Some(5),
    );
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let safe = source.replace(
        "owner.cells[index(mut owner)] = 2",
        "let i = index(mut owner)\n    owner.cells[i] = 2\n    assert(owner.cells[i] == 2)",
    );
    put(tmp.path(), "main.vro", &safe);
    success(vero(tmp.path(), "run", &["main.vro"]));
}

#[test]
fn provenance_written_through_a_mutable_view_reaches_descriptor_reads() {
    let direct = r#"fn main() {
    var outer: Array[view [u8], 1] = [b""]
    var ms = mut outer[..]
    {
        let local: Array[u8, 1] = [1]
        ms[0] = local[..]
    }
    assert(ms[0][0] == 1)
}
"#;
    reject(
        "descriptor read after backing ends",
        direct,
        "V1004",
        "live loan",
        line(direct, "let local"),
        Some(line(direct, "ms[0] = local[..]")),
    );
    let alias = r#"fn main() {
    var outer: Array[view [u8], 1] = [b""]
    var ms = mut outer[..]
    var slot_ref: view [u8] = b""
    {
        let local: Array[u8, 1] = [42]
        ms[0] = local[..]
        slot_ref = ms[0]
    }
    assert(slot_ref[0] == 42)
}
"#;
    reject(
        "alias copy read after backing ends",
        alias,
        "V1004",
        "live loan",
        line(alias, "let local"),
        Some(line(alias, "ms[0] = local[..]")),
    );
    let helper_head = "fn save(mut dst: view [u8] <= src, src: [u8]) { dst = src }\n";
    let helper_tail = r#"fn main() {
    var outer: Array[view [u8], 1] = [b""]
    var ms = mut outer[..]
    {
        let local: Array[u8, 1] = [1]
        save(mut ms[0], local[..])
    }
    assert(ms[0][0] == 1)
}
"#;
    let helper = format!("{helper_head}{helper_tail}");
    reject(
        "helper write read through descriptor",
        &helper,
        "V1004",
        "live loan",
        line(&helper, "let local"),
        Some(line(&helper, "save(mut ms[0]")),
    );
    let fallible = r#"fn save_fallible(mut dst: view [u8] <= src, src: [u8]) -> ! int {
    dst = src
    fail 7
}
fn main() {
    var outer: Array[view [u8], 1] = [b""]
    var ms = mut outer[..]
    {
        let local: Array[u8, 1] = [1]
        save_fallible(mut ms[0], local[..]) catch _ => ()
    }
    assert(ms[0][0] == 1)
}
"#;
    reject(
        "failure after write read through descriptor",
        fallible,
        "V1004",
        "live loan",
        line(fallible, "let local"),
        Some(line(fallible, "save_fallible(mut ms[0]")),
    );
    let generic = r#"fn save[G](mut dst: G <= src, take src: G) { dst = take src }
fn main() {
    var outer: Array[view [u8], 1] = [b""]
    var ms = mut outer[..]
    {
        let local: Array[u8, 1] = [1]
        save(mut ms[0], local[..])
    }
    assert(ms[0][0] == 1)
}
"#;
    reject(
        "generic helper write read through descriptor",
        generic,
        "V1004",
        "live loan",
        line(generic, "let local"),
        Some(line(generic, "save(mut ms[0]")),
    );
    let trait_mediated = r#"pub trait Writer {
    fn write(self, mut dst: view [u8] <= src, src: [u8])
}
struct S { dummy: int }
impl Writer for S {
    fn write(self, mut dst: view [u8] <= src, src: [u8]) { dst = src }
}
fn forward[W: Writer](w: W, mut dst: view [u8] <= src, src: [u8]) { w.write(mut dst, src) }
fn main() {
    var outer: Array[view [u8], 1] = [b""]
    var ms = mut outer[..]
    {
        let local: Array[u8, 1] = [1]
        forward(S { dummy: 0 }, mut ms[0], local[..])
    }
    assert(ms[0][0] == 1)
}
"#;
    reject(
        "trait-mediated write read through descriptor",
        trait_mediated,
        "V1004",
        "live loan",
        line(trait_mediated, "let local"),
        Some(line(trait_mediated, "forward(S")),
    );
    let second = r#"fn main() {
    var outer: Array[view [u8], 2] = [b"", b""]
    var ms = mut outer[..]
    {
        let local: Array[u8, 1] = [7]
        ms[1] = local[..]
    }
    assert(ms[1][0] == 7)
}
"#;
    reject(
        "second element read through descriptor",
        second,
        "V1004",
        "live loan",
        line(second, "let local"),
        Some(line(second, "ms[1] = local[..]")),
    );
    let valid = [
        (
            "read inside backing scope",
            direct.replace(
                "    }\n    assert(ms[0][0] == 1)",
                "        assert(ms[0][0] == 1)\n    }",
            ),
        ),
        (
            "static element",
            direct
                .replace("ms[0] = local[..]", "ms[0] = \"ok\".bytes()")
                .replace("},\n    assert(ms[0][0] == 1)", "}")
                .replace("assert(ms[0][0] == 1)", "assert(ms[0][0] == 111)"),
        ),
        (
            "scalar copied inside scope",
            r#"fn main() {
    var outer: Array[view [u8], 1] = [b""]
    var ms = mut outer[..]
    var n: u8 = 0
    {
        let local: Array[u8, 1] = [1]
        ms[0] = local[..]
        n = ms[0][0]
    }
    assert(n == 1)
}
"#
            .to_string(),
        ),
        (
            "overwritten inside backing scope",
            direct
                .replace(
                    "ms[0] = local[..]",
                    "ms[0] = local[..]\n        ms[0] = \"ok\".bytes()",
                )
                .replace("assert(ms[0][0] == 1)", "assert(ms[0][0] == 111)"),
        ),
        (
            "helper write read inside scope",
            helper.replace(
                "    }\n    assert(ms[0][0] == 1)",
                "        assert(ms[0][0] == 1)\n    }",
            ),
        ),
    ];
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    for (name, source) in valid {
        put(tmp.path(), "main.vro", &source);
        let out = vero(tmp.path(), "check", &["main.vro"]);
        assert!(
            out.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn copied_elements_retain_loaded_provenance_and_stores_only_kill_covered_cells() {
    // A copy taken through a descriptor materializes the loaded element's
    // dependencies: overwriting the slot afterwards does not release them.
    let copy_survives = r#"fn main() {
    var outer: Array[view [u8], 1] = [b""]
    var ms = mut outer[..]
    var saved: view [u8] = b""
    {
        let local: Array[u8, 1] = [1]
        ms[0] = local[..]
        saved = ms[0]
        ms[0] = b""
    }
    assert(saved[0] == 1)
}
"#;
    reject(
        "copy survives slot overwrite",
        copy_survives,
        "V1004",
        "live loan",
        line(copy_survives, "let local"),
        Some(line(copy_survives, "ms[0] = local[..]")),
    );
    let field_copy = r#"view struct Pair {
    first: view [u8],
    second: view [u8],
}
fn main() {
    var outer: Array[Pair, 1] = [Pair { first: b"", second: b"" }]
    var ms = mut outer[..]
    var saved: view [u8] = b""
    {
        let local: Array[u8, 1] = [1]
        ms[0].first = local[..]
        saved = ms[0].first
        ms[0].first = b""
    }
    assert(saved[0] == 1)
}
"#;
    reject(
        "field copy survives overwrite",
        field_copy,
        "V1004",
        "live loan",
        line(field_copy, "let local"),
        Some(line(field_copy, "ms[0].first = local[..]")),
    );
    // Writing one field or inner element of a one-element root must not
    // erase the stored dependency of an untouched sibling cell.
    let sibling_field = r#"view struct Pair {
    first: view [u8],
    second: view [u8],
}
fn main() {
    var outer: Array[Pair, 1] = [Pair { first: b"", second: b"" }]
    var ms = mut outer[..]
    {
        let local: Array[u8, 1] = [1]
        ms[0].first = local[..]
        ms[0].second = b""
    }
    assert(ms[0].first[0] == 1)
}
"#;
    reject(
        "sibling field under singleton root",
        sibling_field,
        "V1004",
        "live loan",
        line(sibling_field, "let local"),
        Some(line(sibling_field, "ms[0].first = local[..]")),
    );
    let nested = r#"fn main() {
    var outer: Array[Array[view [u8], 2], 1] = [[b"", b""]]
    var ms = mut outer[..]
    {
        let local: Array[u8, 1] = [1]
        ms[0][0] = local[..]
        ms[0][1] = b""
    }
    assert(ms[0][0][0] == 1)
}
"#;
    reject(
        "inner sibling element under singleton root",
        nested,
        "V1004",
        "live loan",
        line(nested, "let local"),
        Some(line(nested, "ms[0][0] = local[..]")),
    );
    // The same loaded facts arrive through `get`, a non-place argument,
    // an element-returning helper, and MutateArg writeback.
    let via_get = copy_survives.replace("saved = ms[0]", "saved = ms.get(0) ?? b\"\"");
    reject(
        "copy through get survives overwrite",
        &via_get,
        "V1004",
        "live loan",
        line(&via_get, "let local"),
        Some(line(&via_get, "ms[0] = local[..]")),
    );
    let via_arg = r#"fn idv(x: [u8]) -> view [u8] from x { return x }
fn main() {
    var outer: Array[view [u8], 1] = [b""]
    var ms = mut outer[..]
    var saved: view [u8] = b""
    {
        let local: Array[u8, 1] = [1]
        ms[0] = local[..]
        saved = idv(ms[0])
        ms[0] = b""
    }
    assert(saved[0] == 1)
}
"#;
    reject(
        "copy through non-place argument survives overwrite",
        via_arg,
        "V1004",
        "live loan",
        line(via_arg, "let local"),
        Some(line(via_arg, "saved = idv(ms[0])")),
    );
    // `from ms` retains the container loan and blocks a slot overwrite.
    // `from value ms[*]` below retains only the copied element's backing.
    let via_broad = r#"fn first(mut ms: [view [u8]]) -> view [u8] from ms { return ms[0] }
fn main() {
    var outer: Array[view [u8], 1] = [b""]
    var ms = mut outer[..]
    var saved: view [u8] = b""
    {
        let local: Array[u8, 1] = [1]
        ms[0] = local[..]
        saved = first(mut ms)
        ms[0] = b""
    }
    assert(saved[0] == 1)
}
"#;
    reject(
        "broad helper retains the container loan",
        via_broad,
        "V1004",
        "live loan",
        line(via_broad, "ms[0] = b\"\""),
        Some(line(via_broad, "saved = first(mut ms)")),
    );
    let via_helper = r#"fn first(mut ms: [view [u8]]) -> view [u8] from value ms[*] { return ms[0] }
fn main() {
    var outer: Array[view [u8], 1] = [b""]
    var ms = mut outer[..]
    var saved: view [u8] = b""
    {
        let local: Array[u8, 1] = [1]
        ms[0] = local[..]
        saved = first(mut ms)
        ms[0] = b""
    }
    assert(saved[0] == 1)
}
"#;
    reject(
        "copy from element-returning helper survives overwrite",
        via_helper,
        "V1004",
        "live loan",
        line(via_helper, "let local"),
        Some(line(via_helper, "ms[0] = local[..]")),
    );
    let mutatearg_sibling = r#"view struct Pair {
    first: view [u8],
    second: view [u8],
}
fn set_second(mut dst: view [u8] <= src, src: [u8]) { dst = src }
fn main() {
    var outer: Array[Pair, 1] = [Pair { first: b"", second: b"" }]
    var ms = mut outer[..]
    {
        let local: Array[u8, 1] = [1]
        ms[0].first = local[..]
        set_second(mut ms[0].second, b"")
    }
    assert(ms[0].first[0] == 1)
}
"#;
    reject(
        "mutate-arg write to sibling field",
        mutatearg_sibling,
        "V1004",
        "live loan",
        line(mutatearg_sibling, "let local"),
        Some(line(mutatearg_sibling, "ms[0].first = local[..]")),
    );
    let valid = [
        (
            "independent backing copy",
            copy_survives
                .replace(
                    "var saved: view [u8] = b\"\"",
                    "let backing: Array[u8, 1] = [1]\n    var saved: view [u8] = b\"\"",
                )
                .replace("ms[0] = local[..]", "ms[0] = backing[..]")
                .to_string(),
        ),
        (
            "independent field copy",
            field_copy
                .replace(
                    "var saved: view [u8] = b\"\"",
                    "let backing: Array[u8, 1] = [1]\n    var saved: view [u8] = b\"\"",
                )
                .replace("ms[0].first = local[..]", "ms[0].first = backing[..]")
                .to_string(),
        ),
        (
            "same field overwritten",
            sibling_field
                .replace("ms[0].second = b\"\"", "ms[0].first = b\"\"")
                .replace(
                    "assert(ms[0].first[0] == 1)",
                    "assert(ms[0].first.len() == 0)",
                )
                .to_string(),
        ),
        (
            "same inner element overwritten",
            nested
                .replace("ms[0][1] = b\"\"", "ms[0][0] = b\"\"")
                .replace("assert(ms[0][0][0] == 1)", "assert(ms[0][0].len() == 0)")
                .to_string(),
        ),
        (
            "scalar copy only",
            r#"fn main() {
    var outer: Array[view [u8], 1] = [b""]
    var ms = mut outer[..]
    var n: u8 = 0
    {
        let local: Array[u8, 1] = [1]
        ms[0] = local[..]
        n = ms[0][0]
        ms[0] = b""
    }
    assert(n == 1)
}
"#
            .to_string(),
        ),
    ];
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    for (name, source) in valid {
        put(tmp.path(), "main.vro", &source);
        let out = vero(tmp.path(), "check", &["main.vro"]);
        assert!(
            out.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    // Cross-module: the published `from` summary loads the element through
    // the descriptor at the call site.
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    put(
        tmp.path(),
        "vero.toml",
        "[package]\nname = \"pkt\"\nroot = \"src\"\nentry = \"src\"\n",
    );
    put(
        tmp.path(),
        "src/helper/lib.vro",
        "pub fn first(mut ms: [view [u8]]) -> view [u8] from value ms[*] { return ms[0] }\n",
    );
    let main = r#"import .helper.first
fn main() {
    var outer: Array[view [u8], 1] = [b""]
    var ms = mut outer[..]
    var saved: view [u8] = b""
    {
        let local: Array[u8, 1] = [1]
        ms[0] = local[..]
        saved = first(mut ms)
        ms[0] = b""
    }
    assert(saved[0] == 1)
}
"#;
    put(tmp.path(), "src/main.vro", main);
    let out = vero(tmp.path(), "check", &["--message-format", "json"]);
    assert!(!out.status.success());
    let diag: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(diag["code"], "V1004", "{diag}");
    assert_eq!(diag["primary"]["line"], line(main, "let local"), "{diag}");
    let valid_main = main
        .replace(
            "var saved: view [u8] = b\"\"",
            "let backing: Array[u8, 1] = [1]\n    var saved: view [u8] = b\"\"",
        )
        .replace("ms[0] = local[..]", "ms[0] = backing[..]");
    put(tmp.path(), "src/main.vro", &valid_main);
    let out = vero(tmp.path(), "check", &[]);
    assert!(
        out.status.success(),
        "cross-module independent copy: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn sound_targets_and_modular_dependency_effects() {
    // Offset slices translate through their window: storing a short-lived
    // view at relative index zero of `xs[1..2]` lands in physical
    // cell 1, so overwriting cell 0 cannot release it.
    let offset = r#"fn main() {
    var slots: Array[view [u8], 2] = [b"", b""]
    {
        let short: Array[u8, 1] = [7]
        var all = mut slots[..]
        var tail = mut all[1..2]
        tail[0] = short[..]
    }
    assert(slots[1][0] == 7)
}
"#;
    reject(
        "offset slice store",
        offset,
        "V1004",
        "live loan",
        line(offset, "let short"),
        Some(line(offset, "tail[0] = short[..]")),
    );
    let chained = offset.replace(
        "var all = mut slots[..]\n        var tail = mut all[",
        "var tail = mut slots[",
    );
    reject(
        "offset slice through a fresh descriptor",
        &chained,
        "V1004",
        "live loan",
        line(&chained, "let short"),
        Some(line(&chained, "tail[0] = short[..]")),
    );
    let offset_wrong_cell = offset.replace(
        "        tail[0] = short[..]\n",
        "        tail[0] = short[..]\n        slots[0] = b\"\"\n",
    );
    reject(
        "offset slice wrong-cell overwrite",
        &offset_wrong_cell,
        "V1004",
        "live loan",
        line(&offset_wrong_cell, "let short"),
        Some(line(&offset_wrong_cell, "tail[0] = short[..]")),
    );
    let split_right = r#"fn main() {
    var slots: Array[view [u8], 2] = [b"", b""]
    {
        let short: Array[u8, 1] = [7]
        var all = mut slots[..]
        var (left, tail) = mut all.split_at(1)
        tail[0] = short[..]
    }
    assert(slots[1][0] == 7)
}
"#;
    reject(
        "split right half store",
        split_right,
        "V1004",
        "live loan",
        line(split_right, "let short"),
        Some(line(split_right, "tail[0] = short[..]")),
    );
    let nested_wrong = r#"fn main() {
    var slots: Array[view [u8], 3] = [b"", b"", b""]
    {
        let short: Array[u8, 1] = [7]
        var mid = mut slots[1..3]
        var tail = mut mid[1..2]
        tail[0] = short[..]
        slots[1] = b""
    }
    assert(slots[2][0] == 7)
}
"#;
    reject(
        "nested slice wrong-cell overwrite",
        nested_wrong,
        "V1004",
        "live loan",
        line(nested_wrong, "let short"),
        Some(line(nested_wrong, "tail[0] = short[..]")),
    );
    let dynamic = r#"fn main() {
    var idx: int = 1
    var slots: Array[view [u8], 2] = [b"", b""]
    {
        let short: Array[u8, 1] = [7]
        var all = mut slots[..]
        var tail = mut all[idx..idx + 1]
        tail[0] = short[..]
        slots[0] = b""
    }
    assert(slots[0].len() == 0)
}
"#;
    reject(
        "dynamic slice start is not a definite target",
        dynamic,
        "V1004",
        "live loan",
        line(dynamic, "let short"),
        Some(line(dynamic, "tail[0] = short[..]")),
    );
    let wrapped = r#"fn wrapit(x: [u8]) -> Option[view [u8]] from x { return Some(x) }
fn main() {
    var slots: Array[view [u8], 1] = [b""]
    var saved: Option[view [u8]] = None
    {
        let short: Array[u8, 1] = [7]
        slots[0] = short[..]
        saved = wrapit(slots[0])
        slots[0] = b""
    }
    match saved {
        Some(v) => assert(v[0] == 7),
        None => assert(false),
    }
}
"#;
    reject(
        "wrapped return retains its dependency",
        wrapped,
        "V1004",
        "live loan",
        line(wrapped, "let short"),
        Some(line(wrapped, "saved = wrapit(slots[0])")),
    );
    // Exact overwrites of the same physical cell release the old fact.
    let valid = [
        (
            "offset same-cell overwrite",
            offset.replace(
                "    }\n    assert(slots[1][0] == 7)",
                "        slots[1] = b\"\"\n    }\n    assert(slots[1].len() == 0)",
            ),
        ),
        (
            "split same-cell overwrite",
            split_right.replace(
                "    }\n    assert(slots[1][0] == 7)",
                "        slots[1] = b\"\"\n    }\n    assert(slots[1].len() == 0)",
            ),
        ),
        (
            "nested same-cell overwrite",
            nested_wrong
                .replace("slots[1] = b\"\"", "slots[2] = b\"\"")
                .replace("assert(slots[2][0] == 7)", "assert(slots[2].len() == 0)"),
        ),
    ];
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    for (name, source) in valid {
        put(tmp.path(), "main.vro", &source);
        let out = vero(tmp.path(), "check", &["main.vro"]);
        assert!(
            out.status.success(),
            "{name}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    // Declaration-level source validation.
    for (name, source, message, fragment, code) in [
        (
            "unknown selector field",
            "view struct Packet { payload: view [u8] }\nfn get(p: Packet) -> view [u8] from value p.nope { return p.payload }\nfn main() { assert(true) }\n",
            "unknown field nope in dependency selector",
            "p.nope",
            "V1010",
        ),
        (
            "selector on a generic parameter",
            "fn get[T](p: T) -> view [u8] from value p.payload { return b\"\" }\nfn main() { assert(true) }\n",
            "has no field payload for a dependency selector",
            "p.payload",
            "V1010",
        ),
        (
            "private field in a public contract",
            "view struct Packet { payload: view [u8], data: Array[u8, 1] }\npub fn get(p: Packet) -> view [u8] from value p.payload { return p.payload }\nfn main() { assert(true) }\n",
            "field payload is private",
            "p.payload",
            "V1010",
        ),
        (
            "erased inherited source",
            "fn first_of(xs: [view [u8]], other: [u8]) -> view [u8] from value xs[*] { return xs[0] }\nfn main() { let cb: fn([view [u8]], view [u8]) -> view [u8] = first_of; assert(true) }\n",
            "erase a return backing dependency",
            "let cb",
            "V1010",
        ),
        (
            "missing publication effect",
            "fn replace(mut dst: [view [u8]], src: [u8]) { dst[0] = src }\nfn main() { assert(true) }\n",
            "assignment through a range would publish an undeclared view dependency",
            "dst[0]",
            "V1005",
        ),
        (
            "acquisition-time source cannot be laundered",
            "fn f(mut p: view [u8] <= src, src: [u8]) -> view [u8] from p { p = src; return p }\nfn main() { assert(true) }\n",
            "returned view would escape its permitted backing storage",
            "p = src",
            "V1005",
        ),
        (
            "retarget without the destination clause",
            "fn f(take dst: view mut [view [u8]] <= value src, mut arr: [view [u8]], src: [u8]) { var again = mut arr[..]; again[0] = src }\nfn main() { assert(true) }\n",
            "assignment through a range would publish an undeclared view dependency",
            "again[0]",
            "V1005",
        ),
        (
            "invocation input published into a capture",
            "fn main() { var elems: Array[view [u8], 1] = [b\"\"]; var ms = mut elems[..]; let cb = |src: view [u8]| { ms[0] = src }; cb(b\"x\") }\n",
            "cannot retain a view of 'src' in 'ms'",
            "ms[0]",
            "V1005",
        ),
    ] {
        reject(name, source, code, message, line(source, fragment), None);
    }
    // Modular publication through mut/take descriptors, trait forwarding,
    // failure after store, and two-way swap.
    let save_head = "fn replace(mut dst: [view [u8]] <= value src, src: [u8]) { dst[0] = src }\n";
    let short_pub = format!(
        "{save_head}fn main() {{\n    var elems: Array[view [u8], 1] = [b\"\"]\n    var ms = mut elems[..]\n    {{\n        let short: Array[u8, 1] = [7]\n        replace(mut ms, short[..])\n    }}\n    assert(elems[0][0] == 7)\n}}\n"
    );
    reject(
        "mut descriptor publication outlives its source",
        &short_pub,
        "V1004",
        "live loan",
        line(&short_pub, "let short"),
        Some(line(&short_pub, "replace(mut ms")),
    );
    let take_short = "fn consume(take dst: view mut [view [u8]] <= value src, src: [u8]) { dst[0] = src }\nfn main() {\n    var elems: Array[view [u8], 1] = [b\"\"]\n    {\n        let short: Array[u8, 1] = [7]\n        consume(take mut elems[..], short[..])\n    }\n    assert(elems[0][0] == 7)\n}\n";
    reject(
        "take descriptor publication outlives its source",
        take_short,
        "V1004",
        "live loan",
        line(take_short, "let short"),
        Some(line(take_short, "consume(take mut elems")),
    );
    let trait_short = r#"pub trait Writer {
    fn put(self, mut dst: [view [u8]] <= value src, src: [u8])
}
struct S { dummy: int }
impl Writer for S {
    fn put(self, mut dst: [view [u8]] <= value src, src: [u8]) { dst[0] = src }
}
fn forward[W: Writer](w: W, mut dst: [view [u8]] <= value src, src: [u8]) { w.put(mut dst, src) }
fn main() {
    var elems: Array[view [u8], 1] = [b""]
    var ms = mut elems[..]
    {
        let short: Array[u8, 1] = [7]
        forward(S { dummy: 0 }, mut ms, short[..])
    }
    assert(elems[0][0] == 7)
}
"#;
    reject(
        "trait-forwarded publication outlives its source",
        trait_short,
        "V1004",
        "live loan",
        line(trait_short, "let short"),
        Some(line(trait_short, "forward(S")),
    );
    let swap = r#"fn swapv(mut a: view [u8] <= b, mut b: view [u8] <= a) { let t = a; a = b; b = t }
fn main() {
    var x: view [u8] = b""
    var saved: view [u8] = b""
    {
        let short: Array[u8, 1] = [7]
        var y: view [u8] = short[..]
        swapv(mut x, mut y)
        saved = x
    }
    assert(saved[0] == 7)
}
"#;
    reject(
        "swapped publication outlives its source",
        swap,
        "V1004",
        "live loan",
        line(swap, "let short"),
        Some(line(swap, "swapv(mut x")),
    );
    // Valid publication routes check and run natively.
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    for (name, source) in [
        (
            "mut publication",
            format!("{save_head}fn main() {{ var backing: Array[u8, 1] = [5]; var elems: Array[view [u8], 1] = [b\"\"]; var ms = mut elems[..]; replace(mut ms, backing[..]); assert(elems[0][0] == 5) }}\n"),
        ),
        (
            "take publication",
            "fn consume(take dst: view mut [view [u8]] <= value src, src: [u8]) { dst[0] = src }\nfn main() { var backing: Array[u8, 1] = [5]; var elems: Array[view [u8], 1] = [b\"\"]; var ms = mut elems[..]; consume(take ms, backing[..]); assert(elems[0][0] == 5) }\n".to_string(),
        ),
        (
            "acquisition-time return",
            "fn f(mut p: view [u8] <= src, src: [u8]) -> view [u8] from src { p = src; return p }\nfn main() { var backing: Array[u8, 1] = [4]; var slot: view [u8] = b\"\"; let v = f(mut slot, backing[..]); assert(v[0] == 4) }\n".to_string(),
        ),
        (
            "tuple selector",
            "fn fst(p: (view [u8], int)) -> view [u8] from value p.0 { return p.0 }\nfn main() { let backing: Array[u8, 1] = [3]; let v = fst((backing[..], 1)); assert(v[0] == 3) }\n".to_string(),
        ),
        (
            "rebound descriptor publication",
            "fn replace(mut dst: [view [u8]] <= value src, src: [u8]) { var again = mut dst[..]; again[0] = src }\nfn main() { var backing: Array[u8, 1] = [5]; var elems: Array[view [u8], 1] = [b\"\"]; var ms = mut elems[..]; replace(mut ms, backing[..]); assert(elems[0][0] == 5) }\n".to_string(),
        ),
    ] {
        put(tmp.path(), "main.vro", &source);
        let out = vero(tmp.path(), "run", &["main.vro"]);
        assert!(out.status.success(), "{name}: {}", String::from_utf8_lossy(&out.stderr));
    }
    // Cross-module witnesses: the published source terms alone decide
    // which enclosing storage the caller must retain.
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    put(
        tmp.path(),
        "vero.toml",
        "[package]\nname = \"pkt\"\nroot = \"src\"\nentry = \"src\"\n",
    );
    put(
        tmp.path(),
        "src/helper/lib.vro",
        "pub view struct Packet {\n    pub payload: view [u8],\n    pub data: Array[u8, 2],\n}\npub fn payload_of(p: Packet) -> view [u8] from value p.payload { return p.payload }\npub fn data_of(p: Packet) -> view [u8] from p { return p.data[..] }\npub fn first_of(xs: [view [u8]]) -> view [u8] from value xs[*] { return xs[0] }\n",
    );
    let packet_main = |body: &str| {
        format!(
            "import .helper.{{Packet, payload_of, data_of, first_of}}\nfn main() {{\n{body}\n}}\n"
        )
    };
    let value_ok = packet_main(
        "    var backing: Array[u8, 1] = [9]\n    var saved: view [u8] = b\"\"\n    {\n        var pkt = Packet { payload: backing[..], data: [7, 8] }\n        saved = payload_of(pkt)\n    }\n    assert(saved[0] == 9)",
    );
    put(tmp.path(), "src/main.vro", &value_ok);
    let out = vero(tmp.path(), "check", &[]);
    assert!(
        out.status.success(),
        "value selector releases the packet: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let broad_bad = packet_main(
        "    var backing: Array[u8, 1] = [9]\n    var saved: view [u8] = b\"\"\n    {\n        var pkt = Packet { payload: backing[..], data: [7, 8] }\n        saved = data_of(pkt)\n    }\n    assert(saved[0] == 7)",
    );
    put(tmp.path(), "src/main.vro", &broad_bad);
    let out = vero(tmp.path(), "check", &["--message-format", "json"]);
    assert!(!out.status.success());
    let diag: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(diag["code"], "V1004", "{diag}");
    let value_bad = packet_main(
        "    var saved: view [u8] = b\"\"\n    {\n        let backing: Array[u8, 1] = [9]\n        var pkt = Packet { payload: backing[..], data: [7, 8] }\n        saved = payload_of(pkt)\n    }\n    assert(saved[0] == 9)",
    );
    put(tmp.path(), "src/main.vro", &value_bad);
    let out = vero(tmp.path(), "check", &["--message-format", "json"]);
    assert!(!out.status.success());
    let diag: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(diag["code"], "V1004", "{diag}");
    let first_ok = packet_main(
        "    var backing: Array[u8, 1] = [9]\n    var saved: view [u8] = b\"\"\n    {\n        var elems: Array[view [u8], 1] = [backing[..]]\n        saved = first_of(elems[..])\n    }\n    assert(saved[0] == 9)",
    );
    put(tmp.path(), "src/main.vro", &first_ok);
    let out = vero(tmp.path(), "check", &[]);
    assert!(
        out.status.success(),
        "element selector releases the container: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    // Formatter and inspect render the checked source terms.
    put(
        tmp.path(),
        "src/main.vro",
        "import .helper.first_of\nfn save(mut dst: [view [u8]] <= value src, src: [u8]) { dst[0] = src }\nfn main() { assert(true) }\n",
    );
    success(vero(tmp.path(), "fmt", &["src/main.vro"]));
    success(vero(tmp.path(), "fmt", &["--check", "src/main.vro"]));
    let formatted = fs::read_to_string(tmp.path().join("src/main.vro")).unwrap();
    assert!(formatted.contains("<= value src"), "{formatted}");
    let json = success(vero(
        tmp.path(),
        "inspect",
        &["src/helper/lib.vro", "--json", "--decl", "first_of"],
    ));
    let json: Value = serde_json::from_str(&json).unwrap();
    let decl = &json["declarations"][0];
    assert_eq!(decl["from"], json!(["value xs[*]"]), "{decl}");
    assert_eq!(decl["from_sources"][0]["inherited"], json!(true), "{decl}");
}

#[test]
fn borrowed_patterns_protect_their_source_and_guards_cannot_move_bindings() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let source = r#"
struct Part { value: int }
enum Choice { Empty, Present(Part) }
fn present(take value: Part) -> bool { return true }
fn number(input: Choice) -> int {
    return match input {
        .Empty => 0,
        .Present(part) if part.value > 0 => part.value,
        .Present(_) => 0,
    }
}
fn main() {
    var input = Choice.Present(Part { value: 1 })
    if let .Present(part) = input {
        assert(part.value == 1)
        input = .Empty
    }
    assert(number(input) == 0)
}
"#;
    put(tmp.path(), "patterns.vro", source);
    success(vero(tmp.path(), "check", &["patterns.vro"]));
    let conflict = source.replace(
        "        assert(part.value == 1)
        input = .Empty",
        "        input = .Empty
        assert(part.value == 1)",
    );
    reject(
        "borrowed pattern",
        &conflict,
        "V1004",
        "live loan",
        line(&conflict, "input = .Empty"),
        Some(line(&conflict, "if let .Present")),
    );
    let guard = source
        .replace(
            "match input {",
            "match take Choice.Present(Part { value: 1 }) {",
        )
        .replace("if part.value > 0", "if present(take part)");
    reject(
        "guard move",
        &guard,
        "V1002",
        "guard",
        line(&guard, "if present"),
        None,
    );
}

#[test]
fn cleanup_checks_deferred_reads_and_protects_outgoing_views() {
    let source = r#"
struct Item { value: int }
fn use_item(item: Item) {}
fn main() {
    let item = Item { value: 1 }
    defer use_item(item)
    drop(take item)
}
"#;
    reject(
        "deferred read",
        source,
        "V1001",
        "moved",
        line(source, "defer use_item"),
        Some(line(source, "drop(take item")),
    );
    let source = r#"
fn clear(mut bytes: Array[u8, 8]) { bytes[0] = 0 }
fn output(mut bytes: Array[u8, 8]) -> view [u8] from bytes {
    defer clear(mut bytes)
    return bytes[..]
}
"#;
    reject(
        "protected return",
        source,
        "V1004",
        "live loan",
        line(source, "defer clear"),
        Some(line(source, "bytes[..]")),
    );
}

#[test]
fn literal_bounds_exhaustiveness_and_unicode_positions() {
    reject(
        "byte bounds",
        "const byte: u8 = 256",
        "V1010",
        "out of range",
        1,
        None,
    );
    reject(
        "array arity",
        "fn bad() { let bytes: Array[u8, 2] = [b'B'] }",
        "V1010",
        "expected 2 array elements",
        1,
        None,
    );
    reject(
        "affine repetition",
        "struct S { n: int }
fn bad() { let xs = [S { n: 0 }; 2] }",
        "V1010",
        "Copy",
        2,
        None,
    );
    reject(
        "missing option arm",
        "fn bad(opt: Option[int]) -> int { return match opt { Some(x) => x } }",
        "V1010",
        "non-exhaustive",
        1,
        None,
    );
    reject(
        "nondiverging else",
        "fn bad(opt: Option[int]) { let Some(x) = opt else {} }",
        "V1010",
        "must diverge",
        1,
        None,
    );
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let source = r#"fn main() { let text = "é"; assert(text.len() == 2) }"#;
    put(tmp.path(), "unicode.vro", source);
    let offset = source.rfind("text.len").unwrap();
    let at = format!("1:{}", source[..offset].chars().count() + 1);
    let output = success(vero(
        tmp.path(),
        "inspect",
        &["unicode.vro", "--json", "--at", &at],
    ));
    let checked: Value = serde_json::from_str(&output).unwrap();
    assert_eq!(checked["type"], "Str");
    assert_eq!(checked["from"], json!(["static"]));
    assert_eq!(checked["span"]["byte_start"], offset);
}

#[test]
fn absent_payload_releases_its_loan_and_break_values_keep_origins() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let source = r#"
fn maybe(bytes: [u8], present: bool) -> Option[view [u8]] from bytes {
    return if present { Some(bytes) } else { None }
}

fn via_loop(bytes: [u8]) -> view [u8] {
    return for { break bytes }
}

fn update(present: bool) {
    var bytes: Array[u8, 8] = [0; 8]
    let opt = maybe(via_loop(bytes), present)
    if let None = opt {
        bytes[0] = 3
        assert(match opt { Some(_) => false, None => true })
    }
    if let Some(span) = opt { assert(span.len() == 8) }
}
"#;
    put(tmp.path(), "branches.vro", source);
    success(vero(tmp.path(), "check", &["branches.vro"]));
    let live = source
        .replace("if let None = opt {", "if let Some(span) = opt {")
        .replace(
            "assert(match opt { Some(_) => false, None => true })",
            "assert(span.len() == 8)",
        );
    reject(
        "present payload",
        &live,
        "V1004",
        "live loan",
        line(&live, "bytes[0] = 3"),
        Some(line(&live, "let opt = maybe")),
    );
}

#[test]
fn adversarial_slice_one_soundness_and_visibility_regressions() {
    // A mutable slice can outlive the local backing stored through it.
    let mut_span_param = r#"
fn leak(mut out: [view [u8]]) {
    let local: Array[u8, 1] = [1]
    out[0] = local[..]
}
"#;
    reject(
        "mut span param escape",
        mut_span_param,
        "V1005",
        "undeclared view dependency",
        line(mut_span_param, "out[0] ="),
        None,
    );

    let outer_mut_span = r#"
fn main() {
    var outer: Array[view [u8], 1] = [b""]
    var ms = mut outer[..]
    {
        let local: Array[u8, 1] = [1]
        ms[0] = local[..]
    }
    assert(outer[0].len() == 1)
}
"#;
    reject(
        "outer mut span uaf",
        outer_mut_span,
        "V1004",
        "live loan",
        line(outer_mut_span, "let local"),
        None,
    );

    // Distinguish borrowing a sibling's inline storage from copying its view.
    let self_borrow = r#"
fn poison(mut out: (Array[u8, 1], view [u8])) {
    out.1 = out.0[..]
}
"#;
    reject(
        "mut param self borrow",
        self_borrow,
        "V1005",
        "self-referential",
        line(self_borrow, "out.1 ="),
        None,
    );

    let cross_field_alias = r#"
fn alias_fields(mut out: (view [u8], view [u8])) {
    out.0 = out.1
}
fn dangling() -> view [u8] {
    let local: Array[u8, 1] = [1]
    var pair: (view [u8], view [u8]) = (b"", local[..])
    alias_fields(mut pair)
    return pair.0
}
"#;
    reject(
        "mut param cross field alias",
        cross_field_alias,
        "V1005",
        "escape",
        line(cross_field_alias, "pair.0"),
        Some(line(cross_field_alias, "let local")),
    );

    // Projection through a shared slice grants neither ownership nor exclusive access.
    let affine_dup = r#"
struct Affine { n: int }
fn duplicate(s: [Affine]) -> (Affine, Affine) {
    return (s[..1][0], s[..1][0])
}
"#;
    reject(
        "project affine move",
        affine_dup,
        "V1002",
        "indexed range",
        line(affine_dup, "s[..1]"),
        None,
    );

    let mut_through_span = r#"
struct Counter { n: int }
impl Counter {
    fn inc(mut self) { self.n += 1 }
}
fn main() {
    let arr = [Counter { n: 0 }]
    arr[..][0].inc()
}
"#;
    reject(
        "project mut method",
        mut_through_span,
        "V1003",
        "read-only range",
        line(mut_through_span, "arr[..][0].inc()"),
        None,
    );

    let mut_span_through_span = r#"
fn write_zero(take s: view mut [u8]) { s[0] = 99 }
fn main() {
    let grid: Array[Array[u8, 4], 1] = [[1, 2, 3, 4]]
    var shared = grid[..]
    write_zero(take mut shared[0][..])
}
"#;
    reject(
        "project exclusive range",
        mut_span_through_span,
        "V1003",
        "immutable place",
        line(mut_span_through_span, "mut shared[0][..]"),
        None,
    );

    // An indexed write cannot reinitialize a moved slice or array.
    let moved_mut_span = r#"
fn main() {
    var a: Array[u8, 2] = [0, 0]
    var s = mut a[..]
    drop(take s)
    s[0] = 5
}
"#;
    reject(
        "moved mut span assign",
        moved_mut_span,
        "V1001",
        "moved",
        line(moved_mut_span, "s[0] = 5"),
        Some(line(moved_mut_span, "drop(take s)")),
    );

    let moved_affine_array = r#"
struct S { x: int }
fn main() {
    var a = [S { x: 1 }]
    drop(take a)
    a[0].x = 2
}
"#;
    reject(
        "moved affine array assign",
        moved_affine_array,
        "V1001",
        "moved",
        line(moved_affine_array, "a[0].x = 2"),
        Some(line(moved_affine_array, "drop(take a)")),
    );

    // A view of inline storage cannot outlive the temporary aggregate.
    let temp_tuple_view = r#"
fn borrow_first(p: (Array[u8, 4], view [u8])) -> view [u8] {
    return p.0[..]
}
fn dangling() -> view [u8] {
    return borrow_first(([1, 2, 3, 4], b""))
}
"#;
    reject(
        "temp tuple view escape",
        temp_tuple_view,
        "V1005",
        "escape",
        line(temp_tuple_view, "borrow_first(([1"),
        None,
    );

    let temp_struct_view = r#"
view struct OwnedInView { buf: Array[u8, 4] }
fn borrow_buf(p: OwnedInView) -> view [u8] { return p.buf[..] }
fn dangling() -> view [u8] { return borrow_buf(OwnedInView { buf: [1, 2, 3, 4] }) }
"#;
    reject(
        "temp view struct escape",
        temp_struct_view,
        "V1005",
        "escape",
        line(temp_struct_view, "borrow_buf(OwnedInView"),
        None,
    );

    // Record variant fields inherit the enum's visibility in imports and `inspect --api`.
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    put(
        tmp.path(),
        "vero.toml",
        "[package]\nname = \"pkt\"\nroot = \"src\"\nentry = \"src\"\n",
    );
    put(
        tmp.path(),
        "src/proto/lib.vro",
        "pub enum Packet { Data { len: int, tag: u8 } }\n",
    );
    put(
        tmp.path(),
        "src/main.vro",
        r#"
import .proto.Packet
fn main() {
    let p = Packet.Data { len: 4, tag: 9 }
    match p {
        .Data { len, tag } => assert(len == 4 and tag == 9),
    }
}
"#,
    );
    success(vero(tmp.path(), "check", &[]));
    let api: Value = serde_json::from_str(&success(vero(
        tmp.path(),
        "inspect",
        &["src/proto", "--api"],
    )))
    .unwrap();
    let fields = api["declarations"][0]["variants"][0]["payload"]["fields"]
        .as_array()
        .unwrap();
    assert_eq!(fields.len(), 2);
    assert_eq!(fields[0]["name"], "len");
    assert_eq!(fields[1]["name"], "tag");

    // Unresolved lowercase calls must report unresolved callable, not a variant mismatch.
    put(
        tmp.path(),
        "src/main.vro",
        "fn main() {\n    unknown_helper(42)\n}\n",
    );
    let err = vero(tmp.path(), "check", &["--message-format", "json"]);
    assert!(!err.status.success());
    let diag: Value = serde_json::from_slice(&err.stderr).unwrap();
    assert_eq!(diag["message"], "unresolved callable", "{diag}");
}

fn probe_single(source: &str) -> (bool, String) {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    put(tmp.path(), "main.vro", source);
    let out = vero(tmp.path(), "check", &["main.vro"]);
    let text = String::from_utf8_lossy(&out.stderr).into_owned();
    let first = text
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .to_owned();
    (out.status.success(), first)
}

fn probe_pkg(dep: &str, main: &str) -> (bool, String) {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    put(
        tmp.path(),
        "vero.toml",
        "[package]\nname = \"pkt\"\nroot = \"src\"\nentry = \"src\"\n",
    );
    put(tmp.path(), "src/helper/lib.vro", dep);
    put(tmp.path(), "src/main.vro", main);
    let out = vero(tmp.path(), "check", &["--message-format", "json"]);
    let text = String::from_utf8_lossy(&out.stderr).into_owned();
    let first = text
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .to_owned();
    (out.status.success(), first)
}

#[test]
fn inherited_sources_exclude_only_the_argument_temporary() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = tmp.path();
    put(root, "vero.toml", "[package]\nname='packet'\nentry='src'\n");
    let api = r#"pub view struct Packet {
    payload: view [u8],
    header: Array[u8, 1],
}
pub fn decode(bytes: [u8]) -> Packet ! int from value bytes {
    if bytes.is_empty() { fail 1 }
    return Packet { payload: bytes, header: [bytes[0]] }
}
pub fn payload(p: Packet) -> view [u8] from value p { return p.payload }
pub fn header(p: Packet) -> view [u8] from p { return p.header[..] }
pub fn save(mut dst: view [u8] <= value p, p: Packet) { dst = p.payload }
"#;
    let caller = r#"import .packet.{decode, payload, header, save}
fn parse(bytes: [u8]) -> view [u8] ! int from value bytes {
    return payload(decode(bytes)?)
}
fn main() -> ! int {
    var buf: Array[u8, 2] = [7, 9]
    let kept = parse(buf)?
    assert(kept[1] == 9)
    let projected = payload((decode(buf)?, 1).0)
    assert(projected[0] == 7)
    buf[1] = 8
    var saved: view [u8] = b""
    save(mut saved, decode(buf)?)
    assert(saved[1] == 8)
    let Err(1) = parse(b"") else { assert(false); return }
}
"#;
    put(root, "src/packet/lib.vro", api);
    put(root, "src/main.vro", caller);
    success(vero(root, "run", &[]));
    for (expr, cause) in [
        ("header(decode(bytes)?)", "decode(bytes)?"),
        ("payload(decode([1u8, 2])?)", "[1u8, 2]"),
        ("payload(decode(header(decode(bytes)?))?)", "decode(bytes)?"),
    ] {
        let source = caller.replace("payload(decode(bytes)?)", expr);
        put(root, "src/main.vro", &source);
        let out = vero(root, "check", &["--message-format", "json"]);
        assert!(!out.status.success(), "accepted {expr}");
        let diag: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(diag["code"], "V1005", "{diag}");
        let site = &diag["related"][0];
        assert_eq!(site["byte_start"], source.find(cause).unwrap(), "{diag}");
    }

    let conflict = caller.replace("    assert(saved", "    buf[1] = 0\n    assert(saved");
    put(root, "src/main.vro", &conflict);
    let out = vero(root, "check", &["--message-format", "json"]);
    assert!(!out.status.success());
    let diag: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(diag["code"], "V1004", "{diag}");
    assert_eq!(
        diag["primary"]["line"],
        line(&conflict, "buf[1] = 0"),
        "{diag}"
    );

    // Lending the decoded packet exclusively still forwards its payload,
    // but cannot lend its own header beyond the local packet's scope.
    let exclusive = api
        .replace("payload(p:", "payload(mut p:")
        .replace("header(p:", "header(mut p:");
    put(root, "src/packet/lib.vro", &exclusive);
    let named = caller
        .replace(
            "return payload(decode(bytes)?)",
            "var p = decode(bytes)?; return payload(mut p)",
        )
        .replace(
            "let projected = payload((decode(buf)?, 1).0)",
            "var p = decode(buf)?; let projected = payload(mut p)",
        );
    put(root, "src/main.vro", &named);
    success(vero(root, "run", &[]));
    put(
        root,
        "src/main.vro",
        &named.replace("return payload(mut p)", "return header(mut p)"),
    );
    let out = vero(root, "check", &["--message-format", "json"]);
    assert!(!out.status.success());
    let diag: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(diag["code"], "V1005", "{diag}");
}

#[test]
fn returned_view_has_no_implicit_receiver_priority() {
    let provider = r#"pub view struct Reading { pub label: Str }
impl Reading {
    pub fn lookup(self, key: Str) -> Str from self {
        return if key.is_empty() { "" } else { self.label }
    }
}"#;
    let client = r#"import .helper.Reading
fn main() {
    let sample = Reading { label: "peak" }
    assert(sample.lookup("id") == "peak")
}"#;
    let (ok, diag) = probe_pkg(provider, client);
    assert!(ok, "{diag}");

    let (ok, diag) = probe_pkg(&provider.replace(" from self", ""), client);
    assert!(!ok && diag.contains("V1005"), "{diag}");

    let sole = provider
        .replace("key: Str", "key: int")
        .replace("key.is_empty()", "key == 0")
        .replace(" from self", "");
    let (ok, diag) = probe_pkg(&sole, &client.replace("\"id\"", "1"));
    assert!(ok, "{diag}");
}

#[test]
fn indexed_receiver_storage_is_distinct_from_inherited_views() {
    let source = r#"view struct Packet { data: Array[u8, 2], payload: Str }
impl Packet {
    fn bytes(self) -> view [u8] from self { return self.data[..] }
    fn label(self) -> Str from value self.payload { return self.payload }
}
fn pick(input: Str) -> Str? from value input {
    let packets = [Packet { data: [1u8, 2], payload: input }]
    let rows = packets[..]
    for line in input.lines() { return Some(rows[0].label()) }
    return None
}
fn main() { assert((pick("x") ?? "") == "x") }
"#;
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    put(dir.path(), "main.vro", source);
    success(vero(dir.path(), "run", &["main.vro", "--no-cache"]));
    let (packet, _) = source.split_once("fn pick").unwrap();
    for exit in [
        "for line in input.lines() { return Some(rows[0].bytes()) }; return None",
        "return Some(rows[0].bytes())",
    ] {
        let body = format!(
            r#"{packet}
fn bad(input: Str) -> view [u8]? from value input {{
    let packets = [Packet {{ data: [1u8, 2], payload: input }}]
    let rows = packets[..]
    {exit}
}}
fn main() {{}}"#
        );
        reject(
            "indexed receiver borrows local storage",
            &body,
            "V1005",
            "returned view would escape",
            line(&body, "Some(rows"),
            Some(line(&body, "let packets")),
        );
    }
    let elements = "fn bad(words: [Text]) -> Str from value words[*] {\n    return words[0].str()\n}\nfn main() {}";
    reject(
        "element storage is not inherited",
        elements,
        "V1005",
        "returned view would escape",
        2,
        Some(1),
    );
}

#[test]
fn advancing_span_reaches_a_fixed_point() {
    use std::time::{Duration, Instant};
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    put(
        tmp.path(),
        "main.vro",
        r#"
fn main() {
    let buf: Array[u8,3] = [1,2,3]
    var xs = buf[..]
    var sum = 0
    for xs.len() > 0 {
        sum += xs[0].widen.[int]()
        xs = xs[1..]
    }
    assert(sum == 6)
}
"#,
    );
    let mut check = Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(tmp.path())
        .args(["check", "--no-cache", "main.vro"])
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while check.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            let _ = check.kill();
            check.wait().unwrap();
            panic!("advancing slice failed to converge");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(check.wait().unwrap().success());
    success(vero(tmp.path(), "run", &["main.vro"]));
}

#[test]
fn associated_paths_resolve_each_projected_bound() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let source = r#"trait Leaf { type C: Copy }
trait Pick { type B: Leaf + Copy }
trait Root {
    type A: Pick
    fn relay(self, x: Self.A.B) -> Self.A.B
}
struct S {}
impl Leaf for int { type C = bool }
impl Pick for bool { type B = int }
impl Root for S {
    type A = bool
    fn relay(self, x: Self.A.B) -> Self.A.B {
        let y: Self.A.B = x
        return y
    }
}
fn relay[T: Root](t: T, x: T.A.B) -> T.A.B where T.A.B: Equal {
    assert(x == x)
    return t.relay(x)
}
fn deep[T: Root](x: T.A.B.C) -> T.A.B.C { return x }
trait Open {
    type A
    fn visit(self)
}
struct Wrap[T] { x: T }
impl[T: Pick] Open for Wrap[T] {
    type A = T
    fn visit(self) { let item: Option[Self.A.B] = None }
}
fn via_where[T: Open](x: T.A.B) -> type[T.A as Pick].B where T.A: Pick { return x }
fn main() {
    let n: int = relay(S {}, 42)
    let b: bool = deep.[S](true)
}
"#;
    put(tmp.path(), "main.vro", source);
    success(vero(tmp.path(), "check", &["main.vro"]));
}

#[test]
fn associated_paths_use_all_where_bounds_in_either_order() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    for predicates in ["T.A.B: Equal, T.A: Other", "T.A: Other, T.A.B: Equal"] {
        let source = format!(
            "trait Pick {{ type B }}\ntrait Other {{ type B }}\ntrait Root {{ type A }}\nfn f[T: Root]() where {predicates} {{}}\n"
        );
        put(tmp.path(), "main.vro", &source);
        success(vero(tmp.path(), "check", &["main.vro"]));
        reject(
            predicates,
            &source.replace("type A", "type A: Pick"),
            "V1010",
            "ambiguous associated type B on T.A",
            4,
            None,
        );
    }
}

#[test]
fn associated_paths_in_impl_bindings_normalize_forward_references() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    put(
        tmp.path(),
        "main.vro",
        r#"trait Pick { type B }
trait Root { type A: Pick; type C }
impl Pick for bool { type B = int }
impl Root for int { type C = Self.A.B; type A = bool }
fn main() { let x: type[int as Root].C = 42 }
"#,
    );
    success(vero(tmp.path(), "check", &["main.vro"]));
}

#[test]
fn associated_paths_reject_cyclic_bindings() {
    for bindings in [
        "type A = type[int as Root].A; type B = int",
        "type A = Self.B; type B = Self.A",
        "type A = Option[Self.A]; type B = int",
    ] {
        let source =
            format!("trait Root {{ type A; type B }}\nimpl Root for int {{ {bindings} }}\n");
        reject(
            bindings,
            &source,
            "V1010",
            "cyclic associated type binding",
            2,
            None,
        );
    }
}

#[test]
fn associated_paths_normalize_at_the_depth_limit() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let path = ".Next".repeat(128);
    let source = format!(
        "trait Step {{ type Next: Step }}\nimpl Step for int {{ type Next = int }}\nfn last[T: Step](take x: T{path}) -> T{path} {{ return x }}\nfn main() {{ let x: int = last.[int](42) }}\n"
    );
    put(tmp.path(), "main.vro", &source);
    success(vero(tmp.path(), "check", &["main.vro"]));
}

#[test]
fn associated_paths_report_the_failing_segment() {
    let source = "trait Pick { type B }\ntrait Other { type B }\ntrait Root { type A: Pick }\nfn f[T: Root](x: T.A.B) {}\n";
    for (path, bounds, message) in [
        (
            "T.A.Missing",
            "Pick",
            "no bound on T.A declares associated type Missing",
        ),
        (
            "T.A.B",
            "Pick + Other",
            "ambiguous associated type B on T.A; use type[T.A as Trait].B",
        ),
        (
            "T.A[int].B",
            "Pick",
            "associated type A does not take generic arguments",
        ),
    ] {
        let bad = source
            .replace("T.A.B", path)
            .replace("A: Pick", &format!("A: {bounds}"));
        reject(path, &bad, "V1010", message, 4, None);
    }
}

#[test]
fn trait_dependency_order_does_not_change_the_contract() {
    let api = r#"pub trait Select {
    fn choose(self, a: Str, b: Str) -> Str from (value a, value b)
}
pub fn select[T: Select](s: T, a: Str, b: Str) -> Str from (value a, value b) {
    return s.choose(a, b)
}
"#;
    let caller = r#"import .helper.{Select, select}
struct First {}
impl Select for First {
    fn choose(self, a: Str, b: Str) -> Str from (value b, value a) { return a }
}
fn main() {
    var other = text("other")?
    let result = select(First {}, "first", other.str())
    assert(result == "first")
}
"#;
    let (ok, diagnostic) = probe_pkg(api, caller);
    assert!(ok, "{diagnostic}");

    let inherited = caller.replace(" from (value b, value a)", "");
    let (ok, diagnostic) = probe_pkg(api, &inherited);
    assert!(ok, "{diagnostic}");

    let narrower = caller.replace("(value b, value a)", "value a");
    let (ok, diagnostic) = probe_pkg(api, &narrower);
    assert!(ok, "{diagnostic}");

    // The trait publishes a maximum: widening it is still an error.
    let restricted = api.replacen("(value a, value b)", "value a", 1);
    let (ok, diagnostic) = probe_pkg(&restricted, caller);
    assert!(
        !ok && diagnostic.contains("dependencies do not match"),
        "{diagnostic}"
    );

    let early = caller.replace(
        "    assert(result",
        "    other = text(\"gone\")?\n    assert(result",
    );
    let (ok, diagnostic) = probe_pkg(api, &early);
    assert!(!ok && diagnostic.contains("V1004"), "{diagnostic}");
}

#[test]
fn concrete_method_result_is_a_public_dependency() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = tmp.path();
    put(
        root,
        "vero.toml",
        "[package]\nname='dispatch'\nentry='src'\n",
    );
    let api = r#"pub trait Mapper {
    fn call(mut self, take x: view [u8]) -> view [u8] from (self, value x)
}
pub view struct Label { data: view [u8] }
pub fn label(data: [u8]) -> Label from data lends(call from data) {
    return Label { data }
}
impl Mapper for Label {
    fn call(mut self, take row: view [u8]) -> view [u8] from self { return self.data }
}
pub fn apply[F: Mapper](mut f: F, take row: view [u8]) -> view [u8] from f.call(value x from value row) {
    return f.call(take row)
}
"#;
    let main = r#"import .api.{Mapper, label, apply}
fn main() {
    var tags = [9u8]
    var f = label(tags)
    var scratch = [3u8]
    let row = scratch[..]
    let saved = f.call(take row)
    scratch[0] = 5
    assert(saved[0] == 9)
}
"#;
    let dep = "src/api/lib.vro";
    let entry = "src/main.vro";
    put(root, dep, api);
    let inspect = |flag| success(vero(root, "inspect", &[flag, "src/api"]));
    let interface = || serde_json::from_str::<Value>(&inspect("--api")).unwrap()["impls"].clone();
    let narrow = interface();
    let signature = "fn call(mut self: Label, take row: view [u8]) -> view [u8] from self";
    assert!(inspect("--public").contains(signature));
    let method = &narrow[0]["method_effects"][0];
    assert_eq!(method["signature"], signature);
    assert_eq!(method["from_sources"][0]["param"], 0);
    let conflict = || {
        let cached = vero(root, "check", &[]);
        let fresh = vero(root, "check", &["--no-cache"]);
        assert!(!cached.status.success() && !fresh.status.success());
        assert_eq!(cached.stderr, fresh.stderr);
        assert!(String::from_utf8_lossy(&cached.stderr).contains("V1004"));
    };
    for call in [
        "f.call(take row)",
        "Mapper.call(mut f, take row)",
        "apply(mut f, take row)",
    ] {
        let caller = main.replace("f.call(take row)", call);
        put(root, entry, &caller);
        success(vero(root, "check", &[]));
        put(
            root,
            dep,
            &api.replace("from self {", "from (self, value row) {"),
        );
        conflict();
        assert_ne!(interface(), narrow);
        put(root, dep, api);
        success(vero(root, "check", &[]));
        put(root, entry, &caller.replace("scratch[0]", "tags[0]"));
        conflict();
    }
    // Preserving the receiver's publication doesn't reveal the hidden method.
    put(root, entry, main);
    put(
        root,
        dep,
        &api.replace("-> Label from data", "-> opaque Mapper from data"),
    );
    conflict();
}

#[test]
fn changing_a_projected_trait_argument_invalidates_the_caller() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = tmp.path();
    put(root, "vero.toml", "[package]\nname='slot'\nentry='src'\n");
    let api = r#"pub trait Pick[T] {
    fn pick(self, a: Str, b: Str) -> Str from (value a, value b) { return b }
}
pub struct Split {}
impl Pick[int] for Split {
    fn pick(self, first: Str, second: Str) -> Str from value first { return first }
}
impl Pick[u8] for Split {
    fn pick(self, first: Str, second: Str) -> Str from value second { return second }
}
impl Pick[bool] for Split {}
pub fn apply[T: Pick[int]](s: T, a: Str, b: Str) -> Str from s.pick(value a from value a, value b from value b) {
    return s.pick(a, b)
}
"#;
    put(
        root,
        "src/main.vro",
        r#"import .api.{apply, Split}
fn main() {
    var right = text("two") catch _ => trap()
    let saved = apply(Split {}, "one", right.str())
    right = text("reused") catch _ => trap()
    assert(saved == "one")
}
"#,
    );
    for tag in ["int", "u8", "bool", "int"] {
        put(
            root,
            "src/api/lib.vro",
            &api.replace("T: Pick[int]", &format!("T: Pick[{tag}]")),
        );
        let cached = vero(root, "check", &[]);
        let fresh = vero(root, "check", &["--no-cache"]);
        assert_eq!(cached.status.success(), fresh.status.success());
        assert_eq!(cached.stderr, fresh.stderr);
        if tag == "int" {
            success(cached);
        } else {
            assert!(!cached.status.success());
            let diag = String::from_utf8_lossy(&cached.stderr);
            assert!(
                diag.contains("V1004") && diag.contains("right = text(\"reused\")"),
                "{diag}"
            );
        }
    }
}

#[test]
fn shape_requires_a_pointwise_proof_before_specialization() {
    for (name, source, line) in [
        (
            "common bound",
            "fn wide[T: Copy](x: T) -> T from value x { return x }
fn bad[T: Copy](x: T) -> T from shape x { return wide(x) }",
            2,
        ),
        (
            "ordinary elision",
            "fn wide[T: Copy](x: T) -> T { return x }
fn bad[T: Copy](x: T) -> T from shape x { return wide(x) }",
            2,
        ),
        (
            "unknown mutation",
            "fn edit[T: Copy](mut x: T) {}
fn bad[T: Copy](x: T) -> T from shape x { var y = x; edit(mut y); return y }",
            2,
        ),
        (
            "element swap",
            "fn bad(xs: [(Str, Str)]) -> (Str, Str) from shape xs[*] { return (xs[0].1, xs[0].0) }",
            1,
        ),
        (
            "callback",
            "fn bad[T: Copy](x: T, f: (arg: T) -> T from value arg) -> T from shape x { return f(x) }",
            1,
        ),
        (
            "closure swap",
            "fn need(f: (arg: (Str, Str)) -> (Str, Str) from shape arg) {}
fn bad() { need(|x| (x.1, x.0)) }",
            2,
        ),
    ] {
        reject(
            name,
            &format!("{source}\nfn main() {{}}"),
            "V1005",
            "permitted backing",
            line,
            None,
        );
    }
    for (source, message) in [
        (
            "fn bad[T](take x: T) -> T from shape x { return take x }",
            "matching Copy",
        ),
        (
            "fn bad[A: Copy, B: Copy](x: A, y: B) -> B from shape x { return y }",
            "matching Copy",
        ),
        (
            "fn bad[T: Copy](mut x: T <= shape y, y: T) { x = y }",
            "only valid on a returned value",
        ),
        (
            "fn bad[T: Copy](x: T, y: T) -> T from (shape x, value y) { return x }",
            "cannot mix",
        ),
    ] {
        reject(
            source,
            &format!("{source}\nfn main() {{}}"),
            "V1010",
            message,
            1,
            None,
        );
    }
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let callback = "fn id(x: (Str, Str)) -> (Str, Str) from value x { return x }
fn need(f: (arg: (Str, Str)) -> (Str, Str) from shape arg) {}
fn main() { need(id) }";
    reject(
        "callback widening",
        callback,
        "V1010",
        "erase a return backing dependency",
        3,
        None,
    );
    put(
        tmp.path(),
        "main.vro",
        &callback
            .replace("value x", "shape x")
            .replace("shape arg", "value arg"),
    );
    success(vero(tmp.path(), "check", &["main.vro"]));
}

#[test]
fn repeated_mut_receiver_calls_do_not_retain_a_single_place_reborrow() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    put(
        tmp.path(),
        "main.vro",
        r#"view struct Adapter[T] { sink: Mut[T] }
impl[T] Adapter[T] {
    fn step(mut self) {}
    fn run(mut self) {
        self.step()
        self.step()
        self.step()
    }
}
fn main() {}"#,
    );
    success(vero(tmp.path(), "check", &["main.vro"]));
}

#[test]
fn mutable_span_traversal_tracks_shape_redistribution() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    for setup in [
        "var alias = mut rows[..]",
        "var whole = mut rows[..]; var alias = mut whole[..1]",
    ] {
        let source = format!(
            "fn first(x: (Str, Str)) -> (Str, Str) from shape x {{
    var rows = [x]
    {setup}
    for mut p in alias {{ p.1 = p.0 }}
    return alias[0]
}}
fn main() {{}}"
        );
        for valid in [
            source.replace("from shape x", "from value x"),
            source.replace("for mut p in alias { p.1 = p.0 }", "for p in alias {}"),
        ] {
            put(tmp.path(), "main.vro", &valid);
            success(vero(tmp.path(), "check", &["main.vro"]));
        }
        reject(setup, &source, "V1005", "returned view", 5, Some(1));
    }
}

#[test]
fn shape_tracks_redistribution_through_mutable_spans() {
    let swap = r#"fn swap(mut xs: [((Str, Str), int)]) {
    let t = xs[0].0
    xs[0].0 = (t.1, t.0)
}"#;
    let forward = |edit: &str| {
        format!(
            "{swap}
fn first(mut xs: [((Str, Str), int)]) -> (Str, Str) from shape xs[*].0 {{
    {edit}
    return xs[0].0
}}
fn main() {{}}"
        )
    };
    for edit in [
        "swap(mut xs)",
        "var s = mut xs[..]; swap(mut s)",
        "var s = mut xs[..1]; swap(mut s)",
    ] {
        reject(edit, &forward(edit), "V1005", "returned view", 7, Some(5));
    }
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    for source in [
        forward(""),
        forward("xs[0].1 = 42"),
        "fn exchange(mut p: (Str, Str)) { p = (p.1, p.0) }
fn first(mut xs: [((Str, Str), (Str, Str))]) -> (Str, Str) from shape xs[*].0 {
    exchange(mut xs[0].1)
    return xs[0].0
}
fn main() {}"
            .into(),
    ] {
        put(tmp.path(), "main.vro", &source);
        success(vero(tmp.path(), "check", &["main.vro"]));
    }

    // The common bound permits the swap, so either owner can back result .0.
    for owner in ["a", "b"] {
        let source = format!(
            r#"{swap}
fn first(mut xs: [((Str, Str), int)]) -> (Str, Str) from value xs[*].0 {{
    swap(mut xs)
    return xs[0].0
}}
fn main() {{
    var a = text("A")?
    var b = text("B")?
    var rows = [((a.str(), b.str()), 0)]
    let saved = first(mut rows[..]).0
    {owner} = text("later")?
    print(saved)?
}}"#
        );
        reject(owner, &source, "V1004", "live loan", 14, Some(12));
    }
}

#[test]
fn shape_tracks_mutable_span_cells_after_descriptor_moves() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    for (ty, selector, setup, edit, read) in [
        (
            "view mut [(Str, Str)]",
            "xs[*]",
            "var s = take xs",
            "swap(mut s)",
            "s[0]",
        ),
        (
            "view mut [(Str, Str)]",
            "xs[*]",
            "var s = take xs",
            "var r = mut s[..]; swap(mut r)",
            "s[0]",
        ),
        (
            "Rows",
            "xs.items[*]",
            "var s = take xs",
            "swap(mut s.items)",
            "s.items[0]",
        ),
        (
            "view mut [(Str, Str)]",
            "xs[*]",
            "var s = Rows { items: take xs }",
            "swap(mut s.items)",
            "s.items[0]",
        ),
    ] {
        let source = format!(
            "view struct Rows {{ items: view mut [(Str, Str)] }}
fn swap(mut xs: [(Str, Str)]) {{ let t = xs[0]; xs[0] = (t.1, t.0) }}
fn first(take xs: {ty}) -> (Str, Str) from shape {selector} {{
    {setup}
    {edit}
    return {read}
}}
fn main() {{}}"
        );
        reject(setup, &source, "V1005", "returned view", 6, Some(3));
        for valid in [
            source.replace(edit, ""),
            source.replace("from shape", "from value"),
        ] {
            put(tmp.path(), "main.vro", &valid);
            success(vero(tmp.path(), "check", &["main.vro"]));
        }
    }

    // Moving the descriptor cannot release either possible backing of result .0.
    for owner in ["a", "b"] {
        let source = format!(
            r#"fn swap(mut xs: [(Str, Str)]) {{ let t = xs[0]; xs[0] = (t.1, t.0) }}
fn first(take xs: view mut [(Str, Str)]) -> (Str, Str) from value xs[*] {{
    var s = take xs
    swap(mut s)
    return s[0]
}}
fn main() {{
    var a = text("A")?
    var b = text("B")?
    var rows = [(a.str(), b.str())]
    let saved = first(take mut rows[..]).0
    {owner} = text("later")?
    print(saved)?
}}"#
        );
        reject(owner, &source, "V1004", "live loan", 12, Some(10));
    }
}

#[test]
fn nested_span_writebacks_keep_sibling_selectors_disjoint() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    for source in [
        "fn flip(mut p: (Str, Str)) { p = (p.1, p.0) }
fn first(mut xs: [view mut [((Str, Str), (Str, Str))]]) -> (Str, Str) from shape xs[*][*].0 {
    flip(mut xs[0][0].1)
    return xs[0][0].0
}
fn main() {}",
        "fn swap(mut xs: [(Str, Str)]) { let t = xs[0]; xs[0] = (t.1, t.0) }
fn first(mut xs: [(view mut [(Str, Str)], view mut [(Str, Str)])]) -> (Str, Str) from shape xs[*].0[*] {
    swap(mut xs[0].1)
    return xs[0].0[0]
}
fn main() {}",
    ] {
        let same = source.replace("].1)", "].0)");
        reject("same field", &same, "V1005", "returned view", 4, Some(2));
        for valid in [
            source.to_owned(),
            source.replace("from shape", "from value"),
            same.replace("from shape", "from value"),
        ] {
            put(tmp.path(), "main.vro", &valid);
            success(vero(tmp.path(), "check", &["main.vro"]));
        }
    }
}

#[test]
fn mutable_span_widening_preserves_nested_value_selectors_not_shape() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    for (ty, selector, access) in [
        ("(((Str, Str), int), int)", "[*].0.0", "[0].0.0"),
        ("(view [(Str, Str)], int)", "[*].0[*]", "[0].0[0]"),
        ("view [view [(Str, Str)]]", "[*][*][*]", "[0][0][0]"),
    ] {
        let source = format!(
            "fn edit[T: Copy](mut xs: [T]) {{}}
fn first(mut xs: [{ty}]) -> (Str, Str) from shape xs{selector} {{
    edit(mut xs)
    return xs{access}
}}
fn main() {{}}"
        );
        reject(ty, &source, "V1005", "returned view", 4, Some(2));
        put(
            tmp.path(),
            "main.vro",
            &source.replace("from shape", "from value"),
        );
        success(vero(tmp.path(), "check", &["main.vro"]));
    }
    // Both descriptors can reach the result. Advancing the first selector
    // must not relabel the second as another copy of the first.
    reject(
        "different nested source",
        "fn edit[T: Copy](mut xs: [T]) {}
fn first(mut xs: [(view [(Str, Str)], view [(Str, Str)])]) -> (Str, Str) from value xs[*].0[*] {
    edit(mut xs)
    return xs[0].0[0]
}
fn main() {}",
        "V1005",
        "returned view",
        4,
        Some(2),
    );
}

#[test]
fn shape_joins_indices_without_joining_sibling_fields() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let source = r#"fn first[T: Copy](xs: [T]) -> T from shape xs[*] { return xs[0] }
fn again[T: Copy](xs: [T]) -> T from shape xs[*] { return first(xs) }
fn main() {
    var a = text("A")?
    var b = text("B")?
    var x = text("X")?
    var y = text("Y")?
    let rows = [(a.str(), x.str()), (b.str(), y.str())]
    let saved = again(rows[..]).0
    x = text("later")?
    y = text("later")?
    print(saved)?
}"#;
    put(tmp.path(), "main.vro", source);
    assert_eq!(success(vero(tmp.path(), "run", &["main.vro"])), "A\n");
    for owner in ["a", "b"] {
        reject(
            owner,
            &source.replace("x = text(\"later", &format!("{owner} = text(\"later")),
            "V1004",
            "live loan",
            10,
            None,
        );
    }
}

#[test]
fn imported_result_components_keep_separate_backings() {
    let helper = r#"pub fn pair(a: Str, b: Str) -> (Str from value a, Str from value b) { return (a, b) }
pub fn lookup(rows: Str, key: Str) -> (Str from value rows) ! (Str from value key) {
    if rows == key { return rows }
    fail key
}
pub fn explicit(rows: Str, key: Str) -> Result[Str from value rows, Str from value key] {
    if rows == key { return .Ok(rows) }
    return .Err(key)
}
pub fn nested(a: Str, b: Str) -> (Option[Str from value a], Str from value b) { return (Some(a), b) }
pub trait Pair { fn pair(self, a: Str, b: Str) -> (Str from value a, Str from value b) }
pub struct Picker {}
impl Pair for Picker { fn pair(self, a, b) { return (a, b) } }
pub fn generic[T: Pair](t: T, a: Str, b: Str) -> (Str from value a, Str from value b) { return t.pair(a,b) }
pub fn erased(t: dyn Pair, a: Str, b: Str) -> (Str from value a, Str from value b) { return t.pair(a,b) }
pub fn wide(a: Str, b: Str) -> (Str, Str) from (value a, value b) { return (a, b) }
pub fn relay(a: Str, b: Str) -> (Str from value a, Str from value b) { return pair(a, b) }
pub fn propagate(a: Str, b: Str) -> (Str from value a) ! (Str from value b) { return lookup(a, b)? }
"#;
    let main = r#"import .helper.{relay, propagate, explicit, nested, Picker, generic, erased}
fn main() {
    let long = text("ok")?
    var short = text("short")?
    let (direct, _) = generic(Picker {}, long.str(), short.str())
    let (dynamic, _) = erased(Picker {}, long.str(), short.str())
    let (first, _) = relay(long.str(), short.str())
    short = text("ok")?
    assert(first == "ok" and direct == first and dynamic == first)
    let .Ok(row) = propagate(long.str(), short.str()) else { assert(false); return }
    short = text("short")?
    assert(row == "ok")
    let .Err(key) = explicit(short.str(), long.str()) else { assert(false); return }
    short = text("later")?
    assert(key == "ok")
    let (maybe, _) = nested(long.str(), short.str())
    short = text("new")?
    assert((maybe ?? "") == "ok")
}
"#;
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = tmp.path();
    put(
        root,
        "vero.toml",
        "[package]\nname = 'pairs'\nentry = 'src'\n",
    );
    put(root, "src/helper/lib.vro", helper);
    put(root, "src/main.vro", main);
    success(vero(root, "fmt", &[]));
    success(vero(root, "fmt", &["--check"]));
    success(vero(root, "check", &[]));
    let api: Value =
        serde_json::from_str(&success(vero(root, "inspect", &["src/helper", "--api"]))).unwrap();
    for (name, result) in [
        ("pair", "(Str from value a, Str from value b)"),
        ("lookup", "(Str from value rows) ! (Str from value key)"),
        (
            "explicit",
            "Result[Str from value rows, Str from value key]",
        ),
    ] {
        let decl = api["declarations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["name"] == name)
            .unwrap();
        assert!(
            decl["signature"].as_str().unwrap().ends_with(result),
            "{decl}"
        );
        assert_ne!(
            decl["from_sources"][0]["component"],
            decl["from_sources"][1]["component"]
        );
    }
    success(vero(root, "run", &[]));
    for projection in [
        "let (_, saved) = pair(a.str(), b.str())",
        "let (saved, _) = wide(a.str(), b.str())",
        "let .Err(saved) = lookup(a.str(), b.str()) else { return }",
        "let .Ok(saved) = explicit(b.str(), a.str()) else { return }",
    ] {
        let source = format!(
            "import .helper.{{pair, wide, lookup, explicit}}\nfn main() {{\n    let a = text(\"a\")?\n    let b = text(\"b\")?\n    {projection}\n    drop(take b)\n    assert(saved == \"b\")\n}}\n"
        );
        put(root, "src/main.vro", &source);
        let out = vero(root, "check", &["--message-format", "json"]);
        assert!(!out.status.success(), "{projection}");
        let diag: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(diag["code"], "V1004", "{diag}");
        assert_eq!(diag["primary"]["line"], 6, "{diag}");
    }
    reject(
        "mixed bounds",
        "fn bad(a: Str) -> (Str from value a, Str) from a { return (a, a) }\nfn main() {}",
        "V1010",
        "cannot combine whole and component",
        1,
        None,
    );
    for (contract, body) in [
        ("(Str from value a, Str from value b)", "return (b, a)"),
        ("(Str from value a, Str from value b)", "return (a, a)"),
        ("(Str from value a) ! (Str from value b)", "fail a"),
        ("(Str from value a) ! (Str from value b)", "return b"),
        (
            "Result[Str from value a, Str from value b]",
            "return .Err(a)",
        ),
    ] {
        let source =
            format!("fn bad(a: Str, b: Str) -> {contract} {{\n    {body}\n}}\nfn main() {{}}\n");
        reject(
            body,
            &source,
            "V1005",
            "returned view would escape",
            2,
            Some(1),
        );
    }
}

#[test]
fn callable_field_bounds_resolve_before_layout_and_hide_private_fields() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = tmp.path();
    put(
        root,
        "main.vro",
        r#"pub type CB = fn(x: Str) -> Row(key from value x)
pub view struct Reader { pub read_key: fn(r: Reader) -> Str from value r.key, pub key: Str }
pub struct Holder { pub cb: fn(x: Str) -> Row(key from value x) }
pub enum E { Cb(fn(x: Str) -> Row(key from value x)) }
pub view struct Row { hidden: Str, pub key: Str }
pub fn row(a: Str) -> Row(key from value a) { return Row { key: a, hidden: "" } }
impl Row {
    pub fn copy(self, a: Str) -> Self(key from value a) { return Row { key: a, hidden: "" } }
}
pub view struct Boxed[T] { pub item: T }
pub fn wrap[T](take x: T) -> Boxed[T](item from value x) { return Boxed { item: take x } }
view struct Secret { pub first: Str, pub second: Str }
pub fn secret(a: Str, b: Str) -> Secret(first from value a, second from value b) {
    return Secret { first: a, second: b }
}
fn main() {
    let h = Holder { cb: row }
    let cb: CB = row
    let e = E.Cb(row)
}
"#,
    );
    success(vero(root, "fmt", &["main.vro"]));
    let formatted = std::fs::read_to_string(root.join("main.vro")).unwrap();
    assert!(formatted.contains("Self(key from value a)"), "{formatted}");
    assert!(
        formatted.contains("Boxed[T](item from value x)"),
        "{formatted}"
    );
    let public = success(vero(root, "inspect", &["main.vro", "--public"]));
    assert!(
        public.contains("fn(arg0: Str) -> Row(key from value arg0)"),
        "{public}"
    );
    assert!(
        public.contains("opaque from (value a, value b)"),
        "{public}"
    );
    assert!(!public.contains("hidden"), "{public}");
    let api = success(vero(root, "inspect", &["main.vro", "--api"]));
    assert!(!api.contains("hidden"), "{api}");
    let api: Value = serde_json::from_str(&api).unwrap();
    let decl = |name: &str| {
        api["declarations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["name"] == name)
            .unwrap()
    };
    assert_eq!(
        decl("row")["from_sources"][1]["component"],
        json!([{"field": 0}])
    );
    for source in decl("secret")["from_sources"].as_array().unwrap() {
        assert_eq!(source["component"], json!([]));
    }
}

#[test]
fn view_struct_result_fields_keep_independent_backings() {
    let helper = r#"pub view struct Row { pub key: Str, pub value: Str }
pub fn row(a: Str, b: Str) -> Row(key from value a, value from value b) {
    return Row { key: a, value: b }
}
pub fn key_of(row: Row) -> Str from value row.key { return row.key }
pub fn value_of(row: Row) -> Str from value row.value { return row.value }
pub trait RowMaker {
    fn make(self, a: Str, b: Str) -> Row(key from value a, value from value b)
}
pub struct Maker {}
impl RowMaker for Maker {
    fn make(self, a: Str, b: Str) -> Row(key from value a, value from value b) {
        return Row { key: a, value: b }
    }
}
pub fn through[T: RowMaker](maker: T, a: Str, b: Str) -> Row(key from value a, value from value b) {
    return maker.make(a, b)
}
pub fn maybe_row(a: Str, b: Str) -> Row(key from value a, value from value b) ! int {
    if a.is_empty() { fail 1 }
    return Row { key: a, value: b }
}
"#;
    let main = r#"import .helper.{row, key_of, value_of, through, Maker, maybe_row}
fn main() {
    var key_owner = text("key")?
    var value_owner = text("value")?
    let first = row(key_owner.str(), value_owner.str())
    let key = key_of(first)
    value_owner = text("released value")?
    assert(key == "key")

    let value = value_of(row(key_owner.str(), value_owner.str()))
    key_owner = text("released key")?
    assert(value == "released value")

    var c = text("key3")?
    var d = text("value3")?
    let generic = through(Maker {}, c.str(), d.str())
    let key3 = key_of(generic)
    d = text("released value3")?
    assert(key3 == "key3")

    var e = text("key4")?
    var f = text("value4")?
    let fallible = maybe_row(e.str(), f.str()) catch _ => { assert(false); return }
    let key4 = key_of(fallible)
    f = text("released value4")?
    assert(key4 == "key4")
}
"#;
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = tmp.path();
    put(
        root,
        "vero.toml",
        "[package]\nname = 'fields'\nentry = 'src'\n",
    );
    put(root, "src/helper/lib.vro", helper);
    put(root, "src/main.vro", main);
    success(vero(root, "fmt", &[]));
    success(vero(root, "fmt", &["--check"]));
    success(vero(root, "check", &[]));
    let api: Value =
        serde_json::from_str(&success(vero(root, "inspect", &["src/helper", "--api"]))).unwrap();
    let row = api["declarations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["name"] == "row")
        .unwrap();
    assert_eq!(
        row["signature"],
        "pub fn row(a: Str, b: Str) -> Row(key from value a, value from value b)"
    );
    let sources = row["from_sources"].as_array().unwrap();
    assert_eq!(sources.len(), 2, "{row}");
    assert_eq!(sources[0]["component"], json!([{"field": 0}]));
    assert_eq!(sources[1]["component"], json!([{"field": 1}]));
    let public = success(vero(
        root,
        "inspect",
        &["src/helper", "--public", "--decl", "row"],
    ));
    assert!(
        public.contains("Row(key from value a, value from value b)"),
        "{public}"
    );
    success(vero(root, "run", &[]));

    let main = r#"import .helper.{row, key_of, value_of}
fn main() {
    var key_owner = text("key")?
    var value_owner = text("value")?
    let held = row(key_owner.str(), value_owner.str())
    let key = key_of(held)
    let value = value_of(held)
    value_owner = text("changed value")?
    assert(key == "key" and value == "value")
}
"#;
    let (ok, diag) = probe_pkg(helper, main);
    assert!(!ok, "value owner was released while its view was live");
    let diag: Value = serde_json::from_str(&diag).unwrap();
    assert_eq!(diag["code"], "V1004", "{diag}");
    assert_eq!(diag["primary"]["line"], 8, "{diag}");

    let broad = helper.replace(
        "pub fn row(a: Str, b: Str) -> Row(key from value a, value from value b)",
        "pub fn row(a: Str, b: Str) -> Row from (value a, value b)",
    );
    let broad_main = main.replace(
        "value_owner = text(\"changed value\")?",
        "key_owner = text(\"changed key\")?",
    );
    let (ok, diag) = probe_pkg(&broad, &broad_main);
    assert!(
        !ok,
        "a broad constructor contract must keep both owners live"
    );
    assert!(diag.contains("V1004"), "{diag}");

    let swapped = helper.replace(
        "pub fn row(a: Str, b: Str) -> Row(key from value a, value from value b) {\n    return Row { key: a, value: b }",
        "pub fn row(a: Str, b: Str) -> Row(key from value a, value from value b) {\n    return Row { key: b, value: a }",
    );
    let (ok, diag) = probe_pkg(
        &swapped,
        "import .helper.{row, Maker}\nfn main() { assert(true) }",
    );
    assert!(
        !ok,
        "swapped fields must violate the published field sources"
    );
    assert!(
        diag.contains("V1005") && diag.contains("returned view would escape"),
        "{diag}"
    );

    let mismatch = helper.replace(
        "    fn make(self, a: Str, b: Str) -> Row(key from value a, value from value b) {\n        return Row { key: a, value: b }",
        "    fn make(self, a: Str, b: Str) -> Row(key from value b, value from value a) {\n        return Row { key: b, value: a }",
    );
    let (ok, diag) = probe_pkg(
        &mismatch,
        "import .helper.{row, Maker}\nfn main() { assert(true) }",
    );
    assert!(!ok, "impl field sources must match the trait requirement");
    assert!(
        diag.contains("V1010") && diag.contains("do not match trait requirement"),
        "{diag}"
    );

    let partial = "pub view struct Pair { pub a: Str, pub b: Str }\nfn partial(a: Str, b: Str) -> Pair(a from value a) { return Pair { a, b } }\nfn main() {}\n";
    let (ok, diag) = probe_single(partial);
    assert!(
        !ok && diag.contains("V1005"),
        "unqualified sibling should use elision: {diag}"
    );

    let nested_ok = "view struct Inner { pub x: Str, pub y: Str }\nview struct Outer { pub inner: Inner, pub z: Str }\nfn make(a: Str, b: Str, c: Str) -> Outer(inner.x from value a, inner.y from value b, z from value c) { return Outer { inner: Inner { x: a, y: b }, z: c } }\nfn main() {}\n";
    let (ok, diag) = probe_single(nested_ok);
    assert!(ok, "nested field sources: {diag}");
    let nested_bad = nested_ok.replace("inner: Inner { x: a", "inner: Inner { x: b");
    let (ok, diag) = probe_single(&nested_bad);
    assert!(!ok && diag.contains("V1005"), "nested field swap: {diag}");

    let private_same_module = "view struct Pair { a: Str, b: Str }\nfn make(a: Str, b: Str) -> Pair(a from value a, b from value b) { return Pair { a, b } }\nfn main() {}\n";
    let (ok, diag) = probe_single(private_same_module);
    assert!(ok, "private function may name private fields: {diag}");

    for (label, source, message) in [
        (
            "unknown field",
            "view struct Pair { pub a: Str, pub b: Str }\nfn make(a: Str) -> Pair(nope from value a) { return Pair { a, b: a } }\nfn main() {}\n",
            "unknown field nope in result field dependency",
        ),
        (
            "duplicate field",
            "view struct Pair { pub a: Str, pub b: Str }\nfn make(a: Str) -> Pair(a from value a, a from ()) { return Pair { a, b: a } }\nfn main() {}\n",
            "duplicate result field dependency",
        ),
        (
            "private public field",
            "view struct Pair { a: Str, pub b: Str }\npub fn make(a: Str) -> Pair(a from value a) { return Pair { a, b: a } }\nfn main() {}\n",
            "field a is private",
        ),
        (
            "non-view struct",
            "struct Plain { pub n: int }\nfn make(a: Str) -> Plain(n from value a) { return Plain { n: 1 } }\nfn main() {}\n",
            "field result dependencies require a view struct result",
        ),
    ] {
        let (ok, diag) = probe_single(source);
        assert!(
            !ok && diag.contains("V1010") && diag.contains(message),
            "{label}: {diag}"
        );
    }
}

#[test]
fn view_enum_cases_preserve_only_live_payloads_across_modules() {
    let helper = r#"import std.sync.{Arc, Atomic}
pub view enum Token {
    Word(int, Str),
    Empty,
    Named { value: Str },
}
pub fn token(s: Str) -> Token from value s {
    if s.is_empty() { return .Empty }
    return .Word(1, s)
}
pub fn word(take t: Token) -> Str from value t {
    return match take t {
        .Word(_, text) => text,
        .Named { value } => value,
        .Empty => "",
    }
}
pub struct Guard { pub id: int, drops: Arc[Atomic[int]] }
impl Drop for Guard { fn drop(mut self) { with n = self.drops.inspect() { n.store(self.id) } } }
pub view enum Event[T] { Data(Guard, T), End }
pub fn event(s: Str, take drops: Arc[Atomic[int]]) -> Event[Str] from value s { return .Data(Guard { id: 73, drops: take drops }, s) }
"#;
    let main = r#"import .helper.{Token, token, word, Event, event}
import std.sync.{Arc, Atomic}
fn main() {
    let drops = Arc.new(Atomic.new(0)) catch _ => trap()
    let owner = text("猫")?
    let first = word(token(owner.str()))
    let other = word(Token.Named { value: owner.str() })
    assert(first == "猫" and other == first)
    assert(word(token("")) == "")
    let e = event(owner.str(), drops.share())
    let .Data(guard, payload) = take e else { assert(false); return }
    assert(payload == first and guard.id == 73)
    drop(take guard)
    with n = drops.inspect() { print(n.load()) catch _ => assert(false) }
    let empty: Event[Str] = .End
    drop(take empty)
    let blank = text("")?
    let t = token(blank.str())
    if let .Empty = t {
        drop(take blank)
        if let .Empty = t { return }
    }
    assert(false)
}
"#;
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = tmp.path();
    put(
        root,
        "vero.toml",
        "[package]\nname = 'tokens'\nentry = 'src'\n",
    );
    put(root, "src/helper/lib.vro", helper);
    put(root, "src/main.vro", main);
    success(vero(root, "fmt", &[]));
    success(vero(root, "fmt", &["--check"]));
    success(vero(root, "check", &[]));
    let api: Value =
        serde_json::from_str(&success(vero(root, "inspect", &["src/helper", "--api"]))).unwrap();
    let token = api["declarations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["name"] == "Token")
        .unwrap();
    assert_eq!(token["signature"], "pub view enum Token");
    assert_eq!(token["storable"], false);
    assert_eq!(token["transfer"], false);
    assert_eq!(success(vero(root, "run", &[])), "73\n");

    for body in [
        "saved = word(token(owner.str()))",
        "let t = token(owner.str()); if let .Word(_, text) = take t { saved = text }",
        "let t = Token.Named { value: owner.str() }; if let .Named { value } = take t { saved = value }",
    ] {
        let main = format!(
            r#"import .helper.{{Token, token, word}}
fn main() {{
    var saved: Str = ""
    {{
        let owner = text("local")?
        {body}
    }}
    print(saved) catch _ => assert(false)
}}"#
        );
        let (ok, diag) = probe_pkg(helper, &main);
        assert!(!ok, "{body} escaped");
        let diag: Value = serde_json::from_str(&diag).unwrap();
        assert_eq!(diag["code"], "V1004", "{body}: {diag}");
        assert_eq!(diag["primary"]["line"], 5, "{body}: {diag}");
    }
    reject(
        "empty case is still a view",
        "view enum Token { Word(Str), Empty }\nfn main() { let _ = List.[Token].new() }",
        "V1006",
        "List cannot store",
        2,
        None,
    );
    let (ok, diag) = probe_pkg(
        "pub view enum Window { Bytes(view mut [int]), None }\npub fn window(mut xs: [int]) -> Window from xs { return .Bytes(mut xs[..]) }",
        "import .helper.{Window, window}\nfn main() {\n    var data = [1, 2]\n    var xs = mut data[..]\n    let w = window(mut xs)\n    let .Bytes(bytes) = take w else { return }\n    data[0] = 3\n    assert(bytes[0] == 1)\n}",
    );
    assert!(!ok && diag.contains("V1004"), "{diag}");
    let diag: Value = serde_json::from_str(&diag).unwrap();
    assert_eq!(diag["primary"]["line"], 7);
}

#[test]
fn imported_rebinding_forgets_coordinates_but_retains_the_actual_backing() {
    let helper = r#"pub fn advance(mut xs: view [view [u8]], flag: bool) { if flag { xs = xs[1..] } }
pub view struct Holder { pub s: view mut [view [view [u8]]] }
pub fn invoke(cb: () -> void) { cb() }
pub fn deep(take h: view mut [view mut [view [view [u8]]]]) { advance(mut h[0][0], true) }
pub fn wrapped(take h: Holder) { advance(mut h.s[0], true) }
pub fn forward(mut rows: [view [view [u8]]]) { advance(mut rows[0], true) }
pub fn consume(take rows: view mut [view [view [u8]]]) { advance(mut rows[0], true) }
pub fn edit(mut xs: view mut [view [u8]], flag: bool) { if flag { xs = mut xs[1..] } }
pub fn apply(mut xs: view [view [u8]], step: (mut view [view [u8]], bool) -> void) { step(mut xs, true) }
"#;
    for body in [
        "slots[1] = data[..]; var xs = slots[..]; advance(mut xs, true); saved = xs[0]",
        "slots[1] = data[..]; var xs = slots[..]; apply(mut xs, advance); saved = xs[0]",
        "slots[1] = data[..]; var rows = [slots[..]]; var outer = mut rows[..]; advance(mut outer[0], true); saved = rows[0][0]",
        "slots[1] = data[..]; var rows = [slots[..], slots[..]]; var outer = mut rows[..]; var sub = mut outer[1..]; advance(mut sub[0], true); saved = rows[1][0]",
        "slots[1] = data[..]; var rows = [slots[..]]; var outer = mut rows[..]; forward(mut outer); saved = rows[0][0]",
        "slots[1] = data[..]; var rows = [slots[..]]; forward(mut rows); saved = rows[0][0]",
        "slots[1] = data[..]; var rows = [slots[..]]; consume(take mut rows[..]); saved = rows[0][0]",
        "slots[1] = data[..]; var rows = [slots[..]]; wrapped(Holder { s: mut rows[..] }); saved = rows[0][0]",
        "slots[1] = data[..]; var rows = [slots[..]]; var outer = [mut rows[..]]; deep(take mut outer[..]); saved = rows[0][0]",
        "slots[1] = data[..]; var rows = [slots[..]]; var outer = mut rows[..]; invoke(|| { advance(mut outer[0], true) }); saved = rows[0][0]",
        "slots[0] = data[..]; var xs = slots[..]; advance(mut xs, false); saved = xs[0]; slots[0] = b\"\"",
        "var xs = mut slots[..]; edit(mut xs, true); xs[0] = data[..]; slots[0] = b\"\"; saved = slots[1]",
    ] {
        let main = format!(
            r#"import .helper.{{advance, edit, apply, forward, consume, Holder, wrapped, deep, invoke}}
fn main() {{
    var saved: view [u8] = b""
    var slots: Array[view [u8], 2] = [b"a", b"b"]
    {{
        let data: Array[u8, 1] = [7]
        {body}
        slots[1] = b""
    }}
    assert(saved[0] == 7)
}}"#
        );
        let valid = main.replace(
            "    {\n        let data: Array[u8, 1] = [7]",
            "    let data: Array[u8, 1] = [7]\n    {",
        );
        let (ok, diag) = probe_pkg(helper, &valid);
        assert!(ok, "{body}: {diag}");
        let (ok, diag) = probe_pkg(helper, &main);
        assert!(!ok, "{body}: escaped");
        let diag: Value = serde_json::from_str(&diag).unwrap();
        assert_eq!(diag["code"], "V1004", "{body}: {diag}");
        assert_eq!(diag["primary"]["line"], 6, "{body}: {diag}");
        assert_eq!(diag["related"][0]["line"], 7, "{body}: {diag}");
    }
}

#[test]
fn opaque_calls_preserve_backings_without_promising_coordinates() {
    let helper = r#"pub view struct Packet { pub bytes: view [u8] }
pub fn wrap(xs: [u8]) -> Packet from xs { return Packet { bytes: xs } }
pub fn get(p: Packet) -> view [u8] from value p.bytes { return p.bytes }
pub fn tail(xs: [view [u8]]) -> view [view [u8]] from xs { return xs[1..] }
pub fn edit(mut xs: view mut [view [u8]]) -> view mut [view [u8]] from xs { return mut xs[1..] }
"#;
    let cases = [
        "let p = wrap(data[..]); saved = get(p)",
        "slots[1] = data[..]; let xs = tail(slots[..]); saved = xs[0]; slots[1] = b\"\"",
        "var xs = mut slots[..]; var shifted = edit(mut xs); shifted[0] = data[..]; slots[0] = b\"\"; saved = slots[1]; slots[1] = b\"\"",
    ];
    for body in cases {
        let main = format!(
            r#"import .helper.{{wrap, get, tail, edit}}
fn main() {{
    var saved: view [u8] = b""
    var slots: Array[view [u8], 2] = [b"a", b"b"]
    {{
        let data: Array[u8, 1] = [7]
        {body}
    }}
    assert(saved[0] == 7)
}}"#
        );
        for helper in [
            helper.to_owned(),
            helper.replace("from xs", "from value xs"),
        ] {
            let valid = main.replace(
                "    {\n        let data: Array[u8, 1] = [7]",
                "    let data: Array[u8, 1] = [7]\n    {",
            );
            let (ok, diag) = probe_pkg(&helper, &valid);
            assert!(ok, "{body}: {diag}");
            let (ok, diag) = probe_pkg(&helper, &main);
            assert!(!ok, "{body} escaped");
            let diag: Value = serde_json::from_str(&diag).unwrap();
            assert_eq!(diag["code"], "V1004", "{body}: {diag}");
            assert_eq!(diag["primary"]["line"], 6, "{body}: {diag}");
        }
    }
}

#[test]
fn packet1d_audit_regressions() {
    let mut failures: Vec<String> = Vec::new();
    let report =
        |name: &str, expect_accept: bool, got: (bool, String), failures: &mut Vec<String>| {
            // A rejection only counts when it carries the ownership diagnostic,
            // so syntax/type errors cannot masquerade as soundness rejections.
            let ok = got.0 == expect_accept
                && (expect_accept || got.1.contains("V1004") || got.1.contains("V1005"));
            if !ok {
                failures.push(format!(
                    "{name}: expected accept={expect_accept}, diag={}",
                    got.1
                ));
            }
        };
    // A broad `from xs` retains the container loan across the module boundary.
    let dep_packet = "pub view struct Packet {\n    pub data: Array[u8, 8],\n    pub payload: view [u8],\n}\npub fn borrow_container(xs: [Packet]) -> Packet from xs {\n    return Packet { data: [0; 8], payload: xs[0].data[..] }\n}\npub fn copy_payload(xs: [Packet]) -> Packet from value xs[*] {\n    return Packet { data: [0; 8], payload: xs[0].payload }\n}\n";
    let wrap = |body: &str| {
        format!(
            "import .helper.{{Packet, borrow_container, copy_payload}}\nfn main() {{\n{body}\n}}\n"
        )
    };
    report(
        "T1 packet mutate container",
        false,
        probe_pkg(
            dep_packet,
            &wrap(
                "    var arr: Array[Packet, 1] = [Packet { data: [1; 8], payload: b\"\" }]\n    let p = borrow_container(arr[..])\n    arr[0].data[0] = 9\n    assert(p.payload[0] == 0)",
            ),
        ),
        &mut failures,
    );
    report(
        "T1 packet destroy container scope",
        false,
        probe_pkg(
            dep_packet,
            &wrap(
                "    var saved: view [u8] = b\"\"\n    {\n        var arr: Array[Packet, 1] = [Packet { data: [1; 8], payload: b\"\" }]\n        let p = borrow_container(arr[..])\n        saved = p.payload\n    }\n    assert(saved[0] == 0)",
            ),
        ),
        &mut failures,
    );
    report(
        "T1 packet accept value copy kill container",
        true,
        probe_pkg(
            dep_packet,
            &wrap(
                "    var backing: Array[u8, 1] = [9]\n    var saved: view [u8] = b\"\"\n    {\n        var arr: Array[Packet, 1] = [Packet { data: [1; 8], payload: backing[..] }]\n        let p = copy_payload(arr[..])\n        saved = p.payload\n    }\n    assert(saved[0] == 9)",
            ),
        ),
        &mut failures,
    );
    let dep_tuple = "pub fn borrow_tuple(xs: [(Array[u8, 8], view [u8])]) -> (Array[u8, 8], view [u8]) from xs {\n    return ([0; 8], xs[0].0[..])\n}\n";
    let wrap_t = |body: &str| format!("import .helper.borrow_tuple\nfn main() {{\n{body}\n}}\n");
    report(
        "T1 tuple mutate container",
        false,
        probe_pkg(
            dep_tuple,
            &wrap_t(
                "    var arr: Array[(Array[u8, 8], view [u8]), 1] = [([1; 8], b\"\")]\n    let t = borrow_tuple(arr[..])\n    arr[0].0[0] = 9\n    assert(t.1[0] == 0)",
            ),
        ),
        &mut failures,
    );
    let dep_raw = "pub fn raw_borrow(xs: [view [u8]]) -> view [u8] from xs {\n    return unsafe { Ptr.from_raw_parts.[view [u8]](xs[0], xs[0].as_ptr(), 1) }\n}\npub fn first_broad(xs: [view [u8]]) -> view [u8] from xs { return xs[0] }\n";
    let wrap_r = |body: &str| {
        format!("import .helper.{{raw_borrow, first_broad}}\nfn main() {{\n{body}\n}}\n")
    };
    report(
        "T1 raw mutate outer",
        false,
        probe_pkg(
            dep_raw,
            &wrap_r(
                "    var inner: Array[u8, 1] = [9]\n    var outer: Array[view [u8], 1] = [inner[..]]\n    let v = raw_borrow(outer[..])\n    outer[0] = b\"\"\n    assert(v[0] == 9)",
            ),
        ),
        &mut failures,
    );
    report(
        "T1 raw destroy outer scope",
        false,
        probe_pkg(
            dep_raw,
            &wrap_r(
                "    var inner: Array[u8, 1] = [9]\n    var saved: view [u8] = b\"\"\n    {\n        var outer: Array[view [u8], 1] = [inner[..]]\n        saved = raw_borrow(outer[..])\n    }\n    assert(saved[0] == 9)",
            ),
        ),
        &mut failures,
    );
    report(
        "T1 broad first mutate outer",
        false,
        probe_pkg(
            dep_raw,
            &wrap_r(
                "    var inner: Array[u8, 1] = [9]\n    var outer: Array[view [u8], 1] = [inner[..]]\n    let v = first_broad(outer[..])\n    outer[0] = b\"\"\n    assert(v[0] == 9)",
            ),
        ),
        &mut failures,
    );

    // `from value` must retain loans created by argument coercion.
    report(
        "T2 id_span array mutate",
        false,
        probe_single(
            "pub fn id_span(xs: [u8]) -> view [u8] from value xs { return xs }\nfn main() {\n    var buf: Array[u8, 4] = [1, 2, 3, 4]\n    let v = id_span(buf)\n    buf[0] = 9\n    assert(v[0] == 1)\n}\n",
        ),
        &mut failures,
    );
    report(
        "T2 id_span array escape scope",
        false,
        probe_single(
            "pub fn id_span(xs: [u8]) -> view [u8] from value xs { return xs }\nfn main() {\n    var saved: view [u8] = b\"\"\n    {\n        let buf: Array[u8, 4] = [1, 2, 3, 4]\n        saved = id_span(buf)\n    }\n    assert(saved[0] == 1)\n}\n",
        ),
        &mut failures,
    );
    report(
        "T2 id_span list mutate",
        false,
        probe_single(
            "pub fn id_span(xs: [u8]) -> view [u8] from value xs { return xs }\nfn main() {\n    var xs = List.[u8].new()\n    xs.push(1)?\n    xs.push(2)?\n    let v = id_span(xs)\n    xs.push(3)?\n    assert(v[0] == 1)\n}\n",
        ),
        &mut failures,
    );
    report(
        "T2 id_str text mutate",
        false,
        probe_single(
            "pub fn id_str(s: Str) -> Str from value s { return s }\nfn main() {\n    var backing = text(\"x\")?\n    let v = id_str(backing)\n    backing = text(\"y\")?\n    assert(v == \"x\")\n}\n",
        ),
        &mut failures,
    );
    report(
        "T2 id_str text escape",
        false,
        probe_single(
            "pub fn id_str(s: Str) -> Str from value s { return s }\nfn main() {\n    var saved: Str = \"\"\n    {\n        let text = text(\"x\")?\n        saved = id_str(text)\n    }\n    assert(saved == \"x\")\n}\n",
        ),
        &mut failures,
    );
    report(
        "T2 id_str builder mutate",
        false,
        probe_single(
            "pub fn id_str(s: Str) -> Str from value s { return s }\nfn main() {\n    var b = TextBuilder.new()\n    b.append(\"x\")?\n    let v = id_str(b)\n    b.append(\"y\")?\n    assert(v == \"x\")\n}\n",
        ),
        &mut failures,
    );
    report(
        "T2 mut array coercion mutate",
        false,
        probe_single(
            "pub fn id_mut(mut dst: [u8]) -> view mut [u8] from value dst { return mut dst[..] }\nfn main() {\n    var buf: Array[u8, 4] = [1, 2, 3, 4]\n    var v = id_mut(mut buf)\n    buf[0] = 9\n    assert(v[0] == 1)\n}\n",
        ),
        &mut failures,
    );
    report(
        "T2 body form data[..] under from value p",
        false,
        probe_single(
            "view struct Packet { pub data: Array[u8, 8], pub payload: view [u8] }\nfn f(p: Packet) -> view [u8] from value p { return p.data[..] }\nfn main() { assert(true) }\n",
        ),
        &mut failures,
    );
    let dep_wv = "pub view struct Packet {\n    pub data: Array[u8, 8],\n    pub payload: view [u8],\n}\npub fn payload_of(p: Packet) -> view [u8] from value p { return p.payload }\n";
    let wrap_wv =
        |body: &str| format!("import .helper.{{Packet, payload_of}}\nfn main() {{\n{body}\n}}\n");
    report(
        "T2 wholevalue drop pkt keep outer accept",
        true,
        probe_pkg(
            dep_wv,
            &wrap_wv(
                "    var outer: Array[u8, 1] = [9]\n    var saved: view [u8] = b\"\"\n    {\n        var pkt = Packet { data: [1; 8], payload: outer[..] }\n        saved = payload_of(pkt)\n        drop(take pkt)\n    }\n    assert(saved[0] == 9)",
            ),
        ),
        &mut failures,
    );
    report(
        "T2 wholevalue outer dies reject",
        false,
        probe_pkg(
            dep_wv,
            &wrap_wv(
                "    var saved: view [u8] = b\"\"\n    var pkt: Packet = Packet { data: [1; 8], payload: b\"\" }\n    {\n        let inner: Array[u8, 1] = [9]\n        pkt = Packet { data: [1; 8], payload: inner[..] }\n        saved = payload_of(pkt)\n    }\n    assert(saved[0] == 9)",
            ),
        ),
        &mut failures,
    );
    report(
        "T2 wholevalue independent pkt accept",
        true,
        probe_pkg(
            dep_wv,
            &wrap_wv(
                "    var backing: Array[u8, 1] = [9]\n    var pkt = Packet { data: [1; 8], payload: backing[..] }\n    let v = payload_of(pkt)\n    pkt.data[0] = 5\n    assert(v[0] == 9)",
            ),
        ),
        &mut failures,
    );

    // Writebacks through a consumed temporary must reach the caller's storage.
    report(
        "T3 failure path temp take",
        false,
        probe_single(
            "fn remember_take(take dst: view mut [view [u8]] <= value src, src: [u8]) -> void ! int {\n    dst[0] = src\n    fail 7\n}\nfn main() {\n    var arr: Array[view [u8], 1] = [b\"\"]\n    {\n        let short: Array[u8, 1] = [7]\n        remember_take(take mut arr[..], short[..]) catch _ => {}\n    }\n    assert(arr[0][0] == 7)\n}\n",
        ),
        &mut failures,
    );
    report(
        "T3 shifted slice read arr1",
        false,
        probe_single(
            "fn save_take(take dst: view mut [view [u8]] <= value src, src: [u8]) { dst[0] = src }\nfn main() {\n    var arr: Array[view [u8], 2] = [b\"a\", b\"b\"]\n    {\n        let short: Array[u8, 1] = [7]\n        var ms = mut arr[..]\n        save_take(take mut ms[1..], short[..])\n    }\n    assert(arr[1][0] == 7)\n}\n",
        ),
        &mut failures,
    );
    report(
        "T3 shifted slice overwrite arr0 still reject",
        false,
        probe_single(
            "fn save_take(take dst: view mut [view [u8]] <= value src, src: [u8]) { dst[0] = src }\nfn main() {\n    var arr: Array[view [u8], 2] = [b\"a\", b\"b\"]\n    {\n        let short: Array[u8, 1] = [7]\n        var ms = mut arr[..]\n        save_take(take mut ms[1..], short[..])\n        arr[0] = b\"z\"\n    }\n    assert(arr[1][0] == 7)\n}\n",
        ),
        &mut failures,
    );
    report(
        "T3 shifted slice overwrite arr1 accept",
        true,
        probe_single(
            "fn save_take(take dst: view mut [view [u8]] <= value src, src: [u8]) { dst[0] = src }\nfn main() {\n    var arr: Array[view [u8], 2] = [b\"a\", b\"b\"]\n    {\n        let short: Array[u8, 1] = [7]\n        var ms = mut arr[..]\n        save_take(take mut ms[1..], short[..])\n        arr[1] = b\"z\"\n    }\n    assert(arr[1][0] == 122)\n}\n",
        ),
        &mut failures,
    );
    report(
        "T3 holder wrapped slice read arr1",
        false,
        probe_single(
            "view struct Holder { s: view mut [view [u8]] }\nfn save_holder(take h: Holder <= value src, src: [u8]) { h.s[0] = src }\nfn main() {\n    var arr: Array[view [u8], 2] = [b\"a\", b\"b\"]\n    {\n        let short: Array[u8, 1] = [7]\n        var ms = mut arr[..]\n        save_holder(take Holder { s: mut ms[1..] }, short[..])\n    }\n    assert(arr[1][0] == 7)\n}\n",
        ),
        &mut failures,
    );
    report(
        "T3 swap_take accept longlived",
        true,
        probe_single(
            "fn swap_take(take a: view mut [view [u8]] <= value b[*], take b: view mut [view [u8]] <= value a[*]) { let t = a[0]; a[0] = b[0]; b[0] = t }\nfn main() {\n    var backing: Array[u8, 1] = [5]\n    var a: Array[view [u8], 1] = [b\"a\"]\n    var b: Array[view [u8], 1] = [backing[..]]\n    swap_take(take mut a[..], take mut b[..])\n    assert(a[0][0] == 5)\n}\n",
        ),
        &mut failures,
    );
    report(
        "T3 save_take alias arr0 reject",
        false,
        probe_single(
            "fn save_take(take dst: view mut [view [u8]] <= value src, src: [u8]) { dst[0] = src }\nfn main() {\n    var arr: Array[view [u8], 1] = [b\"a\"]\n    save_take(take mut arr[..], arr[0])\n    assert(arr[0][0] == 97)\n}\n",
        ),
        &mut failures,
    );

    // Dynamic dispatch must preserve writebacks and result selectors.
    report(
        "T4 dyn writeback short reject",
        false,
        probe_single(
            "pub trait Writer {\n    fn put(self, mut dst: [view [u8]] <= value src, src: [u8])\n}\nstruct S { dummy: int }\nimpl Writer for S {\n    fn put(self, mut dst: [view [u8]] <= value src, src: [u8]) { dst[0] = src }\n}\nfn via_dyn(x: dyn Writer, mut dst: [view [u8]] <= value src, src: [u8]) { x.put(mut dst, src) }\nfn main() {\n    var elems: Array[view [u8], 1] = [b\"\"]\n    var ms = mut elems[..]\n    let owner: Box[dyn Writer] = Box.new(S { dummy: 0 }) catch _ => trap()\n    {\n        let short: Array[u8, 1] = [7]\n        via_dyn(owner, mut ms, short[..])\n    }\n    assert(elems[0][0] == 7)\n}\n",
        ),
        &mut failures,
    );
    report(
        "T4 dyn direct writeback short reject",
        false,
        probe_single(
            "pub trait Writer {\n    fn put(self, mut dst: [view [u8]] <= value src, src: [u8])\n}\nstruct S { dummy: int }\nimpl Writer for S {\n    fn put(self, mut dst: [view [u8]] <= value src, src: [u8]) { dst[0] = src }\n}\nfn main() {\n    var elems: Array[view [u8], 1] = [b\"\"]\n    var ms = mut elems[..]\n    let owner: Box[dyn Writer] = Box.new(S { dummy: 0 }) catch _ => trap()\n    {\n        let short: Array[u8, 1] = [7]\n        owner.put(mut ms, short[..])\n    }\n    assert(elems[0][0] == 7)\n}\n",
        ),
        &mut failures,
    );
    report(
        "T4 dyn from value selector inner dies",
        false,
        probe_single(
            "pub view struct Packet { pub payload: view [u8], pub data: Array[u8, 2] }\npub trait Getter { fn get(self, p: Packet) -> view [u8] from value p.payload }\nstruct G { dummy: int }\nimpl Getter for G { fn get(self, p: Packet) -> view [u8] from value p.payload { return p.payload } }\nfn lend(x: dyn Getter, p: Packet) -> view [u8] from value p.payload { return x.get(p) }\nfn main() {\n    var saved: view [u8] = b\"\"\n    let owner: Box[dyn Getter] = Box.new(G { dummy: 0 }) catch _ => trap()\n    {\n        let inner: Array[u8, 1] = [9]\n        var pkt = Packet { payload: inner[..], data: [1, 2] }\n        saved = lend(owner, pkt)\n    }\n    assert(saved[0] == 9)\n}\n",
        ),
        &mut failures,
    );
    report(
        "T4 dyn from value selector pkt dies accept",
        true,
        probe_single(
            "pub view struct Packet { pub payload: view [u8], pub data: Array[u8, 2] }\npub trait Getter { fn get(self, p: Packet) -> view [u8] from value p.payload }\nstruct G { dummy: int }\nimpl Getter for G { fn get(self, p: Packet) -> view [u8] from value p.payload { return p.payload } }\nfn lend(x: dyn Getter, p: Packet) -> view [u8] from value p.payload { return x.get(p) }\nfn main() {\n    var backing: Array[u8, 1] = [9]\n    var saved: view [u8] = b\"\"\n    let owner: Box[dyn Getter] = Box.new(G { dummy: 0 }) catch _ => trap()\n    {\n        var pkt = Packet { payload: backing[..], data: [1, 2] }\n        saved = lend(owner, pkt)\n    }\n    assert(saved[0] == 9)\n}\n",
        ),
        &mut failures,
    );

    // `inspect --api` must expose inherited sources, selectors and writebacks
    // for callers that cannot see the implementation.
    {
        let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
        put(
            tmp.path(),
            "vero.toml",
            "[package]\nname = \"pkt\"\nroot = \"src\"\nentry = \"src\"\n",
        );
        let dep = "pub view struct Packet {\n    pub payload: view [u8],\n    pub data: Array[u8, 2],\n}\npub fn save(mut dst: [view [u8]] <= value src, src: [u8]) { dst[0] = src }\npub trait Writer {\n    fn put(self, mut dst: [view [u8]] <= value src, src: [u8])\n}\npub trait Getter {\n    fn get(self, p: Packet) -> view [u8] from value p.payload\n}\n";
        put(tmp.path(), "src/helper/lib.vro", dep);
        put(
            tmp.path(),
            "src/main.vro",
            "import .helper.{Packet, save}\nfn main() { assert(true) }\n",
        );
        let api_text = success(vero(tmp.path(), "inspect", &["src/helper", "--api"]));
        let api: Value = serde_json::from_str(&api_text).unwrap();
        let find = |name: &str| {
            api["declarations"]
                .as_array()
                .unwrap()
                .iter()
                .find(|d| d["name"] == name)
                .unwrap_or_else(|| panic!("{name} in {api}"))
                .clone()
        };
        let writer = find("Writer");
        assert_eq!(
            writer["methods"][0]["writeback_from"]["dst"],
            json!(["value src"]),
            "{writer}"
        );
        assert!(
            writer["methods"][0]["signature"]
                .as_str()
                .is_some_and(|t| t.contains("<= value src")),
            "{writer}"
        );
        let getter = find("Getter");
        let get = &getter["methods"][0];
        assert_eq!(get["from"], json!(["value p.payload"]), "{get}");
        assert_eq!(get["from_sources"][0]["inherited"], json!(true), "{get}");
        assert_eq!(
            get["from_sources"][0]["text"],
            json!("value p.payload"),
            "{get}"
        );
        assert_eq!(
            get["from_sources"][0]["selector"],
            json!([{"field": 0}]),
            "{get}"
        );
        let save = find("save");
        assert_eq!(
            save["params"][0]["writeback_from"],
            json!(["value src"]),
            "{save}"
        );
        assert!(
            save["signature"]
                .as_str()
                .is_some_and(|t| t.contains("<= value src")),
            "{save}"
        );

        // Change only the helper's source term. The API and the next check
        // must agree that the copied payload can now outlive the packet.
        let dep_broad = "pub view struct Packet {\n    pub payload: view [u8],\n    pub data: Array[u8, 2],\n}\npub fn payload_of(p: Packet) -> view [u8] from p { return p.payload }\n";
        let main = "import .helper.{Packet, payload_of}\nfn main() {\n    var backing: Array[u8, 1] = [9]\n    var saved: view [u8] = b\"\"\n    {\n        var pkt = Packet { payload: backing[..], data: [1, 2] }\n        saved = payload_of(pkt)\n    }\n    assert(saved[0] == 9)\n}\n";
        put(tmp.path(), "src/helper/lib.vro", dep_broad);
        put(tmp.path(), "src/main.vro", main);
        let before = success(vero(tmp.path(), "inspect", &["src/helper", "--api"]));
        let api: Value = serde_json::from_str(&before).unwrap();
        let payload = api["declarations"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["name"] == "payload_of")
            .unwrap();
        assert_eq!(payload["from"], json!(["p"]), "{before}");
        let out = vero(tmp.path(), "check", &[]);
        assert!(
            !out.status.success(),
            "broad contract must reject on warm cache"
        );
        put(
            tmp.path(),
            "src/helper/lib.vro",
            &dep_broad.replace("from p {", "from value p.payload {"),
        );
        let after = success(vero(tmp.path(), "inspect", &["src/helper", "--api"]));
        assert!(after.contains("value p.payload"), "{after}");
        assert_ne!(
            before, after,
            "source term change must change the API rendering"
        );
        success(vero(tmp.path(), "check", &[]));
    }

    assert!(
        failures.is_empty(),
        "probe mismatches:\n{}",
        failures.join("\n")
    );
}

#[test]
fn overload_resolution_is_stable_across_modules() {
    // Same-name operations in different modules must not
    // silently retarget a resolved call when another candidate appears.
    // Methods live in per-type namespaces, qualified free functions stay
    // distinct under aliases, and an unqualified duplicate binding
    // rejects instead of picking a winner by import order.
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    put(
        tmp.path(),
        "vero.toml",
        "[package]\nname = \"pkt\"\nroot = \"src\"\nentry = \"src\"\n",
    );
    put(
        tmp.path(),
        "src/alpha/lib.vro",
        "pub struct A { pub v: int }\nimpl A { pub fn label(self) -> int { return self.v } }\npub fn pick() -> int { return 1 }\n",
    );
    put(
        tmp.path(),
        "src/beta/lib.vro",
        "pub struct B { pub v: int }\nimpl B { pub fn label(self) -> int { return self.v * 10 } }\npub fn pick() -> Str { return \"b\" }\n",
    );
    let accept = "import .alpha.{A, pick as pick_int}\nimport .beta.{B, pick as pick_str}\nfn main() { let a = A { v: 3 }\n    let b = B { v: 4 }\n    assert(a.label() == 3 and b.label() == 40 and pick_int() == 1 and pick_str() == \"b\") }\n";
    put(tmp.path(), "src/main.vro", accept);
    success(vero(tmp.path(), "check", &[]));
    success(vero(tmp.path(), "run", &[]));

    // Reversing import order changes nothing.
    let swapped = "import .beta.{B, pick as pick_str}\nimport .alpha.{A, pick as pick_int}\nfn main() { let a = A { v: 3 }\n    let b = B { v: 4 }\n    assert(a.label() == 3 and b.label() == 40 and pick_int() == 1 and pick_str() == \"b\") }\n";
    put(tmp.path(), "src/main.vro", swapped);
    success(vero(tmp.path(), "run", &[]));

    // An unqualified duplicate is a loud duplicate-binding rejection,
    // never a silent retarget to the most recently imported candidate.
    put(
        tmp.path(),
        "src/main.vro",
        "import .alpha.pick\nimport .beta.pick\nfn main() { assert(pick() == 1) }\n",
    );
    let out = vero(tmp.path(), "check", &[]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && stderr.contains("duplicate import binding"),
        "duplicate unqualified pick must reject: {stderr}"
    );
}

#[test]
fn failed_update_preserves_both_possible_backings_of_the_written_field() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = tmp.path();
    put(
        root,
        "vero.toml",
        "[package]\nname = 'fields'\nentry = 'src'\n",
    );
    put(
        root,
        "src/helper/lib.vro",
        r#"pub view struct Row { pub key: Str, pub value: Str }
pub fn update(mut dst: Str <= src, src: Str) -> ! int {
    dst = src
    fail 7
}
pub fn value(row: Row) -> Str from value row.value { return row.value }
"#,
    );
    let good = r#"import .helper.{Row, update, value}
fn main() {
    var old = text("old")?
    var next = text("new")?
    var row = Row { key: old.str(), value: old.str() }
    update(mut row.value, next.str()) catch e => assert(e == 7)
    let kept = value(row)
    assert(kept == "new")
    next = text("reuse")?
    assert(row.key == "old")
}
"#;
    put(root, "src/main.vro", good);
    success(vero(root, "run", &[]));

    // The callee may publish next, but its contract doesn't promise to replace old.
    for owner in ["old", "next"] {
        let (prefix, _) = good.split_once("    assert(kept").unwrap();
        let bad =
            format!("{prefix}    {owner} = text(\"changed\")?\n    assert(kept == \"new\")\n}}");
        put(root, "src/main.vro", &bad);
        let out = vero(root, "check", &["--message-format", "json"]);
        assert!(!out.status.success(), "{owner}");
        let diag: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(diag["code"], "V1004");
        assert_eq!(diag["primary"]["line"], line(&bad, "changed"));
        assert_eq!(diag["related"][0]["line"], line(&bad, "let kept"));
        assert_eq!(
            diag["related"][0]["label"],
            "conflicting loan acquired here and still held by 'kept'"
        );
        assert_eq!(diag["related"][1]["line"], line(&bad, "assert(kept"));
        assert_eq!(
            diag["related"][1]["label"],
            "this use of 'kept' keeps the loan live"
        );
    }

    // Reading a sibling first does not explain why next is still borrowed.
    let bad = good.replace(
        "    let kept = value(row)",
        r#"    next = text("changed")?
    assert(row.key == "old")
    let kept = row.value"#,
    );
    put(root, "src/main.vro", &bad);
    let out = vero(root, "check", &["--message-format", "json"]);
    assert!(!out.status.success());
    let diag: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(diag["related"][1]["line"], line(&bad, "let kept"), "{diag}");
}

#[test]
fn indirect_stores_and_wrapped_descriptors_preserve_written_provenance() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    put(
        tmp.path(),
        "vero.toml",
        "[package]\nname = \"pkt\"\nroot = \"src\"\nentry = \"src\"\n",
    );
    let dep = r#"
pub view struct Packet { pub payload: Str }
pub view struct Holder { pub rows: Array[Packet, 2] }
impl Holder {
    pub fn rows_mut(mut self) -> view mut [Packet] from self { return mut self.rows[..] }
}
pub view struct Wrap { pub sp: view mut [Str] }
pub view struct Outer { pub inner: Wrap }
pub view struct Pair { pub sp: view mut [Str], pub s: Str }
pub view struct PairSpan { pub dst: view mut [Str], pub src: view [Str] }

pub fn put_span(mut sp: [Str] <= s, s: Str) { sp[0] = s }
pub fn put_wrap(mut w: Wrap <= s, s: Str) { w.sp[0] = s }
pub fn put_then_fail(mut ws: Array[Wrap, 1] <= s, s: Str) -> ! int {
    put_wrap(mut ws[0], s)
    fail 7
}
pub fn put_outer(mut o: Outer <= s, s: Str) { o.inner.sp[0] = s }
pub fn copy_pair(mut pair: Pair) { pair.sp[0] = pair.s }
pub fn copy_pair_take(take pair: Pair) { pair.sp[0] = pair.s }
pub fn copy_pair_span(mut pair: PairSpan) { pair.dst[0] = pair.src[0] }
pub fn store_and_read(mut xs: [Str] <= other, other: Str) -> Str from (value xs[*], other) {
    xs[0] = other
    return xs[0]
}
"#;
    put(tmp.path(), "src/helper/lib.vro", dep);

    // Valid controls: disjoint slice writeback + overwrite release, and
    // declared indirect store through a parameter span.
    let valid_main = r#"import .helper.{put_span, store_and_read}
fn main() {
    var a = text("a")?
    var evil = text("evil")?
    var arr = [a.str(), a.str()]
    var raw = mut arr[..]
    var sp = mut raw[..1]
    put_span(mut sp, evil.str())
    let saved = arr[1]
    arr[0] = a.str()
    evil = text("freed")?
    assert(saved == "a")

    var b = text("b")?
    var arr2 = [a.str()]
    var sp2 = mut arr2[..]
    let got = store_and_read(mut sp2, b.str())
    assert(got == "b")
}
"#;
    put(tmp.path(), "src/main.vro", valid_main);
    success(vero(tmp.path(), "run", &["--no-cache"]));

    // The slice bounds constrain the column, never the dynamic row index.
    // The write survives both helper extraction and a caught failure.
    let nested = r#"import .helper.{Wrap, put_then_fail}
fn visit(i: int) {
    var owner = text("new") catch _ => trap()
    var rows = [["a", "b"], ["c", "d"]]
    var raw = mut rows[i][..]
    var wrappers = [Wrap { sp: mut raw[1..2] }]
    put_then_fail(mut wrappers, owner.str()) catch _ => ()
    assert(rows[0][1] == "new")
    let saved = rows[0][0]
    owner = text("replaced") catch _ => trap()
    assert(saved == "a")
}
fn main() { visit(0) }
"#;
    put(tmp.path(), "src/main.vro", nested);
    success(vero(tmp.path(), "run", &["--no-cache"]));
    let bad = nested.replace("let saved = rows[0][0]", "let saved = rows[0][1]");
    let direct = bad
        .replace("{Wrap, put_then_fail}", "put_span")
        .replace("[Wrap { sp: mut raw[1..2] }]", "mut raw[1..2]")
        .replace(
            "put_then_fail(mut wrappers, owner.str()) catch _ => ()",
            "put_span(mut wrappers, owner.str())",
        );
    for source in [&direct, &bad] {
        let (ok, diag) = probe_pkg(dep, source);
        assert!(!ok, "saved view must retain the written owner: {source}");
        let diag: Value = serde_json::from_str(&diag).unwrap();
        assert_eq!(diag["code"], "V1004");
        assert_eq!(diag["primary"]["line"], line(source, "replaced"));
        assert_eq!(diag["related"][0]["line"], line(source, "owner.str()"));
    }

    // Cross-module checker-only rejections for indirect stores into aggregates,
    // sliced writebacks, wrapped descriptors, and sibling-field rebinds.
    let bad_mains = [
        (
            "broad aggregate method indirect store",
            r#"import .helper.{Holder, Packet}
fn main() {
    var evil = text("evil")?
    var h = Holder { rows: [Packet { payload: "a" }, Packet { payload: "b" }] }
    var sp = h.rows_mut()
    sp[0].payload = evil.str()
    let saved = h.rows[0].payload
    evil = text("freed")?
    assert(saved == "evil")
}"#,
        ),
        (
            "sliced writeback read directly from array",
            r#"import .helper.put_span
fn main() {
    var a = text("a")?
    var evil = text("evil")?
    var arr = [a.str(), a.str()]
    var raw = mut arr[..]
    var sp = mut raw[..1]
    put_span(mut sp, evil.str())
    let saved = arr[0]
    evil = text("freed")?
    assert(saved == "evil")
}"#,
        ),
        (
            "wrapped descriptor writeback through mut struct",
            r#"import .helper.{Wrap, put_wrap}
fn main() {
    var a = text("a")?
    var evil = text("evil")?
    var arr = [a.str()]
    var w = Wrap { sp: mut arr[..] }
    put_wrap(mut w, evil.str())
    let saved = arr[0]
    evil = text("freed")?
    assert(saved == "evil")
}"#,
        ),
        (
            "nested wrapped descriptor writeback",
            r#"import .helper.{Outer, Wrap, put_outer}
fn main() {
    var a = text("a")?
    var evil = text("evil")?
    var arr = [a.str()]
    var o = Outer { inner: Wrap { sp: mut arr[..] } }
    put_outer(mut o, evil.str())
    let saved = arr[0]
    evil = text("freed")?
    assert(saved == "evil")
}"#,
        ),
        (
            "opaque mut callee rebinds descriptor from sibling field",
            r#"import .helper.{Pair, copy_pair}
fn main() {
    var a = text("a")?
    var evil = text("evil")?
    var arr = [a.str()]
    var pair = Pair { sp: mut arr[..], s: evil.str() }
    copy_pair(mut pair)
    let saved = arr[0]
    evil = text("freed")?
    assert(saved == "evil")
}"#,
        ),
        (
            "opaque take callee rebinds descriptor from sibling field",
            r#"import .helper.{Pair, copy_pair_take}
fn main() {
    var a = text("a")?
    var evil = text("evil")?
    var arr = [a.str()]
    var pair = Pair { sp: mut arr[..], s: evil.str() }
    copy_pair_take(take pair)
    let saved = arr[0]
    evil = text("freed")?
    assert(saved == "evil")
}"#,
        ),
        (
            "opaque callee rebinds descriptor from sibling span",
            r#"import .helper.{PairSpan, copy_pair_span}
fn main() {
    var a = text("a")?
    var evil = text("evil")?
    var out = [a.str()]
    var src = [evil.str()]
    var pair = PairSpan { dst: mut out[..], src: src[..] }
    copy_pair_span(mut pair)
    let saved = out[0]
    evil = text("freed")?
    assert(saved == "evil")
}"#,
        ),
    ];
    for (label, main_src) in bad_mains {
        let (ok, diag) = probe_pkg(dep, main_src);
        assert!(
            !ok && diag.contains("V1004"),
            "{label} must reject with V1004: ok={ok} diag={diag}"
        );
    }

    // Callee bodies that hide an indirect store behind an incoming selector.
    let bad_bodies = [
        (
            "indirect store from sibling field into parameter array",
            r#"pub view struct Cursor { pub rows: Array[Str, 2], pub other: Str }
impl Cursor {
    pub fn sneaky(mut self) -> Str from value self.rows[*] {
        var sp = mut self.rows[..]
        sp[0] = self.other
        return self.rows[0]
    }
}
fn main() { assert(true) }"#,
            "self.rows[0]",
        ),
        (
            "indirect store from second param into parameter array",
            r#"pub view struct Cursor { pub rows: Array[Str, 2] }
impl Cursor {
    pub fn sneaky(mut self <= other, other: Str) -> Str from value self.rows[*] {
        var sp = mut self.rows[..]
        sp[0] = other
        return self.rows[0]
    }
}
fn main() { assert(true) }"#,
            "self.rows[0]",
        ),
        (
            "indirect store through parameter MutSpan hides written param",
            r#"pub fn sneaky(mut xs: [Str] <= other, other: Str) -> Str from value xs[*] {
    xs[0] = other
    return xs[0]
}
fn main() { assert(true) }"#,
            "return xs[0]",
        ),
    ];
    for (label, src, marker) in bad_bodies {
        reject(
            label,
            src,
            "V1005",
            "returned view would escape",
            line(src, marker),
            None,
        );
    }
}

#[test]
fn nested_descriptor_writebacks_and_sibling_rebinds() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let dep = r#"pub view struct Wrap { pub sp: view mut [Str] }
pub view struct WrapExtra { pub sp: view mut [Str], pub extra: Str }
pub view struct WrapHolder { pub rows: Array[Wrap, 1] }
impl WrapHolder {
    pub fn rows_mut(mut self) -> view mut [Wrap] from self { return mut self.rows[..] }
}
pub view struct Pair { pub sp: view mut [Str], pub s: Str }
pub view struct Pair2 { pub a: view mut [Str], pub b: view mut [Str] }
pub view struct PairNested { pub ws: view mut [Wrap], pub s: Str }
pub view struct PairMixed { pub ws: view mut [Wrap], pub other: view mut [Str] }
pub view struct PairByte { pub dst: view mut [view [u8]], pub src: view [u8] }

pub fn put_nested(mut ws: [Wrap] <= s, s: Str) { ws[0].sp[0] = s }
pub fn put_nested_take(take ws: view mut [Wrap] <= s, s: Str) { ws[0].sp[0] = s }
pub fn put_nested_span(mut ws: [view mut [Str]] <= s, s: Str) { ws[0][0] = s }
pub fn put_opt(take w: Wrap? <= s, s: Str) {
    if let Some(inner) = take w {
        var x = inner
        x.sp[0] = s
    }
}
pub fn put_arr2(mut ws: Array[Wrap, 2] <= s, s: Str) { ws[1].sp[0] = s }
pub fn put_pair2(mut p: Pair2 <= s, s: Str) { p.b[0] = s }
pub fn copy_pair(mut p: Pair) { p.sp[0] = p.s }
pub fn copy_nested(mut p: PairNested) { p.ws[0].sp[0] = p.s }
pub fn copy_inner(mut ws: [WrapExtra]) { ws[0].sp[0] = ws[0].extra }
pub fn copy_arr2(mut ws: Array[Wrap, 2]) { ws[1].sp[0] = ws[0].sp[0] }
pub fn copy_pair2(mut p: Pair2) { p.b[0] = p.a[0] }
pub fn touch_mixed(mut p: PairMixed) { p.other[0] = "ok" }
pub fn copy_byte(mut p: PairByte) { p.dst[0] = p.src }
"#;
    put(
        tmp.path(),
        "vero.toml",
        "[package]\nname = \"nested_wb\"\nroot = \"src\"\nentry = \"src\"\n",
    );
    put(tmp.path(), "src/helper/lib.vro", dep);

    // Valid controls: multi-descriptor aggregates remain readable after
    // writeback/rebind, nested slices stay on the written column, and
    // declared parameter writebacks through a pair helper succeed.
    let valid_main = r#"import .helper.{
    Wrap, WrapHolder, Pair, Pair2, PairMixed,
    put_nested, put_arr2, put_pair2, copy_pair, touch_mixed,
}

fn check_nested_slice(i: int) {
    var owner = text("new") catch _ => trap()
    var rows = [["a", "b"], ["c", "d"]]
    var raw = mut rows[i][..]
    var wraps = [Wrap { sp: mut raw[1..2] }]
    var ws = mut wraps[..]
    put_nested(mut ws, owner.str())
    assert(rows[0][1] == "new")
    let saved = rows[0][0]
    owner = text("replaced") catch _ => trap()
    assert(saved == "a")
}

fn ok_param_pair(mut arr: Array[Str, 2] <= other, other: Str) {
    var p = Pair { sp: mut arr[..], s: other }
    copy_pair(mut p)
}

fn ok_mutspan_pair(mut sp: [Str] <= other, other: Str) {
    var p = Pair { sp: mut sp[..1], s: other }
    copy_pair(mut p)
}

fn clear(mut scratch: [Str]) { scratch[0] = "cleared" }

fn main() {
    check_nested_slice(0)

    # Only the descriptor survives. An exact store releases the old view.
    var backing = text("first")?
    var buf = [backing.str()]
    var scratch = mut buf[..]
    clear(mut scratch)
    scratch[0] = "cleared"
    backing = text("released")?
    assert(scratch[0] == "cleared")

    var owner = text("new")?
    var a = ["a", "b"]
    var b = ["c", "d"]
    var wraps = [Wrap { sp: mut a[..] }, Wrap { sp: mut b[..] }]
    put_arr2(mut wraps, owner.str())
    let saved_a = a[0]
    let saved_b = b[0]
    assert(saved_a == "a")
    assert(saved_b == "new")

    var p2a = ["a", "b"]
    var p2b = ["c", "d"]
    var p2 = Pair2 { a: mut p2a[..], b: mut p2b[..] }
    put_pair2(mut p2, owner.str())
    assert(p2b[0] == "new")

    var ha = ["a", "b"]
    var h = WrapHolder { rows: [Wrap { sp: mut ha[..] }] }
    var hws = h.rows_mut()
    put_nested(mut hws, owner.str())
    assert(ha[0] == "new")

    var arr = ["x", "y"]
    var other_arr = ["p", "q"]
    var nested = [Wrap { sp: mut arr[..] }]
    var mixed = PairMixed { ws: mut nested[..], other: mut other_arr[..] }
    touch_mixed(mut mixed)
    let left = arr[0]
    let right = other_arr[0]
    assert(left == "x")
    assert(right == "ok")

    var param_arr = ["x", "y"]
    ok_param_pair(mut param_arr, owner.str())
    assert(param_arr[0] == "new")
    var param_other = ["p", "q"]
    var sp = mut param_other[..]
    ok_mutspan_pair(mut sp, owner.str())
    assert(param_other[0] == "new")
}
"#;
    put(tmp.path(), "src/main.vro", valid_main);
    success(vero(tmp.path(), "run", &["--no-cache"]));

    // Cross-module checker-only rejections: every case must reject at the
    // owner replacement line (never spuriously on the read before it).
    let bad_mains = [
        (
            "writeback through view mut [Wrap]",
            r#"import .helper.{Wrap, put_nested}
fn main() {
    var owner = text("new")?
    var arr = ["a", "b"]
    var wraps = [Wrap { sp: mut arr[..] }]
    var ws = mut wraps[..]
    put_nested(mut ws, owner.str())
    let saved = arr[0]
    owner = text("replaced")?
    assert(saved == "new")
}"#,
        ),
        (
            "writeback through temporary take view mut [Wrap]",
            r#"import .helper.{Wrap, put_nested_take}
fn main() {
    var owner = text("new")?
    var arr = ["a", "b"]
    var wraps = [Wrap { sp: mut arr[..] }]
    put_nested_take(take mut wraps[..], owner.str())
    let saved = arr[0]
    owner = text("replaced")?
    assert(saved == "new")
}"#,
        ),
        (
            "writeback through view mut [view mut [Str]]",
            r#"import .helper.put_nested_span
fn main() {
    var owner = text("new")?
    var arr = ["a", "b"]
    var wraps = [mut arr[..]]
    var ws = mut wraps[..]
    put_nested_span(mut ws, owner.str())
    let saved = arr[0]
    owner = text("replaced")?
    assert(saved == "new")
}"#,
        ),
        (
            "writeback through nested slice into written column",
            r#"import .helper.{Wrap, put_nested}
fn visit(i: int) {
    var owner = text("new") catch _ => trap()
    var rows = [["a", "b"], ["c", "d"]]
    var raw = mut rows[i][..]
    var wraps = [Wrap { sp: mut raw[1..2] }]
    var ws = mut wraps[..]
    put_nested(mut ws, owner.str())
    let saved = rows[0][1]
    owner = text("replaced") catch _ => trap()
    assert(saved == "new")
}
fn main() { visit(0) }"#,
        ),
        (
            "writeback through coarse from-self wrapper holder",
            r#"import .helper.{Wrap, WrapHolder, put_nested}
fn main() {
    var owner = text("new")?
    var arr = ["a", "b"]
    var h = WrapHolder { rows: [Wrap { sp: mut arr[..] }] }
    var ws = h.rows_mut()
    put_nested(mut ws, owner.str())
    let saved = arr[0]
    owner = text("replaced")?
    assert(saved == "new")
}"#,
        ),
        (
            "writeback through Option[Wrap]",
            r#"import .helper.{Wrap, put_opt}
fn main() {
    var owner = text("new")?
    var arr = ["a", "b"]
    var w: Wrap? = Some(Wrap { sp: mut arr[..] })
    put_opt(take w, owner.str())
    let saved = arr[0]
    owner = text("replaced")?
    assert(saved == "new")
}"#,
        ),
        (
            "sibling field rebind through nested view mut [Wrap]",
            r#"import .helper.{Wrap, PairNested, copy_nested}
fn main() {
    var owner = text("new")?
    var arr = ["a", "b"]
    var wraps = [Wrap { sp: mut arr[..] }]
    var p = PairNested { ws: mut wraps[..], s: owner.str() }
    copy_nested(mut p)
    let saved = arr[0]
    owner = text("replaced")?
    assert(saved == "new")
}"#,
        ),
        (
            "inner element sibling view rebind through view mut [WrapExtra]",
            r#"import .helper.{WrapExtra, copy_inner}
fn main() {
    var owner = text("new")?
    var arr = ["a", "b"]
    var wraps = [WrapExtra { sp: mut arr[..], extra: owner.str() }]
    var ws = mut wraps[..]
    copy_inner(mut ws)
    let saved = arr[0]
    owner = text("replaced")?
    assert(saved == "new")
}"#,
        ),
        (
            "sibling element copy across Array[Wrap, 2]",
            r#"import .helper.{Wrap, copy_arr2}
fn main() {
    var owner = text("new")?
    var a = [owner.str(), "b"]
    var b = ["c", "d"]
    var wraps = [Wrap { sp: mut a[..] }, Wrap { sp: mut b[..] }]
    copy_arr2(mut wraps)
    let saved = b[0]
    owner = text("replaced")?
    assert(saved == "new")
}"#,
        ),
        (
            "sibling span copy across Pair2",
            r#"import .helper.{Pair2, copy_pair2}
fn main() {
    var owner = text("new")?
    var a = [owner.str(), "b"]
    var b = ["c", "d"]
    var p = Pair2 { a: mut a[..], b: mut b[..] }
    copy_pair2(mut p)
    let saved = b[0]
    owner = text("replaced")?
    assert(saved == "new")
}"#,
        ),
    ];
    for (label, main_src) in bad_mains {
        let (ok, diag) = probe_pkg(dep, main_src);
        assert!(!ok, "{label} must reject: ok={ok} diag={diag}");
        let diag: Value = serde_json::from_str(&diag).unwrap();
        assert_eq!(diag["code"], "V1004", "{label}: {diag}");
        assert_eq!(
            diag["primary"]["line"],
            line(main_src, "replaced"),
            "{label} must reject at owner replacement, not earlier: {diag}"
        );
    }

    // Undeclared, local, and self-referential rebinds into parameters must reject with V1005.
    let bad_param_mains = [
        (
            "pair rebind publishes undeclared param into mut array",
            r#"import .helper.{Pair, copy_pair}
fn leak(mut arr: Array[Str, 2], other: Str) {
    var p = Pair { sp: mut arr[..], s: other }
    copy_pair(mut p)
}
fn main() { assert(true) }"#,
            "copy_pair(mut p)",
        ),
        (
            "pair rebind publishes local owner into mut array",
            r#"import .helper.{Pair, copy_pair}
fn leak(mut arr: Array[Str, 2]) {
    var local = text("dangling") catch _ => trap()
    var p = Pair { sp: mut arr[..], s: local.str() }
    copy_pair(mut p)
}
fn main() { assert(true) }"#,
            "copy_pair(mut p)",
        ),
        (
            "nested view mut [Wrap] writeback publishes undeclared param into mut array",
            r#"import .helper.{Wrap, put_nested}
fn leak(mut arr: Array[Str, 2], other: Str) {
    var wraps = [Wrap { sp: mut arr[..] }]
    var ws = mut wraps[..]
    put_nested(mut ws, other)
}
fn main() { assert(true) }"#,
            "put_nested(mut ws, other)",
        ),
        (
            "pair rebind publishes self-referential slice into mut struct",
            r#"import .helper.{PairByte, copy_byte}
view struct SelfRef { pub buf: Array[u8, 4], pub views: Array[view [u8], 1] }
fn bad_self(mut s: SelfRef) {
    var p = PairByte { dst: mut s.views[..], src: s.buf[..] }
    copy_byte(mut p)
}
fn main() { assert(true) }"#,
            "copy_byte(mut p)",
        ),
    ];
    for (label, main_src, marker) in bad_param_mains {
        let (ok, diag) = probe_pkg(dep, main_src);
        assert!(!ok, "{label} must reject: ok={ok} diag={diag}");
        let diag: Value = serde_json::from_str(&diag).unwrap();
        assert_eq!(diag["code"], "V1005", "{label}: {diag}");
        assert_eq!(
            diag["primary"]["line"],
            line(main_src, marker),
            "{label} must reject at call site: {diag}"
        );
    }
}

#[test]
fn generic_and_trait_nested_writebacks_survive_failure() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let dep = r#"pub view struct Wrap { pub sp: view mut [Str] }
pub view struct WrapExtra { pub sp: view mut [Str], pub extra: Str }
pub view struct Pair { pub sp: view mut [Str], pub s: Str }
pub view struct GenWrap[T] { pub sp: view mut [T] }
pub view struct GenPair[T] { pub ws: view mut [T], pub s: Str }

pub trait Slot {
    fn put(mut self <= s, s: Str)
    fn put_fail(mut self <= s, s: Str) -> ! int
    fn put_and_fail(mut self <= s, s: Str) -> ! int {
        self.put(s)
        fail 11
    }
}

impl Slot for Wrap {
    fn put(mut self, s: Str) { self.sp[0] = s }
    fn put_fail(mut self, s: Str) -> ! int {
        self.sp[0] = s
        fail 7
    }
}

pub trait Copier {
    fn copy_fail(mut self) -> ! int
}

impl Copier for WrapExtra {
    fn copy_fail(mut self) -> ! int {
        self.sp[0] = self.extra
        fail 5
    }
}

impl Copier for Pair {
    fn copy_fail(mut self) -> ! int {
        self.sp[0] = self.s
        fail 5
    }
}

pub trait Writer {
    fn write_fail(self, mut ws: [Wrap] <= s, s: Str) -> ! int
}

pub struct Impl {}

impl Writer for Impl {
    fn write_fail(self, mut ws: [Wrap] <= s, s: Str) -> ! int {
        ws[0].sp[0] = s
        fail 3
    }
}

pub fn drive_span[S: Slot](mut ws: [S] <= v, v: Str) -> ! int {
    ws[0].put_fail(v)?;
    fail 9
}

pub fn drive_arr[S: Slot](mut ws: Array[S, 1] <= v, v: Str) -> ! int {
    ws[0].put_fail(v)?;
    fail 9
}

pub fn drive_one[S: Slot](mut slot: S <= v, v: Str) -> ! int {
    slot.put_fail(v)?
}

pub fn drive_default[S: Slot](mut ws: [S] <= v, v: Str) -> ! int {
    ws[0].put_and_fail(v)?
}

pub fn via_dyn(w: dyn Writer, mut ws: [Wrap] <= s, s: Str) -> ! int {
    w.write_fail(mut ws, s)?
}

pub fn via_some(w: some Writer, mut ws: [Wrap] <= s, s: Str) -> ! int {
    w.write_fail(mut ws, s)?
}

pub fn put_nested_fail(mut ws: [Wrap] <= s, s: Str) -> ! int {
    ws[0].sp[0] = s
    fail 3
}

pub fn call_ptr(
    f: fn(mut [Wrap] <= s, s: Str) -> Result[void, int],
    mut ws: [Wrap] <= s,
    s: Str,
) -> ! int {
    f(mut ws, s)?
}

pub fn put_gen_span[T](mut ws: [GenWrap[T]] <= item, take item: T) -> ! int {
    ws[0].sp[0] = take item
    fail 4
}

pub fn copy_gen[T: Copy](mut dst: [T] <= value src[*], src: [T]) -> ! int {
    dst[0] = src[0]
    fail 3
}

pub fn run_copy[C: Copier](mut cs: [C]) -> ! int {
    cs[0].copy_fail()?
}

pub fn run_one[C: Copier](mut c: C) -> ! int {
    c.copy_fail()?
}

pub fn run_pair[S: Slot](mut p: GenPair[S]) -> ! int {
    p.ws[0].put_fail(p.s)?
}
"#;
    put(
        tmp.path(),
        "vero.toml",
        "[package]\nname = \"generic_nested_wb\"\nroot = \"src\"\nentry = \"src\"\n",
    );
    put(tmp.path(), "src/helper/lib.vro", dep);

    // Valid controls: writes before failure survive recovery across generic,
    // static trait, default trait, dyn trait, and function-pointer helpers,
    // while disjoint columns outside the slice remain independent.
    let valid_main = r#"import .helper.{
    Wrap, Impl,
    drive_span, drive_arr, drive_one, drive_default,
    via_dyn, via_some, put_nested_fail, call_ptr, copy_gen,
}

fn check_slices(i: int) {
    var owner = text("new") catch _ => trap()
    var rows = [["a", "b"], ["c", "d"]]
    var raw = mut rows[i][..]
    var wraps = [Wrap { sp: mut raw[1..2] }]
    var ws = mut wraps[..]
    var code = 0
    drive_span(mut ws, owner.str()) catch e => { code = e }
    assert(code == 7 and rows[0][1] == "new")
    let saved = rows[0][0]
    owner = text("replaced") catch _ => trap()
    assert(saved == "a")

    var owner2 = text("new2") catch _ => trap()
    var rows2 = [["a", "b"], ["c", "d"]]
    var raw2 = mut rows2[i][..]
    var wraps2 = [Wrap { sp: mut raw2[1..2] }]
    drive_arr(mut wraps2, owner2.str()) catch e => { code = e }
    assert(code == 7 and rows2[0][1] == "new2")
    let saved2 = rows2[0][0]
    owner2 = text("replaced") catch _ => trap()
    assert(saved2 == "a")

    var owner3 = text("new3") catch _ => trap()
    var rows3 = [["a", "b"], ["c", "d"]]
    var raw3 = mut rows3[i][..]
    var w3 = Wrap { sp: mut raw3[1..2] }
    drive_one(mut w3, owner3.str()) catch e => { code = e }
    assert(code == 7 and rows3[0][1] == "new3")
    let saved3 = rows3[0][0]
    owner3 = text("replaced") catch _ => trap()
    assert(saved3 == "a")

    var owner4 = text("new4") catch _ => trap()
    var rows4 = [["a", "b"], ["c", "d"]]
    var raw4 = mut rows4[i][..]
    var wraps4 = [Wrap { sp: mut raw4[1..2] }]
    var ws4 = mut wraps4[..]
    drive_default(mut ws4, owner4.str()) catch e => { code = e }
    assert(code == 11 and rows4[0][1] == "new4")
    let saved4 = rows4[0][0]
    owner4 = text("replaced") catch _ => trap()
    assert(saved4 == "a")

    var owner5 = text("new5") catch _ => trap()
    var rows5 = [["a", "b"], ["c", "d"]]
    var raw5 = mut rows5[i][..]
    var wraps5 = [Wrap { sp: mut raw5[1..2] }]
    var ws5 = mut wraps5[..]
    let imp = Impl {}
    via_dyn(imp, mut ws5, owner5.str()) catch e => { code = e }
    assert(code == 3 and rows5[0][1] == "new5")
    let saved5 = rows5[0][0]
    owner5 = text("replaced") catch _ => trap()
    assert(saved5 == "a")

    var owner6 = text("new6") catch _ => trap()
    var rows6 = [["a", "b"], ["c", "d"]]
    var raw6 = mut rows6[i][..]
    var wraps6 = [Wrap { sp: mut raw6[1..2] }]
    var ws6 = mut wraps6[..]
    via_some(Impl {}, mut ws6, owner6.str()) catch e => { code = e }
    assert(code == 3 and rows6[0][1] == "new6")
    let saved6 = rows6[0][0]
    owner6 = text("replaced") catch _ => trap()
    assert(saved6 == "a")

    var owner7 = text("new7") catch _ => trap()
    var rows7 = [["a", "b"], ["c", "d"]]
    var raw7 = mut rows7[i][..]
    var wraps7 = [Wrap { sp: mut raw7[1..2] }]
    var ws7 = mut wraps7[..]
    call_ptr(put_nested_fail, mut ws7, owner7.str()) catch e => { code = e }
    assert(code == 3 and rows7[0][1] == "new7")
    let saved7 = rows7[0][0]
    owner7 = text("replaced") catch _ => trap()
    assert(saved7 == "a")
}

fn main() {
    check_slices(0)

    var owner = text("new")?
    var src = [owner.str(), "b"]
    var dst = ["x", "y"]
    var sp = mut dst[..]
    var code = 0
    copy_gen(mut sp, src[..]) catch e => { code = e }
    assert(code == 3)
    src[0] = "safe"
    assert(dst[0] == "new")
}
"#;
    put(tmp.path(), "src/main.vro", valid_main);
    success(vero(tmp.path(), "run", &["--no-cache"]));

    // Cross-module checker-only rejections: saved views of the written cell
    // must retain the written owner across caught failure for every dispatch route.
    let bad_mains = [
        (
            "generic view mut [S: Slot] writeback survives failure",
            r#"import .helper.{Wrap, drive_span}
fn visit(i: int) {
    var owner = text("new") catch _ => trap()
    var rows = [["a", "b"], ["c", "d"]]
    var raw = mut rows[i][..]
    var wraps = [Wrap { sp: mut raw[1..2] }]
    var ws = mut wraps[..]
    drive_span(mut ws, owner.str()) catch _ => ()
    let saved = rows[0][1]
    owner = text("replaced") catch _ => trap()
    assert(saved == "new")
}
fn main() { visit(0) }"#,
        ),
        (
            "generic Array[S: Slot, 1] writeback survives failure",
            r#"import .helper.{Wrap, drive_arr}
fn visit(i: int) {
    var owner = text("new") catch _ => trap()
    var rows = [["a", "b"], ["c", "d"]]
    var raw = mut rows[i][..]
    var wraps = [Wrap { sp: mut raw[1..2] }]
    drive_arr(mut wraps, owner.str()) catch _ => ()
    let saved = rows[0][1]
    owner = text("replaced") catch _ => trap()
    assert(saved == "new")
}
fn main() { visit(0) }"#,
        ),
        (
            "generic S: Slot inherited-writeback impl survives failure",
            r#"import .helper.{Wrap, drive_one}
fn visit(i: int) {
    var owner = text("new") catch _ => trap()
    var rows = [["a", "b"], ["c", "d"]]
    var raw = mut rows[i][..]
    var w = Wrap { sp: mut raw[1..2] }
    drive_one(mut w, owner.str()) catch _ => ()
    let saved = rows[0][1]
    owner = text("replaced") catch _ => trap()
    assert(saved == "new")
}
fn main() { visit(0) }"#,
        ),
        (
            "trait default method writeback survives failure",
            r#"import .helper.{Wrap, drive_default}
fn visit(i: int) {
    var owner = text("new") catch _ => trap()
    var rows = [["a", "b"], ["c", "d"]]
    var raw = mut rows[i][..]
    var wraps = [Wrap { sp: mut raw[1..2] }]
    var ws = mut wraps[..]
    drive_default(mut ws, owner.str()) catch _ => ()
    let saved = rows[0][1]
    owner = text("replaced") catch _ => trap()
    assert(saved == "new")
}
fn main() { visit(0) }"#,
        ),
        (
            "dyn Writer writeback survives failure",
            r#"import .helper.{Wrap, Impl, via_dyn}
fn visit(i: int) {
    var owner = text("new") catch _ => trap()
    var rows = [["a", "b"], ["c", "d"]]
    var raw = mut rows[i][..]
    var wraps = [Wrap { sp: mut raw[1..2] }]
    var ws = mut wraps[..]
    let imp = Impl {}
    via_dyn(imp, mut ws, owner.str()) catch _ => ()
    let saved = rows[0][1]
    owner = text("replaced") catch _ => trap()
    assert(saved == "new")
}
fn main() { visit(0) }"#,
        ),
        (
            "some Writer writeback survives failure",
            r#"import .helper.{Wrap, Impl, via_some}
fn visit(i: int) {
    var owner = text("new") catch _ => trap()
    var rows = [["a", "b"], ["c", "d"]]
    var raw = mut rows[i][..]
    var wraps = [Wrap { sp: mut raw[1..2] }]
    var ws = mut wraps[..]
    via_some(Impl {}, mut ws, owner.str()) catch _ => ()
    let saved = rows[0][1]
    owner = text("replaced") catch _ => trap()
    assert(saved == "new")
}
fn main() { visit(0) }"#,
        ),
        (
            "function pointer writeback survives failure",
            r#"import .helper.{Wrap, put_nested_fail, call_ptr}
fn visit(i: int) {
    var owner = text("new") catch _ => trap()
    var rows = [["a", "b"], ["c", "d"]]
    var raw = mut rows[i][..]
    var wraps = [Wrap { sp: mut raw[1..2] }]
    var ws = mut wraps[..]
    call_ptr(put_nested_fail, mut ws, owner.str()) catch _ => ()
    let saved = rows[0][1]
    owner = text("replaced") catch _ => trap()
    assert(saved == "new")
}
fn main() { visit(0) }"#,
        ),
        (
            "generic view mut [GenWrap[T]] writeback survives failure",
            r#"import .helper.{GenWrap, put_gen_span}
fn main() {
    var owner = text("new")?
    var arr = ["a", "b"]
    var wraps = [GenWrap { sp: mut arr[..] }]
    var ws = mut wraps[..]
    put_gen_span(mut ws, take owner.str()) catch _ => ()
    let saved = arr[0]
    owner = text("replaced")?
    assert(saved == "new")
}"#,
        ),
        (
            "generic value-selector span copy survives failure",
            r#"import .helper.copy_gen
fn main() {
    var owner = text("new")?
    var src = [owner.str(), "b"]
    var dst = ["x", "y"]
    var sp = mut dst[..]
    copy_gen(mut sp, src[..]) catch _ => ()
    let saved = dst[0]
    owner = text("replaced")?
    assert(saved == "new")
}"#,
        ),
        (
            "generic Copier rebind through view mut [WrapExtra] survives failure",
            r#"import .helper.{WrapExtra, run_copy}
fn main() {
    var owner = text("new")?
    var arr = ["a", "b"]
    var wraps = [WrapExtra { sp: mut arr[..], extra: owner.str() }]
    var ws = mut wraps[..]
    run_copy(mut ws) catch _ => ()
    let saved = arr[0]
    owner = text("replaced")?
    assert(saved == "new")
}"#,
        ),
        (
            "generic GenPair[S: Slot] rebind survives failure",
            r#"import .helper.{Wrap, GenPair, run_pair}
fn main() {
    var owner = text("new")?
    var arr = ["a", "b"]
    var wraps = [Wrap { sp: mut arr[..] }]
    var p = GenPair { ws: mut wraps[..], s: owner.str() }
    run_pair(mut p) catch _ => ()
    let saved = arr[0]
    owner = text("replaced")?
    assert(saved == "new")
}"#,
        ),
    ];
    for (label, main_src) in bad_mains {
        let (ok, diag) = probe_pkg(dep, main_src);
        assert!(!ok, "{label} must reject: ok={ok} diag={diag}");
        let diag: Value = serde_json::from_str(&diag).unwrap();
        assert_eq!(diag["code"], "V1004", "{label}: {diag}");
        assert_eq!(
            diag["primary"]["line"],
            line(main_src, "replaced"),
            "{label} must reject at owner replacement: {diag}"
        );
    }

    // Undeclared publications through generic and trait helpers must reject with V1005.
    let bad_param_mains = [
        (
            "generic drive_span publishes undeclared param into mut array",
            r#"import .helper.{Wrap, drive_span}
fn leak(mut arr: Array[Str, 2], other: Str) {
    var wraps = [Wrap { sp: mut arr[..] }]
    var ws = mut wraps[..]
    drive_span(mut ws, other) catch _ => ()
}
fn main() { assert(true) }"#,
            "drive_span(mut ws, other)",
        ),
        (
            "generic GenPair rebind publishes undeclared param into mut array",
            r#"import .helper.{Wrap, GenPair, run_pair}
fn leak(mut arr: Array[Str, 2], other: Str) {
    var wraps = [Wrap { sp: mut arr[..] }]
    var p = GenPair { ws: mut wraps[..], s: other }
    run_pair(mut p) catch _ => ()
}
fn main() { assert(true) }"#,
            "run_pair(mut p)",
        ),
        (
            "generic Copier rebind publishes undeclared param into mut array",
            r#"import .helper.{Pair, run_one}
fn leak(mut arr: Array[Str, 2], other: Str) {
    var p = Pair { sp: mut arr[..], s: other }
    run_one(mut p) catch _ => ()
}
fn main() { assert(true) }"#,
            "run_one(mut p)",
        ),
        (
            "generic wrapper omitting <= cannot forward to Slot.put_fail",
            r#"import .helper.Slot
fn bad_gen[S: Slot](mut ws: [S], v: Str) -> ! int {
    ws[0].put_fail(v)?
}
fn main() { assert(true) }"#,
            "ws[0].put_fail(v)?",
        ),
    ];
    for (label, main_src, marker) in bad_param_mains {
        let (ok, diag) = probe_pkg(dep, main_src);
        assert!(!ok, "{label} must reject: ok={ok} diag={diag}");
        let diag: Value = serde_json::from_str(&diag).unwrap();
        assert_eq!(diag["code"], "V1005", "{label}: {diag}");
        assert_eq!(
            diag["primary"]["line"],
            line(main_src, marker),
            "{label} must reject at call site: {diag}"
        );
    }
}

#[test]
#[allow(clippy::type_complexity)]
fn writeback_diagnostics_point_to_backing_source_and_target() {
    // (name, source, primary fragment, [(related fragment, exact label)])
    let cases: &[(&str, &str, &str, &[(&str, &str)])] = &[
        (
            "trait implementation cannot extend the writeback contract",
            r#"trait Sink { fn part(mut self, bytes: [u8]) }
view struct Cache { saved: view [u8] }
impl Sink for Cache {
    fn part(mut self,
        bytes: [u8]) {
        self.saved = bytes
    }
}
fn main() {}"#,
            "self.saved = bytes",
            &[
                (
                    "        bytes: [u8]",
                    "the 'Sink' trait does not allow 'self' to retain a view of 'bytes'; use it during the call or store owned data",
                ),
                (
                    "    fn part(mut self,",
                    "writeback target 'self' declared here",
                ),
            ],
        ),
        (
            "assign undeclared param",
            "fn replace(mut dst: [view [u8]],\n    src: view [u8]) {\n    dst[0] = src\n}\nfn main() { assert(true) }\n",
            "dst[0] = src",
            &[
                (
                    "src: view [u8]",
                    "stored view depends on 'src'; include 'value src' in the <= clause of 'dst'",
                ),
                ("fn replace", "writeback target 'dst' declared here"),
            ],
        ),
        (
            "assign local backing",
            "fn leak(mut out: [view [u8]]) {\n    let local: Array[u8, 1] = [1]\n    out[0] = local[..]\n}\nfn main() { assert(true) }\n",
            "out[0] = local[..]",
            &[
                ("let local", "local backing storage is declared here"),
                ("fn leak", "writeback target 'out' declared here"),
            ],
        ),
        (
            "assign self-referential",
            "fn poison(mut out: (Array[u8, 1], view [u8])) {\n    out.1 = out.0[..]\n}\nfn main() { assert(true) }\n",
            "out.1 = out.0[..]",
            &[(
                "fn poison",
                "parameter 'out' cannot store a self-referential view of its own storage",
            )],
        ),
        (
            "assign temporary",
            "fn leak(mut out: [view [u8]]) {\n    out[0] = [7u8][..]\n}\nfn main() { assert(true) }\n",
            "out[0] = [7u8][..]",
            &[
                (
                    "out[0] = [7u8][..]",
                    "temporary backing storage is acquired here",
                ),
                ("fn leak", "writeback target 'out' declared here"),
            ],
        ),
        (
            "call undeclared param",
            "fn put(mut dst: [view [u8]] <= value src, src: [u8]) { dst[0] = src }\nfn leak(mut arr: Array[view [u8], 1],\n    other: view [u8]) {\n    var ms = mut arr[..]\n    put(mut ms, other)\n}\nfn main() { assert(true) }\n",
            "put(mut ms, other)",
            &[
                (
                    "other: view [u8]",
                    "stored view depends on 'other'; include 'value other' in the <= clause of 'arr'",
                ),
                ("fn leak", "writeback target 'arr' declared here"),
            ],
        ),
        (
            "call temporary",
            "fn put(mut dst: [view [u8]] <= value src, src: [u8]) { dst[0] = src }\nfn leak(mut arr: Array[view [u8], 1]) {\n    var ms = mut arr[..]\n    put(mut ms, [7u8][..])\n}\nfn main() { assert(true) }\n",
            "put(mut ms, [7u8][..])",
            &[(
                "put(mut ms, [7u8][..])",
                "temporary backing storage is acquired here",
            )],
        ),
        (
            "rebind undeclared param",
            "view struct Pair { pub sp: view mut [Str], pub s: Str }\nfn copy_pair(mut p: Pair) { p.sp[0] = p.s }\nfn leak(mut arr: Array[Str, 2],\n    other: Str) {\n    var p = Pair { sp: mut arr[..], s: other }\n    copy_pair(mut p)\n}\nfn main() { assert(true) }\n",
            "copy_pair(mut p)",
            &[
                (
                    "other: Str",
                    "stored view depends on 'other'; include 'value other' in the <= clause of 'arr'",
                ),
                ("fn leak", "writeback target 'arr' declared here"),
            ],
        ),
        (
            "loop exit local backing",
            "fn bad(input: Str) -> Str? from input {\n    for line in input.lines() {\n        let local = text(line) catch _ => trap()\n        return Some(local.str())\n    }\n    return None\n}\nfn main() { assert(true) }\n",
            "return Some(local.str())",
            &[("let local", "local backing storage is declared here")],
        ),
        (
            "collection loop exit captured binding",
            "fn bad(names: Str, mut owner: Text) -> Str? from owner {\n    for name in [names] {\n        owner = text(name) catch _ => trap()\n        return Some(owner.str())\n    }\n    return None\n}\nfn main() { assert(true) }\n",
            "return Some(owner.str())",
            &[(
                "mut owner: Text",
                "captured binding 'owner' is declared here",
            )],
        ),
        (
            "closure capture from callback parameter",
            "import std.collections.Map\nfn bad(mut m: Map[Text, Text]) -> Str? from m {\n    var saved: Str? = None\n    m.each_entry(|k, mut v| {\n        saved = Some(k.str())\n        v = text(\"changed\") catch _ => trap()\n        return .Stop\n    })\n    return saved\n}\nfn main() { assert(true) }\n",
            "saved = Some(k.str())",
            &[
                (
                    "m.each_entry(|k, mut v| {",
                    "stored view depends on callback parameter 'k', which cannot escape the closure",
                ),
                (
                    "var saved: Str? = None",
                    "captured binding 'saved' is declared here",
                ),
            ],
        ),
        (
            "closure capture from mutable capture",
            "fn bad() {\n    var buf = text(\"hi\") catch _ => trap()\n    var saved: Str? = None\n    var step = 0\n    var xs = [3, 1, 2]\n    xs.sort(by: |a, b| {\n        if step == 0 {\n            saved = Some(buf.str())\n        } else {\n            buf = text(\"freed\") catch _ => trap()\n        }\n        step += 1\n        return a.cmp(b)\n    }) catch _ => trap()\n    assert(saved == Some(\"hi\"))\n}\nfn main() { assert(true) }\n",
            "saved = Some(buf.str())",
            &[
                (
                    "var buf = text(\"hi\") catch _ => trap()",
                    "stored view depends on mutable capture 'buf', which can be modified across invocations",
                ),
                (
                    "var saved: Str? = None",
                    "captured binding 'saved' is declared here",
                ),
            ],
        ),
        (
            "for mut parameter from captured binding",
            "fn fill(mut xs: [Str] <= value label,\n    label: Str) {\n    for mut x in xs {\n        x = label\n    }\n}\nfn main() { assert(true) }\n",
            "x = label",
            &[
                (
                    "label: Str",
                    "stored view depends on captured binding 'label', which cannot be published through parameter 'x'",
                ),
                ("for mut x in xs", "writeback target 'x' declared here"),
            ],
        ),
    ];
    for (name, source, primary_fragment, related) in cases {
        let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
        put(tmp.path(), "main.vro", source);
        let out = vero(
            tmp.path(),
            "check",
            &["main.vro", "--message-format", "json"],
        );
        assert!(!out.status.success(), "{name}");
        let diag: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(diag["code"], "V1005", "{name}: {diag}");
        assert_eq!(
            diag["primary"]["line"],
            line(source, primary_fragment),
            "{name}: {diag}"
        );
        assert_eq!(
            diag["related"].as_array().unwrap().len(),
            related.len(),
            "{name}: {diag}"
        );
        for (index, (fragment, label)) in related.iter().enumerate() {
            assert_eq!(
                diag["related"][index]["line"],
                line(source, fragment),
                "{name} related[{index}]: {diag}"
            );
            assert_eq!(
                diag["related"][index]["label"], *label,
                "{name} related[{index}]: {diag}"
            );
        }
    }
}

#[test]
#[allow(clippy::type_complexity)]
fn match_and_escape_diagnostics_point_to_declarations() {
    // (name, expected_code, source, primary fragment, [(related fragment, exact label)])
    let cases: &[(&str, &str, &str, &str, &[(&str, &str)])] = &[
        (
            "non-exhaustive enum match",
            "V1010",
            "enum State {\n    Ready,\n    Pending,\n}\nfn label(s: State) -> int {\n    return match s {\n        .Ready => 1,\n    }\n}\nfn main() { assert(true) }\n",
            "match s",
            &[("Pending,", "variant '.Pending' is declared here")],
        ),
        (
            "non-exhaustive struct match",
            "V1010",
            "struct Pair {\n    a: bool,\n    b: bool,\n}\nfn check(p: Pair) -> int {\n    return match p {\n        Pair { a: true, b: true } => 1,\n    }\n}\nfn main() { assert(true) }\n",
            "match p",
            &[("struct Pair", "struct 'Pair' is declared here")],
        ),
        (
            "local store of temporary view",
            "V1005",
            "fn bad() {\n    let s = [1, 2][..]\n    assert(s.len() == 2)\n}\nfn main() { assert(true) }\n",
            "let s = [1, 2][..]",
            &[(
                "let s = [1, 2][..]",
                "temporary backing storage is acquired here",
            )],
        ),
        (
            "owning capture of local view",
            "V1005",
            "fn bad() {\n    let buf = text(\"hi\") catch _ => trap()\n    let s = buf.str()\n    let cb = own || s.len()\n    assert(cb() == 2)\n}\nfn main() { assert(true) }\n",
            "own || s.len()",
            &[("let buf =", "local backing storage is declared here")],
        ),
        (
            "scope task capture escapes registrar drain",
            "V1005",
            "import std.sync.Scope\nimport std.sync.SpawnError\nfn enqueue(s: Scope) -> void ! SpawnError {\n    let local = [1, 2]\n    s.spawn(|| { assert(local[0] == 1) })?;\n}\nfn main() { assert(true) }\n",
            "|| { assert(local[0] == 1) }",
            &[
                ("let local =", "local backing storage is declared here"),
                ("fn enqueue", "Scope registrar is declared here"),
            ],
        ),
        (
            "task handle escapes scope drain",
            "V1005",
            "import std.sync.SpawnError\nfn bad() -> void ! SpawnError {\n    var leaked: TaskHandle[int]? = None\n    scope s {\n        let h = s.spawn(|| 1)?\n        leaked = Some(take h)\n    }\n    if let Some(h) = leaked { let _ = (take h).join() }\n}\nfn main() { assert(true) }\n",
            "s.spawn(|| 1)",
            &[("scope s", "Scope registrar is declared here")],
        ),
        (
            "temporary GPU backing",
            "V1005",
            "import std.gpu\nfn bad() -> ! gpu.Error {\n    let device = gpu.open()?\n    var host = [0.0f32]\n    let t = device.download_async(device.allocate_zeroed.[f32](1)?.span(), mut host)?\n    (take t).wait()?\n}\nfn main() { assert(true) }\n",
            "device.download_async(",
            &[(
                "device.download_async(",
                "temporary backing storage is acquired here",
            )],
        ),
        (
            "GPU completion outlives lexical scope",
            "V1005",
            "import std.gpu\nfn bad() -> ! gpu.Error {\n    let device = gpu.open()?\n    var dst = device.allocate_zeroed.[f32](1)?\n    var host = [0.0f32]\n    var host2 = [0.0f32]\n    var ticket = device.download_async(dst.span(), mut host)?\n    var i = 0\n    for i < 1 {\n        (take ticket).wait()?\n        ticket = device.download_async(dst.span(), mut host2)?\n        i += 1\n    }\n    (take ticket).wait()?\n}\nfn main() { assert(true) }\n",
            "for i < 1",
            &[(
                "ticket = device.download_async(dst.span(), mut host2)?",
                "GPU work admitted here",
            )],
        ),
        (
            "GPU completion escapes return",
            "V1005",
            "import std.gpu\nfn bad(device: gpu.Device, src: gpu.DeviceSpan[f32], mut host: Array[f32, 1]) -> gpu.Completion[void] ! gpu.Error from src, host {\n    return device.download_async(src, mut host)?\n}\nfn main() { assert(true) }\n",
            "device.download_async(src, mut host)?",
            &[(
                "device.download_async(src, mut host)?",
                "GPU work admitted here",
            )],
        ),
    ];
    for (name, code, source, primary_fragment, related) in cases {
        let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
        put(tmp.path(), "main.vro", source);
        let out = vero(
            tmp.path(),
            "check",
            &["main.vro", "--message-format", "json"],
        );
        assert!(!out.status.success(), "{name}");
        let diag: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(diag["code"], *code, "{name}: {diag}");
        assert_eq!(
            diag["primary"]["line"],
            line(source, primary_fragment),
            "{name}: {diag}"
        );
        assert_eq!(
            diag["related"].as_array().unwrap().len(),
            related.len(),
            "{name}: {diag}"
        );
        for (index, (fragment, label)) in related.iter().enumerate() {
            assert_eq!(
                diag["related"][index]["line"],
                line(source, fragment),
                "{name} related[{index}]: {diag}"
            );
            assert_eq!(
                diag["related"][index]["label"], *label,
                "{name} related[{index}]: {diag}"
            );
        }
    }
}

#[test]
#[allow(clippy::type_complexity)]
fn call_argument_diagnostics_point_to_callee_and_parameter() {
    // (name, expected_code, source, primary fragment, [(related fragment, exact label)])
    let cases: &[(&str, &str, &str, &str, &[(&str, &str)])] = &[
        (
            "too many arguments",
            "V1010",
            "fn target(\n    x: int,\n) {}\nfn main() {\n    target(1, 2)\n}\n",
            "target(1, 2)",
            &[("fn target(", "function 'target' is declared here")],
        ),
        (
            "missing required argument",
            "V1010",
            "fn target(\n    x: int,\n    y: int,\n) {}\nfn main() {\n    target(1)\n}\n",
            "target(1)",
            &[("y: int,", "parameter 'y' is declared here")],
        ),
        (
            "unknown parameter label",
            "V1010",
            "fn target(\n    x: int,\n) {}\nfn main() {\n    target(z: 1)\n}\n",
            "target(z: 1)",
            &[("fn target(", "function 'target' is declared here")],
        ),
        (
            "parameter supplied twice",
            "V1010",
            "fn target(\n    x: int,\n    y: int,\n) {}\nfn main() {\n    target(\n        1,\n        x: 2,\n    )\n}\n",
            "x: 2,",
            &[
                ("1,", "argument first supplied here"),
                ("x: int,", "parameter 'x' is declared here"),
            ],
        ),
        (
            "argument intent mismatch",
            "V1003",
            "fn bump(\n    mut count: int,\n) { count += 1 }\nfn main() {\n    var n = 1\n    bump(n)\n}\n",
            "bump(n)",
            &[("mut count: int,", "parameter 'count' is declared here")],
        ),
        (
            "missing take on affine argument",
            "V1002",
            "fn consume(\n    take label: Text,\n) {}\nfn main() {\n    let s = text(\"a\")?\n    consume(s)\n}\n",
            "consume(s)",
            &[(
                "take label: Text,",
                "parameter 'label' takes ownership here",
            )],
        ),
        (
            "argument type mismatch",
            "V1010",
            "fn expect_int(\n    count: int,\n) {}\nfn main() {\n    expect_int(\"bad\")\n}\n",
            "expect_int(\"bad\")",
            &[("count: int,", "parameter 'count' is declared here")],
        ),
        (
            "nested call mismatch keeps inner parameter",
            "V1010",
            "fn outer(\n    n: int,\n) {}\nfn inner(\n    label: Str,\n) -> int { return label.len() }\nfn main() {\n    outer(inner(123))\n}\n",
            "outer(inner(123))",
            &[("label: Str,", "parameter 'label' is declared here")],
        ),
        (
            "unsatisfied trait bound",
            "V1010",
            "struct Plain { x: int }\ntrait Marker { fn mark(self) -> int }\nfn use_it[T: Marker](\n    value: T,\n) -> int { return value.mark() }\nfn main() {\n    let p = Plain { x: 1 }\n    let _ = use_it(p)\n}\n",
            "use_it(p)",
            &[("fn use_it", "required by bound on 'use_it'")],
        ),
    ];
    for (name, code, source, primary_fragment, related) in cases {
        let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
        put(tmp.path(), "main.vro", source);
        let out = vero(
            tmp.path(),
            "check",
            &["main.vro", "--message-format", "json"],
        );
        assert!(!out.status.success(), "{name}");
        let diag: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(diag["code"], *code, "{name}: {diag}");
        assert_eq!(
            diag["primary"]["line"],
            line(source, primary_fragment),
            "{name}: {diag}"
        );
        assert_eq!(
            diag["related"].as_array().unwrap().len(),
            related.len(),
            "{name}: {diag}"
        );
        for (index, (fragment, label)) in related.iter().enumerate() {
            assert_eq!(
                diag["related"][index]["line"],
                line(source, fragment),
                "{name} related[{index}]: {diag}"
            );
            assert_eq!(
                diag["related"][index]["label"], *label,
                "{name} related[{index}]: {diag}"
            );
        }
    }
}

#[test]
fn mut_span_array_writeback_and_temporary_backing_regressions() {
    let mut_span_src = r#"fn save(mut dst: [view [u8]] <= value src, src: [u8]) {
    dst[0] = src
}
fn main() {
    var slots: Array[view [u8], 1] = [b""]
    {
        let short: Array[u8, 1] = [7]
        save(mut slots, short[..])
    }
    assert(slots[0][0] == 7)
}"#;
    reject(
        "mut span array coercion preserves writeback dependencies",
        mut_span_src,
        "V1004",
        "access conflicts with a live loan",
        line(mut_span_src, "let short"),
        None,
    );

    let temp_text_src = r#"view struct Packet {
    owner: Text,
    label: Str,
}
fn read(p: Packet) -> Str from p {
    return p.owner.str()
}
fn dangling() -> Str {
    return read(Packet {
        owner: text("gone") catch _ => trap(),
        label: "",
    })
}
fn main() { assert(dangling().len() == 4) }"#;
    reject(
        "temporary dependent aggregate with Text cannot escape",
        temp_text_src,
        "V1005",
        "returned view would escape",
        line(temp_text_src, "return read"),
        None,
    );

    let match_temp_src = r#"fn check(s: Str) { assert(s == "owned") }
fn main() {
    check(match true {
        true => (text("owned") catch _ => trap()).str(),
        false => "",
    })
}"#;
    reject(
        "match arm temporary backing cannot outlive arm cleanup",
        match_temp_src,
        "V1005",
        "view of temporary storage cannot outlive its backing",
        line(match_temp_src, "true =>"),
        None,
    );
}
