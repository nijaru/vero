#[path = "support/lsp.rs"]
mod lsp;

use lsp::{Client, at, range, uri};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, SystemTime};
use vero::util::TempDir;

fn write(root: &Path, name: &str, contents: &str) -> PathBuf {
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, contents).unwrap();
    path
}

fn cli(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vero"));
    command
        .current_dir(root)
        .env_remove("VERO_NO_CACHE")
        .args(args);
    command
}

fn vero(root: &Path, args: &[&str]) -> Output {
    cli(root, args).output().unwrap()
}

fn success(out: Output) {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        out.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn pair(root: &Path, lib: &str, app: &str) -> (PathBuf, PathBuf) {
    write(root, "lib/vero.toml", "[package]\nname = 'lib'\n");
    write(
        root,
        "app/vero.toml",
        "[package]\nname = 'app'\nentry = 'src'\n[dependencies.lib]\npath = '../lib'\n",
    );
    let lib = write(root, "lib/src/lib.vro", lib);
    write(root, "app/src/main.vro", app);
    (lib, root.join("app"))
}

fn cache_dir(root: &Path) -> PathBuf {
    let version = root.join(".vero-cache/v1");
    let mut entries = fs::read_dir(version)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.join("check.json").is_file());
    let first = entries.next().unwrap();
    assert!(entries.next().is_none());
    first
}

fn artifacts(root: &Path) -> Vec<PathBuf> {
    fs::read_dir(root.join(".vero-cache/v1/artifacts"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .collect()
}

const OLD: SystemTime = SystemTime::UNIX_EPOCH;

fn age(path: &Path) {
    fs::File::open(path).unwrap().set_modified(OLD).unwrap();
}

fn mtime(path: &Path) -> SystemTime {
    path.metadata().unwrap().modified().unwrap()
}

fn record(path: &Path) -> Value {
    serde_json::from_slice::<Value>(&fs::read(path).unwrap()).unwrap()["data"].clone()
}

fn lib_summary(record: &Value) -> &Value {
    let packages = record["public_summaries"].as_object().unwrap();
    assert_eq!(packages.len(), 1);
    packages.values().next().unwrap()
}

#[test]
fn test_harness_reuses_code_but_reruns_the_selected_cases() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let (lib, app) = pair(
        temp.path(),
        "pub fn expected() -> Str { return \"one\" }\n",
        "fn main() {}\n",
    );
    let suite = r#"
import lib.expected
import std.fs
import std.io.IoError

test "read fixture" -> ! IoError {
    let input = fs.read("data")?
    assert(input.str() == expected())
}
test "other case" { assert(true) }
"#;
    let file = write(&app, "src/input_test.vro", suite);
    let data = write(&app, "data", "one");
    let run = |filter| vero(&app, &["test", "--filter", filter]);
    success(run("read fixture"));
    let entries = artifacts(&app);
    assert_eq!(entries.len(), 1);
    let record = entries[0].join("build.json");
    age(&record);
    age(&entries[0]);

    // Same dispatch table, different filter and output format. The new input
    // must be observed even though no source changed.
    fs::write(&data, "two").unwrap();
    let failed = vero(
        &app,
        &["test", "--filter", "fixture", "--message-format", "json"],
    );
    assert_eq!(failed.status.code(), Some(1));
    let events = String::from_utf8(failed.stdout).unwrap();
    assert!(events.contains("\"trapped\":1"), "{events}");
    assert_eq!(mtime(&record), OLD);
    assert_ne!(mtime(&entries[0]), OLD);
    assert_eq!(artifacts(&app), entries);

    // A bad artifact must not be executed. A bypass must leave it untouched.
    let executable = entries[0].join("executable");
    fs::write(&executable, b"incomplete").unwrap();
    fs::write(&data, "one").unwrap();
    success(vero(&app, &["test", "--filter", "fixture", "--no-cache"]));
    assert_eq!(fs::read(&executable).unwrap(), b"incomplete");
    success(run("fixture"));
    assert_ne!(mtime(&record), OLD);
    fs::write(&data, "two").unwrap();

    // A different single-case harness also dispatches ordinal zero.
    success(run("other case"));
    assert_eq!(artifacts(&app).len(), 2);
    fs::write(lib, "pub fn expected() -> Str { return \"two\" }\n").unwrap();
    success(run("fixture"));
    assert_eq!(artifacts(&app).len(), 3);
    fs::write(file, suite.replace("== expected()", "!= expected()")).unwrap();
    assert_eq!(run("fixture").status.code(), Some(1));
    assert_eq!(artifacts(&app).len(), 4);
}

#[test]
fn bundled_source_resolves_through_facades_and_preserves_cache_reuse() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let lib_source = r#"
import std as bundled
pub import .inner.*
pub fn label(p: Str) -> Str? from p { return bundled.path.stem(p) }
"#;
    let (lib, app) = pair(
        temp.path(),
        lib_source,
        r#"
import lib.{label, lexical}
fn main() -> i64 {
    assert(lexical.is_absolute("/file"))
    let name = label("some/file.txt") ?? ""
    return name.len().widen.[i64]()
}
"#,
    );
    write(
        temp.path(),
        "lib/src/inner/lib.vro",
        "pub import std.path as lexical\n",
    );
    let api = vero(&temp.path().join("lib"), &["inspect", "--api"]);
    let stdout = api.stdout.clone();
    success(api);
    let artifact: Value = serde_json::from_slice(&stdout).unwrap();
    assert!(
        artifact["module_exports"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m[0] == "lexical" && m[2] == "path")
    );

    // A file in the worktree cannot override the compiler-owned module.
    #[cfg(unix)]
    write(&app, "<std>/path.vro", "not valid Vero source");
    success(vero(&app, &["check"]));
    let cache = cache_dir(&app);
    let check = cache.join("check.json");
    let deps = record(&cache.join("dependencies.json"));
    assert!(record(&check).get("guard").is_none() && deps.get("guard").is_none());
    assert_eq!(lib_summary(&deps)["modules"].as_object().unwrap().len(), 2);
    assert_eq!(
        record(&check)["dependency_modules"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    age(&check);
    success(vero(&app, &["check"]));
    assert_eq!(mtime(&check), OLD);
    let run = || vero(&app, &["run"]).status.code();
    assert_eq!(run(), Some(4));
    age(&check);
    fs::write(&lib, lib_source.replace("path.stem", "path.file_name")).unwrap();
    success(vero(&app, &["check"]));
    assert_eq!(
        mtime(&check),
        OLD,
        "bundled module disabled dependency check reuse"
    );
    assert_eq!(
        run(),
        Some(8),
        "native build did not reflect the dependency body edit"
    );

    write(
        &app,
        "src/main.vro",
        "import std.path.component_start\nfn main() {}\n",
    );
    let failed = vero(&app, &["check", "--message-format", "json"]);
    assert!(!failed.status.success());
    let diagnostic: Value = serde_json::from_slice(&failed.stderr).unwrap();
    let message = diagnostic["message"].as_str().unwrap();
    assert!(
        message.contains("component_start") && message.contains("private"),
        "{diagnostic}"
    );
}

#[test]
fn native_reuse_follows_the_resolved_imports_not_the_package_inventory() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let (lib, app) = pair(
        temp.path(),
        "pub fn value() -> i64 { return 17 }",
        "fn main() -> i64 { import lib.value; return value() }",
    );
    let sibling = write(
        &app,
        "src/tools/lib.vro",
        "pub fn count() -> i64 { return 1 }",
    );
    let other = write(
        temp.path(),
        "lib/src/other/lib.vro",
        "pub fn value() -> i64 { return 29 }",
    );
    let run = || vero(&app, &["run"]);
    let initial = run();
    assert_eq!(initial.status.code(), Some(17), "{initial:?}");
    let entries = artifacts(&app);
    let record = entries[0].join("build.json");
    age(&record);

    fs::write(sibling, "pub fn count() -> i64 { return 2 }").unwrap();
    fs::write(other, "pub fn value() -> i64 { return 31 }").unwrap();
    success(vero(&app, &["build", "-o", "restored"]));
    assert_eq!(
        Command::new(app.join("restored")).status().unwrap().code(),
        Some(17)
    );
    assert_eq!(artifacts(&app), entries);
    assert_eq!(mtime(&record), OLD);

    // A newly loaded module matters even when the caller's local import stays put.
    fs::write(lib, "pub import .other.value").unwrap();
    assert_eq!(run().status.code(), Some(31));
    let added = write(&app, "src/extra.vro", "fn broken() -> i64 { return false }");
    let stale = run();
    let fresh = vero(&app, &["run", "--no-cache"]);
    assert!(!fresh.status.success());
    assert!(String::from_utf8_lossy(&fresh.stderr).contains("extra.vro"));
    assert_eq!(stale.stderr, fresh.stderr);
    fs::remove_file(added).unwrap();
    assert_eq!(run().status.code(), Some(31));
}

#[test]
fn equivalent_lowering_reuses_one_binary_but_checks_every_edit() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let library = "pub fn value() -> i64 { return 17 }\nfn unused() -> i64 { return 23 }\n";
    let (lib, app) = pair(
        temp.path(),
        library,
        "import lib.value\nfn main() -> i64 { return value() }",
    );
    let run = || vero(&app, &["run"]);
    assert_eq!(run().status.code(), Some(17));
    let entries = artifacts(&app);
    let cached = entries[0].join("executable");
    let check = cache_dir(&app).join("check.json");
    age(&cached);
    age(&check);

    fs::write(&lib, library.replace("23", "29")).unwrap();
    success(vero(&app, &["build", "-o", "out"]));
    assert_ne!(mtime(&check), OLD, "edited source skipped checking");
    assert_eq!(artifacts(&app), entries);
    assert_eq!(mtime(&cached), OLD, "binary was republished");
    assert_eq!(
        fs::read(&cached).unwrap(),
        fs::read(app.join("out")).unwrap()
    );
    age(&check);
    assert_eq!(run().status.code(), Some(17));
    assert_eq!(mtime(&check), OLD, "repeat build missed the source key");

    fs::write(&lib, library.replace("23", "false")).unwrap();
    let invalid = run();
    assert_eq!(invalid.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("lib.vro"));
    assert_eq!(invalid.stderr, vero(&app, &["run", "--no-cache"]).stderr);

    fs::write(&cached, b"incomplete").unwrap();
    fs::write(&lib, library.replace("23", "31")).unwrap();
    assert_eq!(run().status.code(), Some(17));
    assert_eq!(artifacts(&app), entries);
    assert_ne!(fs::read(&cached).unwrap(), b"incomplete");
}

#[test]
fn native_reuse_preserves_trap_locations_after_line_edits() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let body = "pub fn value(n: i64) -> i64 { return 10 / n }";
    let (lib, app) = pair(
        temp.path(),
        body,
        "import lib.value\nfn main() -> i64 { return value(0) }",
    );
    for line in 1..=2 {
        fs::write(&lib, format!("{}{body}", "\n".repeat(line - 1))).unwrap();
        let out = vero(&app, &["run"]);
        assert!(!out.status.success());
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(error.contains("trap: division by zero"), "{error}");
        assert!(error.contains(&format!("lib.vro:{line}:")), "{error}");
    }
}

#[test]
fn split_line_and_column_edits_rebuild_only_glue_and_report_fresh_traps() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let (lib, app) = pair(
        temp.path(),
        "",
        "import lib.{value, other}\nimport std.env.args\nfn main() -> i64 {\n    if args().len() == 0 { return value(0) }\n    return other(0)\n}",
    );
    // The two functions start with identical coordinates in the same unit.
    // Moving only one must not change the slots used by the other.
    fs::write(
        lib.with_file_name("other.vro"),
        "pub fn other(n: i64) -> i64 { return (n + 10) / n }",
    )
    .unwrap();
    for (line, spaces) in [(1, 0), (4, 0), (4, 7)] {
        let source = format!(
            "{}pub fn value(n: i64) -> i64 {{ return {}(n + 10) / n }}",
            "\n".repeat(line - 1),
            " ".repeat(spaces)
        );
        fs::write(&lib, &source).unwrap();
        let build = vero(
            &app,
            &[
                "build",
                "--opt",
                "0",
                "-o",
                "cached",
                "--timings",
                "--message-format",
                "json",
            ],
        );
        assert!(build.status.success(), "{build:?}");
        let t: Value = serde_json::from_slice(&build.stderr).unwrap();
        assert!(t["total_cgus"].as_u64().unwrap() >= 3);
        if line != 1 {
            assert_eq!(t["changed_cgus"], 1, "{t}");
            assert_eq!(t["cgu_cache_hits"].as_u64().unwrap() + 1, t["total_cgus"]);
        }
        success(vero(
            &app,
            &["build", "--opt", "0", "-o", "fresh", "--no-cache"],
        ));
        for (arg, origin) in [
            (None, format!("lib.vro:{line}:{}", 38 + spaces)),
            (Some("other"), "other.vro:1:38".to_owned()),
        ] {
            let run = |name| Command::new(app.join(name)).args(arg).output().unwrap();
            let cached = run("cached");
            let fresh = run("fresh");
            assert!(!cached.status.success());
            assert_eq!(cached.status, fresh.status);
            assert_eq!(cached.stderr, fresh.stderr);
            let error = String::from_utf8_lossy(&cached.stderr);
            assert!(
                error
                    .trim_end()
                    .ends_with(&format!("{origin}: trap: division by zero")),
                "{error}"
            );
        }
    }
}

#[test]
fn dependency_body_rechecks_only_dependency_and_rebuilds_native_output() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let lib_v1 = "fn hidden() -> i64 { return 17 }\npub fn value() -> i64 { return hidden() }\n";
    let (lib, app) = pair(
        temp.path(),
        lib_v1,
        "import lib.{value}\nfn main() -> i64 { return value() }\n",
    );
    let check = || success(vero(&app, &["check"]));
    check();
    let dir = cache_dir(&app);
    let check_record = dir.join("check.json");
    let deps_record = dir.join("dependencies.json");
    let original = record(&check_record);
    let deps = record(&deps_record);
    let summary = lib_summary(&deps).clone();
    assert_eq!(summary["hash"].as_str().unwrap().len(), 64);
    let api = vero(lib.parent().unwrap(), &["inspect", "--api"]);
    assert!(api.status.success());
    let module_hash = vero::util::sha256_hex(api.stdout.strip_suffix(b"\n").unwrap());
    assert_eq!(
        summary["modules"].as_object().unwrap().values().next(),
        Some(&json!(module_hash))
    );

    age(&check_record);
    check();
    assert_eq!(
        mtime(&check_record),
        OLD,
        "warm check rewrote the success record"
    );

    let build = |out: &str| success(vero(&app, &["build", "-o", out]));
    let exit_code = |out: &str| Command::new(app.join(out)).status().unwrap().code();
    build("first");
    assert_eq!(exit_code("first"), Some(17));
    let first_artifact = artifacts(&app).pop().unwrap();
    let native_record = first_artifact.join("build.json");
    age(&native_record);
    build("restored");
    assert_eq!(exit_code("restored"), Some(17));
    assert_eq!(mtime(&native_record), OLD, "native cache miss");

    age(&check_record);
    let lib_v2 = lib_v1.replace("{ return 17 }", "{\n    return 29\n}");
    fs::write(&lib, &lib_v2).unwrap();
    check();
    assert_eq!(
        mtime(&check_record),
        OLD,
        "a private body edit rechecked the app"
    );
    assert_eq!(record(&check_record), original);
    let rechecked = record(&deps_record);
    assert_ne!(rechecked["sources"], deps["sources"]);
    assert_eq!(lib_summary(&rechecked), &summary);
    age(&deps_record);
    check();
    assert_eq!(mtime(&deps_record), OLD, "warm dependency artifact missed");
    // Undo uses the original check; redo uses the dependency-only recheck.
    fs::write(&lib, lib_v1).unwrap();
    check();
    assert_eq!(mtime(&check_record), OLD, "undo rechecked the caller");
    fs::write(&lib, &lib_v2).unwrap();
    check();
    assert_eq!(mtime(&deps_record), OLD, "redo rechecked the dependency");
    build("updated");
    assert_eq!(exit_code("updated"), Some(29));
    let current = artifacts(&app);
    assert_eq!(current.len(), 2);
    let updated = current
        .iter()
        .find(|path| **path != first_artifact)
        .unwrap();
    fs::write(updated.join("executable"), b"not an executable").unwrap();
    build("repaired");
    assert_eq!(exit_code("repaired"), Some(29));

    fs::write(&check_record, "partially written JSON").unwrap();
    check();
    assert!(record(&check_record)["key"].is_string());

    fs::write(
        &lib,
        lib_v1.replace(
            "pub fn value() -> i64 { return hidden() }",
            "pub fn value() -> bool { return hidden() == 17 }",
        ),
    )
    .unwrap();
    let rejected = vero(&app, &["check", "--message-format", "json"]);
    assert!(!rejected.status.success());
    let diagnostic: Value = serde_json::from_slice(&rejected.stderr).unwrap();
    assert_eq!(diagnostic["code"], "V1010");
    assert_eq!(diagnostic["message"], "expected i64, found bool");
    assert_ne!(lib_summary(&record(&deps_record))["hash"], summary["hash"]);
    let rejected = vero(&app, &["build", "-o", "updated"]);
    assert!(!rejected.status.success());
    assert_eq!(
        exit_code("updated"),
        Some(29),
        "failed build replaced output"
    );
    age(&check_record);
    fs::write(&lib, lib_v2).unwrap();
    check();
    assert_eq!(mtime(&check_record), OLD, "repair rechecked the caller");
}

#[path = "support/specimen.rs"]
mod specimen;

fn copy_kv_server(root: &Path) {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/specimens/kv-server");
    specimen::copy_dir(&source, root);
}

#[test]
fn kv_server_reuses_linked_artifacts_and_invalidates_transitive_changes() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    copy_kv_server(root);
    let server = root.join("server");
    let execute = |path: &Path| Command::new(path).output().unwrap();
    let build = || success(vero(root, &["build", "--manifest", "server/vero.toml"]));
    let run = || vero(root, &["run", "--manifest", "server/vero.toml"]);
    let default = server.join("build/bin/server");
    let custom = root.join("nested/custom");

    success(run()); // A cold run must publish something a build can restore.
    let first = artifacts(&server);
    assert_eq!(first.len(), 1);
    let record = first[0].join("build.json");
    let check_record = cache_dir(&server).join("check.json");
    age(&record);
    age(&check_record);
    build();
    success(execute(&default));
    // Replace the output path, not the inode of an executable that can still
    // be mapped by a terminating worker on Linux.
    let stale = default.with_extension("stale");
    fs::write(&stale, b"old output").unwrap();
    fs::rename(stale, &default).unwrap();
    build();
    success(execute(&default));
    success(vero(
        root,
        &[
            "build",
            "--manifest",
            "server/vero.toml",
            "-o",
            "nested/custom",
        ],
    ));
    success(execute(&custom));
    success(run());
    assert_eq!(
        mtime(&record),
        OLD,
        "native build or run republished the artifact"
    );
    assert_eq!(
        mtime(&check_record),
        OLD,
        "warm native route entered the checker"
    );
    assert_eq!(artifacts(&server), first);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in [&default, &custom, &first[0].join("executable")] {
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o755);
        }
    }

    let codec = root.join("storage/src/codec.vro");
    let source = fs::read_to_string(&codec).unwrap();
    let edited = source.replacen(
        "if key.is_empty() {",
        "if key == \"city\" or key.is_empty() {",
        1,
    );
    assert_ne!(source, edited);
    fs::write(&codec, edited).unwrap();
    build();
    assert_eq!(artifacts(&server).len(), 2);
    let updated = execute(&default);
    assert_eq!(updated.status.code(), Some(1), "{updated:?}");
    assert!(
        String::from_utf8_lossy(&updated.stderr).contains("UnexpectedReply"),
        "{updated:?}"
    );
    success(execute(&custom));

    // A transitive link-list change must enter the linker instead of returning
    // either prior executable (and a link failure must not replace the output).
    let checksum = root.join("checksum/vero.toml");
    let manifest = fs::read_to_string(&checksum).unwrap();
    fs::write(
        &checksum,
        manifest.replace("\"z\"", "\"vero_cache_missing_library\""),
    )
    .unwrap();
    let rejected = vero(root, &["build", "--manifest", "server/vero.toml"]);
    assert!(!rejected.status.success());
    let stderr = String::from_utf8_lossy(&rejected.stderr);
    assert!(
        stderr.contains("native linker failed") && stderr.contains("vero_cache_missing_library"),
        "{stderr}"
    );
    assert_eq!(artifacts(&server).len(), 2);
    assert_eq!(execute(&default).stderr, updated.stderr);
}

#[test]
#[cfg(unix)]
fn no_cache_bypasses_check_and_build_caches() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    write(root, "main.vro", "fn main() -> i64 { return 42 }\n");
    let build = |args: &[&str]| {
        let mut command = cli(root, &["build", "main.vro", "-o", "app"]);
        command.args(args);
        command
    };
    success(build(&[]).output().unwrap());
    let entries = artifacts(root);
    assert_eq!(entries.len(), 1);
    let native_record = entries[0].join("build.json");
    age(&native_record);
    // Both bypass forms must ignore the native artifact
    // and leave the existing check and native records untouched.
    let check_record = cache_dir(root).join("check.json");
    fs::write(&check_record, "partially written JSON").unwrap();
    for (flag, env) in [(&[][..], Some("1")), (&["--no-cache"][..], None)] {
        let bypass = |command: &mut Command| {
            if let Some(value) = env {
                command.env("VERO_NO_CACHE", value);
            }
            success(command.output().unwrap());
        };
        bypass(cli(root, &["check", "main.vro"]).args(flag));
        assert_eq!(
            fs::read_to_string(&check_record).unwrap(),
            "partially written JSON"
        );
        bypass(&mut build(flag));
        assert_eq!(
            Command::new(root.join("app")).status().unwrap().code(),
            Some(42)
        );
        assert_eq!(
            fs::read_to_string(&check_record).unwrap(),
            "partially written JSON"
        );
        assert_eq!(mtime(&native_record), OLD);
        assert_eq!(artifacts(root), entries);
    }
}

#[test]
fn native_artifacts_evict_the_least_recently_used_entry() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    let source = write(root, "lib.vro", "pub fn value() -> i64 { return 0 }\n");
    let mut entries = Vec::new();
    let program = |n| format!("pub fn value() -> i64 {{ return {n} }}\n");
    let build = || success(vero(root, &["build", "lib.vro", "-o", "out.a"]));
    for n in 0..8 {
        fs::write(&source, program(n)).unwrap();
        build();
        let current = artifacts(root);
        assert_eq!(current.len(), n + 1);
        let next = current
            .into_iter()
            .find(|entry| !entries.contains(entry))
            .unwrap();
        fs::File::open(&next)
            .unwrap()
            .set_modified(OLD + Duration::from_secs(n as u64))
            .unwrap();
        entries.push(next);
    }
    fs::write(&source, program(0)).unwrap();
    let record = entries[0].join("build.json");
    age(&record);
    fs::remove_file(root.join("out.a")).unwrap();
    build();
    assert_eq!(mtime(&record), OLD, "library cache miss");
    assert_eq!(
        fs::read(root.join("out.a")).unwrap(),
        fs::read(entries[0].join("library.a")).unwrap()
    );
    assert!(
        mtime(&entries[0]) > OLD,
        "cache hit did not refresh recency"
    );
    let archive = entries[0].join("library.a");
    age(&archive);
    fs::write(&source, format!("{}# revised documentation\n", program(0))).unwrap();
    fs::remove_file(root.join("out.a")).unwrap();
    build();
    assert_eq!(mtime(&archive), OLD);
    assert_eq!(
        fs::read(root.join("out.a")).unwrap(),
        fs::read(archive).unwrap()
    );

    let rejected = vero(root, &["run", "lib.vro"]);
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("run requires an executable"));

    for n in 8..10 {
        fs::write(&source, program(n)).unwrap();
        build();
        assert_eq!(artifacts(root).len(), 8);
        assert!(!entries[n - 7].exists());
        assert!(entries[0].exists(), "recently used artifact evicted");
    }
}

#[test]
fn changed_backing_and_inferred_suspension_invalidate_cached_callers() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let from_left = "pub fn choose(left: Str, right: Str) -> Str from left { return left }\n";
    let (lib, app) = pair(
        temp.path(),
        from_left,
        r#"import lib.{choose}
fn select(src: Str) -> Str from src {
    let local = text("local") catch _ => trap()
    return choose(src, local.str())
}
"#,
    );
    success(vero(&app, &["check"]));
    let deps = cache_dir(&app).join("dependencies.json");
    let before = record(&deps);
    fs::write(
        &lib,
        from_left.replace("from left { return left }", "from right { return right }"),
    )
    .unwrap();
    let rejected = vero(&app, &["check", "--message-format", "json"]);
    assert!(!rejected.status.success());
    let diagnostic: Value = serde_json::from_slice(&rejected.stderr).unwrap();
    assert_eq!(diagnostic["code"], "V1005", "{diagnostic}");
    assert_ne!(
        lib_summary(&record(&deps))["hash"],
        lib_summary(&before)["hash"]
    );

    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let synchronous =
        "import std.time.{sleep, Duration}\nfn hidden() {}\npub fn touch() { hidden() }\n";
    let (lib, app) = pair(
        temp.path(),
        synchronous,
        "import lib.{touch}\nstruct Item { value: int }\nimpl Drop for Item { fn drop(mut self) { touch() } }\n",
    );
    success(vero(&app, &["check"]));
    let deps = cache_dir(&app).join("dependencies.json");
    let before = record(&deps);
    fs::write(
        &lib,
        synchronous.replace(
            "hidden() {}",
            "hidden() { sleep(Duration.ns(0)) catch _ => {} }",
        ),
    )
    .unwrap();
    let rejected = vero(&app, &["check", "--message-format", "json"]);
    assert!(!rejected.status.success());
    let diagnostic: Value = serde_json::from_slice(&rejected.stderr).unwrap();
    assert_eq!(diagnostic["code"], "V1010");
    assert!(
        diagnostic["message"]
            .as_str()
            .unwrap()
            .contains("must be non-suspending"),
        "{diagnostic}"
    );
    assert_ne!(
        lib_summary(&record(&deps))["hash"],
        lib_summary(&before)["hash"]
    );
}

#[test]
fn cached_cursor_loops_recheck_a_changed_step_interface() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let library = r#"pub struct Counter { pos: int }
impl Cursor[int] for Counter {
    fn next(mut self) -> int? {
        self.pos += 1
        return Some(self.pos)
    }
}
"#;
    let (lib, app) = pair(
        temp.path(),
        library,
        r#"import lib.Counter
fn produce(mut c: Counter) -> int {
    for n in mut c { return n }
    return 0
}
"#,
    );
    success(vero(&app, &["check"]));
    fs::write(
        &lib,
        library
            .replace("Cursor[int]", "Cursor[bool]")
            .replace("int?", "bool?")
            .replace("Some(self.pos)", "Some(self.pos > 0)"),
    )
    .unwrap();
    for args in [
        &["check", "--message-format", "json"][..],
        &["check", "--message-format", "json", "--no-cache"][..],
    ] {
        let rejected = vero(&app, args);
        assert!(!rejected.status.success(), "accepted: {args:?}");
        let diag: Value = serde_json::from_slice(&rejected.stderr).unwrap();
        assert_eq!(diag["primary"]["line"], 3, "{diag}");
        assert!(diag["message"].as_str().unwrap().contains("int"), "{diag}");
    }
    fs::write(&lib, library).unwrap();
    success(vero(&app, &["check"]));
}

#[path = "incremental_lsp/calls.rs"]
mod calls;

#[path = "incremental_lsp/project.rs"]
mod project;

#[path = "incremental_lsp/edit_latency.rs"]
mod edit_latency;

fn column(line: &str, token: &str) -> usize {
    line[..line.find(token).unwrap()].encode_utf16().count()
}

#[test]
fn rename_edits_only_exact_local_identifiers_in_the_open_revision() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let file = write(temp.path(), "rename.vro", "fn main() {}\n");
    let uri = uri(&file);
    let mut client = Client::launch(temp.path());
    let line = "fn main(){ let note=\"😀 value\"; let value=1; assert(value==value) }";
    let text = format!("fn other(value:int)->int {{ return value }}\r\n{line}\r\n");
    client.open(&uri, &text);
    assert_eq!(client.diagnostics(&uri)["diagnostics"], json!([]));
    let decl = column(line, "value=1");
    let usage = column(line, "value==");
    let last = column(line, "value)");
    for col in [decl, usage, last] {
        let mut pos = at(&uri, 1, col + 1);
        assert_eq!(
            client.request("textDocument/prepareRename", pos.clone()),
            range(1, col, col + 5)
        );
        pos["newName"] = json!("count");
        let edits = [decl, usage, last]
            .map(|start| json!({"range":range(1,start,start+5),"newText":"count"}));
        assert_eq!(
            client.request("textDocument/rename", pos),
            json!({"changes":{(uri.clone()):edits}})
        );
    }
    for name in ["note", "assert", "let", "_", "None", "i64", "not valid"] {
        let mut pos = at(&uri, 1, usage);
        pos["newName"] = json!(name);
        assert!(
            client.request("textDocument/rename", pos).is_null(),
            "{name}"
        );
    }
    // Rename the module function, but not its parameter or text in a string.
    assert_eq!(
        client.request("textDocument/prepareRename", at(&uri, 0, 4)),
        range(0, 3, 8)
    );
    for pos in [
        at(&uri, 0, 1),
        at(&uri, 0, 10),
        at(&uri, 1, column(line, "value\"")),
    ] {
        assert!(client.request("textDocument/prepareRename", pos).is_null());
    }
    let changed = "fn main(){ var n=1; n=2; if true { let inner=3; assert(n<inner) } }";
    client.change(&uri, 2, changed);
    assert_eq!(client.diagnostics(&uri)["diagnostics"], json!([]));
    let mut pos = at(&uri, 0, column(changed, "n=1"));
    pos["newName"] = json!("inner");
    assert!(client.request("textDocument/rename", pos.clone()).is_null());
    pos["newName"] = json!("next");
    let edits = client.request("textDocument/rename", pos);
    assert_eq!(edits["changes"][&uri].as_array().unwrap().len(), 3);
    client.finish();
}

#[test]
fn result_diagnostics_agree_after_edits_and_fresh_checks() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    write(root, "vero.toml", "[package]\nname='repair'\nentry='src'\n");
    write(
        root,
        "src/api/lib.vro",
        "pub enum BatchError[E] { Input(E), Other(int) }\n",
    );
    let broken = r#"import .api.BatchError
fn wrap[E](take step: Result[int, E]) -> int ! BatchError[E] {
    return (take step).map_err(.Input)?
}
fn main() {}
"#;
    let file = write(root, "src/main.vro", broken);
    let uri = uri(&file);
    let check = |text: &str| {
        fs::write(&file, text).unwrap();
        let out = vero(root, &["check", "--message-format", "json"]);
        let fresh = vero(root, &["check", "--message-format", "json", "--no-cache"]);
        assert_eq!(out.status, fresh.status);
        assert_eq!(out.stderr, fresh.stderr);
        if out.stderr.is_empty() {
            success(out);
            return Value::Null;
        }
        let report: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(
            out.status.success(),
            report["class"] == "warning",
            "{report}"
        );
        report
    };
    let error = check(broken);
    assert_eq!(error["code"], "V1010", "{error}");
    let hint = error["hint"].as_str().unwrap();
    assert!(hint.contains("`?` checks propagation"), "{hint}");
    let human = vero(root, &["check"]);
    assert!(String::from_utf8_lossy(&human.stderr).contains(hint));
    let repair = hint.split('`').nth(3).unwrap();
    assert_eq!(repair, "BatchError.[E].Input");
    let fixed = broken.replace(".Input", repair);
    let stored = broken.replace(
        "return (take step).map_err(.Input)?",
        "let mapped: Result[int, BatchError[E]] = (take step).map_err(.Input)\n    return (take mapped)?",
    );
    for valid in [&fixed, &stored] {
        assert_eq!(check(valid), Value::Null);
    }
    let qualified = broken
        .replace("import .api.BatchError", "import .api")
        .replace("BatchError[E]", "api.BatchError[E]");
    assert!(
        check(&qualified)["hint"]
            .as_str()
            .unwrap()
            .contains("api.BatchError.[E].Input")
    );
    assert_eq!(
        check(&qualified.replace(".Input", "api.BatchError.[E].Input")),
        Value::Null
    );
    for invalid in [
        broken.replace(
            "return (take step)",
            "let BatchError = 0; return (take step)",
        ),
        broken.replace(".Input", ".Other"),
        broken.replace("BatchError[E]", "ParseIntError"),
        "fn main() { let _ = int.parse(\"1\").map_err(.Input)? }".to_owned(),
    ] {
        let report = check(&invalid);
        assert_eq!(report["code"], "V1010", "{report}");
        let hint = report["hint"].as_str().unwrap();
        assert!(
            hint.contains("generic arguments") && hint.contains("typed Result"),
            "{hint}"
        );
        assert!(!hint.contains("BatchError"), "{hint}");
    }
    let unread = fixed.replace(
        "fn main() {}",
        "fn main() { let pending = int.parse(\"1\") }",
    );
    let warning = check(&unread);
    assert_eq!(warning["code"], "V1012");
    let mut client = Client::launch(root);
    client.open(&uri, &unread);
    let initial = client.diagnostics(&uri)["diagnostics"].clone();
    assert_eq!(initial[0]["severity"], 2, "{initial}");
    assert_eq!(initial[0]["message"], warning["message"]);
    assert_eq!(initial[0]["data"]["hint"], warning["hint"]);
    assert_eq!(initial[0]["range"], range(4, 16, 23));
    assert_eq!(
        initial[0]["relatedInformation"][0]["location"]["range"],
        range(4, 26, 40)
    );
    client.change(&uri, 2, broken);
    let edited = client.diagnostics(&uri)["diagnostics"].clone();
    assert_eq!(edited[0]["severity"], 1);
    assert_eq!(edited[0]["data"]["hint"], error["hint"]);
    assert_eq!(edited[0]["range"], range(2, 31, 37));
    client.change(&uri, 3, &fixed);
    assert_eq!(client.diagnostics(&uri)["diagnostics"], json!([]));
    client.change(&uri, 4, &unread);
    assert_eq!(client.diagnostics(&uri)["diagnostics"], initial);
    client.finish();
    let mut fresh = Client::launch(root);
    fresh.open(&uri, broken);
    assert_eq!(fresh.diagnostics(&uri)["diagnostics"], edited);
    fresh.finish();
}

#[test]
fn stdio_lsp_queries_and_live_utf16_diagnostics() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let text = concat!(
        "const BASE:i64=1\r\n",
        "struct Item { value: i64 }\r\n",
        "impl Item { fn get(self)->i64{ return self.value } }\r\n",
        "enum Choice { Alpha }\r\n",
        "trait Read { fn get(self) -> i64 }\r\n",
        "fn add(n:i64)->i64{return n+1}\r\n",
        "fn main(){ let note=\"😀\"; let value=add(BASE); assert(value==2) }\r\n",
        "test \"smoke\" { assert(add(BASE)==2) }\r\n",
    );
    let file = write(temp.path(), "editor #1.vro", text);
    let uri = uri(&file);
    let mut client = Client::launch(temp.path());
    client.open(&uri, text);
    assert_eq!(client.diagnostics(&uri)["diagnostics"], json!([]));
    let line = text.lines().nth(6).unwrap();
    let add = at(&uri, 6, column(line, "add(BASE)"));
    let hover = client.request("textDocument/hover", add.clone());
    assert!(
        hover["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("fn add(n: i64) -> i64"),
        "{hover}"
    );
    assert!(
        hover["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("may_suspend: false")
    );
    let definition = client.request("textDocument/definition", add);
    assert_eq!(definition, json!({"uri": uri, "range": range(5, 3, 6)}));
    let local = client.request(
        "textDocument/definition",
        at(&uri, 6, column(line, "value==2")),
    );
    let local_start = column(line, "value=add");
    assert_eq!(
        local,
        json!({"uri": uri, "range": range(6, local_start, local_start + 5)})
    );
    let base = client.request("textDocument/definition", at(&uri, 6, column(line, "BASE")));
    assert_eq!(base["range"], range(0, 6, 10));

    let document = json!({"textDocument": {"uri": uri}});
    let symbols = client.request("textDocument/documentSymbol", document.clone());
    let names: Vec<_> = symbols
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "BASE",
            "Item",
            "impl Item",
            "get",
            "Choice",
            "Read",
            "get",
            "add",
            "main",
            "smoke"
        ]
    );
    assert_eq!(symbols[3]["selectionRange"], range(2, 15, 18));
    assert_eq!(symbols[6]["selectionRange"], range(4, 16, 19));
    assert_eq!(symbols[7]["selectionRange"], range(5, 3, 6));
    let edits = client.request("textDocument/formatting", document.clone());
    let canonical = vero::syntax::format(text, vero::diag::FileId(0)).unwrap();
    assert_eq!(
        edits,
        json!([{"range": {"start": {"line": 0, "character": 0}, "end": {"line": 8, "character": 0}}, "newText": canonical}])
    );
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        text,
        "formatting edited the disk"
    );

    let invalid = text.replacen("add(BASE);", "add(true);", 1);
    client.change(&uri, 2, &invalid);
    let params = client.diagnostics(&uri);
    assert_eq!(params["version"], 2);
    let error = &params["diagnostics"][0];
    assert_eq!(error["code"], "V1010");
    assert_eq!(error["message"], "expected i64, found bool");
    let start = column(invalid.lines().nth(6).unwrap(), "true");
    assert_eq!(error["range"], range(6, start, start + 4));

    let moved = "struct Item { value: int }\nfn consume(take item: Item) -> int { return item.value }\nfn main() {\n    let item = Item { value: 1 }\n    consume(take item)\n    assert(item.value == 1)\n}\n";
    client.change(&uri, 3, moved);
    let error = &client.diagnostics(&uri)["diagnostics"][0];
    assert_eq!(error["code"], "V1001");
    assert_eq!(error["range"]["start"], json!({"line": 5, "character": 11}));
    let cause = &error["relatedInformation"][0];
    assert_eq!(cause["location"]["uri"], uri);
    assert_eq!(cause["location"]["range"]["start"]["line"], 4);
    assert!(cause["message"].is_string());
    client.notify(
        "textDocument/didSave",
        json!({"textDocument": {"uri": uri}, "text": canonical}),
    );
    assert_eq!(client.diagnostics(&uri)["diagnostics"], json!([]));
    client.close(&uri);
    assert_eq!(client.diagnostics(&uri)["diagnostics"], json!([]));
    client.finish();
}

#[test]
fn removing_an_import_clears_the_unopened_dependency_report() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'editor'\nentry = 'src'\n",
    );
    let main = "import .helper.fetch\nfn main() { fetch() }\n";
    let main_uri = uri(&write(root, "src/main.vro", main));
    let helper_uri = uri(&write(
        root,
        "src/helper/lib.vro",
        "pub fn fetch() { unknown() }\n",
    ));
    let mut client = Client::launch(root);
    client.open(&main_uri, main);
    assert_eq!(
        client.diagnostics(&helper_uri)["diagnostics"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    client.change(&main_uri, 2, "fn main() {}\n");
    assert_eq!(client.diagnostics(&main_uri)["version"], 2);
    assert_eq!(client.diagnostics(&helper_uri)["diagnostics"], json!([]));
}

#[test]
fn retained_map_values_keep_the_same_loan_after_helper_extraction() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'routes'\nentry = 'src'\n",
    );
    let helper = "import std.map.Key\npub fn save[K: Key](mut map: Map[K, Str] <= value label, key: K.Query, label: Str) { if let mut v = map.entry(key) { v = label } }\n";
    write(root, "src/routes/routes.vro", helper);
    let main = uri(&write(root, "src/main.vro", "fn main() {}\n"));
    let mut client = Client::launch(root);
    for (index, (setup, receiver)) in [
        ("var map = Map.[int, Str].new()", "map"),
        ("var maps = [Map.[int, Str].new()]", "maps[0]"),
        (
            "var maps = [Map.[int, Str].new()]; var rows = mut maps[..]",
            "rows[0]",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let imported = format!(
            r#"import .routes.save
fn main() {{
    var config = text("east")?
    {setup}
    {receiver}.insert(1, "old")?
    save(mut {receiver}, 1, config.str())
    config = text("west")?
    assert({receiver}.get(1) == Some("east"))
}}
"#
        );
        let local = imported.replace(
            &format!("save(mut {receiver}, 1, config.str())"),
            &format!("if let mut v = {receiver}.entry(1) {{ v = config.str() }}"),
        );
        let version = 1 + 3 * index as u64;
        if index == 0 {
            client.open(&main, &local);
        } else {
            client.change(&main, version, &local);
        }
        for extracted in [false, true] {
            if extracted {
                client.change(&main, version + 1, &imported);
            }
            let report = client.diagnostics(&main);
            let error = &report["diagnostics"][0];
            assert_eq!(error["range"]["start"]["line"], 6, "{report}");
            assert!(
                error["message"].as_str().unwrap().contains("live loan"),
                "{report}"
            );
            assert_eq!(
                error["relatedInformation"][0]["location"]["range"]["start"]["line"], 5,
                "{report}"
            );
        }
        let fixed = imported.replace("    config = text(\"west\")?\n", "");
        client.change(&main, version + 2, &fixed);
        assert_eq!(client.diagnostics(&main)["diagnostics"], json!([]));
    }
    client.finish();
}

#[test]
fn bare_import_tracks_missing_and_empty_parent_membership() {
    use vero::db::{CompilerHost, SelectionMode};
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path().canonicalize().unwrap();
    write(&root, "vero.toml", "[package]\nname = 'demo'\n");
    let caller = write(&root, "src/main.vro", "import child\nfn main() {}\n");
    let host = CompilerHost::default();
    let mut db = host.database(SelectionMode::Compile);
    assert!(db.verified_selection(&caller).checked.is_err());
    let leaf = write(&root, "src/child/nested/file.vro", "fn f() {}\n");
    db.notify_fs_change(std::slice::from_ref(&leaf));
    assert!(db.verified_selection(&caller).checked.is_ok());
    fs::remove_file(&leaf).unwrap();
    db.notify_fs_change(&[leaf]);
    assert!(db.verified_selection(&caller).checked.is_err());
}

#[test]
fn creating_a_missing_entry_refreshes_an_unrelated_open_module() {
    use vero::db::{CompilerHost, SelectionMode};
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path().canonicalize().unwrap();
    write(
        &root,
        "vero.toml",
        "[package]\nname = 'demo'\nentry = './src/bin'\n",
    );
    let caller = write(&root, "src/lib.vro", "fn helper() {}\n");
    let host = CompilerHost::default();
    let mut db = host.database(SelectionMode::Test);
    assert!(db.verified_selection(&caller).checked.is_err());
    let main = write(&root, "src/bin/main.vro", "fn main() {}\n");
    db.notify_fs_change(&[main]);
    assert!(db.verified_selection(&caller).checked.is_ok());
}

#[test]
fn listed_build_file_invalidates_valid_and_failed_graphs() {
    use vero::db::{CompilerHost, SelectionKey, SelectionMode};
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path().canonicalize().unwrap();
    write(
        &root,
        "vero.toml",
        "[package]\nname = 'demo'\n[build]\nfiles = ['src/other/code.generated.vro']\n",
    );
    let caller = write(&root, "src/app/main.vro", "fn main() {}\n");
    let listed = write(&root, "src/other/code.generated.vro", "fn f() {}\n");
    let host = CompilerHost::default();
    let mut db = host.database(SelectionMode::Compile);
    assert!(db.verified_selection(&caller).checked.is_ok());
    fs::remove_file(&listed).unwrap();
    db.notify_fs_change(std::slice::from_ref(&listed));
    assert!(db.verified_selection(&caller).checked.is_err());
    assert!(matches!(
        db.snapshot().key(&caller),
        Some(SelectionKey::InvalidTarget(_))
    ));
    fs::write(&listed, "fn f() {}\n").unwrap();
    db.notify_fs_change(&[listed]);
    assert!(db.verified_selection(&caller).checked.is_ok());
}

#[test]
fn strict_speculation_cannot_replace_live_proofs_or_publish_recovery() {
    use vero::db::{CompilerHost, SelectionMode};

    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let caller = "import lib.answer\nfn main() { assert(answer() == 7) }\n";
    let (lib, app) = pair(temp.path(), "pub fn answer() -> int { return 7 }\n", caller);
    let main = app.join("src/main.vro").canonicalize().unwrap();
    let lib = lib.canonicalize().unwrap();
    let host = CompilerHost::default();
    let mut db = host.database(SelectionMode::Test);
    db.set_overlay(main.clone(), caller.into(), Some(4));
    let revision = db.verified_selection(&main).revision;
    let mut speculative = db.overlays().clone();
    let broken = "import lib.answer\nfn main() { answer( }\n";
    speculative.insert(main.clone(), broken.into());
    let rejected = db.check_speculative(&main, &speculative);
    assert!(rejected.checked.is_err());
    assert!(rejected.recovery.is_empty());
    let snapshot = db.snapshot();
    assert_eq!(snapshot.source.revision, revision);
    assert_eq!(snapshot.source.version(&main), Some(4));
    assert_eq!(snapshot.source.overlays()[&main], caller);
    assert!(snapshot.get(&main).unwrap().checked.is_ok());

    db.set_overlay(main.clone(), broken.into(), Some(5));
    let recovering = db.verified_selection(&main);
    assert!(recovering.checked.is_err());
    assert!(!recovering.syntax_errors.is_empty());
    assert!(!recovering.recovery.is_empty());
    db.remove_overlay(&main);
    assert!(db.verified_selection(&main).checked.is_ok());
    fs::write(&lib, "pub fn answer() -> bool { return true }\n").unwrap();
    db.notify_fs_change(&[lib]);
    assert!(db.snapshot().get(&main).is_none());
    assert!(db.verified_selection(&main).checked.is_err());
}

#[test]
fn provider_edits_agree_across_disk_cache_and_versioned_overlays() {
    use vero::db::{CompilerHost, SelectionMode};

    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let provider = r#"pub trait Feed { fn next(mut self) -> Option[Result[Str, Str]] from self }
pub view struct Words { slot: Text, pub route: Str, pub key: Str }
impl Feed for Words {
    fn next(mut self) -> Option[Result[Str, Str]] from self {
        if self.key == "" { return Some(Ok(self.slot.str())) }
        return Some(Err(self.route))
    }
}
pub fn words(route: Str, key: Str) -> Words from (value route, value key)
    lends(next.Some.Err from value route) {
    return Words { slot: text("inline") catch _ => trap(), route, key }
}
"#;
    let safe = provider.replace("route, key }", "route, key: route }");
    let caller = "import lib.Words\nfn corrupt(mut q: Words) { q.route = q.key }\nfn main() {}\n";
    let (lib, app) = pair(temp.path(), &safe, caller);
    let lib = lib.canonicalize().unwrap();
    let main = app.join("src/main.vro").canonicalize().unwrap();
    let other = write(temp.path(), "other.vro", "fn main() {}\n")
        .canonicalize()
        .unwrap();
    let host = CompilerHost::default();
    let mut db = host.database(SelectionMode::Test);
    db.set_overlay(main.clone(), caller.into(), Some(1));
    assert!(db.verified_selection(&other).checked.is_ok());
    let mut client = Client::launch(&app);
    client.open(&uri(&main), caller);
    assert_eq!(client.diagnostics(&uri(&main))["diagnostics"], json!([]));
    for (version, text, valid) in [
        (1, safe.as_str(), true),
        (2, provider, false),
        (3, safe.as_str(), true),
    ] {
        let before = db.snapshot().source.revision;
        db.set_overlay(lib.clone(), text.into(), Some(version));
        assert!(db.snapshot().source.revision > before);
        assert_eq!(
            db.snapshot().get(&other).unwrap().revision,
            db.snapshot().source.revision
        );
        assert!(db.snapshot().get(&main).is_none());
        if version == 1 {
            client.open(&uri(&lib), text);
        } else {
            client.change(&uri(&lib), version as u64, text);
        }
        let published = client.diagnostics(&uri(&main));
        assert_eq!(published["version"], 1);
        let selection = db.verified_selection(&main);
        assert_eq!(selection.checked.is_ok(), valid);
        let diagnostic = selection
            .diagnostics()
            .next()
            .map(|d| d.render_json_line(&selection.sources))
            .unwrap_or_default();
        let stats = db.stats();
        assert_eq!(db.verified_selection(&main).checked.is_ok(), valid);
        assert_eq!(db.stats().misses, stats.misses);
        assert_eq!(db.stats().hits, stats.hits + 1);
        fs::write(&lib, text).unwrap();
        for flags in [vec![], vec![], vec!["--no-cache"]] {
            let mut args = vec!["check", "--message-format", "json"];
            args.extend(flags);
            let out = vero(&app, &args);
            assert_eq!(out.status.success(), valid, "{out:?}");
            assert_eq!(String::from_utf8(out.stderr).unwrap().trim(), diagnostic);
        }
        if valid {
            assert_eq!(published["diagnostics"], json!([]));
        } else {
            let error: Value = serde_json::from_str(&diagnostic).unwrap();
            assert_eq!(error["code"], "V1005");
            let report = &published["diagnostics"][0];
            assert_eq!(report["code"], error["code"]);
            assert_eq!(report["message"], error["message"]);
            assert_eq!(
                report["range"]["start"]["line"].as_u64().unwrap() + 1,
                error["primary"]["line"]
            );
        }
    }
    client.finish();
}

#[test]
fn lsp_resolves_unsaved_cross_module_and_new_file_overlays() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'editor'\nentry = 'src'\n",
    );
    let main = "import .helper as helper\nfn main() { let value = helper.fetch() }\n";
    let helper = "pub fn fetch() -> i64 { return 2 }\n";
    let main_uri = uri(&write(root, "src/main.vro", main));
    let helper_file = write(root, "src/helper/file.vro", helper);
    let helper_uri = uri(&helper_file);
    let mut client = Client::launch(root);
    client.open(&main_uri, main);
    assert_eq!(client.diagnostics(&main_uri)["diagnostics"], json!([]));
    let row = main.lines().nth(1).unwrap();
    let use_site = at(&main_uri, 1, column(row, "fetch()"));
    let module = client.request(
        "textDocument/definition",
        at(&main_uri, 1, column(row, "helper.fetch")),
    );
    assert_eq!(module, json!({"uri": helper_uri, "range": range(0, 0, 0)}));
    let def = client.request("textDocument/definition", use_site.clone());
    assert_eq!(def, json!({"uri": helper_uri, "range": range(0, 7, 12)}));
    client.open(&helper_uri, "\npub fn fetch() -> bool { return true }\n");
    assert_eq!(client.diagnostics(&helper_uri)["diagnostics"], json!([]));
    let hover = client.request("textDocument/hover", use_site.clone());
    assert!(
        hover["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("-> bool"),
        "{hover}"
    );
    let def = client.request("textDocument/definition", use_site.clone());
    assert_eq!(def["range"], range(1, 7, 12));
    client.change(
        &main_uri,
        2,
        "import .helper as helper\nfn main() { let value: i64 = helper.fetch() }\n",
    );
    let diagnostic = client.diagnostics(&main_uri);
    assert_eq!(
        diagnostic["diagnostics"][0]["message"],
        "expected i64, found bool"
    );
    assert_eq!(fs::read_to_string(&helper_file).unwrap(), helper);
    client.close(&helper_uri);
    assert_eq!(client.diagnostics(&helper_uri)["diagnostics"], json!([]));
    assert_eq!(client.diagnostics(&main_uri)["diagnostics"], json!([]));

    let new_file = root.join("src/new.vro");
    let new_uri = format!("{}/new.vro", main_uri.strip_suffix("/main.vro").unwrap());
    client.open(&new_uri, "const FRESH: i64 = 7\n");
    assert_eq!(client.diagnostics(&new_uri)["diagnostics"], json!([]));
    client.change(&main_uri, 3, "fn main() { assert(FRESH == 7) }\n");
    assert_eq!(client.diagnostics(&main_uri)["diagnostics"], json!([]));
    let fresh = client.request("textDocument/definition", at(&main_uri, 0, 19));
    assert_eq!(fresh, json!({"uri": new_uri, "range": range(0, 6, 11)}));
    assert!(!new_file.exists());
    client.finish();
}

#[test]
fn incremental_range_edits_apply_sequentially_and_invalid_ranges_are_ignored() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let text = "fn main() { assert(true) }\n";
    let file = write(temp.path(), "main.vro", text);
    let uri = uri(&file);
    let mut client = Client::launch(temp.path());
    client.open(&uri, text);
    assert_eq!(client.diagnostics(&uri)["diagnostics"], json!([]));

    // One notification, two sequential range edits against `true` at
    // UTF-16 columns 19..23: the second range addresses the text the
    // first edit produced.
    client.change_ranges(&uri, 2, &[(0, 19, 0, 23, "false")]);
    assert_eq!(client.diagnostics(&uri)["diagnostics"], json!([]));
    client.change_ranges(&uri, 3, &[(0, 24, 0, 24, " "), (0, 19, 0, 24, "true")]);
    assert_eq!(client.diagnostics(&uri)["diagnostics"], json!([]));

    // An out-of-bounds range drops the whole notification (no publish,
    // no version bump); a hover round-trip is the barrier proving the
    // server processed it without disturbing the coherent overlay.
    client.change_ranges(&uri, 4, &[(0, 999, 0, 1000, "x")]);
    let _ = client.request("textDocument/hover", at(&uri, 0, 4));

    // The next valid edit still applies against the pre-invalid text:
    // replacing `true` with `1` is a type error the checker must report.
    client.change_ranges(&uri, 5, &[(0, 19, 0, 23, "1")]);
    let report = client.diagnostics(&uri);
    let diagnostics = report["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 1, "{report}");
    assert_eq!(report["version"], 5, "{report}");
    client.close(&uri);
    client.finish();
}

#[test]
fn lsp_navigates_fields_variants_regions_and_cross_module_related_diagnostics() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'nav'\nentry = 'src'\n",
    );
    let model = r#"pub struct Inner {
    pub count: int,
}

pub struct Store {
    pub inner: Inner,
    pub total: int,
    region meta { inner }
    region stats { total }
}

impl Store {
    pub fn bump(mut(stats) read(meta) self) {
        self.total += self.inner.count
    }
}

pub enum State {
    Ready,
    Pending(int),
}

pub fn require_count(
    amount: int,
) -> int {
    return amount
}
"#;
    let main = r#"import .model.{Inner, State, Store, require_count}

fn inspect_state(s: State) -> int {
    return match s {
        .Ready => 0,
        .Pending(n) => n,
    }
}

fn main() {
    var store = Store { inner: Inner { count: 3 }, total: 0 }
    store.bump()
    let Store { inner: Inner { count: c }, total: _ } = store
    let state: State = .Pending(store.inner.count + c)
    assert(inspect_state(state) == 6)
    let _ = require_count(1)
}
"#;
    let model_uri = uri(&write(root, "src/model/lib.vro", model));
    let main_uri = uri(&write(root, "src/main.vro", main));
    let mut client = Client::launch(root);
    client.open(&main_uri, main);
    assert_eq!(client.diagnostics(&main_uri)["diagnostics"], json!([]));
    client.open(&model_uri, model);
    assert_eq!(client.diagnostics(&model_uri)["diagnostics"], json!([]));

    let line_of = |text: &str, needle: &str| {
        text.lines()
            .position(|l| l.contains(needle))
            .unwrap_or_else(|| panic!("missing {needle}"))
    };
    let pos_in = |uri: &str, text: &str, line_needle: &str, tok: &str| {
        let l = line_of(text, line_needle);
        let row = text.lines().nth(l).unwrap();
        at(uri, l, column(row, tok))
    };

    // Chained field access `store.inner.count` -> Inner.count.
    let chained = pos_in(&main_uri, main, "store.inner.count", "count + c");
    let def = client.request("textDocument/definition", chained.clone());
    assert_eq!(def["uri"], model_uri, "{def}");
    assert_eq!(
        def["range"]["start"]["line"],
        line_of(model, "pub count: int"),
        "{def}"
    );
    let hov = client.request("textDocument/hover", chained);
    assert!(
        hov["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("Inner.count: int"),
        "{hov}"
    );

    // Struct literal field `count: 3` -> Inner.count.
    let lit_field = pos_in(&main_uri, main, "count: 3", "count: 3");
    let def = client.request("textDocument/definition", lit_field);
    assert_eq!(def["uri"], model_uri, "{def}");
    assert_eq!(
        def["range"]["start"]["line"],
        line_of(model, "pub count: int"),
        "{def}"
    );

    // Struct pattern field `count: c` -> Inner.count.
    let pat_field = pos_in(&main_uri, main, "count: c", "count: c");
    let def = client.request("textDocument/definition", pat_field);
    assert_eq!(def["uri"], model_uri, "{def}");
    assert_eq!(
        def["range"]["start"]["line"],
        line_of(model, "pub count: int"),
        "{def}"
    );

    // Enum variant expression `.Pending(...)` -> State.Pending.
    let var_expr = pos_in(&main_uri, main, ".Pending(store", "Pending(store");
    let def = client.request("textDocument/definition", var_expr.clone());
    assert_eq!(def["uri"], model_uri, "{def}");
    assert_eq!(
        def["range"]["start"]["line"],
        line_of(model, "Pending(int)"),
        "{def}"
    );
    let hov = client.request("textDocument/hover", var_expr);
    assert!(
        hov["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("State.Pending(int)"),
        "{hov}"
    );

    // Enum variant pattern `.Pending(n)` -> State.Pending.
    let var_pat = pos_in(&main_uri, main, ".Pending(n)", "Pending(n)");
    let def = client.request("textDocument/definition", var_pat);
    assert_eq!(def["uri"], model_uri, "{def}");
    assert_eq!(
        def["range"]["start"]["line"],
        line_of(model, "Pending(int)"),
        "{def}"
    );

    // Region grant `mut(stats)` -> region stats, and field inside region -> Store.total.
    let reg_grant = pos_in(&model_uri, model, "mut(stats)", "stats)");
    let def = client.request("textDocument/definition", reg_grant.clone());
    assert_eq!(def["uri"], model_uri, "{def}");
    assert_eq!(
        def["range"]["start"]["line"],
        line_of(model, "region stats"),
        "{def}"
    );
    let hov = client.request("textDocument/hover", reg_grant);
    assert!(
        hov["contents"]["value"]
            .as_str()
            .unwrap_or("")
            .contains("region Store.stats { total }"),
        "{hov}"
    );
    let reg_field = pos_in(&model_uri, model, "region stats", "total }");
    let def = client.request("textDocument/definition", reg_field);
    assert_eq!(def["uri"], model_uri, "{def}");
    assert_eq!(
        def["range"]["start"]["line"],
        line_of(model, "pub total: int"),
        "{def}"
    );

    // Find all references to Inner.count from its declaration across both modules.
    let mut refs_req = |mut pos: Value, include_decl: bool| {
        pos["context"] = json!({"includeDeclaration": include_decl});
        client.request("textDocument/references", pos)
    };
    let ref_lines = |resp: &Value| -> Vec<(String, u64)> {
        resp.as_array()
            .unwrap()
            .iter()
            .map(|loc| {
                (
                    loc["uri"].as_str().unwrap().to_owned(),
                    loc["range"]["start"]["line"].as_u64().unwrap(),
                )
            })
            .collect()
    };
    let count_decl = pos_in(&model_uri, model, "pub count: int", "count: int");
    let count_refs = ref_lines(&refs_req(count_decl.clone(), false));
    assert_eq!(
        count_refs,
        vec![
            (main_uri.clone(), line_of(main, "count: 3") as u64),
            (main_uri.clone(), line_of(main, "count: c") as u64),
            (main_uri.clone(), line_of(main, "store.inner.count") as u64),
            (model_uri.clone(), line_of(model, "self.inner.count") as u64),
        ]
    );
    let count_refs_with_decl = ref_lines(&refs_req(count_decl, true));
    assert_eq!(count_refs_with_decl.len(), 5, "{count_refs_with_decl:?}");
    assert!(
        count_refs_with_decl
            .contains(&(model_uri.clone(), line_of(model, "pub count: int") as u64))
    );

    // Find all references to State.Pending across expression, pattern, and declaration.
    let pending_refs = ref_lines(&refs_req(
        pos_in(&main_uri, main, ".Pending(store", "Pending(store"),
        true,
    ));
    assert_eq!(
        pending_refs,
        vec![
            (main_uri.clone(), line_of(main, ".Pending(n)") as u64),
            (main_uri.clone(), line_of(main, ".Pending(store") as u64),
            (model_uri.clone(), line_of(model, "Pending(int)") as u64),
        ]
    );

    // Find all references to region Store.stats with and without declaration.
    let stats_refs = ref_lines(&refs_req(
        pos_in(&model_uri, model, "mut(stats)", "stats)"),
        true,
    ));
    assert_eq!(
        stats_refs,
        vec![
            (model_uri.clone(), line_of(model, "region stats") as u64),
            (model_uri.clone(), line_of(model, "mut(stats)") as u64),
        ]
    );

    // Find all references to local variable `store` in main.vro.
    let store_refs = ref_lines(&refs_req(
        pos_in(&main_uri, main, "var store =", "store ="),
        false,
    ));
    assert_eq!(
        store_refs,
        vec![
            (main_uri.clone(), line_of(main, "store.bump()") as u64),
            (main_uri.clone(), line_of(main, "= store") as u64),
            (main_uri.clone(), line_of(main, "store.inner.count") as u64),
        ]
    );

    // Find all references to function `require_count` (import, call, and declaration).
    let fn_refs = ref_lines(&refs_req(
        pos_in(&main_uri, main, "require_count(1)", "require_count(1)"),
        true,
    ));
    assert_eq!(
        fn_refs,
        vec![
            (main_uri.clone(), line_of(main, "import .model") as u64),
            (main_uri.clone(), line_of(main, "require_count(1)") as u64),
            (
                model_uri.clone(),
                line_of(model, "pub fn require_count") as u64
            ),
        ]
    );

    // Cross-module call argument mismatch surfaces relatedInformation pointing to model/lib.vro.
    client.change(
        &main_uri,
        2,
        &main.replace("require_count(1)", "require_count(\"bad\")"),
    );
    let report = client.diagnostics(&main_uri);
    let diag = &report["diagnostics"][0];
    assert_eq!(diag["code"], "V1010", "{report}");
    assert_eq!(
        diag["relatedInformation"][0]["location"]["uri"], model_uri,
        "{report}"
    );
    assert_eq!(
        diag["relatedInformation"][0]["location"]["range"]["start"]["line"],
        line_of(model, "amount: int,"),
        "{report}"
    );
    assert_eq!(
        diag["relatedInformation"][0]["message"], "parameter 'amount' is declared here",
        "{report}"
    );

    // Cross-module non-exhaustive match surfaces relatedInformation pointing to State.Pending.
    client.change(
        &main_uri,
        3,
        &main.replace("        .Pending(n) => n,\n", ""),
    );
    let report = client.diagnostics(&main_uri);
    let diag = &report["diagnostics"][0];
    assert_eq!(diag["code"], "V1010", "{report}");
    assert_eq!(
        diag["relatedInformation"][0]["location"]["uri"], model_uri,
        "{report}"
    );
    assert_eq!(
        diag["relatedInformation"][0]["location"]["range"]["start"]["line"],
        line_of(model, "Pending(int)"),
        "{report}"
    );
    assert_eq!(
        diag["relatedInformation"][0]["message"], "variant '.Pending' is declared here",
        "{report}"
    );

    client.close(&model_uri);
    client.close(&main_uri);
    client.finish();
}

#[test]
fn lsp_field_references_cr_edits_and_compile_mode_rename() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    write(root, "vero.toml", "[package]\nname = \"app\"\n");
    write(root, "src/model/lib.vro", "pub fn work() {}\n");
    let main_src = "import .model.*\nstruct Item { count: int }\nfn read(count: Item) -> int { return count.count }\nfn main() { work(); assert(read(Item { count: 1 }) == 1) }\n";
    let main_uri = uri(&write(root, "src/main.vro", main_src));
    let model_uri = uri(&root.join("src/model/lib.vro"));
    let shadow_uri = uri(&write(root, "src/shadow_test.vro", "fn work() {}\n"));

    let mut client = Client::launch(root);
    client.open(&main_uri, main_src);
    assert_eq!(client.diagnostics(&main_uri)["diagnostics"], json!([]));
    client.open(&model_uri, "pub fn work() {}\n");
    assert_eq!(client.diagnostics(&model_uri)["diagnostics"], json!([]));

    // Field reference on `count.count` must highlight the `.count` field, not receiver `count`.
    let refs = client.request(
        "textDocument/references",
        json!({
            "textDocument": { "uri": main_uri },
            "position": { "line": 1, "character": 14 },
            "context": { "includeDeclaration": false }
        }),
    );
    let list = refs.as_array().unwrap();
    assert_eq!(list.len(), 2, "{refs}");
    assert_eq!(list[0]["range"]["start"]["line"], 2, "{refs}");
    assert_eq!(
        list[0]["range"]["start"]["character"],
        main_src.lines().nth(2).unwrap().rfind("count").unwrap(),
        "{refs}"
    );

    // Renaming `model.work` must be declined because `shadow_test.vro` shadows it in test mode.
    let rename = client.request(
        "textDocument/rename",
        json!({
            "textDocument": { "uri": model_uri },
            "position": { "line": 0, "character": 7 },
            "newName": "execute"
        }),
    );
    assert!(rename.is_null(), "rename should be declined: {rename}");

    client.open(&shadow_uri, "fn work() {}\n");
    assert_eq!(client.diagnostics(&shadow_uri)["diagnostics"], json!([]));
    let reverse = client.request(
        "textDocument/rename",
        json!({
            "textDocument": {"uri": shadow_uri}, "position": {"line": 0, "character": 4},
            "newName": "execute"
        }),
    );
    assert!(reverse.is_null(), "test rename edits production: {reverse}");
    client.close(&shadow_uri);

    // CR-only document accepts incremental line 1 edit.
    let cr_src = "fn first() {}\rfn second() -> int { return 1 }\r";
    let cr_uri = uri(&write(root, "src/cr.vro", cr_src));
    client.open(&cr_uri, cr_src);
    assert_eq!(client.diagnostics(&cr_uri)["diagnostics"], json!([]));
    client.notify(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": cr_uri, "version": 2 },
            "contentChanges": [{
                "range": {
                    "start": { "line": 1, "character": 28 },
                    "end": { "line": 1, "character": 29 }
                },
                "text": "true"
            }]
        }),
    );
    let report = client.diagnostics(&cr_uri);
    assert!(
        !report["diagnostics"].as_array().unwrap().is_empty(),
        "CR-only incremental edit was ignored: {report}"
    );

    client.close(&cr_uri);
    client.close(&model_uri);
    client.close(&main_uri);
    client.finish();
}
