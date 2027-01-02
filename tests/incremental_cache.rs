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
fn associated_paths_keep_the_declaring_trait_in_api_edits() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = tmp.path();
    write(root, "vero.toml", "[package]\nname='paths'\nentry='src'\n");
    let apis = ["Pick", "Other"].map(|name| {
        let projection = format!("type[T.A as {name}].B");
        write(root, "src/lib.vro", &format!("pub trait Pick {{ type B }}\npub trait Other {{ type B }}\npub trait Root {{ type A: Pick }}\npub fn f[T: Root](x: {projection}) where T.A: Other {{}}\n"));
        let api = success(root, &["inspect", "--api"]);
        assert_eq!(api, success(root, &["inspect", "--api", "--no-cache"]));
        let text = String::from_utf8(api).unwrap();
        assert!(text.contains(&projection), "{text}");
        text
    });
    assert_ne!(apis[0], apis[1]);
}

#[test]
fn nested_range_reads_preserve_only_the_declared_backing() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = tmp.path();
    write(root, "vero.toml", "[package]\nname='rows'\nentry='src'\n");
    let helper = r#"pub fn read(xs: List[view [Str]]) -> Str from value xs[*][*] {
    let r = xs[1..]
    return r[0][0]
}
"#;
    let provider = write(root, "src/lib/lib.vro", helper);
    let source = r#"import .lib.read
fn main() {
    let owner = text("kept")?
    var words = [owner.str()]
    let rows = List.from([words[..], words[..]])?
    let copy = read(rows)
    drop(take rows)
    words = ["new"]
    assert(copy == "kept")
}
"#;
    let caller = write(root, "src/main.vro", source);
    success(root, &["check"]);
    success(root, &["run", "--opt", "2"]);
    fs::write(&provider, helper.replace("[*][*]", "[*]")).unwrap();
    same_diagnostic(root, &["check"], &caller, "V1004");
    fs::write(&provider, helper).unwrap();
    success(root, &["check"]);
    fs::write(
        &caller,
        source.replace("    assert", "    drop(take owner)\n    assert"),
    )
    .unwrap();
    same_diagnostic(root, &["check"], &caller, "V1004");
}

#[test]
fn shape_survives_two_packages_and_invalidates_on_widening() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = tmp.path();
    let pick = root.join("pick");
    write(root, "pick/vero.toml", "[package]\nname='pick'\n");
    write(
        root,
        "wrap/vero.toml",
        "[package]\nname='wrap'\n[dependencies]\npick={path='../pick'}\n",
    );
    write(
        root,
        "vero.toml",
        "[package]\nname='client'\nentry='src'\n[dependencies]\nwrap={path='wrap'}\n",
    );
    let supplier = r#"pub fn first[T: Copy](xs: [T]) -> T from shape xs[*] { return xs[0] }
pub fn choose[T: Copy](x: T, y: T, flag: bool) -> T from (shape x, shape y) {
    if flag { return x }
    return y
}
pub fn apply[T: Copy](x: T, f: (arg: T) -> T from shape arg) -> T from shape x {
    return f(x)
}
"#;
    let provider = write(root, "pick/src/lib.vro", supplier);
    let wrapper = r#"import pick.choose
import pick.first
import pick.apply
pub fn select[T: Copy](x: T, y: T, flag: bool) -> Option[T from (shape x, shape y)] {
    return Some(choose(first([x]), first([y]), flag))
}
pub fn relay[T: Copy](x: T, f: (arg: T) -> T from shape arg) -> T from shape x {
    return apply(x, f)
}
"#;
    let adapter = write(root, "wrap/src/lib.vro", wrapper);
    let source = r#"import wrap.select
import wrap.relay
fn identity(x: (Str, Str)) -> (Str, Str) from shape x { return x }
fn demo(flag: bool) -> ! AllocationError {
    var a = text("A")?
    var b = text("B")?
    var x = text("X")?
    var y = text("Y")?
    if let Some(pair) = select((a.str(), x.str()), (b.str(), y.str()), flag) {
        let saved = relay(pair, identity).0
        x = text("later")?
        y = text("later")?
        print(saved) catch _ => trap()
    }
}
fn main() { demo(true)?; demo(false)? }
"#;
    let caller = write(root, "src/main.vro", source);
    let inspect = || {
        ["--api", "--public"].map(|flag| {
            let data = success(&pick, &["inspect", flag]);
            assert_eq!(data, success(&pick, &["inspect", flag, "--no-cache"]));
            data
        })
    };
    success(root, &["check"]);
    let original = inspect();
    let api: Value = serde_json::from_slice(&original[0]).unwrap();
    let choose = api["declarations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|decl| decl["name"] == "choose")
        .unwrap();
    assert_eq!(choose["from_sources"][0]["shape"], true);
    assert!(
        std::str::from_utf8(&original[1])
            .unwrap()
            .contains("from (shape x, shape y)")
    );
    assert_eq!(success(root, &["run", "--opt", "0"]), b"A\nB\n");
    for name in ["a", "b"] {
        fs::write(
            &caller,
            source.replace("x = text(\"later", &format!("{name} = text(\"later")),
        )
        .unwrap();
        same_diagnostic(root, &["check"], &caller, "V1004");
    }
    fs::write(
        &caller,
        source
            .replace("identity).0", "identity).1")
            .replace("x = text(\"later", "a = text(\"later")
            .replace("y = text(\"later", "b = text(\"later"),
    )
    .unwrap();
    assert_eq!(success(root, &["run", "--opt", "2"]), b"X\nY\n");
    fs::write(&caller, source.replace("return x }", "return (x.1, x.0) }")).unwrap();
    same_diagnostic(root, &["check"], &caller, "V1005");
    fs::write(&caller, source).unwrap();
    fs::write(
        &provider,
        supplier.replace("(shape x, shape y)", "(value x, value y)"),
    )
    .unwrap();
    same_diagnostic(root, &["check"], &adapter, "V1005");
    for (before, after) in original.iter().zip(inspect()) {
        assert_ne!(*before, after);
    }
    fs::write(&provider, supplier).unwrap();
    assert_eq!(original, inspect());
    success(root, &["check"]);
    fs::write(
        &adapter,
        wrapper.replace("(shape x, shape y)", "(value x, value y)"),
    )
    .unwrap();
    same_diagnostic(root, &["check"], &caller, "V1004");
}

#[test]
fn selecting_elements_of_a_field_does_not_reborrow_the_enclosing_argument() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = tmp.path();
    write(root, "store/vero.toml", "[package]\nname='store'\n");
    write(
        root,
        "vero.toml",
        "[package]\nname='client'\nentry='src'\n[dependencies]\nstore={path='store'}\n",
    );
    for (ty, pair) in [
        ("List[Str]", "(take keys, take vals)"),
        ("Array[Str, 1]", "([key.str()], [val.str()])"),
        ("view [Str]", "(keys[..], vals[..])"),
    ] {
        let helper = format!(
            "pub fn fetch(rows: ({ty}, {ty})) -> Str from value rows.1[*] {{ return rows.1[0] }}"
        );
        let provider = write(root, "store/src/lib.vro", &helper);
        let source = format!(
            r#"import store.fetch
fn main() {{
    var key = text("city")?
    var val = text("Paris")?
    let saved = {{
        var keys = List.[Str].new()
        var vals = List.[Str].new()
        keys.push(key.str())?
        vals.push(val.str())?
        let rows = {pair}
        fetch(rows)
    }}
    key = text("other")?
    print(saved)?
}}
"#
        );
        let inline = source.replace(
            &format!("let rows = {pair}\n        fetch(rows)"),
            &format!("fetch({pair})"),
        );
        let caller = write(root, "src/main.vro", &inline);
        success(root, &["check"]);
        fs::write(&caller, &source).unwrap();
        success(root, &["check"]);
        success(root, &["check", "--no-cache"]);
        assert_eq!(success(root, &["run", "--opt", "2"]), b"Paris\n");
        fs::write(&provider, helper.replace("return rows.1", "return rows.0")).unwrap();
        same_diagnostic(root, &["check"], &provider, "V1005");
        fs::write(&provider, helper).unwrap();
        for invalid in [
            source.replace("key = text(\"other\")", "val = text(\"other\")"),
            source.replace("val.str()", "key.str()"),
        ] {
            fs::write(&caller, invalid).unwrap();
            same_diagnostic(root, &["check"], &caller, "V1004");
        }
    }
}

#[test]
fn nested_span_selectors_survive_forwarding_and_provider_edits() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = tmp.path();
    write(root, "vero.toml", "[package]\nname='rows'\nentry='src'\n");
    let helper = r#"pub fn read(xs: [view [Str]]) -> Str from value xs[*][*] {
    let tail = xs[1..]
    return tail[0][0]
}
"#;
    let provider = write(root, "src/lib/lib.vro", helper);
    let source = r#"import .lib.read
fn forward(rows: [view [Str]]) -> Str from value rows[*][*] { return read(rows) }
fn main() {
    let owner = text("kept")?
    var words = [owner.str()]
    let rows = [words[..], words[..]]
    let copy = forward(rows[..])
    words = ["new"]
    print(copy)?
}
"#;
    let caller = write(root, "src/main.vro", source);
    success(root, &["check"]);
    assert_eq!(success(root, &["run", "--opt", "0"]), b"kept\n");
    fs::write(&provider, helper.replace("[*][*]", "[*]")).unwrap();
    same_diagnostic(root, &["check"], &caller, "V1005");
    fs::write(&provider, helper).unwrap();
    success(root, &["check"]);
    assert_eq!(success(root, &["run", "--opt", "2"]), b"kept\n");
    fs::write(
        &caller,
        source.replace("    print", "    drop(take owner)\n    print"),
    )
    .unwrap();
    same_diagnostic(root, &["check"], &caller, "V1004");
}

#[test]
fn selecting_a_field_of_a_span_element_preserves_its_backing() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = tmp.path();
    write(root, "vero.toml", "[package]\nname='rows'\nentry='src'\n");
    let library = r#"pub view struct Row { pub words: view [Text] }
fn first(row: Row) -> Str from value row.words { return row.words[0].str() }
pub fn read(groups: [view [Row]]) -> Str from value groups[*][*].words {
    return first(groups[0][0])
}
"#;
    let provider = write(root, "src/lib/lib.vro", library);
    let source = r#"import .lib.{Row, read}
fn main() {
    let words = [text("held")?]
    let rows = [Row { words: words[..] }]
    let groups = [rows[..]]
    let s = read(groups[..])
    print(s)?
}
"#;
    let caller = write(root, "src/main.vro", source);
    success(root, &["check"]);
    assert_eq!(success(root, &["run", "--opt", "2"]), b"held\n");
    fs::write(
        &caller,
        source.replace("    print", "    drop(take words)\n    print"),
    )
    .unwrap();
    same_diagnostic(root, &["check"], &caller, "V1004");

    // Neither hiding the borrow behind a helper nor spelling it inline
    // permits the provider to omit the storage loan on the inner texts.
    for body in ["first(groups[0][0])", "groups[0][0].words[0].str()"] {
        let valid = library.replace("first(groups[0][0])", body);
        for wrong in ["()", "value groups[*][*].words[*]"] {
            fs::write(&provider, valid.replace("value groups[*][*].words", wrong)).unwrap();
            same_diagnostic(root, &["check"], &provider, "V1005");
        }
        fs::write(&provider, valid).unwrap();
        same_diagnostic(root, &["check"], &caller, "V1004");
    }
    fs::write(caller, source).unwrap();
    success(root, &["check"]);
}

#[test]
fn changing_a_read_to_mutation_requires_a_real_destination() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    write(root, "vero.toml", "[package]\nname='fields'\nentry='src'\n");
    let api = "pub fn field(rest: Str) -> Str from value rest { return rest.split_once(\" \").or_trap().0 }";
    let provider = write(root, "src/fields/lib.vro", api);
    let source = r#"import .fields.field
fn main() {
    var rest: Str = "  200 503 12 ok"
    let service = field(rest.trim())
    assert(service == "200")
}"#;
    let caller = write(root, "src/main.vro", source);
    success(root, &["check"]);
    fs::write(
        provider,
        r#"pub fn field(mut rest: Str) -> Str from value rest {
    let (head, tail) = rest.split_once(" ").or_trap()
    rest = tail
    return head
}"#,
    )
    .unwrap();
    same_diagnostic(root, &["check"], &caller, "V1003");
    let repair = source.replace(
        "let service = field(rest.trim())",
        "rest = rest.trim()\n    let service = field(mut rest)\n    assert(rest == \"503 12 ok\")",
    );
    fs::write(caller, repair).unwrap();
    success(root, &["run"]);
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
        assert_eq!(fault["storable"].take(), !direct);
        let validate = api["declarations"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|d| d["name"] == "validate")
            .unwrap();
        assert_eq!(validate["return_markers"]["storable"].take(), !direct);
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
    // changes the loan and storage facts, not its name or selector.
    fs::write(&dep, lend(owned)).unwrap();
    success(root, &["check"]);
    assert_eq!(published, inspect(false));
    fs::write(api_file, facade).unwrap();
    fs::write(dep, owned).unwrap();
    success(root, &["check"]);
    assert_eq!(baseline, inspect(false));
}

#[test]
fn dyn_callback_mode_invalidates_cached_caller() {
    let api = "pub trait Gate { fn ask(self, f: once (int) -> bool) -> bool }\n";
    dependency_edit(
        "import lib.Gate\nfn run(g: dyn Gate, f: once (int) -> bool) -> bool { return g.ask(take f) }\nfn main() {}\n",
        api,
        &api.replace("once ", ""),
        Some("argument intent does not match"),
    );
}

fn dependency_edit(caller: &str, before: &str, after: &str, rejection: Option<&str>) {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'app'\n[dependencies.lib]\npath = 'lib'\n",
    );
    write(root, "lib/vero.toml", "[package]\nname = 'lib'\n");
    write(root, "src/main.vro", caller);
    let dep = write(root, "lib/src/lib.vro", before);
    success(root, &["check"]);
    let record = check_record(root);
    age(&record);
    fs::write(dep, after).unwrap();
    if let Some(needle) = rejection {
        let cached = vero(root, &["check"]);
        let fresh = vero(root, &["check", "--no-cache"]);
        assert_eq!(cached.stderr, fresh.stderr, "{cached:?} {fresh:?}");
        assert_eq!(cached.status.code(), Some(1));
        assert_eq!(fresh.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&cached.stderr).contains(needle),
            "{cached:?}"
        );
    } else {
        success(root, &["check"]);
        assert!(reused(&record));
    }
}

#[test]
fn signature_and_additional_capability_edits_invalidate_callers() {
    dependency_edit(
        "import lib.value\nportable fn small() { let _ = value() }\nfn main() {}",
        "pub portable fn value() -> f32 { return 1.0 }",
        "pub portable fn value() -> f64 { return 1.0 }",
        Some("V1010"),
    );
    dependency_edit(
        "import lib.Op\nportable fn small[T: Op + Transfer](x: T) { x.go() }\nfn main() {}",
        "pub trait Op { portable fn go(self) }",
        "pub trait Op { portable[f64] fn go(self) }",
        Some("V1010"),
    );
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    write(root, "vero.toml", "[package]\nname = 'lib'\n");
    let baseline = r#"import std.gpu
pub portable fn mix(a: f32, b: f32) -> f32 { return a + b }
pub pure portable fn identity(x: f32) -> f32 { return x }
pub portable fn precise(x: f64) -> f64 { return x }
pub kernel[gpu] fn apply(grid: gpu.Grid[1, 1], x: f32) { let _ = mix(x, x) }
"#;
    let file = write(root, "src/lib.vro", baseline);
    let inspect = |flag: &str, profiles: &[&str]| {
        let cached = success(root, &["inspect", flag]);
        assert_eq!(cached, success(root, &["inspect", flag, "--no-cache"]));
        let text = String::from_utf8(cached).unwrap();
        if flag == "--api" {
            let api: serde_json::Value = serde_json::from_str(&text).unwrap();
            for d in api["declarations"].as_array().unwrap() {
                let explicit = d["name"] != "precise" && profiles[0].contains("[f64]");
                let expected: &[&str] = if explicit { &["f64"] } else { &[] };
                assert_eq!(
                    d["additional_capabilities"],
                    serde_json::json!(expected),
                    "{d}"
                );
                assert!(d.get("requires_f64").is_none());
            }
        }
        for profile in profiles {
            assert!(text.contains(profile), "{text}");
        }
    };
    success(root, &["check"]);
    for flag in ["--public", "--api"] {
        inspect(
            flag,
            &[
                "portable fn mix",
                "pure portable fn identity",
                "kernel[gpu] fn apply",
            ],
        );
    }
    let wide = baseline.replace(
        "a + b",
        "(a.widen.[f64]() + b.widen.[f64]()).round_to.[f32]()",
    );
    fs::write(&file, &wide).unwrap();
    same_error(root, &["check"], &file);
    let opt_in = wide.replacen("portable fn", "portable[f64] fn", 2);
    fs::write(&file, &opt_in).unwrap();
    same_error(root, &["check"], &file);
    fs::write(&file, opt_in.replace("kernel[gpu]", "kernel[gpu, f64]")).unwrap();
    success(root, &["check"]);
    for flag in ["--public", "--api"] {
        inspect(
            flag,
            &[
                "portable[f64] fn mix",
                "pure portable[f64] fn identity",
                "kernel[gpu, f64] fn apply",
            ],
        );
    }
    dependency_edit(
        "import std.gpu\nimport lib.mix\nkernel[gpu] fn apply(grid: gpu.Grid[1, 1], x: f32) { let _ = mix(x, x) }\nfn main() {}",
        "pub portable fn mix(a: f32, b: f32) -> f32 { return a + b }",
        "pub portable[f64] fn mix(a: f32, b: f32) -> f32 { return a + b }",
        Some("V1010"),
    );
}

#[test]
fn gpu_dependency_edits_recheck_direct_and_transitive_helpers() {
    for name in ["h", "forward"] {
        let caller = format!(
            "import std.gpu\nimport lib.{name}\nkernel[gpu] fn apply(grid: gpu.Grid[1, 1], x: int) {{ let _ = {name}(x) }}\nfn main() {{}}\n"
        );
        let dep =
            "pub fn h(x: int) -> int { return x }\npub fn forward(x: int) -> int { return h(x) }\n";
        dependency_edit(
            &caller,
            dep,
            &dep.replace("return x", "return 1 / x"),
            Some("GPU"),
        );
        dependency_edit(
            &caller,
            dep,
            &dep.replace("return x", "return x; let _ = 1.0f64"),
            Some("V1010"),
        );
    }
}

#[test]
fn static_helper_owners_distinguish_gpu_and_reducer_dependencies() {
    let dep = r#"pub struct A {}
pub struct B {}
impl A { pub fn step(x: int) -> int { return x } }
impl B { pub fn step(x: int) -> int { return x } }
"#;
    dependency_edit(
        "import std.gpu\nimport lib.{A, B}\nkernel[gpu] fn apply(grid: gpu.Grid[1, 1], x: int) { let _ = A.step(x); let _ = B.step(x) }\nfn main() {}\n",
        dep,
        &dep.replacen("return x", "return 1 / x", 1),
        Some("GPU"),
    );
    let dep = r#"struct A {}
struct B {}
impl A { portable fn step(a: u32, b: u32) -> u32 { return a.wrapping_add(b) } }
impl B { portable fn step(a: u32, b: u32) -> u32 { return a } }
pub portable fn wrap(a: u32, b: u32) -> u32 { return A.step(a, b) }
"#;
    dependency_edit(
        "import std.compute\nimport lib.wrap\nportable fn id(x: u32) -> u32 { return x }\nfn main() -> ! compute.Error { let t = compute.Tensor.from_span([1u32; 4])?; let _ = compute.map_reduce(.Cpu, t, id, wrap, seed: 0u32, policy: .WrappingSum)? }",
        dep,
        &dep.replace("A.step", "B.step"),
        Some("WrappingSum"),
    );
}

fn inspect_interfaces(root: &Path, text: &str) -> (String, String) {
    write(root, "main.vro", text);
    success(root, &["check", "main.vro"]);
    let inspect = |flag| {
        let warm = success(root, &["inspect", "main.vro", flag]);
        assert_eq!(
            warm,
            success(root, &["inspect", "main.vro", flag, "--no-cache"])
        );
        String::from_utf8(warm).unwrap()
    };
    (inspect("--api"), inspect("--public"))
}

#[test]
fn inspection_tracks_direct_call_requirements_through_private_helpers() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let inspect = |source: &str| inspect_interfaces(temp.path(), source);
    for (source, from, to, label, updated, requirement) in [
        (
            "fn helper(f: () -> void) { f() }\npub fn run(a: () -> void, b: () -> void) { helper(|| a()) }\n",
            "a()",
            "b()",
            "callback a",
            "callback b",
            serde_json::json!({"kind":"callback", "parameter":"a"}),
        ),
        (
            "pub trait Task { fn start(self, first: () -> void, second: () -> void) }\npub struct Job {}\nimpl Task for Job { fn start(self, x: () -> void, y: () -> void) { x() } }\npub fn run(j: Job, a: () -> void, b: () -> void) { j.start(a, b) }\n",
            "j.start(a, b)",
            "j.start(b, a)",
            "callback a",
            "callback b",
            serde_json::json!({"kind":"callback", "parameter":"a"}),
        ),
        (
            "pub trait Task { fn start(self, first: () -> void, second: () -> void) { first() } }\npub struct Job {}\nimpl Task for Job {}\npub fn run(j: Job, a: () -> void, b: () -> void) { j.start(a, b) }\n",
            "j.start(a, b)",
            "j.start(b, a)",
            "callback a",
            "callback b",
            serde_json::json!({"kind":"callback", "parameter":"a"}),
        ),
        (
            "pub trait Work[T] { fn go(self, t: T) }\nfn helper[T, X: Work[T]](x: X, t: T) { x.go(t) }\npub fn run[A: Work[int], B: Work[int]](a: A, b: B) { helper(a, 1) }\n",
            "helper(a, 1)",
            "helper(b, 1)",
            "A.Work[int].go",
            "B.Work[int].go",
            serde_json::json!({"kind":"method", "parameter":"A", "trait":"Work[int]", "method":"go"}),
        ),
        (
            "pub trait Work[T] { fn go(self, t: T) }\npub fn run[A: Work[int], B: Work[int]](a: A, b: B) { a.go(1) }\n",
            "a.go(1)",
            "b.go(1)",
            "A.Work[int].go",
            "B.Work[int].go",
            serde_json::json!({"kind":"method", "parameter":"A", "trait":"Work[int]", "method":"go"}),
        ),
        (
            "pub trait Work { fn go(self) }\nfn helper[X: Work, Y: Work](x: X, y: Y) { x.go() }\npub fn run[A: Work, B: Work](a: A, b: B) { helper(a, b) }\n",
            "x.go()",
            "y.go()",
            "A.Work.go",
            "B.Work.go",
            serde_json::json!({"kind":"method", "parameter":"A", "trait":"Work", "method":"go"}),
        ),
        (
            "fn helper(x: () -> void, y: () -> void) { x() }\npub fn run(a: () -> void, b: () -> void) { helper(a, b) }\n",
            "x()",
            "y()",
            "callback a",
            "callback b",
            serde_json::json!({"kind":"callback", "parameter":"a"}),
        ),
        (
            "fn helper[X, Y](mut xs: List[X], mut ys: List[Y]) { xs.clear() }\npub fn run[A, B](mut a: List[A], mut b: List[B]) { helper(mut a, mut b) }\n",
            "xs.clear()",
            "ys.clear()",
            "drop A",
            "drop B",
            serde_json::json!({"kind":"drop", "parameter":"A"}),
        ),
    ] {
        let before = inspect(source);
        let after = inspect(&source.replace(from, to));
        let mut expected: Value = serde_json::from_str(&before.0).unwrap();
        let run = expected["declarations"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|d| d["name"] == "run")
            .unwrap();
        assert_eq!(
            run["conditional_effects"],
            serde_json::json!({
                "parks":false, "blocks":false, "requirements":[requirement]
            })
        );
        let next = if requirement["kind"] == "callback" {
            "b"
        } else {
            "B"
        };
        run["conditional_effects"]["requirements"][0]["parameter"] = next.into();
        assert_eq!(after.0, format!("{expected:#}\n"));
        assert!(
            before.1.contains(&format!("[conditional: {label}]")),
            "{}",
            before.1
        );
        assert_eq!(after.1, before.1.replace(label, updated));
        assert_eq!(before, inspect(&format!("fn unrelated() {{}}\n{source}")));
        assert_eq!(before, inspect(source));
    }
}

#[test]
fn inspection_uses_trait_callback_positions_and_separates_unconditional_effects() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let inspect = |source: &str| inspect_interfaces(temp.path(), source);
    let source = r#"import std.time.{Duration, sleep}
pub trait Task { fn run(self, first: () -> void, second: () -> void) }
pub struct Job {}
impl Task for Job { fn run(self, x: () -> void, y: () -> void) { x() } }
pub fn log() { let _ = print(42) }
"#;
    let before = inspect(source);
    let swapped = inspect(&source.replace("x: () -> void, y:", "y: () -> void, x:"));
    assert!(
        before.1.contains("[run conditional: callback first]"),
        "{}",
        before.1
    );
    assert!(before.0.contains("\"parameter\": \"first\""));
    assert_eq!(
        swapped.1,
        before.1.replace("callback first", "callback second")
    );
    assert_eq!(
        swapped.0,
        before
            .0
            .replace("\"parameter\": \"first\"", "\"parameter\": \"second\"")
    );
    assert_eq!(before, inspect(source));
    let parked =
        inspect(&source.replace("let _ = print(42)", "sleep(Duration.ns(1)) catch _ => {}"));
    assert!(before.1.contains("[blocks]"));
    assert_eq!(parked.1, before.1.replace("[blocks]", "[parks]"));
    let mut api: Value = serde_json::from_str(&before.0).unwrap();
    let log = api["declarations"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|d| d["name"] == "log")
        .unwrap();
    assert_eq!(log["may_block"], true);
    assert_eq!(log["may_park"], false);
    log["may_block"] = false.into();
    log["may_park"] = true.into();
    assert_eq!(parked.0, format!("{api:#}\n"));
    assert_eq!(before, inspect(source));
}

#[test]
fn inspection_orders_requirements_and_distinguishes_default_and_base_effects() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let inspect = |source: &str| inspect_interfaces(temp.path(), source);
    let source = r#"pub trait Work { fn go(self) }
pub fn run(x: some Work, y: some Work) { y.go(); x.go() }
pub trait Task {
    fn start(self, z: () -> void, a: () -> void) { z(); a(); let _ = print(42) }
}
pub struct Job {}
impl Task for Job {}
"#;
    let before = inspect(source);
    assert!(before.1.contains("[conditional: x.Work.go, y.Work.go]"));
    assert!(
        before
            .1
            .contains("[default conditional: base blocks, callback a, callback z]")
    );
    assert!(
        before
            .1
            .contains("[start conditional: base blocks, callback a, callback z]")
    );
    let api: Value = serde_json::from_str(&before.0).unwrap();
    let default = &api["declarations"][1]["methods"][0]["default_conditional_effects"];
    assert_eq!(default["blocks"], true);
    assert_eq!(
        default,
        &api["impls"][0]["method_effects"][0]["conditional_effects"]
    );
    assert_eq!(
        before,
        inspect(
            &source
                .replace("z(); a()", "a(); z()")
                .replace("y.go(); x.go()", "x.go(); y.go()")
        )
    );
    let after = inspect(&source.replace("; let _ = print(42)", ""));
    assert_eq!(after.1, before.1.replace("base blocks, ", ""));
    assert_eq!(
        after.0,
        before.0.replace("\"blocks\": true", "\"blocks\": false")
    );
}

#[test]
fn review_recovered_read_without_signature_or_path_noise() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    let original =
        "import std.fs\npub fn size() -> int { return 25 }\npub fn limit() -> int { return 50 }\n";
    let edited = original.replace(
        "return 25",
        "let data = fs.read(\"page\", 64) catch _ => return 25; return data.len()",
    );
    let inspect = |text: &str| inspect_interfaces(root, text);
    let before = inspect(original);
    let after = inspect(&edited);
    let mut expected: Value = serde_json::from_str(&before.0).unwrap();
    let size = expected["declarations"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|d| d["name"] == "size")
        .unwrap();
    assert_eq!(size["may_suspend"], false);
    size["may_suspend"] = true.into();
    size["may_block"] = true.into();
    size["may_park"] = true.into();
    assert_eq!(after.0, format!("{expected:#}\n"));
    assert_eq!(
        after.1,
        before.1.replace(
            "size() -> int",
            "size() -> int [may suspend] [parks] [blocks]"
        )
    );
    assert_eq!(after, inspect(&edited.replace("page", "other")));
    assert_eq!(before, inspect(original));
}

#[test]
fn recovering_a_whole_file_read_still_invalidates_drop() {
    let dep = r#"import std.fs
fn load() -> int { return 25 }
pub fn page_size() -> int { return load() }
"#;
    for read in ["read", "read_bytes"] {
        let edit =
            format!("let data = fs.{read}(\"page\", 64) catch _ => return 25; return data.len()");
        dependency_edit(
            "import lib.page_size\nstruct Token {}\nimpl Drop for Token { fn drop(mut self) { let _ = page_size() } }\nfn main() {}\n",
            dep,
            &dep.replace("return 25", &edit),
            Some("Drop.drop must be non-suspending"),
        );
    }
}

#[test]
fn shadowing_a_private_function_with_a_callback_changes_drop_safety() {
    let dep = r#"import std.time.{Duration, sleep}
fn tick() {}
fn wait() { sleep(Duration.ns(0)) catch _ => {} }
fn invoke(callback: () -> void) { tick() }
pub fn flush() { invoke(wait) }
"#;
    // Only the parameter name changes. The identical call now invokes the
    // supplied callable rather than the non-suspending module function.
    dependency_edit(
        "import lib.flush\nstruct Token {}\nimpl Drop for Token { fn drop(mut self) { flush() } }\nfn main() {}\n",
        dep,
        &dep.replace("callback:", "tick:"),
        Some("Drop.drop must be non-suspending"),
    );
}

#[test]
fn changing_which_callback_runs_invalidates_drop() {
    for dep in [
        "pub fn run(a: () -> void, b: () -> void) { a() }\n",
        "fn invoke(a: () -> void, b: () -> void) { a() }\npub fn run(a: () -> void, b: () -> void) { invoke(a, b) }\n",
    ] {
        dependency_edit(
            r#"import lib.run
import std.fs.File
struct Token { xs: List[File] }
impl Drop for Token { fn drop(mut self) { run(|| {}, || { self.xs.clear() }) } }
fn main() {}
"#,
            dep,
            &dep.replace("a()", "b()"),
            Some("[V1010]: Drop.drop must be non-suspending"),
        );
    }
}

#[test]
fn unconditional_blocking_invalidates_a_conditional_callback_contract() {
    // The callback requirements and aggregate flags stay the same, but even
    // a safe callback can no longer discharge the whole effect.
    dependency_edit(
        "import lib.run\nstruct Token {}\nimpl Drop for Token { fn drop(mut self) { run(|| {}) } }\nfn main() {}\n",
        "pub fn run(f: () -> void) { f() }\n",
        "pub fn run(f: () -> void) { f(); let _ = print(42) }\n",
        Some("[V1010]: Drop.drop must be non-suspending; this operation may block"),
    );
}

#[test]
fn changing_which_generic_collection_is_cleared_invalidates_drop() {
    // Both versions may suspend in general; only the second destroys File here.
    let dep = r#"fn reset[A, B](mut left: List[A], mut right: List[B]) { left.clear() }
pub fn outer[A, B](mut a: List[A], mut b: List[B]) { reset(mut a, mut b) }
"#;
    dependency_edit(
        r#"import lib.outer
import std.fs.File
struct Token { ints: List[int], files: List[File] }
impl Drop for Token { fn drop(mut self) { outer(mut self.ints, mut self.files) } }
fn main() {}
"#,
        dep,
        &dep.replace("left.clear()", "right.clear()"),
        Some("[V1010]: Drop.drop must be non-suspending"),
    );
}

#[test]
fn private_generic_effects_invalidate_drop_through_public_wrapper() {
    let dep = r#"import std.time.{Duration, sleep}
struct Sink {}
impl TextSink for Sink {
    type Error = int
    fn write_str(mut self, s: Str) -> ! int {}
}
fn helper[T: Display](x: T) { var s = Sink {}; x.display(mut s) catch _ => {} }
pub fn show[T: Display](x: T) { helper(x) }
"#;
    dependency_edit(
        "import lib.show\nstruct Token {}\nimpl Drop for Token { fn drop(mut self) { show(42) } }\nfn main() {}\n",
        dep,
        &dep.replace("var s", "sleep(Duration.ns(0)) catch _ => {}; var s"),
        Some("Drop.drop must be non-suspending"),
    );
}

#[test]
fn private_layout_edits_recheck_transfer_and_purity() {
    for (before, after, body, needle) in [
        (
            "u8",
            "u64",
            "fn require[T: Transfer]() {}\nfn main() { require.[(u8, Cell)]() }",
            "Transfer",
        ),
        (
            "int",
            "List[u8]",
            "pure fn consume(take c: Cell) {}\nfn main() {}",
            "pure",
        ),
    ] {
        let dep = format!("pub struct Cell {{ hidden: {before} }}\n");
        dependency_edit(
            &format!("import lib.Cell\n{body}\n"),
            &dep,
            &dep.replace(before, after),
            Some(needle),
        );
        let dep = format!(
            "struct Hidden[A, B] {{ first: A }}\npub struct Cell {{ hidden: Hidden[{before}, {after}] }}\n"
        );
        dependency_edit(
            &format!("import lib.Cell\n{body}\n"),
            &dep,
            &dep.replace("[A, B]", "[B, A]"),
            Some(needle),
        );
    }
}

#[test]
fn unrelated_edit_preserves_comptime_and_wrapping_reducer_checks() {
    for (caller, decl) in [
        (
            "import lib.choose\nfn main() { choose.[2]() }",
            "pub fn choose[const N: int]() { comptime if N > 0 {} }",
        ),
        (
            "import std.compute\nimport lib.wrap\nportable fn id(x: u32) -> u32 { return x }\nfn main() -> ! compute.Error { let t = compute.Tensor.from_span([1u32; 4])?; let _ = compute.map_reduce(.Cpu, t, id, wrap, seed: 0u32, policy: .WrappingSum)? }",
            "pub portable fn wrap(a: u32, b: u32) -> u32 { return a.wrapping_add(b) }",
        ),
    ] {
        let dep = format!("fn helper() -> int {{ return 1 }}\n{decl}\n");
        dependency_edit(caller, &dep, &dep.replace("return 1", "return 1 + 1"), None);
    }
}

#[test]
fn disk_checks_isolate_targets_across_dependency_edits() {
    use vero::checked::{
        Constant,
        inspect::{Format, Selection},
    };
    use vero::db::{CompilerHost, SelectionMode};
    use vero::diag::SourceMap;
    use vero::pkg::Target;

    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    write(
        root,
        "vero.toml",
        "[package]\nname='app'\n[dependencies.lib]\npath='lib'\n",
    );
    write(root, "lib/vero.toml", "[package]\nname='lib'\n");
    let caller = write(
        root,
        "src/lib.vro",
        r#"import lib.{Scale, echo}
import std.ffi.CChar
pub const Ratio = 8 / Scale
pub fn forward(c: CChar) -> CChar { return echo(c) }
"#,
    );
    let source = r#"import std.ffi.CChar
pub const Scale = comptime if target.os == .None { 2 } else { 4 }
pub fn echo(c: CChar) -> CChar { return c }
"#;
    let dep = write(root, "lib/src/lib.vro", source);
    let host = CompilerHost::default();
    let db = host.database(SelectionMode::Compile);
    let mut sources = SourceMap::default();
    let hosted = db.load_disk(root, None, None, false, &mut sources).unwrap();
    let bare = db
        .load_disk_for_target(root, None, None, false, &mut sources, Target::AARCH64_NONE)
        .unwrap();
    assert_eq!(hosted.graph().target, Target::host());
    assert_eq!(bare.graph().target.triple, "aarch64-none-elf");

    // Same paths and bytes, two different checked programs in the same database.
    let caching = vero::cache::enabled();
    for (input, expected) in [(&hosted, 2), (&bare, 4)] {
        let query = input.query();
        assert!(!query.cached_check());
        assert!(
            query
                .cached_inspection(Selection::Module, Format::Api)
                .is_none()
        );
        let verified = query.prepare(&mut sources).unwrap().verify();
        let program = verified
            .checked
            .unwrap_or_else(|e| panic!("{}", e.render_human(&verified.sources)));
        let ratio = program.consts.iter().find(|c| c.name == "Ratio").unwrap();
        assert_eq!(ratio.value, Constant::Integer(expected));
        query.store_check(
            verified.hir.as_ref().unwrap(),
            &program,
            &verified.sources,
            None,
        );
    }
    for input in [&bare, &hosted] {
        let query = input.query();
        assert_eq!(query.cached_check(), caching);
        assert_eq!(
            query
                .cached_inspection(Selection::Module, Format::Api)
                .is_some(),
            caching
        );
    }

    // Rechecking just the dependency must use the same target as its caller.
    for (arm, affected, unaffected) in [("{ 2 }", &bare, &hosted), ("{ 4 }", &hosted, &bare)] {
        fs::write(&dep, source.replace(arm, "{ 0 }")).unwrap();
        assert_eq!(unaffected.query().cached_check(), caching);
        let query = affected.query();
        assert!(!query.cached_check());
        let verified = query.prepare(&mut sources).unwrap().verify();
        let error = verified.checked.unwrap_err();
        assert_eq!(error.code, "V1010");
        assert_eq!(
            verified.sources.get(error.primary.unwrap().file).path,
            caller.canonicalize().unwrap()
        );

        fs::write(&dep, source).unwrap();
        let repaired = affected.query();
        assert_eq!(repaired.cached_check(), caching);
        let verified = repaired.prepare(&mut sources).unwrap().verify();
        verified.checked.unwrap();
    }
}

#[test]
fn dependency_const_mir_ignores_locations_but_rechecks_caller_evaluation() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'app'\n[dependencies.lib]\npath = 'lib'\n",
    );
    write(root, "lib/vero.toml", "[package]\nname = 'lib'\n");
    let caller = write(
        root,
        "src/main.vro",
        "import lib.square\nconst Ratio = 1 / (square(2) - 3)\nfn main() { assert(Ratio == 1) }\n",
    );
    let source =
        "fn helper() -> int { return 1 }\npub const fn square(n: int) -> int { return n * n }\n";
    let dep = write(root, "lib/src/lib.vro", source);
    success(root, &["check"]);
    let record = check_record(root);
    age(&record);
    let shifted = source.replace("return 1", "return 200");
    fs::write(&dep, &shifted).unwrap();
    success(root, &["check"]);
    assert!(reused(&record));
    fs::write(&dep, shifted.replace("n * n", "n + 1")).unwrap();
    same_error(root, &["check"], &caller);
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
        &["inspect", "--mir"],
        &["inspect", "--mir", "--json"],
        &["inspect", "--mir", "--opt", "2"],
        &["inspect", "--mir", "--opt", "2", "--json"],
        &["inspect", "--mir", "--opt", "3", "--json"],
        &[
            "inspect", "--mir", "--opt", "3", "--json", "--decl", "price",
        ],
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

#[test]
fn cached_private_generic_closure_suspension_edit_invalidates_drop() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'app'\n[dependencies.lib]\npath = 'lib'\n",
    );
    write(root, "lib/vero.toml", "[package]\nname = 'lib'\n");
    let helper_src = r#"import std.io.Write
import std.time.{Duration, sleep}
fn noop() {}
fn wait() { sleep(Duration.ns(1)) catch _ => {} }
fn inner[W: Write](mut w: W) -> ! W.Error {
    let f: fn() -> void = || { noop() }
    f()
    print(42, to: mut w)?;
}
pub fn emit[W: Write](mut w: W) -> ! W.Error {
    inner(mut w)?;
}
"#;
    let dep = write(root, "lib/src/lib.vro", helper_src);
    let main = write(
        root,
        "src/main.vro",
        r#"import std.io.Write
import lib.emit
struct Quiet {}
impl Write for Quiet {
    type Error = int
    fn write_all(mut self, data: [u8]) -> ! int {}
}
struct Guard {}
impl Drop for Guard {
    fn drop(mut self) {
        var q = Quiet {}
        emit(mut q) catch _ => {}
    }
}
fn main() { let _ = Guard {} }
"#,
    );
    success(root, &["check"]);
    fs::write(&dep, helper_src.replace("{ noop() }", "{ wait() }")).unwrap();
    same_diagnostic(root, &["check"], &main, "V1010");
}

#[cfg(target_os = "linux")]
#[test]
fn non_utf8_module_path_reports_the_same_error_with_or_without_the_cache() {
    use std::os::unix::ffi::OsStrExt;
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let app = dir.path();
    write(app, "vero.toml", "[package]\nname = 'app'\n");
    write(app, "src/main.vro", "fn main() {}\n");
    let module = app
        .join("src")
        .join(std::ffi::OsStr::from_bytes(b"module-\xff"));
    write(&module, "lib.vro", "pub fn work() {}\n");
    let cached = vero(app, &["check", "--all"]);
    let fresh = vero(app, &["check", "--all", "--no-cache"]);
    assert_eq!(cached.status.code(), Some(1), "{cached:?}");
    assert_eq!(cached.stderr, fresh.stderr);
    assert!(
        String::from_utf8_lossy(&cached.stderr).contains("V0002"),
        "{cached:?}"
    );
}

#[test]
fn dependency_must_use_changes_invalidate_cached_check() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let lib = dir.path().join("lib");
    let app = dir.path().join("app");
    write(&lib, "vero.toml", "[package]\nname = \"lib\"\n");
    let lib_src = write(
        &lib,
        "src/lib.vro",
        "pub fn request() -> int { return 7 }\n",
    );
    write(
        &app,
        "vero.toml",
        "[package]\nname = \"app\"\n\n[dependencies]\nlib = { path = \"../lib\" }\n",
    );
    let main = write(
        &app,
        "src/main.vro",
        "import lib.request\nfn main() {\n    request()\n    assert(true)\n}\n",
    );
    success(&app, &["check"]);
    fs::write(
        &lib_src,
        "@must_use\npub fn request() -> int { return 7 }\n",
    )
    .unwrap();
    same_diagnostic(&app, &["check"], &main, "V1010");

    let api = "pub struct Job {}\npub trait Inspect {\n    fn score(self) -> int\n}\nimpl Inspect for Job { fn score(self) { return 9 } }\n";
    fs::write(&lib_src, api).unwrap();
    let caller = "import lib.{Job, Inspect}\nfn main() { Job {}.score(); assert(true) }\n";
    fs::write(&main, caller).unwrap();
    success(&app, &["check"]);
    fs::write(
        &lib_src,
        api.replace("    fn score", "    @must_use\n    fn score"),
    )
    .unwrap();
    same_diagnostic(&app, &["check"], &main, "V1010");
    fs::write(&lib_src, api).unwrap();
    success(&app, &["check"]);
    success(&app, &["check", "--no-cache"]);
    fs::write(
        &lib_src,
        api.replace("    fn score", "    @must_use\n    fn score"),
    )
    .unwrap();
    fs::write(&main, caller.replace("Job {}", "let _ = Job {}")).unwrap();
    success(&app, &["check"]);
    success(&app, &["check", "--no-cache"]);
}

#[test]
fn wildcard_ambiguity_invalidates_cached_check() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let lib = dir.path().join("lib");
    let app = dir.path().join("app");
    write(&lib, "vero.toml", "[package]\nname = \"lib\"\n");
    write(&lib, "src/a/lib.vro", "pub fn pick() {}\n");
    write(&lib, "src/b/lib.vro", "pub fn pick() {}\n");
    let facade = write(&lib, "src/lib.vro", "import .a\nimport .b\n");
    write(
        &app,
        "vero.toml",
        "[package]\nname = \"app\"\n\n[dependencies]\nlib = { path = \"../lib\" }\n",
    );
    write(&app, "src/local/lib.vro", "pub fn pick() {}\n");
    let main = write(
        &app,
        "src/main.vro",
        "import lib.*\nimport .local.*\nfn main() { pick() }\n",
    );
    success(&app, &["check"]);
    fs::write(&facade, "pub import .a.*\npub import .b.*\n").unwrap();
    same_diagnostic(&app, &["check"], &main, "V0404");
}
