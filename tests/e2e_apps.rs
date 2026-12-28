#[path = "support/lsp.rs"]
mod lsp;

use lsp::{Client, at, range, uri};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime};
use vero::util::TempDir;

const STORE: &str = include_str!("fixtures/e2e_apps/store.vro");
const NETKV: &str = include_str!("fixtures/e2e_apps/netkv.vro");
const WIRE: &str = include_str!("fixtures/e2e_apps/wire.vro");
const JSON: &str = include_str!("fixtures/e2e_apps/json_summary.vro");

fn write(root: &Path, path: &str, text: &str) -> PathBuf {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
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

fn success(out: Output) -> String {
    assert!(
        out.status.success() && out.stderr.is_empty(),
        "{}\nstdout: {}\nstderr: {}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn published_examples_are_formatted_and_run_as_documented() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut outputs = std::collections::BTreeMap::from([
        ("hello.vro", "Vero\n"),
        ("readings.vro", "42\nInvalid reading\n"),
        ("jobs.vro", "build\ntest\n"),
        ("views.vro", "Ada\nGrace\n"),
    ]);
    for entry in fs::read_dir(examples).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "vro") {
            continue;
        }
        let name = path.file_name().unwrap().to_str().unwrap();
        let expected = outputs
            .remove(name)
            .unwrap_or_else(|| panic!("add the expected output for {name}"));
        fs::copy(&path, root.join(name)).unwrap();
        success(vero(root, &["fmt", "--check", name]));
        success(vero(root, &["check", name]));
        assert_eq!(success(vero(root, &["run", name])), expected, "{name}");
    }
    assert!(outputs.is_empty(), "missing examples: {outputs:?}");
}

fn copy_example(root: &Path, name: &str, inputs: &[&str]) {
    let package = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("examples")
        .join(name);
    for file in ["vero.toml"].iter().chain(inputs) {
        fs::copy(package.join(file), root.join(file)).unwrap();
    }
    let mut dirs = vec![PathBuf::from("src")];
    while let Some(dir) = dirs.pop() {
        fs::create_dir(root.join(&dir)).unwrap();
        for entry in fs::read_dir(package.join(&dir)).unwrap() {
            let entry = entry.unwrap();
            let path = dir.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                dirs.push(path);
            } else {
                fs::copy(entry.path(), root.join(path)).unwrap();
            }
        }
    }
}

fn run_with_input(root: &Path, input: &[u8]) -> Output {
    let stdin = root.join("input");
    fs::write(&stdin, input).unwrap();
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(root)
        .arg("run")
        .stdin(fs::File::open(&stdin).unwrap())
        .output()
        .unwrap()
}

#[test]
fn interpreter_checks_syntax_before_execution_and_bounds_nesting() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    copy_example(root, "interpreter", &[]);
    success(vero(root, &["test"]));
    assert_eq!(
        success(run_with_input(root, b"x = 7\nx = x * 2\nx\n")),
        "7\n14\n14\n"
    );
    let input = format!(
        "2+3*4\n{}7{}\n{}",
        "(".repeat(64),
        ")".repeat(64),
        "1+".repeat(8192) + "1"
    );
    assert_eq!(
        success(run_with_input(root, input.as_bytes())),
        "14\n7\n8193\n"
    );
    for (line, expected) in [
        ("(".repeat(65), "TooDeep(64)"),
        ("2 + 茶".into(), "ExpectedExpression(4)"),
        (format!("{} + 1", isize::MAX), "Overflow("),
    ] {
        let output = run_with_input(root, line.as_bytes());
        assert!(!output.status.success() && output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains(expected));
    }
}

#[test]
fn interpreter_files_stop_but_interactive_errors_preserve_bindings() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    copy_example(root, "interpreter", &[]);
    let source = format!(
        "twice = fn(x) x * 2\r\n\r\ntwice = twice({})\ntwice = twice(1, 2)\ntwice(21)\n",
        isize::MAX
    );
    let path = write(root, "input.expr", &source);
    let batch = vero(root, &["run", "--", "input.expr"]);
    assert!(!batch.status.success());
    assert_eq!(batch.stdout, b"<function>\n");
    let error = String::from_utf8(batch.stderr).unwrap();
    assert!(
        error.contains("Line(3, Overflow(Site { line: 1, byte: 16 }))"),
        "{error}"
    );

    let interactive = Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(root)
        .args(["run", "--", "-i"])
        .stdin(fs::File::open(path).unwrap())
        .output()
        .unwrap();
    assert!(interactive.status.success());
    assert_eq!(interactive.stdout, b"<function>\n42\n");
    let feedback = String::from_utf8(interactive.stderr).unwrap();
    assert!(
        feedback.starts_with("> ")
            && feedback.contains("Overflow(")
            && feedback.contains("WrongArity(Site { line: 4, byte: 13 }, 1, 2)"),
        "{feedback}"
    );
}

#[test]
fn frequency_counts_across_reads_and_rejects_invalid_input_before_output() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    copy_example(root, "frequency", &[]);
    success(vero(root, &["test"]));
    let word = "x".repeat(3 * 8192 - 1);
    let input = format!("{word}茶\u{2003}blue {word}茶 red blue");
    assert_eq!(
        success(run_with_input(root, input.as_bytes())),
        format!("{word}茶 2\nblue 2\nred 1\n")
    );
    let invalid = run_with_input(root, b"first \xff next");
    assert!(!invalid.status.success() && invalid.stdout.is_empty());
    assert!(String::from_utf8_lossy(&invalid.stderr).contains("InvalidUtf8"));
}

#[test]
fn ledger_label_must_be_used_before_batch_update() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    copy_example(root, "ledger", &[]);
    let facade = root.join("src/lib.vro");
    let mut api = fs::read_to_string(&facade).unwrap();
    api.push_str(
        "\npub fn first_label(book: Ledger) -> Str from book { return book.entries()[0].label() }\n",
    );
    fs::write(facade, api).unwrap();
    let good = r#"import ".." as ledger
fn main() {
    var book = ledger.Ledger.new()
    let Ok(_) = book.post_batch(ledger.Postings { rest: "opening:100" }) else { assert(false); return }
    let label = ledger.first_label(book)
    assert(label == "opening")
    let Ok(_) = book.post_batch(ledger.Postings { rest: "deposit:50" }) else { assert(false); return }
    assert(book.balance() == 150)
}
"#;
    let bad = good
        .replace("    assert(label == \"opening\")\n", "")
        .replace(
            "    assert(book.balance()",
            "    assert(label == \"opening\")\n    assert(book.balance()",
        );
    let main = write(root, "src/main/main.vro", good);
    let doc = uri(&main);
    let mut editor = Client::launch(root);
    editor.open(&doc, good);
    assert_eq!(editor.diagnostics(&doc)["diagnostics"], json!([]));
    success(vero(root, &["check"]));
    editor.change(&doc, 2, &bad);
    let diagnostics = editor.diagnostics(&doc);
    let error = &diagnostics["diagnostics"][0];
    assert_eq!(error["code"], "V1004", "{diagnostics}");
    assert_eq!(error["range"]["start"]["line"], 5);
    fs::write(&main, bad).unwrap();
    let cached = vero(root, &["check", "--message-format", "json"]);
    let fresh = vero(root, &["check", "--no-cache", "--message-format", "json"]);
    assert!(!cached.status.success() && !fresh.status.success());
    assert_eq!(cached.stderr, fresh.stderr);
    let diag: Value = serde_json::from_slice(&cached.stderr).unwrap();
    assert_eq!(diag["code"], error["code"]);
    assert_eq!(diag["primary"]["line"], 6);
    for (i, line) in [5, 7].into_iter().enumerate() {
        let note = &error["relatedInformation"][i];
        assert_eq!(diag["related"][i]["line"], line);
        assert_eq!(note["location"]["range"]["start"]["line"], line - 1);
        assert_eq!(note["message"], diag["related"][i]["label"]);
    }
    editor.change(&doc, 3, good);
    assert_eq!(editor.diagnostics(&doc)["diagnostics"], json!([]));
    editor.finish();
    fs::write(main, good).unwrap();
    success(vero(root, &["check"]));
    success(vero(root, &["run"]));
}

#[test]
fn ledger_package_checks_tests_builds_and_runs_as_documented() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    copy_example(root, "ledger", &[]);
    for args in [["check", "--all"], ["fmt", "--check"]] {
        assert_eq!(success(vero(root, &args)), "");
    }
    let manifest = root.join("vero.toml").canonicalize().unwrap();
    let ids = [
        (
            "main",
            "input and posting errors stay distinct even with the same type",
        ),
        ("main", "input failure rolls back a batch"),
        ("main", "invalid amounts keep their parse error"),
        ("main", "signed postings use integer cents"),
        ("store", "batch failure permits a corrected retry"),
        ("store", "overflow leaves the ledger unchanged"),
    ]
    .map(|(module, case)| json!([manifest, module, case]).to_string());
    assert_eq!(
        success(vero(root, &["test", "--list"])),
        ids.join("\n") + "\n"
    );
    let results = success(vero(root, &["test"]));
    // Only durations vary. Require one pass per ID and the exact summary.
    let mut lines: Vec<_> = results
        .lines()
        .map(|line| {
            let (text, ms) = line
                .strip_suffix(" ms)")
                .unwrap()
                .rsplit_once(" (")
                .unwrap();
            ms.parse::<u128>().unwrap();
            text
        })
        .collect();
    assert_eq!(lines.pop(), Some("6 passed, 0 failed, 0 trapped"));
    lines.sort_unstable();
    assert_eq!(lines, ids.map(|id| format!("pass {id}")));
    let api: Value =
        serde_json::from_str(&success(vero(root, &["inspect", "src", "--api"]))).unwrap();
    let declarations = api["declarations"].as_array().unwrap();
    for name in ["Ledger.entries", "Ledger.post_batch", "BatchError"] {
        assert!(declarations.iter().any(|d| d["name"] == name), "{name}");
    }
    assert_eq!(success(vero(root, &["build"])), "");
    let ledger = root.join("build/bin/ledger");
    let usage = Command::new(&ledger).output().unwrap();
    assert_eq!(usage.status.code(), Some(1));
    assert!(usage.stdout.is_empty());
    assert_eq!(usage.stderr, b"Usage: ledger label:cents ...\n");
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let out = Command::new(&ledger)
            .arg("deposit:1250")
            .arg(std::ffi::OsStr::from_bytes(b"\xff"))
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        assert!(out.stdout.is_empty());
        assert_eq!(out.stderr, b"Input(InvalidUtf8)\n");
    }
    let args = ["deposit:1250", "lunch:-475"];
    let expected = "deposit: 1250 cents\nlunch: -475 cents\nbalance: 775 cents\n";
    assert_eq!(
        success(Command::new(&ledger).args(args).output().unwrap()),
        expected
    );
    assert_eq!(
        success(vero(root, &["run", "--", args[0], args[1]])),
        expected
    );
    for (input, error) in [
        ("lunch:4.75", "Posting(Amount(InvalidDigit))\n"),
        ("lunch\nbalance:1", "Posting(MultilineLabel)\n"),
        ("lunch\rbalance:1", "Posting(MultilineLabel)\n"),
        ("credit:9223372036854775807", "Posting(BalanceOverflow)\n"),
    ] {
        let out = vero(root, &["run", "--", "deposit:1250", input]);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert!(out.stdout.is_empty());
        assert_eq!(out.stderr, error.as_bytes());
    }
}

#[test]
fn logscope_checks_tests_and_reports_in_argument_order() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    copy_example(root, "logscope", &["east.log", "west.log"]);
    for args in [["check", "--all"], ["fmt", "--check"]] {
        assert_eq!(success(vero(root, &args)), "");
    }
    let listed = success(vero(root, &["test", "--list"]));
    let tests = success(vero(root, &["test"]));
    for id in listed.lines() {
        assert!(tests.contains(&format!("pass {id} (")), "{tests}");
    }
    assert_eq!(listed.lines().count(), 17, "{listed}");
    assert_eq!(success(vero(root, &["build"])), "");
    let run = |args: &[&str]| vero(root, &[&["run", "--"], args].concat());
    let summary = concat!(
        "SERVICE  REQUESTS  5XX     MEAN_MS      MAX_MS     PEAK_AT_MS\n",
        "api             2    1        7.75       12.25  1700000000010\n",
        "web             2    0        9.25       11.00  1700000000030\n",
    );
    let args = ["summary", "east.log", "west.log"];
    // A read-only stdout forces failure at the buffered output boundary.
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let bin = root.join("build/bin/logscope");
        let large = (0..128)
            .map(|i| format!("1 INFO service{i} 200 1 ok\n"))
            .collect::<String>();
        write(root, "large.log", &large);
        // Exercise both the final flush and an earlier write inside the JSON encoder.
        for input in [args, ["json", "large.log", "east.log"]] {
            let out = Command::new(&bin)
                .current_dir(root)
                .args(input)
                .stdout(fs::File::open(root.join("east.log")).unwrap())
                .output()
                .unwrap();
            assert_eq!(out.status.code(), Some(1), "{out:?}");
            assert_eq!(out.stderr, b"output: Write\n");
        }
        let out = execute(Command::new(bin).arg(std::ffi::OsStr::from_bytes(b"\xff")));
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert_eq!(out.stderr, b"argument: InvalidUtf8\n");
    }
    assert_eq!(success(run(&args)), summary);
    assert_eq!(
        success(execute(
            Command::new(root.join("build/bin/logscope"))
                .current_dir(root)
                .env("VERO_WORKERS", "1")
                .args(args),
        )),
        summary
    );
    let json = concat!(
        r#"[{"service":"api","requests":2,"errors_5xx":1,"mean_ms":7.75,"max_ms":12.25,"peak_at_ms":1700000000010},"#,
        r#"{"service":"web","requests":2,"errors_5xx":0,"mean_ms":9.25,"max_ms":11,"peak_at_ms":1700000000030}]"#,
        "\n",
    );
    assert_eq!(success(run(&["json", "east.log", "west.log"])), json);
    write(root, "last.log", "1700000000040 INFO api 204 1 done");
    assert_eq!(
        success(run(&["filter", "api", "west.log", "east.log", "last.log"])),
        concat!(
            "1700000000020 INFO api 200 3.25 retry succeeded\n",
            "1700000000010 ERROR api 503 12.25 upstream unavailable\n",
            "1700000000040 INFO api 204 1 done\n",
        )
    );
    assert_eq!(success(run(&["filter", "db", "east.log"])), "");
    // An empty worker result must not replace earlier matches or stop the next pair.
    write(root, "quiet.log", "1 INFO web 200 1 api\n");
    assert_eq!(
        success(run(&["filter", "api", "last.log", "quiet.log", "east.log"])),
        concat!(
            "1700000000040 INFO api 204 1 done\n",
            "1700000000010 ERROR api 503 12.25 upstream unavailable\n",
        )
    );
    write(
        root,
        "bad.log",
        "1 INFO api 200 1 ok\r\n2 WARN web 503 NaN bad\n",
    );
    // CR and LF fall on opposite sides of a cursor refill.
    let record = format!(
        "1 INFO api 200 1 {}",
        "x".repeat(4095 - "1 INFO api 200 1 ".len())
    );
    write(root, "crlf.log", &format!("{record}\r\n"));
    assert_eq!(
        success(run(&["filter", "api", "crlf.log"])),
        format!("{record}\n")
    );
    write(root, "bare.log", "1 INFO api 200 1 ok\r");
    fs::write(root.join("invalid.log"), b"1 INFO api 200 1 ok\n\xff\n").unwrap();
    // Each file is valid on its own. Only the cross-file merge overflows.
    write(root, "huge.log", "0 ERROR api 500 1e308 overload\n");
    let usage = "usage: logscope (summary | json | filter <service>) <file>...\n";
    for (args, error) in [
        (
            &["filter", "api", "east.log", "bad.log"][..],
            "\"bad.log\":2: Latency(Invalid)\n",
        ),
        (
            &["summary", "missing.log", "bad.log"],
            "\"missing.log\": NotFound\n",
        ),
        (&["json", "huge.log", "huge.log"], "LatencyOverflow\n"),
        // The third file overflows the running total before the fourth error is observed.
        (
            &["json", "huge.log", "quiet.log", "huge.log", "bad.log"],
            "LatencyOverflow\n",
        ),
        (&["summary", "bare.log"], "\"bare.log\":1: InvalidMessage\n"),
        (
            &["filter", "api", "east.log", "invalid.log"],
            "\"invalid.log\": InvalidUtf8\n",
        ),
        (&["json"], usage),
        (&["filter", "api"], usage),
        (&["unknown", "east.log"], usage),
    ] {
        let out = run(args);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert!(out.stdout.is_empty(), "{out:?}");
        assert_eq!(out.stderr, error.as_bytes(), "{args:?}");
    }
}

fn rejection(root: &Path, target: &str) -> Value {
    let out = vero(root, &["check", target, "--message-format", "json"]);
    assert!(!out.status.success(), "unexpectedly accepted {target}");
    let error: Value = serde_json::from_slice(&out.stderr).unwrap_or_else(|_| {
        panic!(
            "expected diagnostic: {}",
            String::from_utf8_lossy(&out.stderr)
        )
    });
    assert_eq!(error["class"], "invalid_source", "{error}");
    error
}

fn execute(command: &mut Command) -> Output {
    let mut child = command
        .env_remove("VERO_FAIL_SPAWN_AT")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // The fixtures have bounded output. The host watchdog is independent of
    // Vero's scheduler, including when the one worker is stuck in a syscall.
    let deadline = Instant::now() + Duration::from_secs(15);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            child.kill().unwrap();
            let out = child.wait_with_output().unwrap();
            panic!("native app timed out: {command:?}: {out:?}");
        }
        thread::sleep(Duration::from_millis(5));
    }
    child.wait_with_output().unwrap()
}

fn network_project(root: &Path) {
    write(root, "store/vero.toml", "[package]\nname = 'store'\n");
    write(
        root,
        "netkv/vero.toml",
        "[package]\nname = 'netkv'\nentry = 'src'\n[dependencies.store]\npath = '../store'\n",
    );
    write(root, "store/src/lib.vro", STORE);
    write(root, "netkv/src/main.vro", NETKV);
    write(root, "netkv/src/wire/lib.vro", WIRE);
}

#[test]
fn tcp_kv_uses_real_connections_and_invalidates_cached_dependency_code() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    network_project(root);
    for package in ["store", "netkv"] {
        let package = root.join(package);
        success(vero(&package, &["fmt"]));
        success(vero(&package, &["fmt", "--check"]));
        success(vero(&package, &["check"]));
    }

    let app = root.join("netkv");
    let build = |name| success(vero(&app, &["build", "-o", name]));
    let run = |name: &str, workers, prefix| {
        let mut cmd = Command::new("/bin/sh");
        cmd.current_dir(&app)
            .args(["-c", "ulimit -n 64 && exec \"$@\"", "netkv"])
            .arg(app.join(name))
            .arg(prefix)
            .env_remove("VERO_WORKERS");
        if let Some(workers) = workers {
            cmd.env("VERO_WORKERS", workers);
        }
        assert_eq!(
            success(execute(&mut cmd)),
            "eight clients, eight clean shutdowns\n"
        );
    };

    build("netkv");
    run("netkv", None, "STATS ");
    run("netkv", Some("1"), "STATS ");

    let cached = app.join(".vero-cache/v1/artifacts");
    let artifacts = || {
        fs::read_dir(&cached)
            .unwrap()
            .map(|entry| entry.unwrap().path().join("build.json"))
            .filter(|path| path.is_file())
            .collect::<Vec<_>>()
    };
    let records = artifacts();
    assert_eq!(records.len(), 1);
    let record = &records[0];
    fs::File::open(record)
        .unwrap()
        .set_modified(SystemTime::UNIX_EPOCH)
        .unwrap();
    let original = fs::read(app.join("netkv")).unwrap();
    fs::remove_file(app.join("netkv")).unwrap();
    build("restored");
    assert_eq!(fs::read(app.join("restored")).unwrap(), original);
    assert_eq!(artifacts(), records);
    assert_eq!(
        record.metadata().unwrap().modified().unwrap(),
        SystemTime::UNIX_EPOCH
    );

    let lib = root.join("store/src/lib.vro");
    let source = fs::read_to_string(&lib).unwrap();
    let edited = source.replace("\"STATS\"", "\"COUNTS\"");
    assert_ne!(source, edited);
    fs::write(lib, edited).unwrap();
    build("netkv");
    assert_eq!(artifacts().len(), 2);
    run("netkv", Some("1"), "COUNTS ");
    run("restored", None, "STATS ");
}

fn token(text: &str, anchor: &str, name: &str) -> (usize, usize) {
    let (line, row) = text
        .lines()
        .enumerate()
        .find(|(_, row)| row.contains(anchor))
        .unwrap();
    let offset = row.find(anchor).unwrap() + anchor.find(name).unwrap();
    (line, row[..offset].encode_utf16().count())
}

#[test]
fn tcp_kv_editor_queries_follow_checked_cross_package_symbols_and_overlays() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    network_project(root);
    let main = root.join("netkv/src/main.vro");
    let main_uri = uri(&main);
    let store_uri = uri(&root.join("store/src/lib.vro"));
    let wire_uri = uri(&root.join("netkv/src/wire/lib.vro"));
    let mut lsp = Client::launch(root);
    lsp.open(&main_uri, NETKV);
    assert_eq!(lsp.diagnostics(&main_uri)["diagnostics"], json!([]));

    let site = |anchor, name| {
        let (line, col) = token(NETKV, anchor, name);
        at(&main_uri, line, col)
    };
    let mut definition = |anchor, name, target_uri, target_src, target_anchor| {
        let def = lsp.request("textDocument/definition", site(anchor, name));
        let (line, col) = token(target_src, target_anchor, name);
        assert_eq!(
            def,
            json!({"uri": target_uri, "range": range(line, col, col + name.len())})
        );
    };
    definition(
        "import store.{MemoryStore",
        "MemoryStore",
        &store_uri,
        STORE,
        "pub struct MemoryStore",
    );
    definition(
        "MemoryStore.new()",
        "new",
        &store_uri,
        STORE,
        "pub fn new()",
    );
    definition(
        "store.put(words",
        "put",
        &store_uri,
        STORE,
        "fn put(mut self",
    );
    definition(
        "wire.line() catch",
        "line",
        &wire_uri,
        WIRE,
        "pub fn line(mut self)",
    );

    for (anchor, name, expected) in [
        ("listener.accept()", "accept", "may_suspend: true"),
        ("TcpListener.bind(", "bind", "may_suspend: false"),
        ("Io(IoError)", "IoError", "IoError"),
        ("Io(IoError)", "Io", "RunError.Io"),
        (
            "listener.local_addr() catch cause => fail .Io",
            "Io",
            "RunError.Io",
        ),
        ("line.str() !=", "str", "from self"),
        ("reply(service, line)", "line", "type: Str from line"),
    ] {
        let hover = lsp.request("textDocument/hover", site(anchor, name));
        assert!(
            hover["contents"]["value"]
                .as_str()
                .is_some_and(|s| s.contains(expected)),
            "{name}: {hover}"
        );
    }

    let conversion = lsp.request(
        "textDocument/definition",
        site("listener.local_addr() catch cause => fail .Io", "Io"),
    );
    let (line, col) = token(NETKV, "Io(IoError)", "Io(");
    assert_eq!(
        conversion,
        json!({"uri": main_uri, "range": range(line, col, col + 2)})
    );

    let doc = json!({"textDocument": {"uri": main_uri}});
    let symbols = lsp.request("textDocument/documentSymbol", doc.clone());
    let names: Vec<_> = symbols
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "RunError", "reply", "serve", "expect", "client", "exercise", "main"
        ]
    );
    // Introduce a formatting-only edit without keeping a noncanonical fixture.
    let unformatted = NETKV.replace("fn main(", "fn main(  ");
    assert_ne!(NETKV, unformatted);
    lsp.change(&main_uri, 2, &unformatted);
    assert_eq!(lsp.diagnostics(&main_uri)["diagnostics"], json!([]));
    let edits = lsp.request("textDocument/formatting", doc);
    assert_eq!(edits.as_array().unwrap().len(), 1);
    let canonical = edits[0]["newText"].as_str().unwrap();
    assert_eq!(fs::read_to_string(&main).unwrap(), NETKV);
    assert_eq!(canonical, NETKV);
    fs::write(&main, unformatted).unwrap();
    success(vero(&root.join("netkv"), &["fmt"]));
    assert_eq!(fs::read_to_string(&main).unwrap(), canonical);

    // Shift the dependency's declaration in an unsaved overlay and verify the
    // consumer follows it. Then make the consumer pass the wrong argument.
    lsp.open(&store_uri, &format!("\n{STORE}"));
    assert_eq!(lsp.diagnostics(&store_uri)["diagnostics"], json!([]));
    let def = lsp.request("textDocument/definition", site("MemoryStore.new()", "new"));
    let (line, col) = token(STORE, "pub fn new()", "new");
    assert_eq!(
        def,
        json!({"uri": store_uri, "range": range(line + 1, col, col + 3)})
    );
    let invalid = NETKV.replace("store.put(words[1], words[2])", "store.put(words[1], true)");
    assert_ne!(NETKV, invalid);
    lsp.change(&main_uri, 3, &invalid);
    let params = lsp.diagnostics(&main_uri);
    let (line, col) = token(&invalid, "store.put(words[1], true)", "true");
    let errors = params["diagnostics"].as_array().unwrap();
    assert_eq!(params["version"], 3);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0]["code"], "V1010");
    assert_eq!(errors[0]["message"], "expected Str, found bool");
    assert_eq!(errors[0]["range"], range(line, col, col + 4));
    lsp.change(&main_uri, 4, NETKV);
    let params = lsp.diagnostics(&main_uri);
    assert_eq!(params["version"], 4);
    assert_eq!(params["diagnostics"], json!([]));
    assert_eq!(fs::read_to_string(main).unwrap(), NETKV);
    assert_eq!(
        fs::read_to_string(root.join("store/src/lib.vro")).unwrap(),
        STORE
    );
    lsp.close(&store_uri);
    lsp.finish();
}

#[test]
fn writes_to_captured_view_slots_do_not_conflict_with_their_referents() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    let file = write(
        root,
        "slots.vro",
        r#"
fn replace(input: Str) {
    var words = [input; 2]
    var i = 0
    for _ in input.split() {
        words[0] = "first"
        words[i] = "last"
        i += 1
    }
    assert(i == 2 and words[0] == "first" and words[1] == "last")
}
fn main() { replace("one two") }
"#,
    );
    success(vero(root, &["run", "slots.vro"]));

    fs::write(
        &file,
        r#"
fn bad(i: int) {
    var words = ["first", "second"]
    let borrowed = words[..]
    words[i] = "overwrite"
    print(borrowed[0]) catch _ => assert(false)
}
"#,
    )
    .unwrap();
    let error = rejection(root, "slots.vro");
    assert_eq!(error["code"], "V1004", "{error}");
    assert_eq!(error["primary"]["line"], 5);
    assert_eq!(error["related"][0]["line"], 4);

    // Fixing the descriptor/referent overlap must not make an ephemeral
    // visit loan eligible for writeback to the captured array.
    fs::write(
        file,
        r#"
fn bad(input: Str) {
    var words = [""; 2]
    for word in input.split() {
        words[0] = word
        break
    }
    print(words[0]) catch _ => assert(false)
}
"#,
    )
    .unwrap();
    let error = rejection(root, "slots.vro");
    assert_eq!(error["code"], "V1004", "{error}");
    assert_eq!(error["primary"]["line"], 4);
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("cursor step loan cannot outlive the iteration"),
        "{error}"
    );
}

#[test]
fn json_cli_sorts_keys_and_preserves_typed_errors_and_input_lifetimes() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    let source = write(root, "main.vro", JSON);
    success(vero(root, &["fmt", "main.vro"]));
    success(vero(root, &["fmt", "--check", "main.vro"]));
    success(vero(root, &["check", "main.vro"]));
    success(vero(root, &["build", "main.vro", "-o", "json-summary"]));
    write(
        root,
        "input data.json",
        "{\"z\":[null,[true,false],-27,\"café\",[]],\"a\":130,\"middle\":\"𐐷\"}\n",
    );
    write(root, "bad.json", "{\"a\":[1,]}\n");
    write(root, "form-feed.json", "{\u{c}}\n");
    write(
        root,
        "numbers.json",
        r#"{"n":9223372036854775808,"\u0061":{"x":-1.5e+300},"x":"\ud83d\udc26"}"#,
    );
    write(root, "scalar.json", "true");
    let run = |file| {
        execute(
            Command::new(root.join("json-summary"))
                .current_dir(root)
                .args(["--", file]),
        )
    };
    assert_eq!(
        success(run("input data.json")),
        "keys: 3\na=130\nmiddle=\"𐐷\"\nz=[null,[true,false],-27,\"café\",[]]\n"
    );
    assert_eq!(
        success(run("numbers.json")),
        "keys: 3\n\\u0061={\"x\":-1.5e+300}\nn=9223372036854775808\nx=\"\\ud83d\\udc26\"\n"
    );
    for (file, error) in [
        ("bad.json", "Json(Syntax(8))\n"),
        ("form-feed.json", "Json(Syntax(1))\n"),
        ("scalar.json", "ObjectRequired\n"),
        ("missing.json", "File(NotFound)\n"),
    ] {
        let out = run(file);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert!(out.stdout.is_empty(), "{out:?}");
        assert_eq!(out.stderr, error.as_bytes());
    }

    let mut escaping = fs::read_to_string(&source).unwrap();
    escaping.push_str(
        r#"
fn leak() -> Str ! JsonError {
    let scratch = text("\"borrowed\"") catch _ => trap()
    let doc = parse(scratch)?
    let value = doc.root()
    return value.raw()
}
"#,
    );
    fs::write(source, &escaping).unwrap();
    let error = rejection(root, "main.vro");
    let (line, _) = token(&escaping, "return value.raw()", "value");
    let (owner, _) = token(&escaping, "let scratch =", "scratch");
    assert_eq!(error["code"], "V1005", "{error}");
    assert_eq!(
        error["message"],
        "returned view would escape its permitted backing storage"
    );
    assert_eq!(error["primary"]["line"], line + 1);
    assert_eq!(error["related"][0]["line"], owner + 1, "{error}");
}
