use super::*;
use std::collections::BTreeMap;

const MANIFEST: &str = "[package]\nname = 'editor'\nentry = 'src'\n";

fn project() -> TempDir {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    write(temp.path(), "vero.toml", MANIFEST);
    temp
}

fn reports(client: &mut Client, file: &str) -> BTreeMap<String, Value> {
    let mut reports = BTreeMap::new();
    client.request_observing(
        "textDocument/documentSymbol",
        json!({"textDocument":{"uri":file}}),
        |msg| {
            if msg["method"] == "textDocument/publishDiagnostics" {
                let p = &msg["params"];
                reports.insert(
                    p["uri"].as_str().unwrap().to_owned(),
                    p["diagnostics"].clone(),
                );
            }
        },
    );
    reports
}

fn symbols(client: &mut Client, file: &str) -> Value {
    client.request(
        "textDocument/documentSymbol",
        json!({"textDocument":{"uri":file}}),
    )
}

#[test]
fn a_new_mut_parameter_points_back_to_the_provider() {
    let temp = project();
    let root = temp.path();
    let api = "pub fn update(x: int) {}\n";
    let source = "import .counter.update\nfn main() { update(42) }\n";
    let provider = uri(&write(root, "src/counter/lib.vro", api));
    let file = uri(&write(root, "src/main.vro", source));
    let mut client = Client::launch(root);
    client.open(&file, source);
    client.open(&provider, api);
    assert_eq!(reports(&mut client, &file)[&file], json!([]));
    client.change(&provider, 2, "pub fn update(mut x: int) { x += 1 }\n");
    let report = reports(&mut client, &provider);
    let fault = &report[&file][0];
    assert_eq!(fault["code"], "V1003", "{report:?}");
    assert_eq!(fault["range"], range(1, 19, 21));
    assert_eq!(fault["relatedInformation"][0]["location"]["uri"], provider);
    client.change(
        &file,
        2,
        &source.replace("update(42)", "var x = 42; update(mut x)"),
    );
    assert_eq!(reports(&mut client, &file)[&file], json!([]));
    client.finish();
}

#[test]
fn cursor_steps_require_exact_errors_after_a_provider_edit() {
    let temp = project();
    let root = temp.path();
    let lib =
        "pub enum Problem { Input(int) }\npub fn next() -> int? ! Problem { fail .Input(1) }\n";
    let source = r#"import .feed.{Problem, next}
fn scan() -> ! Problem {
    for let Some(n) = next()? { break }
    let _ = next()?
}
fn main() {}
"#;
    let provider = uri(&write(root, "src/feed/lib.vro", lib));
    let file = uri(&write(root, "src/main.vro", source));
    let mut client = Client::launch(root);
    client.open(&file, source);
    client.open(&provider, lib);
    assert_eq!(reports(&mut client, &file)[&file], json!([]));
    client.change(
        &provider,
        2,
        &lib.replace("! Problem { fail .Input(1)", "! int { fail 1"),
    );
    let report = reports(&mut client, &provider);
    let error = &report[&file][0];
    assert_eq!(error["range"], range(2, 22, 29), "{error}");
    assert_eq!(error["message"], "cannot propagate int as Problem");
    let mapped = source.replace("next()?", "next() catch e => fail .Input(e)");
    client.change(&file, 2, &mapped);
    assert_eq!(reports(&mut client, &file)[&file], json!([]));
    client.finish();
}

#[test]
fn borrowing_a_diagnostic_requires_a_provider_edit_before_the_reader_is_frozen() {
    let temp = project();
    let root = temp.path();
    let owned = r#"pub view enum Problem { Bad(Text) }
pub fn decode(line: Str) -> int ! Problem {
    return int.parse(line) catch _ => fail .Bad(text(line) catch _ => trap())
}
"#;
    let main = r#"import .record.decode
fn main() {
    var buf = TextBuilder.new()
    buf.append("wrong")?
    let r = decode(buf.str())
    buf.clear()
    if let Err(.Bad(word)) = r { print(word)? }
}
"#;
    let provider = uri(&write(root, "src/record/lib.vro", owned));
    let caller = uri(&write(root, "src/main.vro", main));
    let mut client = Client::launch(root);
    client.open(&caller, main);
    client.open(&provider, owned);
    assert_eq!(reports(&mut client, &provider)[&caller], json!([]));

    let borrowed = owned
        .replace("Bad(Text)", "Bad(Str)")
        .replace("text(line) catch _ => trap()", "line");
    client.change(&provider, 2, &borrowed);
    let report = reports(&mut client, &provider);
    let fault = &report[&provider][0];
    assert_eq!(fault["code"], "V1005", "{report:?}");
    assert_eq!(fault["range"]["start"]["line"], 2);
    assert!(
        fault["relatedInformation"][0]["message"]
            .as_str()
            .unwrap()
            .contains("value line"),
        "{fault}"
    );

    let published = borrowed.replace("! Problem {", "! Problem from value line {");
    client.change(&provider, 3, &published);
    let report = reports(&mut client, &provider);
    assert_eq!(report[&provider], json!([]));
    assert_eq!(report[&caller][0]["code"], "V1004", "{report:?}");
    assert_eq!(report[&caller][0]["range"]["start"]["line"], 5);
    let released = main
        .replace("    buf.clear()\n", "")
        .replace("print(word)? }", "print(word)? }\n    buf.clear()");
    client.change(&caller, 2, &released);
    assert_eq!(reports(&mut client, &caller)[&caller], json!([]));
    client.finish();
}

#[test]
fn changing_a_policy_error_invalidates_only_its_propagation_site() {
    let temp = project();
    let root = temp.path();
    let policy = r#"pub enum Setup { Negative }
pub enum Score { Invalid }
pub enum Revised { Negative, Invalid }
pub fn prepare(limit: int) -> (pure (int) -> Result[int, Score]) + Send ! Setup {
    if limit < 0 { fail .Negative }
    return own |x| if x < 0 { Err(.Invalid) } else { Ok(x + limit) }
}
"#;
    let source = r#"import .record.{prepare, Setup, Score}
enum Failure { Build(Setup), Call(Score) }
fn apply(limit: int) -> int ! Failure {
    let rule = prepare(limit) catch e => fail .Build(take e)
    return rule(3) catch e => fail .Call(take e)
}
fn main() {}
"#;
    let provider = uri(&write(root, "src/record/lib.vro", policy));
    let file = uri(&write(root, "src/main.vro", source));
    let mut client = Client::launch(root);
    client.open(&file, source);
    client.open(&provider, policy);
    assert_eq!(reports(&mut client, &file)[&file], json!([]));
    for (version, old, new, line) in [
        (2, "! Setup", "! Revised", 3),
        (3, "int, Score]", "int, Revised]", 4),
    ] {
        client.change(&provider, version, &policy.replace(old, new));
        let report = reports(&mut client, &provider);
        let errors = report[&file].as_array().unwrap();
        assert_eq!(errors.len(), 1, "{report:?}");
        assert_eq!(errors[0]["range"]["start"]["line"], line);
        assert!(
            errors[0]["message"].as_str().unwrap().contains("Revised"),
            "{errors:?}"
        );
    }
    client.finish();
}

#[test]
fn scoring_policy_keeps_its_contract_across_private_edits() {
    let temp = project();
    let root = temp.path();
    let policy = r#"fn exceeds(old: int, next: int) -> bool { return next > old }
pub pure fn improves(old: int?, next: int) -> bool {
    return if let Some(value) = old { exceeds(value, next) } else { true }
}

pub fn capped(config: [int]) -> (pure (int) -> int) + Send {
    let limit = config[0]
    return own |x| if x > limit { limit } else { x }
}
"#;
    let path = write(root, "src/policy/lib.vro", policy);
    let file = uri(&path);
    let main = r#"import .policy.{capped, improves}

pure fn winner(xs: [int], score: pure (int) -> int) -> int? {
    var best: int? = None
    var position: int? = None
    for i in 0..xs.len() {
        let value = score(xs[i])
        if not improves(best, value) { continue }
        best = Some(value)
        position = Some(i)
    }
    return position
}

fn main() {
    var config = [7]
    let rule = capped(config[..])
    config[0] = 10
    let samples = [3, 7, 7, 2]
    assert((winner(samples[..], rule) ?? -1) == 1)
    let rising = [3, 7, 9]
    assert((winner(rising[..], rule) ?? -1) == 1)
    assert((winner(rising[..], capped(config[..])) ?? -1) == 2)
    scope s {
        let Ok(h) = s.spawn(take rule, |r| winner(rising[..], r)) else { assert(false); return }
        assert(((take h).join() ?? -1) == 1)
    }
}
"#;
    let caller = uri(&write(root, "src/main.vro", main));
    let mut client = Client::launch(root);
    client.open(&caller, main);
    client.open(&file, policy);
    let verify = || {
        let api = vero(root, &["inspect", "src/policy", "--api"]);
        let text = String::from_utf8(api.stdout.clone()).unwrap();
        success(api);
        assert!(text.contains("pub pure fn improves"), "{text}");
        assert!(text.contains("(pure (int) -> int) + Send"), "{text}");
        for args in [&["run"][..], &["run", "--no-cache"]] {
            let out = vero(root, args);
            assert!(out.stdout.is_empty(), "{out:?}");
            success(out);
        }
        text
    };
    let original = verify();
    let changed = policy
        .replace("let limit = config[0]", "let limits = [config[0]]")
        .replace("x > limit { limit }", "x > limits[0] { limits[0] }");
    client.change(&file, 2, &changed);
    assert_eq!(reports(&mut client, &file)[&file], json!([]));
    fs::write(&path, &changed).unwrap();
    assert_eq!(original, verify());

    let retained = changed.replace("let limits = [config[0]]", "let limits = config");
    let logging = policy.replace(
        "return next > old",
        "print(1) catch _ => {}; return next > old",
    );
    let noisy_rule = policy.replace(
        "own |x| if x > limit { limit } else { x }",
        "own |x| { print(x) catch _ => assert(false); return x }",
    );
    let local = format!(
        "import std.sync.Shared\n{}",
        policy.replace(
            "return own |x| if x > limit { limit } else { x }",
            "let local = Shared.new(limit) catch _ => trap()\n    return own |x| { let _ = local.share(); return x }"
        )
    );
    for (version, edit, expected) in [
        (3, retained, "opaque view result"),
        (4, logging, "pure"),
        (5, noisy_rule, "pure contract"),
        (6, local, "does not implement Send"),
    ] {
        client.change(&file, version, &edit);
        let report = reports(&mut client, &file);
        let error = &report[&file][0];
        assert!(
            error["message"].as_str().unwrap().contains(expected),
            "{error}"
        );
        fs::write(&path, &edit).unwrap();
        for fresh in [false, true] {
            let mut command = cli(root, &["check", "--message-format", "json"]);
            if fresh {
                command.arg("--no-cache");
            }
            let out = command.output().unwrap();
            assert!(!out.status.success());
            let diag: Value = serde_json::from_slice(&out.stderr).unwrap();
            assert_eq!(diag["code"], error["code"]);
            assert_eq!(diag["message"], error["message"]);
            if expected == "pure" {
                assert_eq!(error["range"]["start"]["line"], 0, "{error}");
                let hint = diag["hint"].as_str().unwrap();
                assert!(
                    hint.contains("exceeds") && hint.contains("improves"),
                    "{diag}"
                );
            }
        }
    }
    let lost_send = policy.replace(" + Send", "");
    client.change(&file, 7, &lost_send);
    let report = reports(&mut client, &file);
    assert!(
        report[&caller][0]["message"]
            .as_str()
            .unwrap()
            .contains("requires Send"),
        "{report:?}"
    );
    client.change(&file, 8, policy);
    assert_eq!(reports(&mut client, &file)[&file], json!([]));
    client.finish();
}

#[test]
fn opening_a_new_sibling_repairs_the_unedited_caller_immediately() {
    let temp = project();
    let main = "fn main() { assert(FRESH == 7) }\n";
    let caller = uri(&write(temp.path(), "src/main.vro", main));
    let sibling = caller.replace("main.vro", "fresh.vro");
    let mut client = Client::launch(temp.path());
    client.open(&caller, main);
    let error = &client.diagnostics(&caller)["diagnostics"][0];
    assert!(
        error["message"].as_str().unwrap().contains("FRESH"),
        "{error}"
    );
    client.open(&sibling, "const FRESH: i64 = 7\n");
    let report = reports(&mut client, &caller);
    assert_eq!(report[&caller], json!([]));
    assert_eq!(report[&sibling], json!([]));
    assert_eq!(symbols(&mut client, &sibling)[0]["name"], "FRESH");
    assert_eq!(
        client.request("textDocument/definition", at(&caller, 0, 19))["uri"],
        sibling
    );
    client.close(&sibling);
    assert!(
        !reports(&mut client, &caller)[&caller]
            .as_array()
            .unwrap()
            .is_empty()
    );
    client.finish();
}

#[test]
fn a_new_dependency_sibling_refreshes_only_its_importers_in_a_large_package() {
    let temp = project();
    let root = temp.path();
    let main = "import .model.value\nfn main() { assert(value() == 1) }\n";
    let caller = uri(&write(root, "src/main.vro", main));
    let model = "pub fn value() -> int { return FRESH }\n";
    let dep = uri(&write(root, "src/model/lib.vro", model));
    let mut client = Client::launch(root);
    for i in 0..100 {
        let source = format!("pub fn independent_{i}() {{}}\n");
        let file = write(root, &format!("src/module_{i}/lib.vro"), &source);
        if i % 20 == 0 {
            client.open(&uri(&file), &source);
        }
    }
    client.open(&caller, main);
    client.open(&dep, model);
    assert_eq!(
        reports(&mut client, &dep)[&dep].as_array().unwrap().len(),
        1
    );
    let sibling = dep.replace("lib.vro", "fresh.vro");
    client.open(&sibling, "const FRESH: int = 1\n");
    assert_eq!(
        reports(&mut client, &caller),
        BTreeMap::from([
            (caller.clone(), json!([])),
            (dep.clone(), json!([])),
            (sibling.clone(), json!([]))
        ])
    );
    let symbols = client.request("workspace/symbol", json!({"query":"INDEPENDENT_"}));
    assert_eq!(symbols.as_array().unwrap().len(), 100);
    client.close(&sibling);
    let after = reports(&mut client, &caller);
    assert_eq!(after[&dep].as_array().unwrap().len(), 1);
    assert!(after.contains_key(&caller));
    client.finish();
}

#[test]
fn watched_file_creation_repairs_a_missing_block_import() {
    let temp = project();
    let main = "fn main() { if true { import .helper.ok; ok() } }\n";
    let file = uri(&write(temp.path(), "src/main.vro", main));
    let mut client = Client::launch(temp.path());
    client.open(&file, main);
    assert_eq!(client.diagnostics(&file)["diagnostics"][0]["code"], "V0402");
    let helper = uri(&write(
        temp.path(),
        "src/helper/lib.vro",
        "pub fn ok() {}\n",
    ));
    client.notify(
        "workspace/didChangeWatchedFiles",
        json!({"changes":[{"uri":helper,"type":1}]}),
    );
    assert_eq!(reports(&mut client, &file)[&file], json!([]));
    assert_eq!(
        client.request(
            "textDocument/definition",
            at(&file, 0, column(main, "ok()"))
        )["uri"],
        helper
    );
    client.change(&file, 2, &main.replace(".helper.ok", ".new.helper.ok"));
    assert_eq!(client.diagnostics(&file)["diagnostics"][0]["code"], "V0402");
    let nested = uri(&write(
        temp.path(),
        "src/new/helper/lib.vro",
        "pub fn ok() {}\n",
    ));
    client.notify(
        "workspace/didChangeWatchedFiles",
        json!({"changes":[{"uri":nested,"type":1}]}),
    );
    assert_eq!(reports(&mut client, &file)[&file], json!([]));
    client.finish();
}

#[test]
fn watched_changes_are_batched_scoped_and_clear_deleted_reports() {
    let temp = project();
    let root = temp.path();
    let main = "import .helper.answer\nfn main() { assert(answer() == 7) }\n";
    let caller = uri(&write(root, "src/main.vro", main));
    let other = "pub fn unrelated() {}\n";
    let unrelated = uri(&write(root, "src/other/lib.vro", other));
    let mut client = Client::launch(root);
    client.open(&unrelated, other);
    client.open(&caller, main);
    assert!(
        !reports(&mut client, &caller)[&caller]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let watch = |client: &mut Client, file: &str, kind: u8| {
        client.notify(
            "workspace/didChangeWatchedFiles",
            json!({"changes":[{"uri":file,"type":kind}]}),
        );
        reports(client, &caller)
    };
    let good = "pub fn answer() -> int { return 7 }\n";
    let helper = write(root, "src/helper/lib.vro", good);
    let dep = uri(&helper);
    assert_eq!(
        watch(&mut client, &dep, 1),
        BTreeMap::from([(caller.clone(), json!([]))])
    );
    client.change(&unrelated, 2, "pub fn another() {}\n");
    assert_eq!(
        reports(&mut client, &caller),
        BTreeMap::from([(unrelated.clone(), json!([]))])
    );
    fs::write(&helper, "pub fn answer() -> int { return false }\n").unwrap();
    let changed = watch(&mut client, &dep, 2);
    assert_eq!(changed[&dep][0]["code"], "V1010");
    assert!(!changed.contains_key(&unrelated));
    fs::remove_file(&helper).unwrap();
    let deleted = watch(&mut client, &dep, 3);
    assert_eq!(deleted[&dep], json!([]));
    assert!(!deleted[&caller].as_array().unwrap().is_empty());
    fs::write(&helper, good).unwrap();
    assert_eq!(watch(&mut client, &dep, 1)[&caller], json!([]));
    // A new package boundary hides the unchanged source from its importer.
    let nested = write(root, "src/helper/vero.toml", MANIFEST);
    let boundary = uri(&nested);
    let hidden = watch(&mut client, &boundary, 1);
    let fresh = super::vero(root, &["check", "--no-cache", "--message-format", "json"]);
    assert_eq!(fresh.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&fresh.stderr).unwrap();
    assert_eq!(hidden[&caller][0]["code"], error["code"]);
    assert_eq!(hidden[&caller][0]["message"], error["message"]);
    fs::remove_file(nested).unwrap();
    assert_eq!(watch(&mut client, &boundary, 3)[&caller], json!([]));
    super::success(super::vero(root, &["check", "--no-cache"]));
    let renamed = root.join("src/helper/renamed.vro");
    fs::rename(&helper, &renamed).unwrap();
    client.notify(
        "workspace/didChangeWatchedFiles",
        json!({"changes":[{"uri":dep,"type":3},{"uri":uri(&renamed),"type":1}]}),
    );
    assert_eq!(reports(&mut client, &caller).len(), 1);
    assert_eq!(
        client.request("textDocument/definition", at(&caller, 1, 20))["uri"],
        uri(&renamed)
    );
    let manifest = write(root, "vero.toml", "invalid = [");
    assert!(
        !watch(&mut client, &uri(&manifest), 2)[&caller]
            .as_array()
            .unwrap()
            .is_empty()
    );
    fs::write(&manifest, MANIFEST).unwrap();
    assert_eq!(watch(&mut client, &uri(&manifest), 2)[&caller], json!([]));
    client.finish();
}

#[test]
fn workspace_search_discovers_unopened_packages_and_external_dependencies() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let (lib, app) = pair(
        temp.path(),
        "pub fn needle_lib() {}\n",
        "import lib.needle_lib\nfn needle_app() { needle_lib() }\n",
    );
    let sibling = uri(&write(
        temp.path(),
        "other/src/lib.vro",
        "pub fn needle_sibling() {}\n",
    ));
    write(
        temp.path(),
        "other/vero.toml",
        "[package]\nname = 'other'\n",
    );
    for (root, count) in [(temp.path(), 3), (app.as_path(), 2)] {
        let mut client = Client::launch(root);
        let result = client.request("workspace/symbol", json!({"query":"needle_"}));
        let symbols = result.as_array().unwrap();
        assert_eq!(symbols.len(), count, "{result}");
        assert!(symbols.iter().any(|s| s["location"]["uri"] == uri(&lib)));
        assert_eq!(
            symbols.iter().any(|s| s["location"]["uri"] == sibling),
            count == 3
        );
        client.finish();
    }
}

#[test]
fn current_outlines_survive_parse_and_dependency_errors_and_search_unopened_modules() {
    let temp = project();
    let root = temp.path();
    let main = "import .bad.broken\nfn caller() { broken() }\n";
    let caller = uri(&write(root, "src/main.vro", main));
    write(root, "src/bad/lib.vro", "pub fn broken() { unknown() }\n");
    let hidden = uri(&write(
        root,
        "src/unused/lib.vro",
        "pub struct Needle { n: int }\n",
    ));
    let mut client = Client::launch(root);
    client.open(&caller, main);
    assert_eq!(symbols(&mut client, &caller)[0]["name"], "caller");
    let invalid = "const START = 1\ntype Count = int\nstruct Item { n: int }\nimpl Item { accessor always value(self) -> read int { yield self.n } }\ntrait Show { fn show(self) }\nenum Choice { One }\ntest \"sample\" {}\nfn newNeedle() { let x = }\n";
    client.change(&caller, 2, invalid);
    assert!(
        !client.diagnostics(&caller)["diagnostics"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let outline = symbols(&mut client, &caller);
    let names: Vec<_> = outline
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "START",
            "Count",
            "Item",
            "impl Item",
            "value",
            "Show",
            "show",
            "Choice",
            "sample",
            "newNeedle"
        ]
    );
    let results = client.request("workspace/symbol", json!({"query":"eEdLe"}));
    assert_eq!(results.as_array().unwrap().len(), 2, "{results}");
    assert_eq!(
        results[0]["location"],
        json!({"uri":caller,"range":range(7,3,12)})
    );
    assert_eq!(results[0]["kind"], 12);
    assert_eq!(
        results[1]["location"],
        json!({"uri":hidden,"range":range(0,11,17)})
    );
    assert_eq!(results[1]["kind"], 23);
    client.finish();
}

fn complete(client: &mut Client, file: &str, text: &str) -> BTreeMap<String, u64> {
    let before = text.split_once('|').unwrap().0;
    let line = before.bytes().filter(|b| *b == b'\n').count();
    let pos = at(
        file,
        line,
        before.rsplit('\n').next().unwrap().encode_utf16().count(),
    );
    let result = client.request("textDocument/completion", pos);
    let mut items = BTreeMap::new();
    for item in result.as_array().unwrap() {
        assert!(
            items
                .insert(
                    item["label"].as_str().unwrap().to_owned(),
                    item["kind"].as_u64().unwrap()
                )
                .is_none(),
            "{result}"
        );
    }
    items
}

const MODEL: &str = "pub struct Item { pub count: int }\nimpl Item { pub fn get(self) -> int { return self.count }; fn hidden(self) {} }\npub trait Read { fn read(self) -> int }\nimpl Read for Item { fn read(self) -> int { return self.count } }\npub fn make() -> Item { return Item { count: 1 } }\npub enum State { Ready, Pending(int) }\nfn secret() {}\n";

#[test]
fn completion_uses_scope_receiver_visibility_and_context_even_on_first_open() {
    let temp = project();
    let root = temp.path();
    write(root, "src/model/lib.vro", MODEL);
    write(root, "src/other.vro", "const BASE: int = 5\n");
    let file = uri(&write(root, "src/main.vro", "fn main() {}\n"));
    let prefix = "import .model as m\nimport .model.{Item, State, Read, make as create}\n";
    let check = |prefix: &str, body: &str| {
        let text = format!("{prefix}{body}\n");
        let mut client = Client::launch(root);
        client.open(&file, &text.replace('|', ""));
        let items = complete(&mut client, &file, &text);
        client.finish();
        items
    };
    let methods = check("", "fn run(xs: [u8]) { xs.| }");
    for name in ["position", "chunks", "windows", "lines"] {
        assert_eq!(methods.get(name), Some(&2), "{name}: {methods:?}");
    }
    for name in ["each", "next", "find_map", "try_fold"] {
        assert!(!methods.contains_key(name));
    }
    let names = check(
        prefix,
        "fn run(arg: Item) { if true { let gone = 1 }; let local = create(); |; let later = 2 }",
    );
    for (name, kind) in [
        ("arg", 6),
        ("local", 6),
        ("m", 9),
        ("create", 3),
        ("BASE", 21),
        ("Item", 22),
        ("Read", 8),
        ("State", 13),
        ("run", 3),
    ] {
        assert_eq!(names.get(name), Some(&kind), "{name}: {names:?}");
    }
    for name in ["gone", "later", "make", "secret"] {
        assert!(!names.contains_key(name), "{names:?}");
    }
    for body in [
        "fn run(arg: Item) { arg.| }",
        "fn run() { let x = create(); x.| }",
        "fn run() -> int { return create().| }",
        "fn run(arg: Item) { arg.ge|",
        "struct Holder { item: Item }\nfn run(h: Holder) { h.item.| }",
        "fn run(arg: Item) { let n: int = arg.| }",
    ] {
        let items = check(prefix, body);
        for (name, kind) in [("count", 5), ("get", 2), ("read", 2)] {
            assert_eq!(items.get(name), Some(&kind), "{body}: {items:?}");
        }
        assert!(!items.contains_key("hidden"));
    }
    let arm = check(
        prefix,
        "fn run(s: State) -> int { return match s { .Ready => 0\n.Pending(n) => { let local = 2; |n + local } } }",
    );
    assert_eq!(arm.get("n"), Some(&6));
    assert_eq!(arm.get("local"), Some(&6));
    let after = check(
        prefix,
        "fn run(s: State) { if let .Pending(n) = s { assert(n == 1) }; | }",
    );
    assert!(after.contains_key("s") && !after.contains_key("n"));
    let no_trait = check("import .model.Item\n", "fn run(arg: Item) { arg.| }");
    assert_eq!(no_trait.get("count"), Some(&5));
    assert!(!no_trait.contains_key("read"));
    let module = check(prefix, "fn run() { m.| }");
    assert_eq!(module.get("make"), Some(&3));
    assert!(!module.contains_key("secret"));
    let fs = check("import std.fs as files\n", "fn run() { files.| }");
    assert_eq!(fs.get("read"), Some(&3));
    assert_eq!(fs.get("File"), Some(&22));
    let std = check("", "import std.|");
    for name in ["io", "net", "json", "path", "collections"] {
        assert_eq!(std.get(name), Some(&9));
    }
    for body in [
        "fn run() -> State { return .| }",
        "fn run(s: State) -> int { return match s { .| => 0 } }",
        "fn run(s: State) -> int { return match s { .Ready => 0\n.| => 1 } }",
        "fn run() { let s: State = .| }",
        "fn run() { let _: State = .| }",
        "fn pick(s: State) {}\nfn run() { pick(.|) }",
    ] {
        let variants = check(prefix, body);
        assert_eq!(variants.get("Ready"), Some(&20), "{body}: {variants:?}");
        assert_eq!(variants.get("Pending"), Some(&20));
    }
}

#[test]
fn completion_observes_block_import_order_and_scope() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let (_, app) = pair(temp.path(), MODEL, "fn main() {}\n");
    let file = uri(&app.join("src/main.vro"));
    let mut client = Client::launch(&app);
    for (i, (body, member, kind)) in [
        ("import lib as dep; dep.|", "make", Some(3)),
        ("import lib as dep; dep.|make();", "Item", Some(22)),
        ("import lib.{make as create}; |", "create", Some(3)),
        ("import lib.*; |", "Item", Some(22)),
        ("|; import lib as dep", "dep", None),
        ("if true { import lib as dep }; |", "dep", None),
    ]
    .into_iter()
    .enumerate()
    {
        let text = format!("fn main() {{ {body} }}\n");
        let source = text.replace('|', "");
        if i == 0 {
            client.open(&file, &source);
        } else {
            client.change(&file, i as u64 + 1, &source);
        }
        let items = complete(&mut client, &file, &text);
        assert_eq!(items.get(member).copied(), kind, "{body}: {items:?}");
    }
    client.finish();
}

#[test]
fn standard_completions_match_the_public_inventory() {
    let temp = project();
    let file = uri(&write(temp.path(), "src/main.vro", "fn main() {}\n"));
    let mut client = Client::launch(temp.path());
    client.open(&file, "fn main() {}\n");
    for (version, module) in ["text", "ops", "prelude", "process", "io"]
        .into_iter()
        .enumerate()
    {
        let text = format!("fn main() {{ std.{module}.| }}\n");
        client.change(&file, version as u64 + 2, &text.replace('|', ""));
        let items = complete(&mut client, &file, &text);
        let expected: &[(&str, u64)] = match module {
            "text" => &[("ParseFloatError", 13)],
            "io" => &[
                ("Read", 8),
                ("stdout", 3),
                ("read_exact", 3),
                ("ProgressError", 13),
            ],
            "ops" => &[("PartialOrder", 8), ("TryClone", 8)],
            "prelude" => &[
                ("ParseFloatError", 13),
                ("TryClone", 8),
                ("PartialOrder", 8),
                ("Shared", 22),
                ("Weak", 22),
                ("Arc", 22),
                ("Mutex", 22),
                ("Atomic", 22),
                ("replace", 3),
                ("swap", 3),
            ],
            _ => {
                assert!(!items.contains_key("ProcessStream"));
                &[("Command", 22)]
            }
        };
        for &(name, kind) in expected {
            assert_eq!(items.get(name), Some(&kind), "{module}.{name}: {items:?}");
        }
    }
    client.finish();
}

#[test]
fn last_good_assists_completion_but_not_diagnostics_or_rename() {
    let temp = project();
    let root = temp.path();
    let dep = uri(&write(root, "src/model/lib.vro", MODEL));
    let text = "import .model.Item\nfn run(arg: Item) -> int { return arg.|count }\n";
    let file = uri(&write(root, "src/main.vro", &text.replace('|', "")));
    let mut client = Client::launch(root);
    client.open(&file, &text.replace('|', ""));
    assert_eq!(client.diagnostics(&file)["diagnostics"], json!([]));
    client.open(&dep, "pub struct Broken { ");
    assert!(
        !reports(&mut client, &file)[&dep]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let incomplete = text.replace("count", "");
    client.change(&file, 2, &incomplete.replace('|', ""));
    assert!(
        !reports(&mut client, &file)[&file]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        complete(&mut client, &file, &incomplete).get("count"),
        Some(&5)
    );
    // An incomplete member selection cannot publish the last good header.
    assert_eq!(symbols(&mut client, &file), json!([]));
    assert!(
        client
            .request("textDocument/prepareRename", at(&file, 1, 4))
            .is_null()
    );
    client.finish();
}

#[test]
fn rename_checks_all_participating_callers_and_preserves_aliases() {
    let temp = project();
    let root = temp.path();
    let model = format!("{MODEL}pub const LIMIT: int = 10\npub type Size = int\n");
    let decl = uri(&write(root, "src/model/lib.vro", &model));
    let main = "import .model.{Item, make, State, Read, LIMIT, Size}\nfn run(x: Item, state: State) -> Size { let item = make(); return item.count + x.count + LIMIT }\n";
    let caller = uri(&write(root, "src/main.vro", main));
    let other = "import ..model.{make as create, Item}\nfn use_it() -> int { let x = create(); return x.count }\n";
    let other_uri = uri(&write(root, "src/other/lib.vro", other));
    let mut client = Client::launch(root);
    client.open(&decl, &model);
    assert_eq!(client.diagnostics(&decl)["diagnostics"], json!([]));
    let rename = |client: &mut Client, mut pos: Value, new: &str| {
        pos["newName"] = json!(new);
        client.request("textDocument/rename", pos)
    };
    for (line, token, new, count) in [
        (0, "Item", "Product", 2),
        (0, "count", "total", 2),
        (2, "Read", "Inspect", 1),
        (4, "make", "build", 2),
        (5, "State", "Status", 2),
        (7, "LIMIT", "CAP", 2),
        (8, "Size", "Length", 2),
    ] {
        let col = column(model.lines().nth(line).unwrap(), token);
        let pos = at(&decl, line, col);
        assert_eq!(
            client.request("textDocument/prepareRename", pos.clone()),
            range(line, col, col + token.len()),
            "{token}"
        );
        let edits = rename(&mut client, pos, new);
        assert_eq!(
            edits["changes"][&caller].as_array().map(Vec::len),
            Some(count),
            "{token}: {edits}"
        );
        if token == "make" || token == "count" {
            assert_eq!(
                edits["changes"][&other_uri].as_array().unwrap().len(),
                1,
                "{edits}"
            );
        }
    }
    client.open(&caller, main);
    assert_eq!(client.diagnostics(&caller)["diagnostics"], json!([]));
    let usage = at(&caller, 1, column(main.lines().nth(1).unwrap(), "make()"));
    for new in ["secret", "run", "fn", "_", "not valid"] {
        assert!(rename(&mut client, usage.clone(), new).is_null(), "{new}");
    }
    assert!(rename(&mut client, usage, "build")["changes"][&decl].is_array());
    client.finish();
}

#[test]
fn field_rename_selects_labels_not_locals_or_unrelated_fields_and_rejects_capture() {
    let temp = project();
    let root = temp.path();
    let model = "pub struct Item { pub count: int, pub other: int, region stats { count } }\npub const BASE: int = 3\n";
    let def = uri(&write(root, "src/model/lib.vro", model));
    let app = "import .model.{Item, BASE}\nstruct Elsewhere { count: int }\nfn run(count: int, unrelated: Elsewhere) -> int {\n    let item = Item { count: count, other: 0 }\n    let Item { count: copy, other: _ } = item\n    let shadow = 4\n    return item.count + copy + unrelated.count + BASE + shadow\n}\n";
    let caller = uri(&write(root, "src/main.vro", app));
    let mut client = Client::launch(root);
    client.open(&caller, app);
    assert_eq!(client.diagnostics(&caller)["diagnostics"], json!([]));
    let mut pos = at(&caller, 6, 17);
    pos["newName"] = json!("total");
    let change = client.request("textDocument/rename", pos.clone());
    assert_eq!(
        change["changes"][&caller],
        json!([
            {"range":range(3,22,27),"newText":"total"},
            {"range":range(4,15,20),"newText":"total"},
            {"range":range(6,16,21),"newText":"total"}
        ]),
        "{change}"
    );
    assert_eq!(change["changes"][&def].as_array().unwrap().len(), 2);
    pos["newName"] = json!("other");
    assert!(client.request("textDocument/rename", pos).is_null());
    let mut capture = at(&caller, 6, column(app.lines().nth(6).unwrap(), "BASE"));
    capture["newName"] = json!("shadow");
    assert!(client.request("textDocument/rename", capture).is_null());
    client.finish();
}

#[test]
fn local_rename_preserves_shorthand_labels_and_verifies_the_overlay() {
    let temp = project();
    let text = "struct Reading { amount: int }\nfn read() -> Reading {\n    let amount = 1\n    return Reading { amount }\n}\n";
    let file = uri(&write(temp.path(), "src/main.vro", text));
    let mut client = Client::launch(temp.path());
    client.open(&file, text);
    assert_eq!(client.diagnostics(&file)["diagnostics"], json!([]));
    let mut pos = at(&file, 2, 9);
    pos["newName"] = json!("price");
    let edits = client.request("textDocument/rename", pos.clone());
    assert_eq!(
        edits["changes"][&file],
        json!([
            {"range":range(2,8,14),"newText":"price"},
            {"range":range(3,21,27),"newText":"amount: price"}
        ])
    );
    let explicit = text.replace("Reading { amount }", "Reading { amount: amount }");
    client.change(&file, 2, &explicit);
    assert_eq!(client.diagnostics(&file)["diagnostics"], json!([]));
    let edits = client.request("textDocument/rename", pos);
    assert_eq!(
        edits["changes"][&file][1],
        json!({"range":range(3,29,35),"newText":"price"})
    );
    // A disk edit not yet reported by the watcher invalidates verification.
    write(temp.path(), "src/broken.vro", "fn broken() { missing() }\n");
    let mut pos = at(&file, 2, 9);
    pos["newName"] = json!("cost");
    assert!(client.request("textDocument/rename", pos).is_null());
    client.finish();
}

#[test]
fn decline_definition_rename_that_would_break_an_open_consumer() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let lib = "pub fn work() {}\npub fn unused() {}\n";
    let (path, app) = pair(temp.path(), lib, "fn main() {}\n");
    let decl = uri(&path);
    let caller = uri(&app.join("src/main.vro"));
    let mut client = Client::launch(temp.path());
    client.open(&decl, lib);
    client.open(
        &caller,
        "import lib.work as execute\nfn main() { execute() }\n",
    );
    assert_eq!(reports(&mut client, &decl)[&caller], json!([]));
    let mut pos = at(&decl, 0, 8);
    assert!(
        client
            .request("textDocument/prepareRename", pos.clone())
            .is_null()
    );
    pos["newName"] = json!("replacement");
    assert!(client.request("textDocument/rename", pos).is_null());
    let mut pos = at(&decl, 1, 8);
    pos["newName"] = json!("free");
    assert!(client.request("textDocument/rename", pos.clone())["changes"][&decl].is_array());
    write(&app, "src/local/lib.vro", "pub fn replacement() {}\n");
    client.change(
        &caller,
        2,
        "import lib.*\nimport .local.*\nfn main() { replacement() }\n",
    );
    assert_eq!(client.diagnostics(&caller)["diagnostics"], json!([]));
    pos["newName"] = json!("replacement");
    assert!(client.request("textDocument/rename", pos).is_null());
    client.finish();
}

#[test]
fn no_rename_edits_to_external_packages_or_standard_library() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let main = "import lib.work\nimport std.path.stem\nfn main() { work() }\n";
    let (_, root) = pair(temp.path(), "pub fn work() {}\n", main);
    let file = uri(&root.join("src/main.vro"));
    let mut client = Client::launch(&root);
    client.open(&file, main);
    assert_eq!(client.diagnostics(&file)["diagnostics"], json!([]));
    for mut pos in [at(&file, 0, 11), at(&file, 1, 16), at(&file, 2, 13)] {
        assert!(
            client
                .request("textDocument/prepareRename", pos.clone())
                .is_null()
        );
        pos["newName"] = json!("replacement");
        assert!(client.request("textDocument/rename", pos).is_null());
    }
    client.finish();
}
