use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Instant, SystemTime};
use vero::util::TempDir;

fn write(root: &Path, path: &str, source: &str) -> PathBuf {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, source).unwrap();
    path
}

fn vero(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(root)
        .env_remove("VERO_NO_CACHE")
        .args(args)
        .output()
        .unwrap()
}

fn success(root: &Path, args: &[&str]) -> Vec<u8> {
    let out = vero(root, args);
    assert!(
        out.status.success() && out.stderr.is_empty(),
        "{args:?}: {out:?}"
    );
    out.stdout
}

fn same_error(root: &Path, args: &[&str], file: &Path) {
    same_diagnostic(root, args, file, "V1010");
}

fn same_diagnostic(root: &Path, args: &[&str], file: &Path, code: &str) {
    let mut args = args.to_vec();
    args.extend(["--message-format", "json"]);
    let cached = vero(root, &args);
    args.push("--no-cache");
    let fresh = vero(root, &args);
    for out in [&cached, &fresh] {
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert!(out.stdout.is_empty());
    }
    assert_eq!(cached.stderr, fresh.stderr);
    let diagnostic: Value = serde_json::from_slice(&cached.stderr).unwrap();
    assert_eq!(diagnostic["code"], code, "{diagnostic}");
    assert_eq!(
        diagnostic["primary"]["file"],
        file.canonicalize().unwrap().to_str().unwrap()
    );
}

fn check_record(root: &Path) -> PathBuf {
    let mut records = fs::read_dir(root.join(".vero-cache/v1"))
        .unwrap()
        .map(|entry| entry.unwrap().path().join("check.json"))
        .filter(|p| p.is_file());
    let path = records.next().unwrap();
    assert!(records.next().is_none());
    path
}

// Successful misses replace the record atomically. Measure hits independently
// of wall time, timestamp resolution and the speed of the test host.
fn age(path: &Path) {
    fs::File::open(path)
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH)
        .unwrap();
}

fn reused(path: &Path) -> bool {
    path.metadata().unwrap().modified().unwrap() == SystemTime::UNIX_EPOCH
}

#[test]
fn changing_a_borrow_to_a_move_requires_a_caller_edit() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    write(
        root,
        "vero.toml",
        "[package]\nname='reader'\nentry='src/main'\n",
    );
    let code = "import .feed.open\nfn main() { var feed = open(); print(feed.count())? }\n";
    let caller = write(root, "src/main/main.vro", code);
    let api = r#"pub struct Feed { data: Text }
pub fn open() -> Feed { return Feed { data: text("abc") catch _ => trap() } }
impl Feed { pub fn count(self) -> int { return self.data.len() } }
"#;
    let provider = write(root, "src/main/feed/lib.vro", api);
    for receiver in ["self", "mut self", "take self"] {
        fs::write(
            &provider,
            api.replace("count(self)", &format!("count({receiver})")),
        )
        .unwrap();
        if receiver == "take self" {
            same_diagnostic(root, &["check"], &caller, "V1002");
            fs::write(&caller, code.replace("feed.count()", "(take feed).count()")).unwrap();
        }
        assert_eq!(success(root, &["run"]), b"3\n");
    }
}

#[test]
fn imported_callback_defaults_use_the_provider_scope_and_specialize_once_checked() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    write(
        root,
        "vero.toml",
        "[package]\nname='alerts'\nentry='src/main'\n",
    );
    write(
        root,
        "src/main/main.vro",
        r#"import .query.{accepts, keep}
fn warning(line: Str) -> bool { return false }
fn main() {
    let prefix = "INFO"
    print(accepts("WARN a"), accepts("INFO", where: |s| s.starts_with(prefix)))?
    assert(keep(7) and keep("ok"))
}
"#,
    );
    let query = r#"pub fn accepts(line: Str, where: (Str) -> bool = |line| warning(line)) -> bool {
    return where(line)
}
fn warning(line: Str) -> bool { return line.starts_with("WARN") }
pub fn keep[T](item: T, test: (T) -> bool = |_| true) -> bool { return test(item) }
"#;
    let file = write(root, "src/main/query/lib.vro", query);
    for (default, expected) in [
        ("|line| warning(line)", "true true\n"),
        ("warning", "true true\n"),
        ("|_| false", "false true\n"),
    ] {
        fs::write(&file, query.replace("|line| warning(line)", default)).unwrap();
        assert_eq!(success(root, &["run"]), expected.as_bytes());
        assert_eq!(success(root, &["run", "--no-cache"]), expected.as_bytes());
    }
    for bad in ["|s| warning(line)", "|s| s.len()"] {
        fs::write(&file, query.replace("|line| warning(line)", bad)).unwrap();
        same_error(root, &["check"], &file);
    }
}

#[test]
fn imported_optional_default_distinguishes_absence_from_zero() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'alerts'\nentry = 'src/main'\n",
    );
    write(
        root,
        "src/main/main.vro",
        r#"import .query.accepts
fn main() {
    let line = "WARN a"
    let configured: int? = None
    assert(not accepts(line, limit: 0))
    assert(accepts(line, limit: configured))
    print(accepts(line), accepts(line, limit: Some(0)), accepts(line, limit: None))?
}
"#,
    );
    let query = r#"pub fn accepts(line: Str, limit: int? = None) -> bool {
    if let Some(cap) = limit {
        if line.len() > cap { return false }
    }
    return line.starts_with("WARN ")
}
"#;
    let file = write(root, "src/main/query/lib.vro", query);
    for (default, expected) in [
        ("None", "true false true\n"),
        ("Some(0)", "false false true\n"),
        ("Some(3 + 3)", "true false true\n"),
    ] {
        fs::write(&file, query.replace("None", default)).unwrap();
        assert_eq!(success(root, &["run"]), expected.as_bytes());
        assert_eq!(success(root, &["run", "--no-cache"]), expected.as_bytes());
    }
    fs::write(&file, query.replace("None", "Some(false)")).unwrap();
    same_error(root, &["check"], &file);
}

#[test]
fn large_package_reuses_only_the_selected_import_closure() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    let manifest = "[package]\nname = 'reports'\nentry = 'src/report'\n";
    write(root, "vero.toml", manifest);
    write(
        root,
        "src/report/main.vro",
        "import ..part0\nfn main() { print(part0.value())? }\n",
    );
    // 32 sibling modules, 12 reached transitively from the entry. Separate
    // files in each directory share private declarations.
    for i in 0..32 {
        let source = if i < 11 {
            format!(
                "import ..part{} as next\npub fn value() -> int {{ return next.value() + local() }}\n",
                i + 1
            )
        } else {
            "pub fn value() -> int { return local() }\n".to_owned()
        };
        write(root, &format!("src/part{i}/lib.vro"), &source);
        let mut helpers = format!("fn local() -> int {{ return {i} }}\n");
        for j in 0..20 {
            helpers.push_str(&format!(
                "fn offset{j}(n: int) -> int {{ return n + local() + {j} }}\n"
            ));
        }
        write(root, &format!("src/part{i}/helpers.vro"), &helpers);
    }
    let check = || {
        let start = Instant::now();
        assert!(success(root, &["check", "src/report"]).is_empty());
        start.elapsed()
    };
    let cold = check();
    let record = check_record(root);
    age(&record);
    let warm = check();
    assert!(reused(&record));
    success(root, &["check", "--all"]);
    let bad = "fn local() -> int { return true }\n";
    let unrelated = write(root, "src/part31/helpers.vro", bad);
    let edited = check();
    assert!(reused(&record), "unrelated module forced a fresh check");
    eprintln!("32 siblings, 12 imported: cold={cold:?} warm={warm:?} unrelated-edit={edited:?}");
    same_error(root, &["check", "--all"], &unrelated);
    // Even an unreadable UTF-8 source outside the closure must not disable reuse.
    fs::write(unrelated, [0xff]).unwrap();
    check();
    assert!(reused(&record));

    let leaf = root.join("src/part11/helpers.vro");
    let original = fs::read(&leaf).unwrap();
    fs::write(&leaf, bad).unwrap();
    same_error(root, &["check"], &leaf);
    same_error(root, &["inspect", "--api"], &leaf);
    fs::write(&leaf, original).unwrap();
    check();
    assert!(reused(&record), "failed checks replaced a valid success");

    // The empty root participates in resolving `..part0`. The first source
    // added there must invalidate the old result too.
    let facade = write(root, "src/lib.vro", bad);
    same_error(root, &["check"], &facade);
    fs::remove_file(facade).unwrap();
    let added = write(
        root,
        "src/part11/extra.vro",
        "fn extra() -> int { return true }\n",
    );
    same_error(root, &["check"], &added);
    fs::write(&added, "fn extra() -> int { return 7 }\n").unwrap();
    check();
    assert!(!reused(&record), "new file missing from the snapshot");
    age(&record);
    fs::remove_file(added).unwrap();
    check();
    assert!(!reused(&record), "removed file still in the snapshot");
    age(&record);
    write(root, "vero.toml", &format!("{manifest}# manifest edit\n"));
    check();
    assert!(!reused(&record));
}

#[cfg(unix)]
#[test]
fn retargeting_an_import_invalidates_unchanged_source_files() {
    use std::os::unix::fs::symlink;

    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    write(root, "vero.toml", "[package]\nname = 'routes'\n");
    write(
        root,
        "src/lib.vro",
        "pub import \"./selected\" as selected\n",
    );
    write(
        root,
        "src/good/lib.vro",
        "pub fn value() -> int { return 1 }\n",
    );
    let bad = write(
        root,
        "src/bad/lib.vro",
        "pub fn value() -> int { return false }\n",
    );
    let alias = root.join("src/selected");
    symlink("good", &alias).unwrap();
    success(root, &["check"]);
    fs::remove_file(&alias).unwrap();
    symlink("bad", alias).unwrap();
    same_error(root, &["check"], &bad);
    same_error(root, &["inspect", "--api"], &bad);
}

#[cfg(unix)]
#[test]
fn native_reuse_distinguishes_routes_with_the_same_loaded_files() {
    use std::os::unix::fs::symlink;

    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'routes'\nentry = 'src'\n",
    );
    write(
        root,
        "src/main.vro",
        r#"
import .a
import .b
import "./selected" as selected
fn main() { print(a.value(), b.value(), selected.value())? }
"#,
    );
    write(root, "src/a/lib.vro", "pub fn value() -> int { return 1 }");
    write(root, "src/b/lib.vro", "pub fn value() -> int { return 2 }");
    let alias = root.join("src/selected");
    symlink("a", &alias).unwrap();
    assert_eq!(success(root, &["run"]), b"1 2 1\n");
    fs::remove_file(&alias).unwrap();
    symlink("b", alias).unwrap();
    assert_eq!(success(root, &["run"]), b"1 2 2\n");
}

#[cfg(unix)]
#[test]
fn dependency_body_revalidation_tracks_the_new_import_route() {
    use std::os::unix::fs::symlink;

    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'app'\n[dependencies.lib]\npath = 'lib'\n",
    );
    write(
        root,
        "src/main.vro",
        "import lib.result\nfn main() { print(result()) catch _ => assert(false) }\n",
    );
    write(root, "lib/vero.toml", "[package]\nname = 'lib'\n");
    let body = "pub fn result() -> int { import .x.value; return value() }\n";
    let dep = write(root, "lib/src/lib.vro", body);
    write(
        root,
        "lib/src/x/lib.vro",
        "pub fn value() -> int { return 1 }\n",
    );
    write(
        root,
        "lib/src/y/lib.vro",
        "pub fn other() -> int { return 2 }\n",
    );
    let live = root.join("lib/src/live");
    symlink("x", &live).unwrap();
    success(root, &["check"]);
    let record = check_record(root);
    age(&record);
    fs::write(dep, body.replace(".x.value", ".live.value")).unwrap();
    success(root, &["check"]);
    assert!(reused(&record), "expected a dependency-only recheck");
    success(root, &["check"]);
    fs::remove_file(&live).unwrap();
    symlink("y", live).unwrap();
    let cached = vero(root, &["check", "--message-format", "json"]);
    let fresh = vero(root, &["check", "--message-format", "json", "--no-cache"]);
    assert_eq!(fresh.status.code(), Some(1));
    assert_eq!(cached.status.code(), Some(1));
    assert_eq!(cached.stderr, fresh.stderr);
    assert_eq!(
        serde_json::from_slice::<Value>(&cached.stderr).unwrap()["code"],
        "V0402"
    );
}

#[test]
fn private_error_edit_changes_the_reexported_loan_contract() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    write(
        root,
        "vero.toml",
        "[package]\nname='app'\n[dependencies.report]\npath='report'\n",
    );
    write(root, "report/vero.toml", "[package]\nname='report'\n");
    let facade = r#"pub import .detail.{Fault, message}
import .detail.reject
pub fn validate(line: Str) -> ! Fault { reject(line)? }
"#;
    let api_file = write(root, "report/src/lib.vro", facade);
    write(
        root,
        "src/main.vro",
        r#"import report.{validate, message}
fn main() {
    var line = text("bad") catch _ => trap()
    if let Err(problem) = validate(line.str()) {
        line = text("next") catch _ => trap()
        assert(message(problem) == "bad")
    }
}
"#,
    );
    let owned = r#"pub view struct Fault { excerpt: Text }
pub fn reject(line: Str) -> ! Fault { fail Fault { excerpt: text(line) catch _ => trap() } }
pub fn message(problem: Fault) -> Str from problem { return problem.excerpt.str() }
"#;
    let dep = write(root, "report/src/detail/lib.vro", owned);
    let report = root.join("report");
    let inspect = |direct: bool| {
        let api = success(&report, &["inspect", "--api"]);
        assert_eq!(api, success(&report, &["inspect", "--api", "--no-cache"]));
        let mut api: Value = serde_json::from_slice(&api).unwrap();
        assert!(!api.to_string().contains("excerpt"));
        let fault = api["declarations"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|d| d["name"] == "Fault")
            .unwrap();
        assert_eq!(
            fault["loan_carriers"].take(),
            serde_json::json!({"direct":direct, "parameters":[]})
        );
        api
    };
    success(root, &["check"]);
    let baseline = inspect(false);
    let borrowed = owned
        .replace("excerpt: Text }", "excerpt: Str }")
        .replace("text(line) catch _ => trap()", "line")
        .replace("excerpt.str()", "excerpt");
    // A type's permission to hold a view does not grant a new source.
    // Both the producer and its forwarding facade must publish the loan.
    let lend = |text: &str| text.replace("! Fault {", "! Fault from line {");
    fs::write(&dep, &borrowed).unwrap();
    same_diagnostic(root, &["check"], &dep, "V1005");
    fs::write(&dep, lend(&borrowed)).unwrap();
    same_diagnostic(root, &["check"], &api_file, "V1005");
    fs::write(&api_file, lend(facade)).unwrap();
    let cached = vero(root, &["check", "--message-format", "json"]);
    let fresh = vero(root, &["check", "--message-format", "json", "--no-cache"]);
    assert_eq!(cached.status.code(), Some(1));
    assert_eq!(cached.stderr, fresh.stderr);
    let diag: Value = serde_json::from_slice(&cached.stderr).unwrap();
    assert_eq!(diag["code"], "V1004");
    assert_eq!(diag["primary"]["line"], 5);
    let published = inspect(true);
    assert_ne!(baseline, published);
    // With the same declared source, changing the private field still
    // changes only the loan carrier summary, not its name or selector.
    fs::write(&dep, lend(owned)).unwrap();
    success(root, &["check"]);
    assert_eq!(published, inspect(false));
    fs::write(api_file, facade).unwrap();
    fs::write(dep, owned).unwrap();
    success(root, &["check"]);
    assert_eq!(baseline, inspect(false));
}

#[test]
fn inspection_reuses_only_the_exact_query_and_current_sources() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'book'\n[dependencies.rates]\npath = 'rates'\n",
    );
    write(root, "rates/vero.toml", "[package]\nname = 'rates'\n");
    let dep = write(
        root,
        "rates/src/lib.vro",
        "pub fn rate() -> int { return 5 }\n",
    );
    let a = write(root, "src/a.vro", "pub fn one() -> int { return 1 }\n");
    write(root, "src/b.vro", "pub fn two() -> int { return 2 }\n");
    write(
        root,
        "src/lib.vro",
        "import rates\npub fn price() -> int { return rates.rate() }\n",
    );
    write(root, "src/other/lib.vro", "fn hidden() {}\n");
    success(root, &["check"]);
    let record = check_record(root);
    age(&record);
    let api = success(root, &["inspect", "--api"]);
    assert_eq!(api, success(root, &["inspect", "--api", "--no-cache"]));
    assert!(reused(&record), "check did not prime module API inspection");
    for args in [
        &["inspect"][..],
        &["inspect", "--json"],
        &["inspect", "--json", "--decl", "one"],
        &["inspect", "--json", "--decl", "two"],
        &["inspect", "src/a.vro", "--json", "--at", "1:23"],
        &["inspect", "src/b.vro", "--json", "--at", "1:23"],
    ] {
        let mut fresh = args.to_vec();
        fresh.push("--no-cache");
        let expected = success(root, &fresh);
        assert!(reused(&record), "--no-cache wrote metadata");
        assert_eq!(success(root, args), expected);
        assert!(!reused(&record), "wrong query hit: {args:?}");
        age(&record);
        assert_eq!(success(root, args), expected);
        assert!(reused(&record), "repeated query missed: {args:?}");
    }
    let inspect = || success(root, &["inspect", "--api"]);
    assert_eq!(inspect(), api);
    age(&record);
    write(root, "src/other/lib.vro", "invalid source\n");
    assert_eq!(inspect(), api);
    assert!(reused(&record));
    fs::write(a, "pub fn one() -> bool { return true }\n").unwrap();
    let updated = inspect();
    assert_ne!(updated, api);
    assert_eq!(updated, success(root, &["inspect", "--api", "--no-cache"]));
    age(&record);
    fs::write(&dep, "pub fn rate() -> int { return 6 }\n").unwrap();
    assert_eq!(inspect(), updated);
    assert!(
        !reused(&record),
        "inspection reused an old dependency snapshot"
    );
    fs::write(&dep, "pub fn rate() -> int { return false }\n").unwrap();
    same_error(root, &["inspect", "--api"], &dep);
    same_error(root, &["check"], &dep);
}
