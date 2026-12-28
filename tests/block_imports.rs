use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::Command;
use vero::util::TempDir;

fn put(root: &Path, path: &str, source: &str) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, source).unwrap();
}

fn package() -> TempDir {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    put(
        root,
        "vero.toml",
        "[package]\nname = 'app'\nentry = 'src/app'\n[dependencies]\nwidgets = {path = 'dep'}\n",
    );
    put(root, "dep/vero.toml", "[package]\nname = 'models'\n");
    put(
        root,
        "dep/src/lib.vro",
        "pub import .model.{Record, Size, make}\n",
    );
    put(
        root,
        "dep/src/model/lib.vro",
        r#"pub struct Record { pub n: int }
pub trait Size { fn size(self) -> int }
impl Size for Record { fn size(self) -> int { return self.n } }
pub fn make(n: int) -> Record { return Record { n } }
"#,
    );
    put(
        root,
        "src/app/sub/lib.vro",
        "pub fn answer() -> int { return 42 }\nfn secret() {}\n",
    );
    put(
        root,
        "src/other/lib.vro",
        "pub fn answer() -> int { return 7 }\n",
    );
    dir
}

fn invoke(dir: &TempDir, args: &[&str], code: i32) -> std::process::Output {
    let result = Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(dir.path())
        .args(args)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(code), "{result:?}");
    result
}

fn reject(dir: &TempDir, source: &str, line: u64, needle: &str) -> Value {
    put(dir.path(), "src/app/main.vro", source);
    let result = invoke(dir, &["check", "--message-format", "json"], 1);
    let error: Value = serde_json::from_slice(&result.stderr).unwrap();
    assert_eq!(error["class"], "invalid_source", "{error}");
    assert_eq!(error["primary"]["line"], line, "{error}");
    assert!(
        error["message"].as_str().unwrap().contains(needle),
        "{error}"
    );
    assert!(error["hint"].is_string(), "{error}");
    error
}

#[test]
fn public_alias_precedes_a_physical_child_in_either_file_order() {
    let dir = package();
    let root = dir.path();
    put(
        root,
        "src/app/real/lib.vro",
        "pub fn value() -> int { return 1 }\n",
    );
    put(
        root,
        "src/app/x/lib.vro",
        "pub fn value() -> int { return 2 }\n",
    );
    put(
        root,
        "src/app/main.vro",
        "import .x.value\nfn main() { print(value())? }\n",
    );
    for export in [
        "pub import .real as x",
        "pub import .{real as x}",
        "pub import actual as x\nimport .real as actual",
    ] {
        for file in ["src/app/a.vro", "src/app/z.vro"] {
            put(root, file, export);
            assert_eq!(invoke(&dir, &["run"], 0).stdout, b"1\n", "{file}: {export}");
            fs::remove_file(root.join(file)).unwrap();
        }
    }
    // A re-export of the child itself must still have a concrete base case.
    put(root, "src/app/z.vro", "pub import .x\n");
    assert_eq!(invoke(&dir, &["run"], 0).stdout, b"2\n");
}

#[test]
fn unordered_file_imports_shadow_exports_and_explicit_paths_beat_wildcards() {
    let dir = package();
    let root = dir.path();
    put(root, "src/app/facade/lib.vro", "pub fn sub() {}\n");
    for (export, imports) in [
        (
            "pub import ..other as x",
            "import x.answer\nimport .sub as x",
        ),
        ("pub import .facade.*", "import .sub.answer"),
    ] {
        put(
            root,
            "src/app/main.vro",
            &format!("{imports}\nfn main() {{ print(answer())? }}\n"),
        );
        for file in ["src/app/a.vro", "src/app/z.vro"] {
            put(root, file, export);
            assert_eq!(
                invoke(&dir, &["run"], 0).stdout,
                b"42\n",
                "{file}: {export}"
            );
            fs::remove_file(root.join(file)).unwrap();
        }
    }
}

#[test]
fn explicit_names_hide_standard_wildcard_traits() {
    let dir = package();
    reject(
        &dir,
        r#"import std.io.*
import std.buffer.Reader
struct Read {}
fn main() {
    var input = Reader.new(stdin(), 4)?
    var bytes = [0u8]
    let _ = input.read(mut bytes)?
}
"#,
        7,
        "unknown method read",
    );
}

#[test]
fn inactive_tests_do_not_add_import_edges_to_compile_graphs() {
    let dir = package();
    put(
        dir.path(),
        "src/app/main.vro",
        "fn main() {}\ntest \"support\" { import .helper.ok; ok() }\n",
    );
    put(
        dir.path(),
        "src/app/helper/lib_test.vro",
        "pub fn ok() { assert(true) }\n",
    );
    for args in [
        &["check"][..],
        &["check", "--all"],
        &["build"],
        &["inspect", "--api"],
        &["test", "--filter", "support"],
    ] {
        invoke(&dir, args, 0);
    }
}

#[test]
fn local_graph_edges_types_traits_and_shadowing_execute_natively() {
    let dir = package();
    put(
        dir.path(),
        "src/app/main.vro",
        r#"import ..other as api
struct Reader { n: int }
impl Reader {
    fn read(self) -> int {
        import widgets as model
        import model.{Record as Row, Size as Measure, make}
        let row: Row = make(self.n)
        return row.size()
    }
}
fn example(answer: int) -> int {
    assert(answer == 3)
    if true {
        import .sub as api
        import api.answer
        assert(api.answer() == 42)
        assert(answer() == 42)
        if true {
            import "../other" as api
            assert(api.answer() == 7)
            let local_answer = 5
            assert(local_answer == 5)
        }
        assert(answer() == 42)
    }
    assert(api.answer() == 7)
    return answer
}
fn main() {
    import std.path.{is_absolute as absolute}
    import std.math as math
    assert(absolute("/path"))
    assert(math.sqrt(9.0) == 3.0)
    if true {
        import std.math.*
        assert(sqrt(4.0) == 2.0)
    }
    let r = Reader { n: 42 }
    assert(r.read() == 42)
    assert(example(3) == 3)
    let n = if true { import .sub.*; answer() } else { 0 }
    assert(n == 42)
    import widgets.make
    let row = make(4)
    let pair = if true { import widgets.Size; (row.size(), 0) } else { (1, 2) }
    assert(pair.0 == 4)
    let calculate = |x: int| { import .sub.answer; return answer() + x }
    assert(calculate(1) == 43)
}
"#,
    );
    invoke(&dir, &["run"], 0);
    put(
        dir.path(),
        "src/app/main_test.vro",
        r#"test "local trait" {
    import widgets.{Size, make}
    assert(make(4).size() == 4)
    import ..other.answer as seven
    assert(seven() == 7)
}
"#,
    );
    invoke(&dir, &["test", "src/app"], 0);
    put(
        dir.path(),
        "src/app/sub/lib.vro",
        "pub fn answer() -> int { return missing() }\n",
    );
    let edited = invoke(&dir, &["check"], 1);
    assert!(String::from_utf8_lossy(&edited.stderr).contains("sub/lib.vro:1:"));
}

#[test]
fn imports_have_statement_order_and_never_escape_their_block() {
    let dir = package();
    for (source, line) in [
        ("fn f() {\n    answer()\n    import .sub.answer\n}", 2),
        (
            "fn f() {\n    if true { import .sub.answer }\n    answer()\n}",
            3,
        ),
        ("fn f() { import .sub.answer }\nfn g() { answer() }", 2),
        (
            "fn f() {\n    if true { import .sub.answer } else {\n        answer()\n    }\n}",
            3,
        ),
    ] {
        reject(&dir, source, line, "unresolved callable");
    }
    reject(&dir, "fn f() {\n    pub import .sub\n}", 2, "pub import");
    reject(&dir, "fn f() {\n    import .sub.secret\n}", 2, "private");
    reject(
        &dir,
        "fn f() {\n    import std.math.missing\n}",
        2,
        "unresolved standard import",
    );
    reject(
        &dir,
        "import .sub as m\nfn f(m: int) {\n    import m.answer\n}",
        3,
        "local value",
    );
    reject(
        &dir,
        "fn f() {\n    import .sub.answer\n    import ..other.answer\n}",
        3,
        "duplicate import",
    );
    reject(
        &dir,
        "fn f() {\n    import widgets.model\n}",
        2,
        "no public member",
    );
}

#[test]
fn trait_imports_do_not_leak_through_module_aliases_or_sibling_branches() {
    let dir = package();
    reject(
        &dir,
        r#"fn f() -> int {
    import widgets as w
    let row = w.make(1)
    return if true { import w.Size; row.size() } else {
        row.size()
    }
}"#,
        5,
        "unknown method size",
    );
    reject(
        &dir,
        r#"fn f() -> int {
    import widgets.{make, Size}
    let row = make(1)
    return if true {
        import .sub as Size
        row.size()
    } else { 0 }
}"#,
        6,
        "unknown method size",
    );
}

#[test]
fn alias_failures_distinguish_a_missing_leaf_from_a_cycle() {
    let dir = package();
    reject(&dir, "import absent", 1, "unresolved import root");
    let missing = reject(
        &dir,
        "import a as b\nimport missing as a",
        2,
        "unresolved import root",
    );
    assert!(!missing["message"].as_str().unwrap().contains("cycle"));
    let cycle = reject(&dir, "import a as b\nimport b as a", 1, "alias cycle");
    assert_eq!(missing["code"], "V0402");
    assert_eq!(cycle["code"], "V0406");
    reject(
        &dir,
        "fn f() {\n    import .sub.absent\n}",
        2,
        "no public member",
    );
}
