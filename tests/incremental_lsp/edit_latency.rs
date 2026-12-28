//! Only the editor sees the synchronous Drop caller and checksum edits.
use super::{Client, TempDir, at, column, copy_kv_server, fs, json, range, uri};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

fn compare_fresh(root: &Path, dep: &str, caller: &str, diagnostics: &Value) {
    // Never save an overlay into the editor's workspace: an accidental
    // fallback to disk on a later edit would hide an invalidation bug.
    let handler = root.join("server/src/handler/lib.vro");
    fs::write(&handler, caller).unwrap();
    fs::write(root.join("checksum/src/lib.vro"), dep).unwrap();
    let out = super::vero(
        &root.join("server"),
        &["check", "--no-cache", "--message-format", "json"],
    );
    if diagnostics == &json!([]) {
        super::success(out);
        return;
    }
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let error: Value = serde_json::from_slice(&out.stderr).unwrap();
    let primary = &error["primary"];
    assert_eq!(
        primary["file"],
        handler.canonicalize().unwrap().to_str().unwrap()
    );
    let live = &diagnostics[0];
    assert_eq!(live["code"], error["code"]);
    assert_eq!(live["message"], error["message"]);
    // The generated call site is ASCII, so columns equal UTF-16 offsets.
    let start = &live["range"]["start"];
    assert_eq!(primary["line"], start["line"].as_u64().unwrap() + 1);
    assert_eq!(primary["col"], start["character"].as_u64().unwrap() + 1);
}

// Keep the same three documents open. Only the Guard's call to empty
// grows deeper; the original crc32 import remains a direct dependency.
fn relay_chain(root: &Path, depth: usize) -> (String, String) {
    let mut package = "checksum".to_owned();
    let mut name = "empty".to_owned();
    for n in 1..=depth {
        let next = format!("relay{n}");
        let dir = root.join(&next);
        super::write(
            &dir,
            "vero.toml",
            &format!(
                "[package]\nname = '{next}'\n[dependencies.{package}]\npath = '../{package}'\n"
            ),
        );
        let forwarded = format!("empty{n}");
        super::write(
            &dir,
            "src/lib.vro",
            &format!(
                "import {package}.{name}\npub fn {forwarded}(data: Span[u8]) -> bool {{ return {name}(data) }}\n"
            ),
        );
        package = next;
        name = forwarded;
    }
    if depth != 0 {
        let manifest = root.join("server/vero.toml");
        let mut text = fs::read_to_string(&manifest).unwrap();
        text.push_str(&format!(
            "\n[dependencies.{package}]\npath = '../{package}'\n"
        ));
        fs::write(manifest, text).unwrap();
    }
    (package, name)
}

fn session(depth: usize, check_fresh: bool) -> [Duration; 6] {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    copy_kv_server(root);
    let (package, name) = relay_chain(root, depth);
    let fresh = check_fresh.then(|| {
        let dir = TempDir::new(&std::env::temp_dir()).unwrap();
        super::specimen::copy_dir(root, dir.path());
        dir
    });
    let load = |path: &str| {
        let path = root.join(path);
        (uri(&path), fs::read_to_string(path).unwrap())
    };
    let (storage, store) = load("storage/src/lib.vro");
    let (server, handler) = load("server/src/handler/lib.vro");
    let (dep, source) = load("checksum/src/lib.vro");
    let caller = format!(
        "import {package}.{name}\n{handler}\nstruct Guard {{}}\nimpl Drop for Guard {{ fn drop(mut self) {{ assert({name}(b\"\")) }} }}\n"
    );
    let guard_line = caller.lines().count() - 1;
    let site = at(
        &server,
        guard_line,
        column(caller.lines().last().unwrap(), &name),
    );
    // Isolate the synchronous check from the conservatively suspending FFI call.
    assert!(source.contains("if data.len() == 0"));
    let source = source.replacen("if data.len() == 0", "if empty(data)", 1);
    let base = format!(
        "import std.time.{{sleep, Duration}}\n{source}\nfn zero(n: int) -> bool {{ return n == 0 }}\npub fn empty(data: Span[u8]) -> bool {{ return zero(data.len()) }}\n"
    );
    let shifted = format!("\n{base}");
    let body = shifted.replacen("n == 0", "n < 1", 1);
    let suspending = body.replacen(
        "return n < 1",
        "sleep(Duration.ns(0)) catch _ => {}; return n < 1",
        1,
    );
    assert_ne!(body, shifted);
    assert_ne!(suspending, body);
    let definition_line = shifted
        .lines()
        .position(|l| l.starts_with("pub fn empty("))
        .unwrap();

    let docs = [dep.as_str(), storage.as_str(), server.as_str()];
    // A hover is a barrier on this synchronous server. Preserve the state an
    // editor sees; unchanged documents need not republish an empty report.
    let hover = |client: &mut Client,
                 line,
                 version: u64,
                 reports: &mut BTreeMap<String, Value>,
                 seen: &mut Vec<String>| {
        client.request_observing("textDocument/hover", at(&dep, line, 7), |msg| {
            if msg["method"] == "textDocument/publishDiagnostics" {
                let p = &msg["params"];
                let uri = p["uri"].as_str().unwrap();
                assert!(docs.contains(&uri), "unexpected report: {p}");
                assert_eq!(p["version"], if uri == dep { version } else { 1 });
                seen.push(uri.to_owned());
                reports.insert(uri.to_owned(), p["diagnostics"].clone());
            }
        })
    };
    let mut reports: BTreeMap<_, _> = docs.iter().map(|u| (u.to_string(), json!([]))).collect();
    let mut client = Client::launch(root);
    let mut times = [Duration::ZERO; 6];
    let start = Instant::now();
    for (i, text) in [base.as_str(), &store, &caller].into_iter().enumerate() {
        client.open(docs[i], text);
    }
    let result = hover(
        &mut client,
        definition_line - 1,
        1,
        &mut reports,
        &mut Vec::new(),
    );
    times[0] = start.elapsed();
    assert!(
        result["contents"]["value"]
            .as_str()
            .unwrap()
            .contains("may_suspend: false")
    );
    assert!(reports.values().all(|v| v == &json!([])), "{reports:?}");

    for (i, edit) in [&shifted, &body, &suspending, &body]
        .into_iter()
        .enumerate()
    {
        let version = i as u64 + 2;
        let start = Instant::now();
        client.change(&dep, version, edit);
        let mut seen = Vec::new();
        let result = hover(
            &mut client,
            definition_line,
            version,
            &mut reports,
            &mut seen,
        );
        times[i + 1] = start.elapsed();
        if let Some(dir) = &fresh {
            compare_fresh(dir.path(), edit, &caller, &reports[&server]);
        }
        // Target filtering trace: the edited document and its caller are
        // rechecked and republished; the unrelated storage document is
        // neither rechecked nor republished.
        assert!(
            seen.iter().any(|u| u == &dep),
            "edited doc not republished: {seen:?}"
        );
        assert!(
            seen.iter().any(|u| u == &server),
            "caller not invalidated by checksum edit: {seen:?}"
        );
        assert!(
            !seen.iter().any(|u| u == &storage),
            "unrelated storage republished: {seen:?}"
        );
        for (uri, report) in &reports {
            if i == 2 && uri == &server {
                let errors = report.as_array().unwrap();
                assert_eq!(errors.len(), 1, "{errors:?}");
                let error = &errors[0];
                assert_eq!(error["code"], "V1010");
                assert_eq!(error["range"]["start"]["line"], guard_line);
                assert!(
                    error["message"]
                        .as_str()
                        .unwrap()
                        .contains("must be non-suspending"),
                    "{error}"
                );
            } else {
                assert_eq!(report, &json!([]), "{report}");
            }
        }
        assert!(
            result["contents"]["value"]
                .as_str()
                .unwrap()
                .contains(&format!("may_suspend: {}", i == 2)),
            "{result}"
        );
    }
    let start = Instant::now();
    let definition = client.request("textDocument/definition", site);
    times[5] = start.elapsed();
    let (location, line) = if depth == 0 {
        (dep.clone(), definition_line)
    } else {
        (uri(&root.join(package).join("src/lib.vro")), 1)
    };
    assert_eq!(
        definition,
        json!({"uri": location, "range": range(line, 7, 7 + name.len())})
    );
    client.finish();
    times
}

#[test]
fn kv_edits_propagate_inferred_suspension_and_clear_it_on_undo() {
    session(0, true);
    session(2, true);
}

#[test]
#[ignore = "latency measurement; run with --release -- --ignored --nocapture"]
fn measure_edit_latency() {
    for depth in [0, 9, 29] {
        println!("{} packages", depth + 3);
        measure_graph(depth);
    }
}

fn measure_graph(depth: usize) {
    session(depth, false); // warm filesystem; each measured session has a fresh server
    let samples: Vec<_> = (0..30).map(|_| session(depth, false)).collect();
    for (i, phase) in [
        "open three documents",
        "whitespace",
        "body-only",
        "inferred effect",
        "repair",
        "hot definition",
    ]
    .iter()
    .enumerate()
    {
        let mut times: Vec<_> = samples
            .iter()
            .map(|s| s[i].as_secs_f64() * 1000.0)
            .collect();
        times.sort_by(f64::total_cmp);
        println!(
            "{phase}: median {:.3} ms, p90 {:.3} ms",
            (times[14] + times[15]) / 2.0,
            times[26]
        );
    }
}
