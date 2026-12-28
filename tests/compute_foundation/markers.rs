use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use vero::util::TempDir;

fn cli(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(root)
        .args(args)
        .output()
        .unwrap()
}

fn ok(out: Output) -> String {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn rejects(root: &Path, expected: &str, at: &str) {
    let out = cli(root, &["check", "main.vro", "--message-format", "json"]);
    assert!(!out.status.success(), "expected {expected} at {at}");
    let stderr = String::from_utf8(out.stderr).unwrap();
    let d: Value = serde_json::from_str(stderr.lines().next().unwrap()).unwrap();
    assert_eq!(d["class"], "invalid_source", "{stderr}");
    assert!(
        d["message"].as_str().unwrap().contains(expected),
        "{stderr}"
    );
    let span = &d["primary"];
    let src = fs::read_to_string(span["file"].as_str().unwrap()).unwrap();
    let selected = &src[span["byte_start"].as_u64().unwrap() as usize
        ..span["byte_end"].as_u64().unwrap() as usize];
    assert!(
        selected.contains(at),
        "expected {at} at {selected:?}: {stderr}"
    );
}

#[test]
fn transfer_and_zeroable_compose_and_refine() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("main.vro"),
        r#"
import std.prelude.Zeroable as Zero
fn transfer[T: Transfer]() {}
fn zero[T: Zero]() {}
fn refine[T: Zero]() {
    transfer.[T]()
    zero.[(T, T)]()
    zero.[Array[T, 3]]()
    zero.[Boxed[T]]()
}
trait Projection { type Item: Zero }
fn forward[T: Projection]() { refine.[T.Item]() }
@derive(Zeroable)
struct Boxed[T] { raw: T }
@derive(Zeroable)
struct Mixed[T] { a: u32, b: T }
struct Private { raw: u32 }
pub struct Word { pub raw: u32 }
@repr(C)
pub struct Pair { pub a: u32, pub b: f32 }
pub enum WordOrEmpty { Empty, Data(u32) }
pub enum ZeroWord { Zero(u32), Other(Private) }
@derive(Zeroable)
enum HiddenFlag { Off, On }
fn hide() -> opaque Zeroable { return 9u32 }
fn need_value[T: Transfer](x: T) {}
fn round_trip[T: Transfer](take x: T) -> T { return take x }
fn main() {
    refine.[bool]()
    refine.[i64]()
    refine.[f32]()
    zero.[Word]()
    zero.[Pair]()
    zero.[Mixed[u32]]()
    zero.[WordOrEmpty]()
    zero.[ZeroWord]()
    zero.[HiddenFlag]()
    zero.[Option[u32]]()
    zero.[Result[u32, Private]]()
    transfer.[Private]()
    need_value(hide())
    let pair = round_trip(Pair { a: 7u32, b: 2.0f32 })
    assert(pair.a == 7u32)
    let value: WordOrEmpty = .Data(42u32)
    let moved = round_trip(take value)
    if let .Data(word) = moved { assert(word == 42u32) } else { assert(false) }
}
"#,
    )
    .unwrap();
    ok(cli(root, &["check", "main.vro"]));
    ok(cli(root, &["run", "main.vro"]));
}

#[test]
fn layout_rejects_padding_owners_loans_drop_and_unproved_bounds() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let prelude = r#"
import std.ffi.Ptr
fn transfer[T: Transfer]() {}
fn zero[T: Zeroable]() {}
struct Private { raw: u32 }
struct Interior { head: u8, word: u32 }
@repr(C)
pub struct Tail { pub word: u32, pub tail: u8 }
pub struct Nested { pub fields: Array[Tail, 2] }
pub struct Address { pub p: Ptr[u32] }
view struct Loan { xs: view [u32] }
pub enum TagGap { A, B(u64) }
pub enum SumTail { A, B(u8) }
pub enum PayloadGap { A, B(u8, u32) }
pub enum InvalidZero { Zero(Private), Other(u32) }
pub struct CleanDrop { pub raw: u32 }
impl Drop for CleanDrop { fn drop(mut self) {} }
pub struct Generic[T] { pub raw: T }
impl Drop for Generic[u64] { fn drop(mut self) {} }
@derive(Zeroable)
struct Mixed[T] { a: u32, b: T }
"#;
    for ty in [
        "Interior",
        "Tail",
        "Nested",
        "Address",
        "Loan",
        "TagGap",
        "SumTail",
        "PayloadGap",
        "CleanDrop",
        "Generic[u64]",
        "Box[u32]",
        "Array[List[u32], 0]",
        "fn() -> void",
        "Array[u64, 1152921504606846976]",
        "(u32, u8)",
        "Option[u8]",
        "Mixed[u8]",
    ] {
        let call = format!("transfer.[{ty}]()");
        fs::write(
            root.join("main.vro"),
            format!("{prelude}\nfn main() {{ {call} }}"),
        )
        .unwrap();
        rejects(root, "does not implement Transfer", &call);
    }
    for ty in ["Private", "InvalidZero", "BoxedPrivate"] {
        let call = format!("zero.[{ty}]()");
        fs::write(
            root.join("main.vro"),
            format!(
                "{prelude}\npub struct BoxedPrivate {{ pub p: Private }}\nfn main() {{ {call} }}"
            ),
        )
        .unwrap();
        rejects(root, "does not implement Zeroable", &call);
    }
    fs::write(
        root.join("main.vro"),
        format!("{prelude}\nfn bad[T: Zeroable]() {{ zero.[Mixed[T]]() }}"),
    )
    .unwrap();
    rejects(root, "does not implement Zeroable", "zero.[Mixed[T]]()");
    fs::write(
        root.join("main.vro"),
        format!("{prelude}\nfn bad[T: Transfer]() {{ zero.[T]() }}"),
    )
    .unwrap();
    rejects(root, "does not implement Zeroable", "zero.[T]()");
    fs::write(
        root.join("main.vro"),
        format!("{prelude}\nfn main() {{ zero.[Generic[u32]]() }}"),
    )
    .unwrap();
    ok(cli(root, &["check", "main.vro"]));
    fs::write(root.join("main.vro"), format!("{prelude}\ntrait Pick {{ type Item: Zeroable }}\nfn bad[T: Pick]() {{ transfer.[Generic[T.Item]]() }}")).unwrap();
    rejects(
        root,
        "does not implement Transfer",
        "transfer.[Generic[T.Item]]()",
    );
    fs::write(
        root.join("main.vro"),
        "fn need[T: Transfer](x: T) {}\nfn main() { let n = 1; let c = own || n; need(c) }",
    )
    .unwrap();
    rejects(root, "does not implement Transfer", "need(c)");
}

#[test]
fn derives_are_checked_and_markers_cannot_be_forged_or_erased() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    for declaration in [
        "struct Bad { a: u8, b: u16 }",
        "struct Bad { a: Text }",
        "struct Bad { a: Hidden }",
        "enum Bad { Bad(Ptr[u32]), Fine }",
        "struct Bad { a: u32 }\nimpl Drop for Bad { fn drop(mut self) {} }",
    ] {
        fs::write(
            root.join("main.vro"),
            format!(
                "import std.ffi.Ptr\nstruct Hidden {{ n: u32 }}\n@derive(Zeroable)\n{declaration}"
            ),
        )
        .unwrap();
        rejects(root, "deriving Zeroable requires", "@derive(Zeroable)");
    }
    fs::write(root.join("main.vro"), "@derive(Transfer)\nstruct Bad {}\n").unwrap();
    rejects(root, "cannot be derived", "@derive(Transfer)");
    for marker in ["Transfer", "Zeroable"] {
        for (code, error, at) in [
            (
                format!("struct Mine {{}}\nimpl {marker} for Mine {{}}"),
                "cannot be implemented explicitly",
                format!("impl {marker}"),
            ),
            (
                format!("fn rejected(x: dyn {marker}) {{}}"),
                "not dyn-compatible",
                format!("dyn {marker}"),
            ),
            (
                format!("trait Read {{}}\nfn rejected(x: dyn Read + {marker}) {{}}"),
                "only Send and Share",
                marker.to_owned(),
            ),
        ] {
            fs::write(root.join("main.vro"), code).unwrap();
            rejects(root, error, &at);
        }
    }
}

#[test]
fn imported_cell_exports_only_the_zeroable_fact_after_opt_in() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'markers'\nroot = '.'\nentry = '.'\n",
    )
    .unwrap();
    fs::create_dir(root.join("cells")).unwrap();
    let cell = root.join("cells/lib.vro");
    let main = root.join("main.vro");
    let caller = "import .cells.Cell\nfn require[T: Zeroable]() {}\nfn main() { require.[Cell]() }";
    let declaration = "pub struct Cell { secret: u32 }\n";
    let api = || {
        let out = ok(cli(root, &["inspect", "cells", "--api"]));
        assert!(!out.contains("secret"), "{out}");
        let api: Value = serde_json::from_str(&out).unwrap();
        api["declarations"][0].clone()
    };
    fs::write(&cell, declaration).unwrap();
    fs::write(&main, caller).unwrap();
    rejects(root, "does not implement Zeroable", "require.[Cell]()");
    assert_eq!(api()["transfer"], true);
    assert_eq!(api()["zeroable"], false);

    fs::write(&cell, format!("@derive(Zeroable)\n{declaration}")).unwrap();
    ok(cli(root, &["check", "main.vro"]));
    assert_eq!(api()["zeroable"], true);
    assert!(
        ok(cli(root, &["inspect", "cells", "--decl", "Cell"])).contains("[Transfer + Zeroable]")
    );
    fs::write(
        &main,
        format!("{caller}\nfn forbidden() -> Cell {{ Cell {{ secret: 0u32 }} }}"),
    )
    .unwrap();
    rejects(root, "private", "0u32");
}

#[test]
fn inspected_operation_uses_the_enclosing_bound() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("main.vro"),
        "fn inspect_me[T: Zeroable](x: T) {\n    sink(x)\n}\nfn sink[T](x: T) {}\n",
    )
    .unwrap();
    let out = ok(cli(
        root,
        &["inspect", "main.vro", "--at", "2:10", "--json"],
    ));
    let fact: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(fact["type"], "T");
    assert_eq!(fact["transfer"], true);
    assert_eq!(fact["zeroable"], true);
}
