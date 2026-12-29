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
    ] {
        let error = diagnostic(root, args);
        assert!(
            error["message"].as_str().unwrap().contains("no main"),
            "{error}"
        );
        assert!(error["hint"].as_str().unwrap().contains("fn main()"));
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
