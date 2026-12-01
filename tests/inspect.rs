#[allow(dead_code)]
mod support;

use serde_json::Value;
use std::process::{Command, Output};
use support::Directory;

fn inspect(directory: &Directory) -> Command {
    let absent = directory.as_ref().join("absent");
    let mut command = Command::new(env!("CARGO_BIN_EXE_vero"));
    command
        .current_dir(directory.as_ref())
        .env("PATH", &absent)
        .env("RUSTC", absent.join("rustc"))
        .env("LLVM_BIN_DIR", &absent)
        .arg("inspect");
    command
}

fn output(command: &mut Command) -> Output {
    command.output().unwrap()
}

fn success(command: &mut Command) -> String {
    let result = output(command);
    assert!(result.status.success(), "{result:?}");
    assert!(result.stderr.is_empty(), "{result:?}");
    String::from_utf8(result.stdout).unwrap()
}

fn json(command: &mut Command) -> Value {
    serde_json::from_str(&success(command.arg("--json"))).unwrap()
}

fn rejection(command: &mut Command, message: &str) -> String {
    let result = output(command);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(result.stdout.is_empty(), "{result:?}");
    let stderr = String::from_utf8(result.stderr).unwrap();
    assert!(stderr.contains(message), "{stderr}");
    stderr
}

fn declaration<'a>(view: &'a Value, name: &str) -> &'a Value {
    view["declarations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|decl| decl["name"] == name)
        .unwrap_or_else(|| panic!("missing {name} in {view}"))
}

#[test]
fn inspect_at_shows_written_preparation_delivery_and_cancellation() {
    let directory = Directory::new();
    directory.write(
        "library.vro",
        r#"struct Cell { value: int }
fn change(target: mut Cell, amount: int, flag: bool) -> int {
    target.value += amount
    if flag { target.value } else { 0 }
}
fn task(p: mut Cell) -> int {
    change(flag: true, target: p, amount: 5)
}
fn cancelled(p: mut Cell) -> int {
    change(target: p, amount: { return 3 }, flag: true)
}
fn moved(x: Bytes) -> Bytes { x }
"#,
    );
    let call = json(inspect(&directory).args(["library.vro", "--at", "7:6"]));
    assert_eq!(
        call,
        serde_json::json!({
            "start": [7, 5], "end": [7, 45], "ty": "int", "acquisition": "value",
            "target": { "kind": "function", "name": "change" },
            "operands": [
                { "parameter": 3, "ty": "bool", "preparation": "value" },
                { "parameter": 1, "ty": "mut[_] Cell", "preparation": "reserved_implicit_exclusive" },
                { "parameter": 2, "ty": "int", "preparation": "value" },
            ]
        })
    );
    let text = success(inspect(&directory).args(["library.vro", "--at", "7:6"]));
    assert_eq!(
        text,
        concat!(
            "7:5-7:45: int (value)\n  call: function change\n",
            "  prepare 1: value bool -> parameter 3\n",
            "  prepare 2: reserved_implicit_exclusive mut[_] Cell -> parameter 1\n",
            "  prepare 3: value int -> parameter 2\n"
        ),
    );
    let cancelled = json(inspect(&directory).args(["library.vro", "--at", "10:6"]));
    assert_eq!(
        cancelled,
        serde_json::json!({
            "start": [10, 5], "end": [10, 56], "ty": "never", "acquisition": "cancelled",
            "operands": [{ "ty": "mut[_] Cell", "preparation": "reserved_implicit_exclusive" }]
        })
    );
    assert_eq!(
        json(inspect(&directory).args(["library.vro", "--at", "12:31"])),
        serde_json::json!({
            "start": [12, 31], "end": [12, 32], "ty": "Bytes", "acquisition": "move",
        })
    );
}

#[test]
fn inspect_at_resolves_trait_calls_and_requires_written_byte_coordinates() {
    let directory = Directory::new();
    directory.write(
        "tool.vro",
        include_str!("../examples/basics/conditional_measure.vro"),
    );
    let selected = json(inspect(&directory).args(["tool.vro", "--at", "38:24"]));
    assert_eq!(selected["ty"], "int");
    assert_eq!(
        selected["target"],
        serde_json::json!({"kind": "method", "name": "measure", "trait": "Measure"})
    );
    assert_eq!(selected["operands"][0]["preparation"], "borrow_shared");

    let bound = json(inspect(&directory).args(["tool.vro", "--at", "26:13"]));
    assert_eq!(
        bound["target"],
        serde_json::json!({"kind": "bound_method", "name": "measure", "trait": "Measure"})
    );
    assert_eq!(bound["operands"][0]["ty"], "ref[_] T");

    directory.write("unicode.vro", "fn word() { let _ = \"é\" }\n");
    assert_eq!(
        success(inspect(&directory).args(["unicode.vro", "--at", "1:22"])),
        "1:21-1:25: TextView[origin _] (value)\n",
    );
    rejection(
        inspect(&directory).args(["unicode.vro", "--at", "1:23"]),
        "no source position",
    );
    rejection(
        inspect(&directory).args(["unicode.vro", "--at", "1:1"]),
        "no checked expression",
    );
    rejection(
        inspect(&directory).args(["unicode.vro", "--at", "0:1"]),
        "expected positive integer line and column",
    );
    rejection(
        inspect(&directory).args(["--at", "1:1"]),
        "explicit source file",
    );
}

#[test]
fn site_inspection_cannot_open_an_imported_body() {
    let directory = Directory::new();
    let library = directory.write("library.vro", "pub fn value() -> int { 8 }");
    let root = directory.write(
        "caller.vro",
        "import \"library.vro\" as library\nfn local() -> int { library.value() }",
    );
    let checked = vero::compile(&root).unwrap();
    let error = checked.inspect_at(&library, 1, 25, false).unwrap_err();
    assert!(error.contains("limited to the target module"), "{error}");
    let own = checked.inspect_at(&root, 2, 25, false).unwrap();
    assert!(own.contains("call: function value"), "{own}");
}

#[test]
fn captureless_literals_are_checked_but_not_interface_declarations() {
    let directory = Directory::new();
    let source = "pub fn step() -> fnptr(i64) -> i64 { fn[](n: i64) -> i64 { n + 1 } }";
    directory.write("library.vro", source);
    let view = json(inspect(&directory).arg("library.vro"));
    let declarations = view["declarations"].as_array().unwrap();
    assert_eq!(declarations.len(), 1, "{view}");
    assert_eq!(declarations[0]["name"], "step");

    let bad =
        format!("{source}\nfn unused() -> fnptr() -> i64 {{ fn[]() -> i64 {{ missing() }} }}");
    directory.write("library.vro", bad);
    let stderr = rejection(inspect(&directory).arg("library.vro"), "N002:");
    assert!(stderr.contains("missing"), "{stderr}");
}

#[test]
fn named_payloads_keep_checked_labels_types_and_order_in_both_views() {
    let directory = Directory::new();
    directory.write(
        "library.vro",
        "pub enum Reply[T] { Empty, Old(T), New { data: T, count: int }, Marker {} }",
    );
    let text = success(inspect(&directory).arg("library.vro"));
    assert!(
        text.contains("  .Empty\n  .Old(T)\n  .New { data: T, count: int }\n  .Marker {}\n"),
        "{text}"
    );
    let view = json(inspect(&directory).arg("library.vro"));
    assert_eq!(
        declaration(&view, "Reply")["variants"],
        serde_json::json!([
            ["Empty", null],
            ["Old", "T"],
            ["New", {"fields": [{"name":"data","ty":"T"},{"name":"count","ty":"int"}]}],
            ["Marker", {"fields": []}]
        ])
    );
}

#[test]
fn symbolic_headers_and_properties_use_the_same_checked_facts_in_text_and_json() {
    let directory = Directory::new();
    directory.write(
        "library.vro",
        r#"
@derive(Copy) @must_use pub struct Boxed[T] { hidden_payload: T }
@derive(Copy) pub struct Flag { pub value: bool }
pub enum Empty {}
struct Secret { hidden_never: never }
pub struct Impossible { hidden_secret: Secret }
pub struct Owned {}
impl Drop for Owned { fn drop(self: mut Owned) {} }
impl[T] Boxed[T] {
    pub fn project[U: Copy](self: ref Self, passthrough: U) -> ref T { ref self.hidden_payload }
    fn local_method(self: ref Self) {}
}
type Erase[T: Copy] = int
pub type Erased[T] = Erase[T]
pub type Lending = fnptr(ref int) -> ref int
pub fn echo[origin input0, T](source: ref T) -> ref T { source }
fn helper() { let internal_binding = 42 }
pub trait Reader { type Item; fn read(self: ref Self) -> Self.Item }
"#,
    );
    let text = success(inspect(&directory).arg("library.vro"));
    for expected in [
        "pub struct Boxed[T] where T: Sized",
        "Copy: conditional, @must_use",
        "pub fn Boxed.project[U](self: ref[input0] Boxed[T], passthrough: U) -> ref[input0] T where T: Sized, T: origin input0, U: Copy; implementation binders: T; implicit binders: origin input0",
        "pub type Erased[T] = int where T: Copy",
        "pub type Lending = for[origin call0] fnptr(ref[call0] int) -> ref[call0] int",
        "pub fn echo[origin input0, T](source: ref[input1] T) -> ref[input1] T where T: origin input1; implicit binders: origin input1",
        "Reader.read(self: ref[input0] Self) -> Self.Item",
    ] {
        assert!(text.contains(expected), "missing {expected} in {text}");
    }
    for private in [
        "hidden_payload",
        "Secret",
        "hidden_secret",
        "local_method",
        "helper",
        "internal_binding",
        "Owned.drop",
    ] {
        assert!(!text.contains(private), "leaked {private} in {text}");
    }
    let view = json(inspect(&directory).arg("library.vro"));
    assert_eq!(view["module"], "library");
    let boxed = declaration(&view, "Boxed");
    assert_eq!(boxed["properties"]["copy"], "conditional");
    assert_eq!(boxed["properties"]["must_use"], true);
    assert_eq!(boxed["fields"], serde_json::json!([]));
    assert_eq!(
        declaration(&view, "Flag")["properties"]["copy"],
        "guaranteed"
    );
    for name in ["Empty", "Impossible"] {
        assert_eq!(
            declaration(&view, name)["properties"]["provably_uninhabited"],
            true
        );
    }
    assert_eq!(
        declaration(&view, "Owned")["properties"]["custom_drop"],
        true
    );
    assert_eq!(
        declaration(&view, "Erased")["bounds"],
        serde_json::json!(["T: Copy"])
    );
    assert_eq!(declaration(&view, "echo")["result"], "ref[input1] T");
    let selected = json(inspect(&directory).args(["library.vro", "--decl", "Boxed.project"]));
    let method = declaration(&selected, "Boxed.project");
    assert_eq!(method, &boxed["members"][0]);
    assert_eq!(method["implementation"], "Boxed[T]");
    assert_eq!(
        method["binders"],
        serde_json::json!([
            {"kind":"type", "name":"T", "role":"implementation"},
            {"kind":"type", "name":"U", "role":"explicit"},
            {"kind":"origin", "name":"input0", "role":"implicit"}
        ])
    );
    let local = success(inspect(&directory).args(["library.vro", "--decl", "Boxed"]));
    assert!(
        local.contains("hidden_payload: T") && local.contains("fn Boxed.local_method"),
        "{local}"
    );
    assert_eq!(
        success(inspect(&directory).args(["library.vro", "--decl", "helper"])),
        "module library\nfn helper() -> void\n"
    );
}

#[test]
fn trait_bounds_preserve_imported_names_in_the_checked_interface() {
    let directory = Directory::new();
    directory.write(
        "once/cursor.vro",
        include_str!("fixtures/traits/once/cursor.vro"),
    );
    directory.write(
        "requirements/forward.vro",
        include_str!("fixtures/traits/requirements/forward.vro"),
    );
    let text = success(inspect(&directory).arg("requirements/forward.vro"));
    assert!(
        text.contains("pub fn keep[I](value: I) -> I where I: Sized, I: Step"),
        "{text}"
    );
    let view = json(inspect(&directory).arg("requirements/forward.vro"));
    for name in ["keep", "relay"] {
        assert_eq!(
            declaration(&view, name)["bounds"],
            serde_json::json!(["I: Sized", "I: Step"])
        );
    }
}

#[test]
fn associated_equalities_are_retained_and_respelled_in_the_checked_interface() {
    let directory = Directory::new();
    directory.write(
        "once/cursor.vro",
        include_str!("fixtures/traits/once/cursor.vro"),
    );
    directory.write(
        "once/conversion.vro",
        include_str!("fixtures/traits/once/conversion.vro"),
    );
    directory.write(
        "export.vro",
        r#"import "once/conversion.vro" as conversion
import "once/cursor.vro" as cursor
pub import conversion.IntoIterator as Convert
pub import cursor.Iterator as Step
"#,
    );
    for (file, name, requirement) in [
        ("once/conversion.vro", "IntoIterator", "std::iter::Iterator"),
        ("export.vro", "Convert", "Step"),
    ] {
        let text = success(inspect(&directory).args([file, "--decl", name]));
        assert!(
            text.contains(&format!("type Iter: {requirement}[Item = Self.Item]")),
            "{text}"
        );
        let view = json(inspect(&directory).args([file, "--decl", name]));
        let contract = declaration(&view, name);
        assert_eq!(
            contract["associated_types"],
            serde_json::json!(["Item", "Iter"])
        );
        assert_eq!(
            contract["associated_bounds"],
            serde_json::json!([{"member": "Iter", "trait": requirement, "equalities": {"Item": "Self.Item"}}])
        );
    }
}

#[test]
fn associated_projection_is_spelled_as_a_type_not_an_explicit_binder() {
    let directory = Directory::new();
    directory.write(
        "once/cursor.vro",
        include_str!("fixtures/traits/once/cursor.vro"),
    );
    directory.write(
        "projection/forward.vro",
        include_str!("fixtures/traits/projection/forward.vro"),
    );
    let text = success(inspect(&directory).args(["projection/forward.vro", "--decl", "preserve"]));
    assert!(
        text.contains("pub fn preserve[I](item: I.Item) -> I.Item where I.Item: Sized, I: Step"),
        "{text}"
    );
    let view = json(inspect(&directory).args(["projection/forward.vro", "--decl", "preserve"]));
    let preserve = declaration(&view, "preserve");
    assert_eq!(
        preserve["binders"],
        serde_json::json!([{
            "kind": "type", "name": "I", "role": "explicit",
        }])
    );
    assert_eq!(
        preserve["bounds"],
        serde_json::json!(["I.Item: Sized", "I: Step"])
    );
    assert_eq!(preserve["parameters"][0]["ty"], "I.Item");
    assert_eq!(preserve["result"], "I.Item");
}

#[test]
fn projected_cursor_bound_is_visible_without_adding_an_explicit_binder() {
    let directory = Directory::new();
    directory.write("relay.vro", include_str!("fixtures/conversion_relay.vro"));
    let text = success(inspect(&directory).args(["relay.vro", "--decl", "step"]));
    assert!(
        text.contains("fn step[I](cursor: mut[input0] I.Iter) -> std::option::Option[I.Item]"),
        "{text}"
    );
    assert!(text.contains("I.Iter: iter.Iterator"), "{text}");
    let view = json(inspect(&directory).args(["relay.vro", "--decl", "step"]));
    assert_eq!(
        declaration(&view, "step")["binders"],
        serde_json::json!([
            {"kind": "type", "name": "I", "role": "explicit"},
            {"kind": "origin", "name": "input0", "role": "implicit"},
        ])
    );
}

#[test]
fn directory_target_uses_the_module_namespace_but_types_use_the_defining_file_imports() {
    let directory = Directory::new();
    directory.write(
        "app/first.vro",
        r#"
import "../left" as shared
pub fn left(input: shared.Row) -> shared.Row { input }
fn peer() {}
"#,
    );
    directory.write(
        "app/second.vro",
        r#"
import "../right" as shared
import shared.{Row as Other}
pub fn right(input: Other) -> Other { peer(); input }
"#,
    );
    directory.write("left/row.vro", "pub struct Row { pub value: int }");
    directory.write("right/row.vro", "pub struct Row { pub value: bool }");
    let text = success(inspect(&directory).args(["--source-root", ".", "app/second.vro"]));
    assert_eq!(
        text,
        "module app\npub fn left(input: left::Row) -> left::Row\npub fn right(input: Other) -> Other\n"
    );
    assert_eq!(
        success(inspect(&directory).args(["--source-root", ".", "app", "--decl", "peer"])),
        "module app\nfn peer() -> void\n"
    );
    rejection(
        inspect(&directory).args(["--source-root", ".", "app", "--decl", "Other"]),
        "no declaration \"Other\"",
    );
}

#[test]
fn reexports_use_target_names_without_exposing_dependency_privates_or_ordinary_imports() {
    let directory = Directory::new();
    directory.write(
        "app/vero.toml",
        "name = 'app'\nentry = '.'\n[dependencies]\napi = '../lib'\n",
    );
    directory.write("lib/vero.toml", "name = 'upstream'\n");
    directory.write(
        "lib/source.vro",
        r#"
@derive(Copy) struct HiddenType {}
@derive(Copy) pub struct Row { pub visible: int, hidden: HiddenType }
impl Row {
    pub fn get(self: ref Row) -> int { self.visible }
    fn secret(self: ref Row) -> int { 3 }
}
pub fn relay(value: Row) -> Row where Row: Copy { let copy = value; copy }
pub fn not_exported() {}
fn hidden_function() {}
"#,
    );
    directory.write(
        "app/source.vro",
        r#"
import api
import api.{not_exported as imported}
pub import api.{Row as Exposed, relay as export}
fn local() { imported() }
"#,
    );
    let text = success(inspect(&directory).args(["--project", "app/vero.toml"]));
    for expected in [
        "pub struct Exposed",
        "pub visible: int",
        "pub fn Exposed.get",
        "pub fn export(value: Exposed) -> Exposed where Exposed: Copy",
    ] {
        assert!(text.contains(expected), "{text}");
    }
    let selected = success(inspect(&directory).args(["app", "--decl", "Exposed"]));
    let export = success(inspect(&directory).args(["app", "--decl", "export", "--json"]));
    for private in [
        "HiddenType",
        "hidden:",
        "secret",
        "hidden_function",
        "not_exported",
        "imported",
        "local",
    ] {
        for view in [&text, &selected, &export] {
            assert!(!view.contains(private), "leaked {private} in {view}");
        }
    }
    let selected = json(inspect(&directory).args(["app", "--decl", "Exposed.get"]));
    let get = declaration(&selected, "Exposed.get");
    assert_eq!(get["result"], "int");
    assert_eq!(get["parameters"][0]["ty"], "ref[input0] Exposed");
    for selector in [
        "Exposed.secret",
        "api.hidden_function",
        "hidden_function",
        "imported",
        "not_exported",
        "Row",
    ] {
        rejection(
            inspect(&directory).args(["app", "--decl", selector]),
            &format!("no declaration {selector:?}"),
        );
    }
}

#[test]
fn invalid_bodies_produce_check_diagnostics_and_no_partial_json() {
    let directory = Directory::new();
    directory.write(
        "broken.vro",
        "pub fn valid() -> bool { true }\nfn broken() -> int { false }\n",
    );
    let checked = Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(directory.as_ref())
        .args(["check", "broken.vro"])
        .output()
        .unwrap();
    assert_eq!(checked.status.code(), Some(1), "{checked:?}");
    let stderr = rejection(
        inspect(&directory).args(["broken.vro", "--decl", "valid", "--json"]),
        "T001",
    );
    assert_eq!(stderr.as_bytes(), checked.stderr);
}
