//! Native and checker qualification of the Vero low-level boundary.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use vero::util::TempDir;

fn temp() -> TempDir {
    TempDir::new(&std::env::temp_dir()).unwrap()
}

fn write(root: &Path, name: &str, text: &str) -> PathBuf {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

fn vero(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vero"));
    command.current_dir(root).args(args);
    command
}

fn ok(cmd: &mut Command) -> Output {
    let result = cmd.output().unwrap();
    assert!(
        result.status.success(),
        "{cmd:?}\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    result
}

fn rejects(source: &str, diagnostic: &str) -> serde_json::Value {
    let dir = temp();
    write(dir.path(), "bad.vro", source);
    let result = vero(
        dir.path(),
        &["check", "bad.vro", "--message-format", "json"],
    )
    .output()
    .unwrap();
    assert!(!result.status.success(), "unexpected acceptance:\n{source}");
    let stderr = String::from_utf8(result.stderr).unwrap();
    let error: serde_json::Value = serde_json::from_str(stderr.lines().next().unwrap()).unwrap();
    assert!(
        error["message"].as_str().unwrap().contains(diagnostic),
        "{stderr}\nsource: {source}"
    );
    assert!(error["primary"]["line"].is_number(), "{stderr}");
    error
}

#[test]
fn c_host_has_empty_args_and_keeps_its_sigpipe_handler() {
    let dir = temp();
    let root = dir.path();
    write(root, "vero.toml", "[package]\nname = 'hosted'\n");
    write(
        root,
        "src/lib.vro",
        r#"
import std.env
extern "C" fn arg_count() -> int {
    let argv = env.args()
    if let Some(_) = argv.program_bytes() { return -1 }
    if let Some(_) = argv.get_bytes(0) { return -2 }
    return env.args().len()
}
"#,
    );
    write(
        root,
        "host.c",
        r#"
#include <signal.h>
#include <stdint.h>
extern int64_t arg_count(void);
static void handler(int sig) { (void)sig; }
int main(void) {
    if (signal(SIGPIPE, handler) == SIG_ERR) return 1;
    if (arg_count() != 0) return 2;
    return signal(SIGPIPE, SIG_DFL) != handler;
}
"#,
    );
    ok(&mut vero(root, &["build", "src", "-o", "hosted.a"]));
    ok(Command::new("cc").current_dir(root).args([
        "host.c",
        "hosted.a",
        "-lm",
        "-ldl",
        "-lpthread",
        "-o",
        "host",
    ]));
    ok(Command::new(root.join("host")).arg("host argument"));
}

#[test]
fn freestanding_build_restricts_only_selected_exports_before_optimization() {
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname='example'\nentry='src'\n",
    );
    write(
        root,
        "src/main.vro",
        r#"import .engine.step
extern "C" fn answer(x: u32) -> u32 { return step(x) }
extern "C" fn record() { let _ = print("host") }
extern "C" fn narrow(x: u8) -> u8 { return x }
pub fn hosted() { let _ = text("record") }
fn main() { hosted() }
"#,
    );
    let engine = "src/engine/lib.vro";
    let source = r#"pub fn step(x: u32) -> u32 {
    comptime if target.os == .None {
        return bump(x)
    } else {
        let _ = print("host")
        return x
    }
}
fn bump(x: u32) -> u32 { return x + 1 }
"#;
    write(root, engine, source);
    let build = |opt: &str, name: &str| {
        let mut cmd = vero(
            root,
            &[
                "build",
                "--freestanding",
                "aarch64-none-elf",
                "--export",
                name,
                "--opt",
                opt,
                "-o",
                "lib.a",
                "--message-format",
                "json",
            ],
        );
        cmd.env("VERO_SYSROOT", root.join("absent"));
        cmd
    };
    let rejection = |cmd: &mut Command| {
        let output = cmd.output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        serde_json::from_slice::<serde_json::Value>(&output.stderr).unwrap()
    };
    // A hosted executable in the native cache cannot satisfy an export check.
    ok(&mut vero(root, &["build", "-o", "host"]));
    for opt in ["0", "2"] {
        ok(&mut build(opt, "answer"));
        let archive = fs::read(root.join("lib.a")).unwrap();
        assert!(archive.starts_with(b"!<arch>\n"));
        for (edit, expected) in [
            (
                r#"fn bump(x: u32) -> u32 { if x != x { let _ = print("log") }; return x }"#,
                "output",
            ),
            (
                r#"fn bump(x: u32) -> u32 { let _ = text("heap"); return x }"#,
                "allocation",
            ),
            (
                r#"struct Token { id: u32 }
impl Drop for Token { fn drop(mut self) { let _ = text("cleanup") } }
fn bump(x: u32) -> u32 { let token = Token { id: x }; return token.id }"#,
                "cleanup",
            ),
            (
                r#"extern "C" fn fetch(x: u32) -> u32
fn bump(x: u32) -> u32 { return unsafe { fetch(x) } }"#,
                "fetch",
            ),
        ] {
            write(
                root,
                engine,
                &source.replace("fn bump(x: u32) -> u32 { return x + 1 }", edit),
            );
            let error = rejection(&mut build(opt, "answer"));
            assert_eq!(error, rejection(build(opt, "answer").arg("--no-cache")));
            assert_eq!(error["class"], "unsupported", "{error}");
            assert_eq!(error["code"], "V0613");
            assert!(
                error["primary"]["file"].as_str().unwrap().ends_with(engine),
                "{error}"
            );
            let trace = error.to_string();
            for term in ["answer", "step", "bump", expected] {
                assert!(trace.contains(term), "{term}: {error}");
            }
            assert_eq!(fs::read(root.join("lib.a")).unwrap(), archive);
        }
        write(root, engine, source);
        ok(&mut build(opt, "answer"));
    }
    for (name, code) in [
        ("record", "V0613"),
        ("narrow", "V0613"),
        ("hosted", "V0602"),
        ("absent", "V0602"),
    ] {
        let error = rejection(&mut build("2", name));
        assert_eq!(error["code"], code, "{error}");
    }
    for args in [
        &["--export", "answer"][..],
        &["--freestanding", "aarch64-none-elf"],
    ] {
        let error = rejection(vero(root, &["build", "--message-format", "json"]).args(args));
        assert_eq!(error["code"], "V0602", "{error}");
    }
    ok(&mut vero(root, &["build", "-o", "host"]));
}

#[test]
fn native_library_emits_selected_exports_but_not_private_imports() {
    let dir = temp();
    let root = dir.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'facade'\nentry = 'src/app'\n[dependencies]\nsupport = { path = 'support' }\n",
    );
    write(root, "src/app/main.vro", "fn main() {}\n");
    write(root, "support/vero.toml", "[package]\nname = 'support'\n");
    write(
        root,
        "src/lib.vro",
        r#"
import std.path
import support.used
pub import support.{renamed as exposed, Item}
pub import .facade.*
pub fn selected() -> i64 { return used() }
"#,
    );
    write(
        root,
        "src/facade/lib.vro",
        "pub import ..nest as accessible\n",
    );
    write(root, "src/nest/lib.vro", "pub import .leaf as leaf\n");
    write(
        root,
        "src/nest/leaf/lib.vro",
        r#"
extern "C" fn from_leaf() -> i64
pub fn leaf() -> i64 { return unsafe { from_leaf() } }
"#,
    );
    write(
        root,
        "support/src/lib.vro",
        r#"
extern "C" fn from_selected_callee() -> i64
extern "C" fn from_reexport() -> i64
extern "C" fn from_method() -> i64
extern "C" fn from_unreachable() -> i64
pub fn used() -> i64 { return unsafe { from_selected_callee() } }
pub fn renamed() -> i64 { return unsafe { from_reexport() } }
pub fn unused() -> i64 { return unsafe { from_unreachable() } }
pub struct Item { value: i64 }
impl Item {
    pub fn value(self) -> i64 { return self.value + unsafe { from_method() } }
}
extern "C" fn explicit_publication() -> i64 { return 123 }
"#,
    );
    ok(&mut vero(root, &["build", "src", "-o", "facade.a"]));
    ok(Command::new("ar")
        .current_dir(root)
        .args(["-x", "facade.a", "program.o", "ffi.o"]));
    let undefined = ok(Command::new("nm")
        .current_dir(root)
        .args(["-u", "program.o"]));
    let undefined = String::from_utf8(undefined.stdout).unwrap();
    for name in [
        "from_selected_callee",
        "from_reexport",
        "from_method",
        "from_leaf",
    ] {
        assert!(undefined.contains(name), "missing {name}:\n{undefined}");
    }
    assert!(!undefined.contains("from_unreachable"), "{undefined}");
    let symbols = ok(Command::new("nm")
        .current_dir(root)
        .args(["-g", "program.o", "ffi.o"]));
    let symbols = String::from_utf8(symbols.stdout).unwrap();
    let mut definitions = symbols.lines().filter(|line| line.contains(" T "));
    assert_eq!(
        definitions
            .clone()
            .filter(|line| line.contains("vero_fn_"))
            .count(),
        4,
        "{symbols}"
    );
    assert!(
        definitions.any(|line| line.ends_with("explicit_publication")),
        "{symbols}"
    );
}

#[test]
fn checksum_specimen_checks_tests_builds_and_links_from_a_dependent_entry() {
    let dir = temp();
    let root = dir.path();
    let specimen = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/specimens/kv-server/checksum");
    write(
        root,
        "checksum/vero.toml",
        &fs::read_to_string(specimen.join("vero.toml")).unwrap(),
    );
    write(
        root,
        "checksum/src/lib.vro",
        &fs::read_to_string(specimen.join("src/lib.vro")).unwrap(),
    );
    ok(&mut vero(
        root,
        &["check", "--manifest", "checksum/vero.toml"],
    ));
    let output = ok(&mut vero(
        root,
        &[
            "test",
            "--manifest",
            "checksum/vero.toml",
            "--message-format",
            "json",
        ],
    ));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(
        stdout.contains("empty_crc32") && stdout.contains("\"passed\":1"),
        "{stdout}"
    );
    ok(&mut vero(
        root,
        &[
            "build",
            "--manifest",
            "checksum/vero.toml",
            "-o",
            "checksum.a",
        ],
    ));
    ok(Command::new("ar")
        .current_dir(root)
        .args(["-x", "checksum.a", "program.o"]));
    let symbols = ok(Command::new("nm")
        .current_dir(root)
        .args(["-u", "program.o"]));
    assert!(String::from_utf8_lossy(&symbols.stdout).contains("crc32_z"));

    // A static archive doesn't absorb -lz. An actual Vero link consuming the
    // package propagates checksum's native library into the clang invocation.
    write(
        root,
        "vero.toml",
        "[package]\nname = 'consumer'\nentry = 'src'\n[dependencies]\nchecksum = { path = 'checksum' }\n",
    );
    write(
        root,
        "src/main.vro",
        r#"
import checksum.crc32
fn main() {
    assert(crc32(b"123456789") == 0xcbf43926)
}
"#,
    );
    ok(&mut vero(root, &["build", "-o", "consumer"]));
    ok(&mut Command::new(root.join("consumer")));
}

#[test]
fn safe_addresses_and_checked_raw_access_run_natively() {
    let dir = temp();
    write(
        dir.path(),
        "pointers.vro",
        r#"
import std.mem.{Ptr, MutPtr}
import std.ffi.{CVoid, CChar}
import std.collections.Map

fn null[T]() -> Ptr[T] { return Ptr.[T].null() }
fn erase[T](ptr: Ptr[T]) -> Ptr[CVoid] { return ptr.cast.[CVoid]() }
fn same[T: Equal](a: T, b: T) -> bool { return a == b }
unsafe fn next[T](ptr: Ptr[T]) -> Ptr[T] { return ptr.offset(1) }
fn call_native(pointer: unsafe fn(Ptr[u8]) -> Ptr[u8], p: Ptr[u8]) -> Ptr[u8] {
    return unsafe { pointer(p) }
}
fn identity(p: Ptr[u8]) -> Ptr[u8] { return p }

fn reborrow(data: [u8]) -> view [u8] from data {
    return unsafe { Ptr.from_raw_parts.[view [u8]](data, data.as_ptr(), data.len()) }
}
fn static_span() -> view [u8] {
    return unsafe { Ptr.from_static_raw_parts(b"ab".as_ptr(), 2) }
}

test "raw operations" {
    assert(null.[u8]().is_null())
    let empty = MutPtr.[CVoid].null().cast.[u8]().as_ptr()
    assert(empty.is_null())
    let p = b"hello".as_ptr()
    assert(erase(p).cast.[u8]() == p.clone())
    assert(not p.cast.[CChar]().is_null())
    assert(same(p, call_native(identity, p)))
    let advanced = unsafe { next(p) }
    assert(p < advanced)
    assert(unsafe { advanced.read() } == b'e')
    assert(unsafe { advanced.read_copy() } == b'e')
    let copied = reborrow(static_span())
    assert(copied[1] == b'b')

    var map = Map.[Ptr[u8], int].new()
    map.insert(p, 8) catch _ => assert(false)
    assert(map.contains(p))

    var buf: Array[u8, 2] = [1, 2]
    var bytes = mut buf[..]
    let ptr = bytes.as_mut_ptr()
    unsafe {
        assert(ptr.read() == 1)
        assert(ptr.write_replace(3) == 1)
        assert(ptr.read_move() == 3)
        ptr.write(4)
        assert(ptr.offset(1).read_copy() == 2)
    }
    let len = bytes.len()
    var raw = unsafe { MutPtr.from_raw_parts(mut bytes, ptr, len) }
    assert(raw[0] == 4)
    raw[1] = 5
    assert(raw[1] == 5)
    assert(bytes[1] == 5)
}
"#,
    );
    ok(&mut vero(dir.path(), &["test", "pointers.vro"]));
}

#[test]
fn unsafe_permissions_close_lexically_and_are_not_erased() {
    let header = r#"
import std.ffi.{Ptr, MutPtr}
extern "C" fn foreign(p: Ptr[u8]) -> u8
unsafe fn local(p: Ptr[u8]) -> u8 { return p.read() }
"#;
    for (body, message) in [
        ("local(Ptr.[u8].null())", "calling an unsafe fn"),
        ("foreign(Ptr.[u8].null())", "calling an extern"),
        ("let f = local\nf(Ptr.[u8].null())", "calling an unsafe fn"),
        ("let f = foreign\nf(Ptr.[u8].null())", "calling an extern"),
        ("Ptr.[u8].null().read()", "read requires an unsafe context"),
        (
            "MutPtr.[u8].null().write(1)",
            "write requires an unsafe context",
        ),
        (
            "Ptr.[u8].null().offset(1)",
            "offset requires an unsafe context",
        ),
        (
            "Ptr.from_raw_parts(b\"\", Ptr.[u8].null(), 0)",
            "from_raw_parts requires an unsafe context",
        ),
        (
            "Ptr.from_static_raw_parts(Ptr.[u8].null(), 0)",
            "from_static_raw_parts requires an unsafe context",
        ),
        ("unsafe {}\nforeign(Ptr.[u8].null())", "calling an extern"),
        ("let f: fn(Ptr[u8]) -> u8 = foreign", "expected fn("),
        ("let f: fn(Ptr[u8]) -> u8 = local", "expected fn("),
        (
            "let f: unsafe fn(Ptr[u8]) -> u8 = foreign",
            "expected unsafe fn(",
        ),
    ] {
        let error = rejects(&format!("{header}\nfn bad() {{\n{body}\n}}\n"), message);
        assert_eq!(error["class"], "invalid_source");
    }
    rejects(
        &format!("{header}\nfn use_it(f: (Ptr[u8]) -> u8) {{}}\nfn bad() {{ use_it(local) }}"),
        "expected",
    );
}

#[test]
fn rejects_erased_backing_and_overlapping_loans() {
    let shared = r#"
import std.ffi.{Ptr, MutPtr}
fn bad() -> view [u8] {
    let bytes: Array[u8, 1] = [1]
    return unsafe { Ptr.from_raw_parts(bytes, bytes[..].as_ptr(), 1) }
}
"#;
    let escape = rejects(shared, "returned view would escape");
    assert_eq!(
        escape["related"][0]["label"],
        "local backing storage is declared here"
    );
    rejects(
        r#"
import std.ffi.{Ptr, MutPtr}
fn bad(a: [u8], b: [u8]) -> view [u8] from a {
    return unsafe { Ptr.from_raw_parts(b, b.as_ptr(), b.len()) }
}
"#,
        "returned view would escape",
    );
    let exclusive = r#"
import std.ffi.{Ptr, MutPtr}
fn bad() {
    var bytes: Array[u8, 1] = [1]
    var owner = mut bytes[..]
    let p = owner.as_mut_ptr()
    var loan = unsafe { MutPtr.from_raw_parts(mut owner, p, 1) }
    owner[0] = 2
    loan[0] = 3
}
"#;
    let conflict = rejects(exclusive, "conflicts with a live loan");
    assert_eq!(
        conflict["related"][0]["label"],
        "conflicting loan acquired here and still held by 'loan'"
    );
    let acquisition_order = r#"
import std.ffi.{Ptr, MutPtr}
fn bad() {
    var bytes: Array[u8, 1] = [1]
    var owner = mut bytes[..]
    var loan = unsafe { MutPtr.from_raw_parts(mut owner, owner.as_mut_ptr(), 1) }
    loan[0] = 3
}
"#;
    rejects(acquisition_order, "conflicts with a live loan");
    rejects(
        "fn bad(s: view mut [u8]) { s.as_mut_ptr() }",
        "immutable place",
    );
}

#[test]
fn validates_opaque_pointees_repr_and_c_signatures() {
    for (src, expected) in [
        (
            "struct Bad { value: CVoid }",
            "only permitted as a raw pointer pointee",
        ),
        (
            "fn bad(x: CVoid) {}",
            "only permitted as a raw pointer pointee",
        ),
        (
            "fn bad(x: Ptr[Option[CVoid]]) {}",
            "only permitted as a raw pointer pointee",
        ),
        (
            "unsafe fn next[T](p: Ptr[T]) -> Ptr[T] { return p.offset(1) }\nfn bad() { unsafe { next(Ptr.[CVoid].null()) } }",
            "cannot infer",
        ),
        (
            "fn bad(x: MutPtr[CVoid]) { unsafe { x.write(1) } }",
            "CVoid has no dereference",
        ),
        (
            "fn bad(x: Ptr[CVoid]) { unsafe { x.read() } }",
            "CVoid has no dereference",
        ),
        (
            "fn bad(x: Ptr[CVoid]) { unsafe { x.offset(1) } }",
            "CVoid has no dereference",
        ),
        (
            "fn bad(p: Ptr[CVoid]) { unsafe { Ptr.from_static_raw_parts(p, 0) } }",
            "CVoid cannot be an element",
        ),
        (
            "@repr(C)\n@repr(C)\nstruct Bad { x: int }",
            "duplicate attribute @repr",
        ),
        ("@repr(Rust)\nstruct Bad { x: int }", "expected `C`"),
        ("@repr(C)\nenum Bad { Bad }", "attribute is misplaced"),
        ("extern \"C\" fn bad[T](p: Ptr[T])", "non-generic"),
        ("extern \"C\" fn bad(x: [u8])", "not C-compatible"),
        ("extern \"C\" fn bad(mut x: i32)", "by value"),
        (
            "extern \"C\" fn bad() -> void ! i32",
            "without a fallible result",
        ),
        (
            "extern \"C\" fn bad() -> CVoid",
            "only permitted as a raw pointer pointee",
        ),
        (
            "struct Bad { x: i32 }\nextern \"C\" fn bad(x: Bad)",
            "not C-compatible",
        ),
        (
            "@repr(C)\nstruct Bad { x: Option[i32] }\nextern \"C\" fn bad(x: Ptr[Bad])",
            "not C-compatible",
        ),
        (
            "fn bad(f: extern \"C\" fn(view [u8]) -> void) {}",
            "not C-compatible",
        ),
    ] {
        rejects(
            &format!("import std.ffi.{{Ptr, MutPtr, CVoid}}\n{src}\n"),
            expected,
        );
    }
}

#[test]
fn raw_pointers_are_neither_send_nor_share_and_foreign_calls_may_block() {
    for ptr in ["Ptr", "MutPtr"] {
        for marker in ["Send", "Share"] {
            rejects(
                &format!(
                    r#"
import std.ffi.{ptr}
struct Wrapper {{ address: {ptr}[u8] }}
fn require[T: {marker}](x: T) {{}}
fn bad(p: Wrapper) {{ require(p) }}
"#
                ),
                marker,
            );
        }
    }
    rejects(
        r#"
extern "C" fn imported()
fn helper() { unsafe { imported() } }
struct Owner { value: int }
impl Drop for Owner {
    fn drop(mut self) { helper() }
}
"#,
        "Drop.drop must be non-suspending; this operation may block",
    );
}

#[test]
fn ffi_exports_repr_signature_and_effects_in_api() {
    let dir = temp();
    write(
        dir.path(),
        "api.vro",
        r#"
import std.ffi.{Ptr, CVoid}
@repr(C)
pub struct Pair { pub x: u8, pub y: u64 }
pub extern "C" fn imported(pair: Pair) -> Ptr[CVoid]
pub unsafe fn invoke(pair: Pair) -> Ptr[CVoid] { return imported(pair) }
pub fn wrapped(pair: Pair) -> Ptr[CVoid] { return unsafe { invoke(pair) } }
"#,
    );
    let output = ok(&mut vero(dir.path(), &["inspect", "api.vro", "--api"]));
    let api: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let declarations = api["declarations"].as_array().unwrap();
    let decl = |name: &str| declarations.iter().find(|d| d["name"] == name).unwrap();
    assert_eq!(decl("Pair")["repr_c"], true);
    assert!(
        decl("imported")["signature"]
            .as_str()
            .unwrap()
            .starts_with("pub extern \"C\" fn")
    );
    assert_eq!(decl("imported")["abi"], "C");
    assert_eq!(decl("invoke")["unsafe"], true);
    assert_eq!(decl("invoke")["abi"], "native");
    assert_eq!(decl("wrapped")["unsafe"], false);
    for function in ["imported", "invoke", "wrapped"] {
        assert_eq!(decl(function)["may_suspend"], true);
    }
}

#[test]
fn c_aggregate_roundtrip_and_callbacks_use_the_host_abi() {
    let dir = temp();
    let root = dir.path();
    let helper = write(
        root,
        "helper.c",
        r#"
#include <stdbool.h>
#include <stdint.h>
typedef struct { uint8_t tag; uint64_t value; bool flag; } Large;
typedef struct { double x, y, z; } Hfa;
Large bump(Large x) { return (Large){x.tag + 1, x.value + 100, !x.flag}; }
Hfa hfa(Hfa v) { return (Hfa){v.z, v.x, v.y}; }
Large pass(Large (*callback)(Large), Large x) { return callback(x); }
int8_t narrow(int8_t x) { return x - 1; }
"#,
    );
    let object = root.join("helper.o");
    ok(Command::new("cc")
        .args(["-c", "-o"])
        .arg(&object)
        .arg(helper));
    ok(Command::new("ar")
        .arg("rcs")
        .arg(root.join("libhelper.a"))
        .arg(object));
    write(
        root,
        "vero.toml",
        "[package]\nname = 'ffi_test'\nroot = 'src'\n[ffi]\nlinks = ['helper']\n",
    );
    write(
        root,
        "src/lib.vro",
        r#"
import std.ffi.{CChar, CInt, CUInt, CLong, CULong, CSize}
@repr(C)
struct Large { tag: u8, value: u64, flag: bool }
@repr(C)
struct Hfa { x: f64, y: f64, z: f64 }
extern "C" fn bump(x: Large) -> Large
extern "C" fn pass(f: extern "C" fn(Large) -> Large, x: Large) -> Large
extern "C" fn hfa(v: Hfa) -> Hfa
extern "C" fn narrow(x: i8) -> i8
extern "C" fn callback(x: Large) -> Large {
    return Large { tag: x.tag, value: x.value + 2, flag: x.flag }
}

test "roundtrip" {
    let x = Large { tag: 4, value: 8000, flag: true }
    let y = unsafe { bump(x) }
    let indirect: extern "C" fn(Large) -> Large = bump
    let z = unsafe { indirect(y) }
    let q = unsafe { pass(callback, z) }
    assert(x.value == 8000 and x.flag)
    assert(y.tag == 5 and y.value == 8100 and not y.flag)
    assert(q.tag == 6 and q.value == 8202 and q.flag)
    let f = unsafe { hfa(Hfa { x: 1.0, y: 2.0, z: 3.0 }) }
    assert(f.x == 3.0 and f.y == 1.0 and f.z == 2.0)
    assert(unsafe { narrow(-5) } == -6)
    let i: CInt = -10
    assert(10.exact.[CUInt]().or_trap() == 10)
    assert(i.widen.[CLong]() == -10 and 20.exact.[CULong]().or_trap() == 20)
    assert(2.exact.[CSize]().or_trap() == 2 and 1.exact.[CChar]().or_trap() == 1)
}
"#,
    );
    ok(vero(root, &["test"]).env("LIBRARY_PATH", root));
    ok(vero(root, &["build", "-o", "libvero_ffi_test.a"]).env("LIBRARY_PATH", root));
}

const VOLATILE_PROGRAM: &str = r#"
import std.mem.MutPtr

fn main() {
    var buf: Array[u32, 2] = [7, 0]
    var cells = mut buf[..]
    let ptr = cells.as_mut_ptr()
    unsafe {
        ptr.write_volatile(0xA5A5)
        ptr.write_volatile(0x1234)
        let v = ptr.read_volatile()
        assert(v == 0x1234)
        let second = ptr.offset(1)
        second.write_volatile(9)
        assert(second.read_volatile() == 9)
        assert(ptr.read_volatile() == 0x1234)
    }
    assert(cells[0] == 0x1234 and cells[1] == 9)
}
"#;

#[test]
fn volatile_access_runs_natively() {
    let dir = temp();
    write(dir.path(), "volatile.vro", VOLATILE_PROGRAM);
    ok(&mut vero(dir.path(), &["run", "volatile.vro"]));
}

#[test]
fn volatile_access_emits_volatile_ir_in_order() {
    let dir = temp();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'volatile_ir'\nentry = 'src'\n",
    )
    .unwrap();
    write(root, "src/main.vro", VOLATILE_PROGRAM);
    let manifest = root.join("vero.toml");
    let graph = vero::pkg::load(
        root,
        None,
        Some(&manifest),
        vero::pkg::Target::host(),
        vero::pkg::Mode::Compile,
    )
    .unwrap();
    let mut sources = vero::diag::SourceMap::default();
    let hir = vero::hir::build(&graph, &mut sources).unwrap();
    let checked = vero::checked::check_package(&hir, &graph).unwrap();
    let ir = vero::backend::emit_llvm_ir(&checked, &sources).unwrap();
    assert!(
        ir.contains("store volatile"),
        "missing volatile store:\n{ir}"
    );
    assert!(ir.contains("load volatile"), "missing volatile load:\n{ir}");
    let stores: Vec<usize> = ir
        .match_indices("store volatile")
        .map(|(index, _)| index)
        .collect();
    assert!(
        stores.len() >= 3,
        "back-to-back volatile stores elided: {stores:?}"
    );
    assert!(
        stores.windows(2).all(|pair| pair[0] < pair[1]),
        "volatile store order changed"
    );
}

#[test]
fn volatile_access_requires_unsafe_copy_and_mutable_pointer() {
    for (source, message) in [
        (
            "import std.ffi.Ptr\nfn f(p: Ptr[u8]) -> u8 { p.read_volatile() }\nfn main() { assert(true) }\n",
            "requires an unsafe context",
        ),
        (
            "import std.ffi.MutPtr\nstruct Pair { a: int, b: List[int] }\nfn f(p: MutPtr[Pair]) -> Pair { unsafe { p.read_volatile() } }\nfn main() { assert(true) }\n",
            "requires a Copy pointee",
        ),
        (
            "import std.ffi.MutPtr\nstruct Pair { a: int, b: List[int] }\nfn f(p: MutPtr[Pair]) { unsafe { p.write_volatile(Pair { a: 1, b: List.new() }) } }\nfn main() { assert(true) }\n",
            "requires a Copy pointee",
        ),
        (
            "import std.ffi.Ptr\nfn f(p: Ptr[u8]) { unsafe { p.write_volatile(1) } }\nfn main() { assert(true) }\n",
            "requires MutPtr",
        ),
    ] {
        rejects(source, message);
    }
}

#[test]
fn compute_only_binary_does_not_pull_hosted_runtime_symbols() {
    fn symbols(binary: &Path) -> String {
        let out = Command::new("nm")
            .arg(binary)
            .output()
            .expect("nm available");
        assert!(out.status.success(), "nm failed on {binary:?}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    }
    let dir = temp();
    write(
        dir.path(),
        "compute.vro",
        "fn main() -> i64 { return 40 + 2 }\n",
    );
    ok(&mut vero(
        dir.path(),
        &["build", "compute.vro", "-o", "compute"],
    ));
    let compute = symbols(&dir.path().join("compute"));
    for hosted in [
        "__vero_fs_write",
        "__vero_command_output",
        "__vero_dir_entries_open",
    ] {
        assert!(
            !compute.contains(hosted),
            "compute-only binary pulled {hosted}"
        );
    }

    let dir = temp();
    write(
        dir.path(),
        "hosted.vro",
        r#"
import std.fs
import std.io.IoError

fn main() -> ! IoError {
    fs.write("out.txt", "x")?
}
"#,
    );
    ok(&mut vero(
        dir.path(),
        &["build", "hosted.vro", "-o", "hosted"],
    ));
    let hosted = symbols(&dir.path().join("hosted"));
    assert!(
        hosted.contains("__vero_fs_write"),
        "fs program missing hosted symbol"
    );
}
