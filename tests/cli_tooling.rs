use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use vero::util::TempDir;

fn temp() -> TempDir {
    TempDir::new(&std::env::temp_dir()).unwrap()
}

fn put(root: &Path, path: &str, text: &str) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

fn vero(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vero"));
    command.current_dir(root).args(args);
    command
}

fn expect(command: &mut Command, code: i32) -> Output {
    let result = command.output().unwrap();
    assert_eq!(result.status.code(), Some(code), "{command:?}: {result:?}");
    result
}

fn diagnostic(root: &Path, args: &[&str]) -> Value {
    let result = expect(vero(root, args).args(["--message-format", "json"]), 1);
    assert!(result.stdout.is_empty());
    let value: Value = serde_json::from_slice(&result.stderr).unwrap();
    assert_eq!(value["class"], "invalid_source", "{value}");
    value
}

#[test]
fn configured_entry_requires_main_but_libraries_do_not() {
    let temp = temp();
    let root = temp.path();
    put(
        root,
        "vero.toml",
        "[package]\nname = 'sample'\nentry = 'src/bin'\n",
    );
    put(root, "src/bin/foo.vro", "pub fn f() {}\n");
    put(root, "src/lib.vro", "pub fn main() {}\n");
    for args in [
        &["build"][..],
        &["build", "src/bin"],
        &["build", "src/bin/foo.vro", "-o", "app"],
        &["run"],
        &["inspect", "--llvm"],
    ] {
        let error = diagnostic(root, args);
        assert_eq!(error["code"], "V0602");
        assert!(
            error["message"].as_str().unwrap().contains("no main"),
            "{error}"
        );
        assert!(error["hint"].as_str().unwrap().contains("fn main()"));
    }
    for mode in ["--json", "--mir", "--layout"] {
        expect(&mut vero(root, &["inspect", mode]), 0);
    }
    assert!(!root.join("app").exists() && !root.join("build").exists());
    expect(&mut vero(root, &["build", "src", "-o", "first.a"]), 0);
    put(root, "vero.toml", "[package]\nname = 'sample'\n");
    expect(
        &mut vero(root, &["build", "--opt", "0", "-o", "second.a"]),
        0,
    );
    for file in ["first.a", "second.a"] {
        assert!(fs::read(root.join(file)).unwrap().starts_with(b"!<arch>\n"));
    }
}

#[test]
fn inspect_public_renders_only_public_human_interface() {
    let temp = temp();
    let root = temp.path();
    put(
        root,
        "main.vro",
        r#"
pub fn shown() -> int { return 1 }
fn hidden() -> int { return 2 }
fn main() { assert(hidden() == 2) }
test "exposed test" { assert(shown() == 1) }
"#,
    );
    let human = expect(&mut vero(root, &["inspect", "main.vro", "--public"]), 0);
    let text = String::from_utf8_lossy(&human.stdout);
    assert!(text.contains("pub fn shown() -> int"), "{text}");
    assert!(!text.contains("hidden"), "{text}");
    assert!(!text.contains("exposed test"), "{text}");

    let api = expect(&mut vero(root, &["inspect", "main.vro", "--api"]), 0);
    let api: Value = serde_json::from_slice(&api.stdout).unwrap();
    assert_eq!(api["schema_version"], 1);
    assert_eq!(api["declarations"].as_array().unwrap().len(), 1);

    expect(
        &mut vero(root, &["inspect", "main.vro", "--public", "--json"]),
        2,
    );
}

#[test]
fn readable_enum_inspection_distinguishes_dependency_routes() {
    let temp = temp();
    let root = temp.path();
    for dep in ["left", "right"] {
        put(
            root,
            &format!("{dep}/vero.toml"),
            "[package]\nname = 'model'\n",
        );
        put(root, &format!("{dep}/src/lib.vro"), "pub struct Id {}\n");
    }
    let app = root.join("app");
    put(
        &app,
        "src/history/lib.vro",
        "pub struct Id {}\npub enum Change { Added(Id) }\n",
    );
    put(
        &app,
        "vero.toml",
        "\
[package]
name = 'app'
[dependencies]
left = { path = '../left' }
right = { path = '../right' }
",
    );
    put(
        &app,
        "src/lib.vro",
        "\
pub import .history.Change as Revision
import left.Id as A
import right.Id as B
pub enum Event[T] { Idle, Ready(), Pair(A, B), Data { id: B, value: T } }
pub fn emit(a: A) -> Event[int] { return .Idle }
",
    );
    let inspect =
        |args: &[&str]| String::from_utf8(expect(&mut vero(&app, args), 0).stdout).unwrap();
    let expected = "\
pub enum Event[T] where T: Storable {
    Idle,
    Ready(),
    Pair(app/left::Id, app/right::Id),
    Data { id: app/right::Id, value: T },
}";
    let public = inspect(&["inspect", "--public"]);
    assert!(public.contains(expected), "{public}");
    assert!(public.contains("emit(a: app/left::Id)"), "{public}");
    assert!(!public.contains("vero.toml"));
    assert_eq!(
        inspect(&["inspect", "--public", "--decl", "Revision"]).trim(),
        "pub enum Revision [Transfer + Zeroable] {\n    Added(app::history::Id),\n}"
    );
    assert_eq!(inspect(&["inspect", "--decl", "Event"]).trim(), expected);
    let api: Value =
        serde_json::from_str(&inspect(&["inspect", "--api", "--decl", "Event"])).unwrap();
    let pair = &api["declarations"][0]["variants"][2]["payload"]["types"];
    for (i, dep) in ["left", "right"].iter().enumerate() {
        let manifest = root.join(dep).join("vero.toml").canonicalize().unwrap();
        assert_eq!(pair[i], format!("{}::Id", json!([manifest, "."])));
    }
}

#[test]
fn readable_enum_inspection_tracks_checked_edits_and_exhaustive_callers() {
    use vero::checked::inspect::{self, Format, Selection};
    use vero::db::{CompilerHost, SelectionMode};

    let temp = temp();
    let root = temp.path();
    put(
        root,
        "vero.toml",
        "[package]\nname = 'app'\nentry = 'src'\n",
    );
    let provider = "src/events/lib.vro";
    let original = "pub enum Event { Stop, Start(int) }\nfn private_code() -> int { return 1 }\n";
    put(root, provider, original);
    let caller = "\
import .events.Event
fn code(e: Event) -> int {
    return match e {
        .Stop => 0,
        .Start(n) => n,
    }
}
fn decode(tag: u8) -> Event {
    if tag == 1 { return .Start(7) }
    return .Stop
}
fn main() { assert(code(decode(0)) == 0 and code(decode(1)) == 7) }
";
    put(root, "src/main.vro", caller);
    let inspect = |expected: &str| {
        for flags in [
            vec!["--public"],
            vec!["--decl", "Event"],
            vec!["--public", "--decl", "Event"],
        ] {
            for extra in [None, None, Some("--no-cache")] {
                let mut cmd = vero(root, &["inspect", provider]);
                cmd.args(&flags).args(extra);
                let text = String::from_utf8(expect(&mut cmd, 0).stdout).unwrap();
                assert_eq!(text.trim(), expected);
            }
        }
    };
    let initial = "pub enum Event {\n    Stop,\n    Start(int),\n}";
    inspect(initial);
    expect(&mut vero(root, &["run"]), 0);
    put(root, provider, &original.replace("return 1", "return 2"));
    inspect(initial);

    // The unsaved provider must win over disk, even after warming inspection.
    let added = original.replace("Start(int)", "Start(int), Pause");
    let expanded = "pub enum Event {\n    Stop,\n    Start(int),\n    Pause,\n}";
    let file = root.join(provider).canonicalize().unwrap();
    let host = CompilerHost::default();
    let mut db = host.database(SelectionMode::Compile);
    db.set_overlay(file.clone(), added.clone(), Some(1));
    let checked = db.verified_selection(&file);
    for format in [Format::Public, Format::Human] {
        let text = inspect::render(
            checked.checked.as_ref().unwrap(),
            file.parent().unwrap(),
            &checked.sources,
            Selection::Declaration("Event"),
            format,
        )
        .unwrap();
        assert_eq!(text, expanded);
    }

    put(root, provider, &added);
    inspect(expanded);
    let error = diagnostic(root, &["check"]);
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("non-exhaustive"),
        "{error}"
    );
    assert_eq!(error, diagnostic(root, &["check", "--no-cache"]));
    assert_eq!(error["primary"]["line"], 3);
    let repaired = caller
        .replace(".Stop => 0,", ".Stop => 0,\n        .Pause => 2,")
        .replace(
            "return .Stop",
            "if tag == 2 { return .Pause }\n    return .Stop",
        )
        .replace(
            "code(decode(0)) == 0",
            "code(decode(0)) == 0 and code(decode(2)) == 2",
        );
    put(root, "src/main.vro", &repaired);
    expect(&mut vero(root, &["run"]), 0);

    put(root, provider, &added.replace("Stop, ", ""));
    inspect("pub enum Event {\n    Start(int),\n    Pause,\n}");
    put(
        root,
        provider,
        &original.replace("Start(int)", "Start { n: u8 }"),
    );
    inspect("pub enum Event {\n    Stop,\n    Start { n: u8 },\n}");
}

#[test]
fn public_inspection_distinguishes_dispatch_default_and_override() {
    let dir = temp();
    put(
        dir.path(),
        "main.vro",
        r#"import std.fs
pub trait Load {
    fn size(self) -> int { let page = fs.read("page", 64) catch _ => return 0; return page.len() }
}
pub struct Disk {}
impl Load for Disk {}
pub struct Memory {}
impl Load for Memory { fn size(self) -> int { return 0 } }
"#,
    );
    let out = expect(
        &mut vero(dir.path(), &["inspect", "main.vro", "--public"]),
        0,
    );
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        text.contains(
            "fn size(self: Self) -> int [may suspend] [default may suspend] [default parks] [default blocks]"
        ),
        "{text}"
    );
    assert!(
        text.lines()
            .any(|line| line == "impl Load for Disk [may suspend: size] [size parks] [size blocks]"),
        "{text}"
    );
    assert!(
        text.lines().any(|line| line == "impl Load for Memory"),
        "{text}"
    );
}

#[test]
fn inspect_tail_propagation_reports_the_success_type() {
    let tmp = temp();
    let f = "fn f() -> int ! int { return g()? }";
    put(
        tmp.path(),
        "app.vro",
        &format!("fn g() -> int ! int {{ return 1 }}\n{f}\nfn main() {{}}"),
    );
    let at = format!("2:{}", f.find('?').unwrap() + 1);
    let output = expect(
        &mut vero(tmp.path(), &["inspect", "app.vro", "--json", "--at", &at]),
        0,
    );
    let inspection: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(inspection["type"], "int", "{inspection}");

    let f = "fn f(s: Str) -> Str ! int from s { return g(s)? }";
    put(
        tmp.path(),
        "app.vro",
        &format!("fn g(s: Str) -> Str ! int from s {{ return s }}\n{f}\nfn main() {{}}"),
    );
    let at = format!("2:{}", f.find('?').unwrap() + 1);
    let output = expect(
        &mut vero(tmp.path(), &["inspect", "app.vro", "--json", "--at", &at]),
        0,
    );
    let inspection: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(inspection["type"], "Str", "{inspection}");
    assert_eq!(inspection["origins"][0]["param"], 0, "{inspection}");
}

#[test]
fn inspect_mir_filters_device_bodies_and_keys_erased_arguments() {
    let dir = temp();
    let root = dir.path();
    put(
        root,
        "vero.toml",
        "[package]\nname = 'demo'\nentry = 'src'\n",
    );
    let src = include_str!("support/gpu_row_join.vro").replace("dst[i] = value","dst[i] = shared(value)").replace("let d = gpu.open()?","assert(shared(host_only()) == 1); assert(number.[1]() != number.[2]()); let d = gpu.open()?");
    put(
        root,
        "src/main.vro",
        &format!(
            "{src}\nfn shared(n: int) -> int {{ return n }}\nfn host_only() -> int {{ return 1 }}\nfn number[const N: int]() -> int {{ return N }}\n"
        ),
    );
    for (name, count) in [
        ("select_row", 0),
        ("host_only", 1),
        ("shared", 1),
        ("number", 2),
    ] {
        for specialized in [false, true] {
            let mut cmd = vero(root, &["inspect", "--mir", "--json", "--decl", name]);
            if specialized {
                cmd.args(["--opt", "2"]);
            }
            let view: Value = serde_json::from_slice(&expect(&mut cmd, 0).stdout).unwrap();
            let bodies = view["bodies"].as_array().unwrap();
            assert_eq!(bodies.len(), if specialized { count } else { 1 }, "{name}");
            if bodies.len() == 2 {
                assert_ne!(bodies[0]["stable_key"], bodies[1]["stable_key"]);
            }
        }
    }
}

#[test]
fn inspect_mir_requires_qualified_ambiguous_method_names() {
    let dir = temp();
    let root = dir.path();
    put(
        root,
        "vero.toml",
        "[package]\nname = 'demo'\nentry = 'src'\n",
    );
    put(
        root,
        "src/main.vro",
        "struct Item {}\nstruct Other {}\nimpl Drop for Item { fn drop(mut self) {} }\nimpl Drop for Other { fn drop(mut self) {} }\nfn main() {}\n",
    );
    let d = diagnostic(root, &["inspect", "--mir", "--decl", "drop"]);
    let llvm = diagnostic(root, &["inspect", "--llvm", "--decl", "drop"]);
    assert_eq!(llvm["message"], d["message"]);
    for name in ["Drop for Item.drop", "Drop for Other.drop"] {
        assert!(d["message"].as_str().unwrap().contains(name));
        let view: Value = serde_json::from_slice(
            &expect(
                &mut vero(root, &["inspect", "--mir", "--json", "--decl", name]),
                0,
            )
            .stdout,
        )
        .unwrap();
        assert_eq!(view["bodies"].as_array().unwrap().len(), 1);
        assert_eq!(view["bodies"][0]["owner"], name);
    }
}

#[test]
fn inspect_distinguishes_trait_owners_and_static_instances() {
    let dir = temp();
    let root = dir.path();
    put(
        root,
        "vero.toml",
        "[package]\nname = 'demo'\nentry = 'src'\n",
    );
    put(
        root,
        "src/main.vro",
        r#"
struct Item {}
trait Left { fn value(self) -> int { return 0 } }
trait Right { fn value(self) -> int }
impl Left for Item { fn value(self) -> int { return 1 } }
impl Right for Item { fn value(self) -> int { return 2 } }
struct A {}
struct B {}
impl A { fn step(x: int) -> int { return x } }
impl B { fn step(x: int) -> int { return x } }
fn main() { assert(A.step(1) == B.step(1)) }
"#,
    );
    let d = diagnostic(root, &["inspect", "--mir", "--decl", "value"]);
    let select = |name: &str, specialized: bool| {
        let mut cmd = vero(root, &["inspect", "--mir", "--decl", name, "--json"]);
        if specialized {
            cmd.args(["--opt", "2"]);
        }
        let result: Value = serde_json::from_slice(&expect(&mut cmd, 0).stdout).unwrap();
        let bodies = result["bodies"].as_array().unwrap();
        assert_eq!(bodies.len(), 1);
        assert_eq!(bodies[0]["owner"], name);
        bodies[0]["stable_key"].clone()
    };
    for name in ["Left.value", "Left for Item.value", "Right for Item.value"] {
        assert_eq!(
            d["message"].as_str().unwrap().matches(name).count(),
            1,
            "{d}"
        );
        select(name, false);
    }
    for specialized in [false, true] {
        assert_ne!(select("A.step", specialized), select("B.step", specialized));
    }
}

#[test]
fn inspect_mir_selects_definitions_and_reachable_instances() {
    let dir = temp();
    let root = dir.path();
    put(
        root,
        "vero.toml",
        "[package]\nname = 'demo'\nentry = 'src'\n",
    );
    put(
        root,
        "src/main.vro",
        r#"
struct Cell { n: int }
impl Cell { accessor value(mut self) -> mut int { yield mut self.n } }
trait Read { fn get(self) -> int }
impl Read for Cell { fn get(self) -> int { return self.n } }
fn keep[T](take x: T) -> T { return x }
fn unused[T](take x: T) -> T { return x }
fn apply(f: (int) -> int) -> int { return f(1) }
fn main() {
    assert(apply(|x| x + 1) == 2)
    var c = Cell { n: keep(2) }
    if let mut v = c.value() { v += 1 }
    assert(keep(c.get() == 3))
}
"#,
    );
    let query = |flags: &[&str]| {
        let mut command = vero(root, &["inspect", "--mir"]);
        command.args(flags);
        let miss = expect(&mut command, 0).stdout;
        assert_eq!(miss, expect(&mut command, 0).stdout);
        assert_eq!(miss, expect(command.arg("--no-cache"), 0).stdout);
        String::from_utf8(miss).unwrap()
    };
    let text = query(&[]);
    for needle in [
        "fn keep#",
        "fn unused#",
        "accessor yields",
        "structure: structured",
    ] {
        assert!(text.contains(needle), "{text}");
    }
    let accessor = query(&["--decl", "Cell.value"]);
    assert!(accessor.contains("accessor yields") && !accessor.contains("fn main#"));
    let generic: Value = serde_json::from_str(&query(&["--json"])).unwrap();
    assert_eq!(generic["schema_version"], 1);
    assert!(!generic["compiler_revision"].as_str().unwrap().is_empty());
    assert_eq!(generic["mode"], "generic");
    assert!(generic.get("opt").is_none());
    let entries = generic["bodies"].as_array().unwrap();
    assert!(entries.iter().any(|b| b["name"] == "unused"));
    assert!(
        entries
            .iter()
            .any(|b| b["name"].as_str().unwrap().starts_with("closure@"))
    );
    assert!(entries.iter().all(|b| b["phase"] == "generic"
        && b["stable_key"]["signature_hash"].is_string()
        && text.contains(b["mir"].as_str().unwrap())));
    let specialized = query(&["--opt", "2"]);
    assert!(specialized.contains("structure: general") && !specialized.contains("fn unused#"));
    assert!(query(&["--opt", "2", "--decl", "Read for Cell.get"]).contains("fn get#"));
    for level in ["0", "1", "2", "3"] {
        let view: Value =
            serde_json::from_str(&query(&["--decl", "keep", "--opt", level, "--json"])).unwrap();
        assert_eq!(view["mode"], "specialized");
        assert_eq!(view["opt"], level.parse::<u8>().unwrap());
        let bodies = view["bodies"].as_array().unwrap();
        assert_eq!(bodies.len(), 2);
        assert!(
            bodies
                .iter()
                .all(|b| b["owner"] == "keep" && b["phase"] == "specialized")
        );
    }
    let empty: Value =
        serde_json::from_str(&query(&["--decl", "unused", "--opt", "2", "--json"])).unwrap();
    assert_eq!(empty["bodies"], json!([]));
}

#[test]
fn inspect_llvm_preserves_native_partitions_and_filters_concrete_instances() {
    let dir = temp();
    let root = dir.path();
    put(
        root,
        "vero.toml",
        "[package]\nname = 'sample'\nentry = 'src'\n",
    );
    put(
        root,
        "src/helper/lib.vro",
        "pub fn value() -> int { return 2 }\n",
    );
    put(
        root,
        "src/main.vro",
        r#"import .helper.value
fn keep[T](take x: T) -> T { return x }
fn unused[T](take x: T) -> T { return x }
fn main() { assert(keep(keep(value()) == 2)) }
"#,
    );
    let query = |flags: &[&str]| {
        let mut cmd = vero(root, &["inspect", "--llvm", "--json"]);
        cmd.args(flags).env_remove("VERO_O2_MODE");
        let bytes = expect(&mut cmd, 0).stdout;
        assert_eq!(bytes, expect(&mut cmd, 0).stdout);
        let view: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(view["mode"], "llvm");
        assert_eq!(view["schema_version"], 1);
        assert!(!view["compiler_revision"].as_str().unwrap().is_empty());
        for module in view["modules"].as_array().unwrap() {
            let ir = module["ir"].as_str().unwrap();
            assert_eq!(module["bytes"], ir.len());
            assert_eq!(module["hash"], vero::util::sha256_hex(ir.as_bytes()));
            for key in ["triple", "data_layout"] {
                let target = view["target"][key].as_str().unwrap();
                assert!(!target.is_empty() && ir.contains(target));
            }
            assert_eq!(ir.matches("; Vero Direct LLVM").count(), 1);
        }
        view
    };
    let default = query(&[]);
    assert!(default["opt"].is_null());
    let human = expect(
        vero(root, &["inspect", "--llvm"]).env_remove("VERO_O2_MODE"),
        0,
    );
    assert!(human.stdout.starts_with(b"; cgu: program ("));
    for level in ["0", "1", "2", "3"] {
        let view = query(&["--opt", level]);
        assert_eq!(view["opt"], level.parse::<u8>().unwrap());
        let modules = view["modules"].as_array().unwrap();
        if level < "2" {
            assert!(modules.len() > 1);
        } else {
            assert_eq!(view["modules"], default["modules"]);
        }
        let filtered = query(&["--opt", level, "--decl", "keep"]);
        let count: usize = filtered["modules"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| {
                m["ir"]
                    .as_str()
                    .unwrap()
                    .lines()
                    .filter(|l| l.starts_with("define "))
                    .count()
            })
            .sum();
        assert_eq!(count, 2);
    }
    assert_eq!(query(&["--decl", "unused"])["modules"], json!([]));
    let split: Value = serde_json::from_slice(
        &expect(
            vero(root, &["inspect", "--llvm", "--json"]).env("VERO_O2_MODE", "split"),
            0,
        )
        .stdout,
    )
    .unwrap();
    assert!(split["modules"].as_array().unwrap().len() > 1);
    assert_eq!(query(&[]), default);
    assert_eq!(
        diagnostic(root, &["inspect", "--llvm", "--decl", "absent"])["code"],
        "V1020"
    );
}

#[test]
fn inspect_layout_uses_concrete_field_and_payload_geometry() {
    let dir = temp();
    let root = dir.path();
    put(
        root,
        "main.vro",
        r#"
struct Zst {}
struct Record { a: u8, b: int, c: u16 }
enum Choice { Empty, Pair(u8, int) }
struct GenericBox[T] { value: T }
struct Inner[T] { n: T }
struct Outer { nested: Inner[int] }
fn main() {}
"#,
    );
    let human = expect(
        &mut vero(
            root,
            &["inspect", "main.vro", "--layout", "--decl", "Record"],
        ),
        0,
    );
    assert!(
        String::from_utf8(human.stdout)
            .unwrap()
            .contains("b: int offset=8")
    );
    let bytes = expect(
        vero(root, &["inspect", "main.vro", "--layout", "--json"])
            .env("VERO_SYSROOT", "absent")
            .env("LLVM_BIN_DIR", "absent"),
        0,
    )
    .stdout;
    let view: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(view["schema_version"], 1);
    assert_eq!(view["mode"], "layout");
    assert_eq!(view["target"]["pointer_width"], usize::BITS);
    let types = view["types"].as_array().unwrap();
    assert_eq!(types.len(), 5, "{view}");
    let find = |name: &str| types.iter().find(|t| t["name"] == name).unwrap();
    assert_eq!(find("Zst")["size"], 0);
    assert_eq!(find("Zst")["abi"]["take"], "omitted");
    assert_eq!(find("Zst")["abi"]["read"], "indirect");
    let record = find("Record");
    assert_eq!(record["size"], 24);
    assert_eq!(record["align"], 8);
    assert_eq!(record["abi"]["read"], "indirect");
    for (i, (offset, size)) in [(0, 1), (8, 8), (16, 2)].into_iter().enumerate() {
        let field = &record["fields"][i];
        assert_eq!(field["offset"], offset);
        assert_eq!(field["size"], size);
        assert_eq!(field["align"], size);
    }
    let choice = find("Choice");
    assert_eq!(choice["size"], 24);
    assert_eq!(choice["tag_offset"], 0);
    assert_eq!(choice["tag_size"], 4);
    assert_eq!(choice["payload_offset"], 8);
    assert_eq!(choice["variants"][0]["discriminant"], 0);
    assert_eq!(choice["variants"][1]["discriminant"], 1);
    assert_eq!(choice["variants"][1]["fields"][1]["offset"], 16);
    assert_eq!(find("Inner[int]")["fields"][0]["type"], "int");
    let error = diagnostic(
        root,
        &["inspect", "main.vro", "--layout", "--decl", "GenericBox"],
    );
    assert_eq!(error["code"], "V1020");
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("uninstantiated")
    );
}

#[test]
fn inspect_distinguishes_nominal_impl_targets_and_layout_arguments() {
    let dir = temp();
    let root = dir.path();
    put(root, "vero.toml", "[package]\nname = 'demo'\n");
    for side in ["left", "right"] {
        put(
            root,
            &format!("src/{side}/item.vro"),
            "pub struct Item { n: int }\n",
        );
    }
    put(
        root,
        "src/main.vro",
        r#"import left
import right
trait Show { fn show(self) }
impl Show for left.Item { fn show(self) {} }
impl Show for right.Item { fn show(self) {} }
struct Wrap[T] { value: T }
struct Both { a: Wrap[left.Item], b: Wrap[right.Item] }
"#,
    );
    let err = diagnostic(root, &["inspect", "--mir", "--decl", "Show for Item.show"]);
    let out = expect(&mut vero(root, &["inspect", "--layout", "--json"]), 0);
    let layout: Value = serde_json::from_slice(&out.stdout).unwrap();
    let types = layout["types"].as_array().unwrap();
    for side in ["left", "right"] {
        let selector = format!("Show for {side}.Item.show");
        assert!(
            err["message"].as_str().unwrap().contains(&selector),
            "{err}"
        );
        let out = expect(
            &mut vero(root, &["inspect", "--mir", "--json", "--decl", &selector]),
            0,
        );
        let mir: Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(mir["bodies"][0]["owner"], selector);
        let wrapped = types
            .iter()
            .find(|t| t["name"] == format!("Wrap[{side}.Item]"))
            .unwrap();
        assert_eq!(wrapped["fields"][0]["type"], format!("{side}.Item"));
    }
}

#[test]
fn inspect_position_usage_is_distinct_from_no_expression() {
    let dir = temp();
    let root = dir.path();
    put(root, "hello.vro", "fn main() {}\n");
    fs::create_dir(root.join("dir")).unwrap();
    expect(&mut vero(root, &["inspect", "--at", "1:1"]), 2);
    expect(&mut vero(root, &["inspect", "dir", "--at", "1:1"]), 2);
    for at in ["0:2", "1:0", "1", "1:2:3", "+1:1"] {
        expect(&mut vero(root, &["inspect", "hello.vro", "--at", at]), 2);
    }
    diagnostic(root, &["inspect", "hello.vro", "--at", "1:1"]);
}

#[test]
fn fmt_timings_preserve_stdout() {
    let dir = temp();
    let root = dir.path();
    put(root, "main.vro", "fn main() {}\n");
    for mode in ["human", "json"] {
        let args = ["fmt", "main.vro", "--message-format", mode];
        let plain = expect(&mut vero(root, &args), 0);
        let timed = expect(vero(root, &args).arg("--timings"), 0);
        assert_eq!(plain.stdout, timed.stdout);
        if mode == "json" {
            let t: Value = serde_json::from_slice(&timed.stderr).unwrap();
            assert!(t["phases"]["fmt"].is_number());
        } else {
            assert!(String::from_utf8_lossy(&timed.stderr).contains("[vero-timing] wall"));
        }
    }
}

#[test]
fn compiler_timing_precedes_unterminated_child_stderr_and_excludes_sleep() {
    let dir = temp();
    let root = dir.path();
    put(
        root,
        "main.vro",
        r#"import std.io.stderr
import std.time.{Duration, sleep}
fn main() {
    var err = stderr()
    print("child", end: "", to: mut err) catch _ => assert(false)
    sleep(Duration.ms(400)) catch _ => assert(false)
}
"#,
    );
    let start = std::time::Instant::now();
    let out = expect(
        &mut vero(
            root,
            &["run", "main.vro", "--timings", "--message-format", "json"],
        ),
        0,
    );
    let elapsed = start.elapsed().as_secs_f64() * 1000.;
    let stderr = String::from_utf8(out.stderr).unwrap();
    let record = stderr.strip_suffix("\nchild").expect(&stderr);
    let t: Value = serde_json::from_str(record).unwrap();
    assert_eq!(t["event"], "timing");
    assert!(
        elapsed - t["wall_ms"].as_f64().unwrap() >= 350.,
        "{elapsed}: {t}"
    );
}

#[test]
fn compiler_wall_excludes_test_harness_execution() {
    let dir = temp();
    let root = dir.path();
    put(
        root,
        "main.vro",
        r#"import std.time.{Duration, sleep}
test "wait" { sleep(Duration.ms(400)) catch _ => assert(false) }
"#,
    );
    let start = std::time::Instant::now();
    let out = expect(
        &mut vero(
            root,
            &["test", "main.vro", "--timings", "--message-format", "json"],
        ),
        0,
    );
    let elapsed = start.elapsed().as_secs_f64() * 1000.;
    let t: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert!(
        elapsed - t["wall_ms"].as_f64().unwrap() >= 350.,
        "{elapsed}: {t}"
    );
}

#[test]
fn cache_bypasses_are_not_misses() {
    let dir = temp();
    let root = dir.path();
    expect(&mut vero(root, &["init", "--name", "demo"]), 0);
    for args in [
        ["check", "--no-cache"],
        ["inspect", "--no-cache"],
        ["inspect", "--llvm"],
        ["build", "--no-cache"],
    ] {
        let out = expect(
            vero(root, &args).args(["--timings", "--message-format", "json"]),
            0,
        );
        let t: Value = serde_json::from_slice(&out.stderr).unwrap();
        for field in ["db_hits", "db_misses", "cgu_cache_hits", "cgu_cache_misses"] {
            assert_eq!(t[field], 0, "{args:?}: {t}");
        }
    }
}

#[test]
fn timings_are_stderr_only_and_report_cache_reuse() {
    let dir = temp();
    let root = dir.path();
    expect(&mut vero(root, &["init", "--name", "demo"]), 0);
    for cmd in ["check", "inspect", "build", "run", "test"] {
        let mut args = vec![cmd, "--timings"];
        if cmd == "inspect" {
            args.push("--json");
        }
        let human = expect(
            vero(root, &args).args(["--no-cache", "--message-format", "human"]),
            0,
        );
        assert!(String::from_utf8_lossy(&human.stderr).contains("[vero-timing] wall"));
        let mut command = vero(root, &args);
        command.args(["--message-format", "json"]);
        let result = expect(&mut command, 0);
        let timing = |bytes: &[u8]| {
            let t: Value = serde_json::from_slice(bytes).unwrap();
            assert_eq!(t["event"], "timing");
            assert_eq!(t["schema_version"], 1);
            for key in [
                "wall_ms",
                "worker_cpu_ms",
                "total_cgus",
                "changed_cgus",
                "emitted_bytes",
                "cgu_cache_hits",
                "cgu_cache_misses",
                "db_hits",
                "db_misses",
            ] {
                assert!(t[key].is_number(), "{t}");
            }
            assert!(t["phases"]["pkg::load"].is_number());
            assert!(t["sysroot_components"].is_array());
            t
        };
        let t = timing(&result.stderr);
        if cmd != "test" {
            assert_eq!(human.stdout, result.stdout);
        }
        match cmd {
            "check" | "build" => assert!(result.stdout.is_empty()),
            "run" => assert_eq!(result.stdout, b"Hello, Vero!\n"),
            "inspect" => assert!(serde_json::from_slice::<Value>(&result.stdout).is_ok()),
            _ => assert!(!String::from_utf8_lossy(&result.stdout).contains("timing")),
        }
        if cmd == "build" {
            assert_eq!(t["total_cgus"], 1);
            assert_eq!(t["changed_cgus"], 1);
            assert_eq!(t["cgu_cache_misses"], 1);
            assert!(t["emitted_bytes"].as_u64().unwrap() > 0);
            assert!(
                t["sysroot_components"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("core.a"))
            );
        }
        let warm = timing(&expect(&mut command, 0).stderr);
        if matches!(cmd, "check" | "inspect") {
            assert_eq!(t["db_misses"], 1);
            assert_eq!(t["db_hits"], 0);
            assert_eq!(warm["db_hits"], 1);
            assert_eq!(warm["db_misses"], 0);
        }
        if cmd == "build" {
            assert_eq!(warm["total_cgus"], t["total_cgus"]);
            assert_eq!(warm["changed_cgus"], 0);
            assert_eq!(warm["sysroot_components"], t["sysroot_components"]);
        }
        assert_eq!(
            warm[if matches!(cmd, "check" | "inspect") {
                "check_cache_hit"
            } else {
                "native_cache_hit"
            }],
            true,
            "{cmd}: {warm}"
        );
    }
}

#[test]
fn timings_count_only_recompiled_units_after_a_module_edit() {
    let dir = temp();
    let root = dir.path();
    put(
        root,
        "vero.toml",
        "[package]\nname = 'sample'\nentry = 'src'\n",
    );
    put(
        root,
        "src/main.vro",
        "import .helper.value\nfn main() { print(value())? }\n",
    );
    let build = |n| {
        put(
            root,
            "src/helper/lib.vro",
            &format!("pub fn value() -> int {{ return {n} }}\n"),
        );
        let output = expect(
            vero(root, &["run", "--opt", "0", "--message-format", "json"]).env("VERO_TIMINGS", "1"),
            0,
        );
        assert_eq!(output.stdout, format!("{n}\n").as_bytes());
        let timing: Value = serde_json::from_slice(&output.stderr).unwrap();
        assert!(timing["phases"]["backend::cgu_compile"].is_number());
        assert_eq!(timing["changed_cgus"], timing["cgu_cache_misses"]);
        timing
    };
    let cold = build(10);
    assert_eq!(cold["changed_cgus"], cold["total_cgus"]);
    let edit = build(20);
    assert_eq!(edit["changed_cgus"], 1);
    assert_eq!(
        edit["cgu_cache_hits"].as_u64().unwrap() + 1,
        edit["total_cgus"]
    );
    let bypass = expect(
        &mut vero(
            root,
            &[
                "run",
                "--opt",
                "0",
                "--no-cache",
                "--timings",
                "--message-format",
                "json",
            ],
        ),
        0,
    );
    let t: Value = serde_json::from_slice(&bypass.stderr).unwrap();
    assert_eq!(t["changed_cgus"], cold["total_cgus"]);
    assert_eq!(t["cgu_cache_hits"], 0);
    assert_eq!(t["cgu_cache_misses"], 0);
}

#[test]
fn inspect_mir_rejects_invalid_views_before_loading_a_target() {
    let dir = temp();
    for args in [
        &["--mir", "--api"][..],
        &["--mir", "--public"],
        &["--mir", "--at", "1:1"],
        &["--opt", "2"],
        &["--api", "--opt", "2"],
        &["--public", "--opt", "2"],
        &["--at", "1:1", "--opt", "2"],
        &["--mir", "--opt", "4"],
        &["--llvm", "--mir"],
        &["--layout", "--mir"],
        &["--layout", "--opt", "2"],
        &["--llvm", "--api"],
        &["--layout", "--at", "1:1"],
        &["--llvm", "--layout"],
        &["--llvm", "--at", "1:1"],
        &["--public", "--llvm"],
        &["--public", "--layout"],
        &["--api", "--layout"],
        &["--llvm", "--opt", "4"],
    ] {
        expect(vero(dir.path(), &["inspect"]).args(args), 2);
    }
}

#[test]
fn strict_usage_and_run_argument_boundary() {
    let temp = temp();
    let root = temp.path();
    for sub in ["check", "build", "run", "test", "fmt", "inspect", "init"] {
        let error = expect(&mut vero(root, &[sub, "--unknown"]), 2);
        assert!(String::from_utf8_lossy(&error.stderr).contains("--unknown"));
    }
    expect(&mut vero(root, &["check", "--all", "src"]), 2);
    expect(&mut vero(root, &["build", "--opt", "4"]), 2);
    put(root, "app.vro", "fn main() -> i64 { return 17 }\n");
    let conflict = expect(
        &mut vero(root, &["inspect", "app.vro", "--at", "1:1", "--api"]),
        2,
    );
    let usage = String::from_utf8_lossy(&conflict.stderr);
    assert!(usage.contains("--at") && usage.contains("--api"), "{usage}");
    for level in ["0", "1", "2", "3"] {
        expect(
            &mut vero(
                root,
                &[
                    "run",
                    "app.vro",
                    "--opt",
                    level,
                    "--",
                    "--unknown",
                    "--opt",
                    "4",
                ],
            ),
            17,
        );
    }
}

#[test]
fn check_all_has_a_distinct_selection_and_obeys_compile_file_rules() {
    let temp = temp();
    let root = temp.path();
    put(
        root,
        "vero.toml",
        "[package]\nname = 'app'\nentry = 'src'\n",
    );
    put(root, "src/main.vro", "fn main() {}\n");
    put(root, "src/unused/lib.vro", "fn f() { missing() }\n");
    put(root, "src/unused/lib_test.vro", "bad syntax\n");
    put(root, "src/unused/lib.generated.vro", "bad syntax\n");
    put(root, "src/inner/vero.toml", "[package]\nname = 'inner'\n");
    put(root, "src/inner/src/lib.vro", "bad syntax\n");
    expect(&mut vero(root, &["check"]), 0);
    let e = diagnostic(root, &["check", "--all"]);
    assert!(
        e["primary"]["file"]
            .as_str()
            .unwrap()
            .ends_with("unused/lib.vro")
    );
    put(root, "src/unused/lib.vro", "fn f() {}\n");
    expect(&mut vero(root, &["check", "--all"]), 0);
}

#[test]
fn test_listing_is_hir_only_and_filters_never_silently_match_nothing() {
    let temp = temp();
    let root = temp.path();
    put(root, "vero.toml", "[package]\nname = 'app'\n");
    put(root, "src/a_test.vro", "test \"first\" { unresolved() }\n");
    put(
        root,
        "src/child/b_test.vro",
        "test \"second\" { assert(false) }\n",
    );
    let list = expect(
        vero(root, &["test", "--list"]).env("VERO_SYSROOT", "missing"),
        0,
    );
    let manifest = root.join("vero.toml").canonicalize().unwrap();
    let ids: Vec<Value> = String::from_utf8(list.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            json!([manifest, ".", "first"]),
            json!([manifest, "child", "second"])
        ]
    );
    let json_list = expect(
        &mut vero(
            root,
            &[
                "test",
                "src/child",
                "--list",
                "--filter",
                "secon",
                "--message-format",
                "json",
            ],
        ),
        0,
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&json_list.stdout).unwrap(),
        json!({"event": "test_list", "schema_version": 1, "id": ids[1].to_string()})
    );
    for args in [
        &["test", "--filter", "NOT_PRESENT"][..],
        &["test", "--list", "--filter", "NOT_PRESENT"],
    ] {
        let e = diagnostic(root, args);
        assert!(e["message"].as_str().unwrap().contains("NOT_PRESENT"));
        assert!(e["hint"].as_str().unwrap().contains("--list"));
    }
}

#[test]
fn init_creates_formatted_runnable_packages_and_preserves_existing_files() {
    let temp = temp();
    let root = temp.path();
    expect(&mut vero(root, &["init", "demo"]), 0);
    expect(
        &mut vero(root, &["init", "Library", "--lib", "--name", "math-utils"]),
        0,
    );
    for (dir, stem, name) in [("demo", "main", "demo"), ("Library", "lib", "math-utils")] {
        let dir = root.join(dir);
        let text = fs::read_to_string(dir.join("vero.toml")).unwrap();
        assert!(text.contains(name));
        assert_eq!(text.contains("entry"), stem == "main");
        assert!(dir.join(format!("src/{stem}.vro")).exists());
        assert!(dir.join(format!("src/{stem}_test.vro")).exists());
        expect(&mut vero(&dir, &["fmt", "--check"]), 0);
        expect(&mut vero(&dir, &["test", "--opt", "0"]), 0);
        expect(&mut vero(&dir, &["init", "--name", "other"]), 1);
        assert_eq!(text, fs::read_to_string(dir.join("vero.toml")).unwrap());
    }
    let greeting = expect(&mut vero(&root.join("demo"), &["run"]), 0);
    assert_eq!(greeting.stdout, b"Hello, Vero!\n");
    put(root, "existing/src/main_test.vro", "unchanged");
    expect(&mut vero(root, &["init", "existing"]), 1);
    assert!(!root.join("existing/vero.toml").exists());
    assert_eq!(
        fs::read_to_string(root.join("existing/src/main_test.vro")).unwrap(),
        "unchanged"
    );
    expect(&mut vero(root, &["init", "bad", "--name", "Bad!"]), 1);
    assert!(!root.join("bad").exists());
}

#[test]
fn missing_manifest_and_toml_validation_have_repairs_and_precise_spans() {
    let temp = temp();
    let root = temp.path();
    let e = diagnostic(root, &["check"]);
    assert!(e["hint"].as_str().unwrap().contains("vero init"));
    put(root, "src/lib.vro", "");
    for (tail, token) in [
        ("name = 'Bad'", "'Bad'"),
        ("name = 'app'\nentry = 42", "42"),
        ("name = 'app'\nentry = 'absent'", "'absent'"),
        ("name = 'app'\nunknown = true", "unknown"),
        (
            "name = 'app'\n[build]\nfiles = ['missing.vro']",
            "'missing.vro'",
        ),
    ] {
        let source = format!("# café\n[package]\n{tail}\n");
        put(root, "vero.toml", &source);
        let error = diagnostic(root, &["check"]);
        let span = &error["primary"];
        let start = source.find(token).unwrap();
        assert_eq!(
            span["file"],
            json!(root.join("vero.toml").canonicalize().unwrap()),
            "{error}"
        );
        assert_eq!(span["byte_start"], start, "{error}");
        assert_eq!(span["byte_end"], start + token.len(), "{error}");
    }
}

#[cfg(unix)]
#[test]
fn native_tool_errors_explain_versions_and_configuration() {
    use std::os::unix::fs::PermissionsExt;
    let temp = temp();
    let root = temp.path();
    put(root, "app.vro", "fn main() {}\n");
    put(root, "opt", "#!/bin/sh\necho 'LLVM version 22.1.0'\n");
    fs::set_permissions(root.join("opt"), fs::Permissions::from_mode(0o755)).unwrap();
    let mut command = vero(root, &["build", "app.vro"]);
    let out = expect(command.env("LLVM_BIN_DIR", root), 1);
    let message = String::from_utf8(out.stderr).unwrap();
    for text in [
        "22.1.0",
        "LLVM 23",
        "LLVM_BIN_DIR=",
        "llvm-link",
        "opt",
        "clang",
        "llvm-ar",
    ] {
        assert!(message.contains(text), "{message}");
    }
    let out = expect(command.env("VERO_SYSROOT", root.join("missing")), 1);
    assert!(String::from_utf8_lossy(&out.stderr).contains("VERO_SYSROOT"));
}

#[test]
fn mir_inspect_disambiguates_same_named_imported_traits() {
    let temp = temp();
    let root = temp.path();
    put(root, "vero.toml", "[package]\nname = 'app'\n");
    put(
        root,
        "src/left/lib.vro",
        "pub trait Read { fn value(self) -> int }\n",
    );
    put(
        root,
        "src/right/lib.vro",
        "pub trait Read { fn value(self) -> int }\n",
    );
    put(
        root,
        "src/lib.vro",
        r#"import .left.Read as Left
import .right.Read as Right
pub struct Item {}
impl Left for Item { fn value(self) -> int { return 1 } }
impl Right for Item { fn value(self) -> int { return 2 } }
"#,
    );
    let err = diagnostic(
        root,
        &[
            "inspect",
            "--no-cache",
            "--mir",
            "--decl",
            "Read for Item.value",
        ],
    );
    let msg = err["message"].as_str().unwrap();
    assert!(msg.contains("ambiguous"), "{msg}");
    assert!(msg.contains("left.Read for Item.value"), "{msg}");
    assert!(msg.contains("right.Read for Item.value"), "{msg}");

    for selector in ["left.Read for Item.value", "right.Read for Item.value"] {
        let out = expect(
            &mut vero(
                root,
                &[
                    "inspect",
                    "--no-cache",
                    "--mir",
                    "--json",
                    "--decl",
                    selector,
                ],
            ),
            0,
        );
        let payload: Value = serde_json::from_slice(&out.stdout).unwrap();
        let bodies = payload["bodies"].as_array().unwrap();
        assert_eq!(bodies.len(), 1, "{payload}");
        assert_eq!(bodies[0]["owner"], selector, "{payload}");
    }
}
