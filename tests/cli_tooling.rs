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
        vero(root, &["test", "--list"]).env("RUSTC", "not-a-compiler"),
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
    put(
        root,
        "mlir-translate",
        "#!/bin/sh\necho 'LLVM version 22.1.0'\n",
    );
    fs::set_permissions(
        root.join("mlir-translate"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    let mut command = vero(root, &["build", "app.vro"]);
    let out = expect(command.env("LLVM_BIN_DIR", root), 1);
    let message = String::from_utf8(out.stderr).unwrap();
    for text in [
        "22.1.0",
        "LLVM 23",
        "LLVM_BIN_DIR=",
        "rustc",
        "mlir-translate",
        "llvm-link",
        "opt",
        "clang",
        "llvm-ar",
    ] {
        assert!(message.contains(text), "{message}");
    }
    let out = expect(command.env("RUSTC", root.join("missing")), 1);
    assert!(String::from_utf8_lossy(&out.stderr).contains("RUSTC"));
}
