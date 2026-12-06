use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Output, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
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
fn dependency_body_rechecks_only_dependency_and_rebuilds_native_output() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let lib_v1 = "fn hidden() -> i64 { 17 }\npub fn value() -> i64 { hidden() }\n";
    let (lib, app) = pair(
        temp.path(),
        lib_v1,
        "import lib.{value}\nfn main() -> i64 { value() }\n",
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

    let old = SystemTime::UNIX_EPOCH + Duration::from_secs(100);
    let age_check_record = || {
        fs::File::open(&check_record)
            .unwrap()
            .set_modified(old)
            .unwrap()
    };
    let check_mtime = || check_record.metadata().unwrap().modified().unwrap();
    age_check_record();
    check();
    assert_eq!(check_mtime(), old, "warm check rewrote the success record");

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

    age_check_record();
    fs::write(&lib, lib_v1.replace("{ 17 }", "{\n    29\n}")).unwrap();
    check();
    assert_eq!(check_mtime(), old, "a private body edit rechecked the app");
    assert_eq!(record(&check_record), original);
    let rechecked = record(&deps_record);
    assert_ne!(rechecked["sources"], deps["sources"]);
    assert_eq!(lib_summary(&rechecked), &summary);
    fs::File::open(&deps_record)
        .unwrap()
        .set_modified(old)
        .unwrap();
    check();
    assert_eq!(
        deps_record.metadata().unwrap().modified().unwrap(),
        old,
        "warm dependency artifact missed"
    );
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
            "pub fn value() -> i64 { hidden() }",
            "pub fn value() -> bool { hidden() == 17 }",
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
}

#[test]
fn kv_server_reuses_linked_artifacts_and_invalidates_transitive_changes() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    let specimen = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/specimens/kv-server");
    for package in ["server", "storage", "checksum"] {
        let manifest = format!("{package}/vero.toml");
        write(
            root,
            &manifest,
            &fs::read_to_string(specimen.join(&manifest)).unwrap(),
        );
        for entry in fs::read_dir(specimen.join(package).join("src")).unwrap() {
            let file = entry.unwrap().path();
            if file.extension().is_some_and(|ext| ext == "vro") {
                write(
                    root,
                    file.strip_prefix(&specimen).unwrap().to_str().unwrap(),
                    &fs::read_to_string(&file).unwrap(),
                );
            }
        }
    }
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
    fs::write(&default, b"old output").unwrap();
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
fn no_cache_bypasses_check_build_and_runtime_caches() {
    use std::os::unix::fs::PermissionsExt;

    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    write(root, "main.vro", "fn main() -> i64 { 42 }\n");
    let marker = root.join("runtime-compiled");
    let wrapper = write(
        root,
        "rustc",
        "#!/bin/sh\nif [ \"$1\" != --version ]; then : > \"$VERO_TEST_MARKER\"; fi\nexec \"$VERO_TEST_RUSTC\" \"$@\"\n",
    );
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    let build = |args: &[&str]| {
        let mut command = cli(root, &["build", "main.vro", "-o", "app"]);
        command
            .args(args)
            .env("RUSTC", &wrapper)
            .env("VERO_TEST_MARKER", &marker)
            .env(
                "VERO_TEST_RUSTC",
                std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()),
            );
        command
    };
    success(build(&[]).output().unwrap());
    let entries = artifacts(root);
    assert_eq!(entries.len(), 1);
    let native_record = entries[0].join("build.json");
    age(&native_record);
    // Both bypass forms must ignore the native artifact, compile the runtime,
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
        let _ = fs::remove_file(&marker);
        bypass(&mut build(flag));
        assert!(marker.is_file(), "runtime compiler was not invoked");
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
    let source = write(root, "lib.vro", "pub fn value() -> i64 { 0 }\n");
    let mut entries = Vec::new();
    let program = |n| format!("pub fn value() -> i64 {{ {n} }}\n");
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
    let from_left = "pub fn choose(left: Str, right: Str) -> Str from left { left }\n";
    let (lib, app) = pair(
        temp.path(),
        from_left,
        r#"import lib.{choose}
fn select(src: Str) -> Str from src {
    let local = Text.from("local")
    choose(src, local.str())
}
"#,
    );
    success(vero(&app, &["check"]));
    let deps = cache_dir(&app).join("dependencies.json");
    let before = record(&deps);
    fs::write(
        &lib,
        from_left.replace("from left { left }", "from right { right }"),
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

fn uri(path: &Path) -> String {
    let path = path.canonicalize().unwrap();
    let path = path.to_str().unwrap();
    format!(
        "file://{}",
        path.replace('%', "%25")
            .replace(' ', "%20")
            .replace('#', "%23")
    )
}

struct Client {
    child: Child,
    input: ChildStdin,
    messages: Receiver<Value>,
    reader: Option<JoinHandle<()>>,
    next_id: u64,
}

impl Client {
    fn launch(cwd: &Path) -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_vero"))
            .arg("lsp")
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        let input = child.stdin.take().unwrap();
        let (tx, messages) = mpsc::channel();
        let reader = thread::spawn(move || {
            loop {
                let mut header = String::new();
                if output.read_line(&mut header).unwrap() == 0 {
                    break;
                }
                let length: usize = header
                    .strip_prefix("Content-Length: ")
                    .unwrap()
                    .trim_end()
                    .parse()
                    .unwrap();
                header.clear();
                output.read_line(&mut header).unwrap();
                assert_eq!(header, "\r\n");
                let mut bytes = vec![0; length];
                std::io::Read::read_exact(&mut output, &mut bytes).unwrap();
                if tx.send(serde_json::from_slice(&bytes).unwrap()).is_err() {
                    break;
                }
            }
        });
        let mut client = Self {
            child,
            input,
            messages,
            reader: Some(reader),
            next_id: 0,
        };
        let capabilities = client.request("initialize", json!({"capabilities": {}}));
        assert_eq!(capabilities["capabilities"]["positionEncoding"], "utf-16");
        assert_eq!(
            capabilities["capabilities"]["textDocumentSync"]["change"],
            1
        );
        client.notify("initialized", json!({}));
        client
    }

    fn send(&mut self, mut msg: Value) {
        msg["jsonrpc"] = json!("2.0");
        let text = msg.to_string();
        write!(self.input, "Content-Length: {}\r\n\r\n{text}", text.len()).unwrap();
        self.input.flush().unwrap();
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send(json!({"method": method, "params": params}));
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({"method": method, "params": params, "id": id}));
        let response = self.receive(|msg| msg["id"] == id);
        assert!(response.get("error").is_none(), "{response}");
        response["result"].clone()
    }

    fn receive(&self, matches: impl Fn(&Value) -> bool) -> Value {
        loop {
            let message = self
                .messages
                .recv_timeout(Duration::from_secs(10))
                .expect("LSP response");
            assert_eq!(message["jsonrpc"], "2.0");
            if matches(&message) {
                return message;
            }
        }
    }

    fn diagnostics(&self, uri: &str) -> Value {
        self.receive(|msg| {
            msg["method"] == "textDocument/publishDiagnostics" && msg["params"]["uri"] == uri
        })["params"]
            .clone()
    }

    fn open(&mut self, uri: &str, text: &str) {
        self.notify(
            "textDocument/didOpen",
            json!({"textDocument": {"uri": uri, "languageId": "vero", "version": 1, "text": text}}),
        );
    }

    fn change(&mut self, uri: &str, version: u64, text: &str) {
        self.notify("textDocument/didChange", json!({"textDocument": {"uri": uri, "version": version}, "contentChanges": [{"text": text}]}));
    }

    fn close(&mut self, uri: &str) {
        self.notify(
            "textDocument/didClose",
            json!({"textDocument": {"uri": uri}}),
        );
    }

    fn finish(mut self) {
        assert_eq!(self.request("shutdown", Value::Null), Value::Null);
        self.notify("exit", Value::Null);
        assert!(self.reader.take().unwrap().join().is_ok());
        assert!(self.child.wait().unwrap().success());
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

fn range(line: usize, start: usize, end: usize) -> Value {
    json!({"start": {"line": line, "character": start}, "end": {"line": line, "character": end}})
}

fn at(uri: &str, line: usize, character: usize) -> Value {
    json!({"textDocument": {"uri": uri}, "position": {"line": line, "character": character}})
}

fn column(line: &str, token: &str) -> usize {
    line[..line.find(token).unwrap()].encode_utf16().count()
}

#[test]
fn stdio_lsp_queries_and_live_utf16_diagnostics() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let text = concat!(
        "const BASE:i64=1\r\n",
        "struct Item { value: i64 }\r\n",
        "impl Item { fn get(self)->i64{ self.value } }\r\n",
        "enum Choice { Alpha }\r\n",
        "trait Read { fn get(self) -> i64 }\r\n",
        "fn add(n:i64)->i64{n+1}\r\n",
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
            "Choice",
            "Read",
            "add",
            "main",
            "smoke"
        ]
    );
    assert_eq!(symbols[5]["selectionRange"], range(5, 3, 6));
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

    let moved = "struct Item { value: int }\nfn consume(take item: Item) -> int { item.value }\nfn main() {\n    let item = Item { value: 1 }\n    consume(take item)\n    assert(item.value == 1)\n}\n";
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
fn lsp_resolves_unsaved_cross_module_and_new_file_overlays() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = temp.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'editor'\nentry = 'src'\n",
    );
    let main = "import .helper as helper\nfn main() { let value = helper.fetch() }\n";
    let helper = "pub fn fetch() -> i64 { 2 }\n";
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
    client.open(&helper_uri, "\npub fn fetch() -> bool { true }\n");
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
