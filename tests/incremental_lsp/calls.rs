use super::*;

fn prepare(client: &mut Client, pos: Value) -> Value {
    let items = client.request("textDocument/prepareCallHierarchy", pos);
    assert_eq!(items.as_array().map(Vec::len), Some(1), "{items}");
    items[0].clone()
}

fn incoming(client: &mut Client, item: &Value) -> Value {
    client.request("callHierarchy/incomingCalls", json!({"item":item}))
}

fn outgoing(client: &mut Client, item: &Value) -> Value {
    client.request("callHierarchy/outgoingCalls", json!({"item":item}))
}

#[test]
fn unopened_callers_through_a_facade_follow_current_overlays() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    let lib = "pub fn accept(s: Str) -> bool { return not s.is_empty() }\nfn local() { assert(accept(\"a\")); assert(accept(\"b\")) }\n";
    let main = "import lib.check as valid\nfn main() { let _ = \"🍋\"; assert(valid(\"a\")) }\n";
    let (_, app) = pair(root, "pub import .inner.accept as check\n", main);
    let provider = uri(&write(root, "lib/src/inner/lib.vro", lib));
    let caller = uri(&app.join("src/main.vro"));
    write(
        &app,
        "src/other/lib.vro",
        "fn accept() {}\nfn other() { accept() }\n",
    );
    let mut client = Client::launch(root);
    client.open(&provider, lib);
    assert_eq!(client.diagnostics(&provider)["diagnostics"], json!([]));
    let pos = at(&provider, 0, 8);
    let item = prepare(&mut client, pos.clone());
    assert_eq!(item["selectionRange"], range(0, 7, 13));
    let refs = client.request("textDocument/references", pos.clone());
    // Both sides of each alias, plus three calls in two source owners.
    assert_eq!(refs.as_array().unwrap().len(), 7, "{refs}");
    let calls = incoming(&mut client, &item);
    assert_eq!(calls.as_array().unwrap().len(), 2, "{calls}");
    let run = &calls[0]["from"];
    assert_eq!(run["uri"], caller);
    assert_eq!(run["name"], "main");
    let col = column(main.lines().nth(1).unwrap(), "valid");
    assert_eq!(calls[0]["fromRanges"], json!([range(1, col, col + 5)]));
    assert_eq!(calls[1]["from"]["name"], "local");
    assert_eq!(calls[1]["fromRanges"].as_array().unwrap().len(), 2);
    assert_eq!(
        outgoing(&mut client, run),
        json!([{"to":item,"fromRanges":calls[0]["fromRanges"]}])
    );

    client.open(&caller, main);
    assert_eq!(client.diagnostics(&caller)["diagnostics"], json!([]));
    assert_eq!(prepare(&mut client, at(&caller, 1, col)), item);
    assert_eq!(incoming(&mut client, &item), calls);
    client.change(&caller, 3, "fn main() {}\n");
    client.change(&caller, 2, main);
    assert_eq!(incoming(&mut client, &item), json!([calls[1]]));
    client.close(&caller);
    assert_eq!(incoming(&mut client, &item), calls);
    client.change(&provider, 2, &lib.replace("accept", "permit"));
    assert_eq!(incoming(&mut client, &item), json!([]));
    client.change(&provider, 3, lib);
    assert_eq!(incoming(&mut client, &item), calls);
    client.finish();
}

#[test]
fn qualified_call_does_not_count_the_module_as_a_function_use() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    write(root, "vero.toml", "[package]\nname = 'app'\n");
    let source = "pub fn work() {}\n";
    let decl = uri(&write(root, "src/work/lib.vro", source));
    let caller = uri(&write(
        root,
        "src/lib.vro",
        "import .work\nfn run() { work.work() }\n",
    ));
    let mut client = Client::launch(root);
    client.open(&decl, source);
    let pos = at(&decl, 0, 7);
    let refs = client.request("textDocument/references", pos.clone());
    assert_eq!(refs, json!([{"uri":caller, "range":range(1,16,20)}]));
    let item = prepare(&mut client, pos);
    assert_eq!(
        incoming(&mut client, &item)[0]["fromRanges"],
        json!([range(1, 16, 20)])
    );
    assert!(
        client
            .request("textDocument/prepareCallHierarchy", at(&caller, 1, 11))
            .is_null()
    );
    assert_eq!(prepare(&mut client, at(&caller, 1, 16)), item);
    client.finish();
}

#[test]
fn partial_checks_keep_healthy_callers_without_publishing_diagnostics() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    write(root, "vero.toml", "[package]\nname = 'app'\n");
    let model = "pub fn work() {}\n";
    let provider = uri(&write(root, "src/model/lib.vro", model));
    write(
        root,
        "src/lib.vro",
        "import .model.*\nfn run() { work() }\n",
    );
    let extra = "import ..model.work\nfn extra() { work() }\n";
    let path = write(root, "src/extra/lib.vro", extra);
    let mut client = Client::launch(root);
    client.open(&provider, model);
    assert_eq!(client.diagnostics(&provider)["diagnostics"], json!([]));
    let item = prepare(&mut client, at(&provider, 0, 7));
    let all = incoming(&mut client, &item);
    assert_eq!(all.as_array().unwrap().len(), 2, "{all}");
    fs::write(&path, extra.replace("work()", "work(1)")).unwrap();
    let mut notifications = Vec::new();
    let partial =
        client.request_observing("callHierarchy/incomingCalls", json!({"item":item}), |msg| {
            notifications.push(msg.clone())
        });
    assert_eq!(partial.as_array().unwrap().len(), 1);
    assert_eq!(partial[0]["from"]["name"], "run");
    assert_eq!(notifications.len(), 1, "{notifications:?}");
    assert_eq!(notifications[0]["method"], "window/logMessage");
    assert!(
        notifications[0]["params"]["message"]
            .as_str()
            .unwrap()
            .contains("extra")
    );
    fs::write(&path, extra).unwrap();
    assert_eq!(incoming(&mut client, &item), all);
    client.finish();
}

#[test]
fn production_and_test_resolutions_are_not_interchangeable() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    write(root, "vero.toml", "[package]\nname = 'app'\n");
    let model = "pub fn work() {}\n";
    let provider = uri(&write(root, "src/model/lib.vro", model));
    write(
        root,
        "src/lib.vro",
        "import .model.*\nfn run() { work() }\n",
    );
    let shadow = uri(&write(
        root,
        "src/shadow_test.vro",
        "fn work() {}\ntest \"local work\" { work() }\n",
    ));
    let mut client = Client::launch(root);
    client.open(&provider, model);
    let prod = prepare(&mut client, at(&provider, 0, 7));
    let uses = incoming(&mut client, &prod);
    assert_eq!(uses.as_array().unwrap().len(), 1, "{uses}");
    let run = &uses[0]["from"];
    assert_eq!(run["name"], "run");
    let both = outgoing(&mut client, run);
    assert_eq!(both.as_array().unwrap().len(), 2, "{both}");
    assert_eq!(both[0]["to"], prod);
    assert_eq!(both[1]["to"]["uri"], shadow);
    let test_uses = incoming(&mut client, &both[1]["to"]);
    assert_eq!(test_uses.as_array().unwrap().len(), 2);
    assert_eq!(test_uses[1]["from"]["name"], "local work");
    assert_eq!(
        outgoing(&mut client, &test_uses[1]["from"])[0]["to"],
        both[1]["to"]
    );
    client.finish();
}

#[test]
fn test_file_order_and_errors_do_not_hide_production_uses() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    let facade = "pub import .model as sizes\nfn buffer() { let xs: Array[int, const sizes.square(2)] = [5; 4] }\n";
    let (lib, app) = pair(
        root,
        facade,
        "import lib.sizes\nfn main() { assert(sizes.square(1) == 1) }\n",
    );
    let source = "pub const fn square(n: int) -> int { return n * n }\n";
    let provider = uri(&write(root, "lib/src/model/lib.vro", source));
    let tests = "test \"works\" { assert(square(2) == 4) }\n";
    let test = uri(&write(root, "lib/src/model/a_test.vro", tests));
    let mut client = Client::launch(root);
    client.open(&provider, source);
    let refs = client.request("textDocument/references", at(&uri(&lib), 0, 13));
    // The module's first file in test mode isn't part of the app build.
    assert!(
        refs.as_array()
            .unwrap()
            .iter()
            .any(|r| r["uri"] == uri(&app.join("src/main.vro"))),
        "{refs}"
    );
    let pos = at(&provider, 0, 16);
    let item = prepare(&mut client, pos.clone());
    let uses = incoming(&mut client, &item);
    assert_eq!(uses.as_array().unwrap().len(), 3, "{uses}");
    assert_eq!(uses[1]["from"]["name"], "buffer");
    assert_eq!(uses[1]["fromRanges"], json!([range(1, 45, 51)]));
    client.open(&test, "test \"broken\" { assert(1) }\n");
    assert!(
        !client.diagnostics(&test)["diagnostics"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(prepare(&mut client, pos.clone()), item);
    assert_eq!(incoming(&mut client, &item), json!([uses[0], uses[1]]));
    assert_eq!(
        client
            .request("textDocument/references", pos)
            .as_array()
            .unwrap()
            .len(),
        2
    );
    client.change(&test, 2, tests);
    assert_eq!(incoming(&mut client, &item), uses);
    client.finish();
}

#[test]
fn hierarchy_uses_explicit_calls_and_lexical_owners() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let text = r#"fn probe(x: int) -> bool { return x > 0 }
fn apply(x: int, rule: (int) -> bool = |n| probe(n)) -> bool { return rule(x) }
fn check() {
    assert(apply(1, probe))
    assert(apply(1))
    for n in [1, 2] { assert(probe(n)) }
}
trait Read { fn get(self) -> int }
struct Item {}
impl Read for Item { fn get(self) -> int { return 1 } }
fn generic[T: Read](x: T) -> int { return x.get() }
fn erased(x: dyn Read) -> int { return x.get() }
fn invoke(x: Item) { assert(generic.[Item](x) == 1) }
"#;
    let file = uri(&write(temp.path(), "lib.vro", text));
    let mut client = Client::launch(temp.path());
    client.open(&file, text);
    assert_eq!(client.diagnostics(&file)["diagnostics"], json!([]));
    let probe = prepare(&mut client, at(&file, 0, 3));
    let uses = incoming(&mut client, &probe);
    assert_eq!(uses.as_array().unwrap().len(), 2, "{uses}");
    assert_eq!(uses[0]["from"]["name"], "apply");
    assert_eq!(uses[1]["from"]["name"], "check");
    assert_eq!(uses[1]["fromRanges"].as_array().unwrap().len(), 1);
    assert_eq!(uses[1]["fromRanges"][0]["start"]["line"], 5);
    let read = prepare(&mut client, at(&file, 7, 16));
    let uses = incoming(&mut client, &read);
    assert_eq!(uses.as_array().unwrap().len(), 2, "{uses}");
    assert_eq!(uses[0]["from"]["name"], "generic");
    assert_eq!(uses[1]["from"]["name"], "erased");
    let implementation = prepare(&mut client, at(&file, 9, 25));
    assert_eq!(incoming(&mut client, &implementation), json!([]));
    let generic = incoming(&mut client, &uses[0]["from"]);
    assert_eq!(generic[0]["from"]["name"], "invoke");
    assert_eq!(generic[0]["fromRanges"], json!([range(12, 28, 35)]));
    client.finish();
}
