use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use std::thread;
use std::time::{Duration, Instant};
use vero::util::TempDir;

const WITNESS: &str = include_str!("fixtures/mutex_channel.vro");
const IMPORTS: &str = "import std.sync.{Mutex, MutexGuard, Channel, Sender, Receiver, SendError, RecvError, Shared}\n";

fn vero(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(root)
        .env_remove("VERO_FAIL_SPAWN_AT")
        .args(args)
        .output()
        .unwrap()
}

fn success(out: Output) -> String {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn run_with_watchdog(exe: &Path, workers: Option<&str>) {
    let mut command = Command::new(exe);
    command
        .env_remove("VERO_FAIL_SPAWN_AT")
        .env_remove("VERO_WORKERS");
    if let Some(n) = workers {
        command.env("VERO_WORKERS", n);
    }
    let mut child = command.spawn().unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(
                status.success(),
                "native witness with workers={workers:?}: {status}"
            );
            return;
        }
        if Instant::now() >= deadline {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("native witness stalled with workers={workers:?}");
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn mutex_channel_native_witnesses_with_one_and_default_workers() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(root.join("main.vro"), WITNESS).unwrap();
    success(vero(root, &["check", "main.vro"]));
    success(vero(root, &["build", "main.vro", "-o", "sync-witness"]));
    for workers in [Some("1"), None] {
        run_with_watchdog(&root.join("sync-witness"), workers);
    }
    let report = success(vero(
        root,
        &["test", "main.vro", "--message-format", "json"],
    ));
    assert!(
        report.lines().any(|line| {
            let entry: Value = serde_json::from_str(line).unwrap();
            entry["status"] == "pass" && line.contains("deadline_cancels_blocked_send")
        }),
        "{report}"
    );
}

#[test]
fn guard_dependency_and_channel_errors_cross_modules() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = \"app\"\nentry = \"src\"\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("src/synclib")).unwrap();
    fs::write(
        root.join("src/synclib/lib.vro"),
        r#"
import std.sync.{Mutex, MutexGuard, Sender, SendError}
pub fn acquire(m: Mutex[int]) -> MutexGuard[int] from m { m.lock() }
pub fn send(tx: Sender[int], value: int) -> ! SendError[int] { tx.send(value)? }
"#,
    )
    .unwrap();
    fs::write(
        root.join("src/main.vro"),
        r#"
import std.sync.{Mutex, Channel}
import .synclib.{acquire, send}
fn main() {
    let m = Mutex.new(41)?
    var g = acquire(m)
    with mut value = g.entry() { value += 1 }
    let (tx, rx) = Channel[int].bounded(1) catch _ => { assert(false); return }
    rx.close()
    with value = g.inspect() {
        let Err(.Closed(42)) = send(tx, value) else { assert(false); return }
    }
    (take g).unlock()
}
"#,
    )
    .unwrap();
    success(vero(root, &["check", "--manifest", "vero.toml"]));
    success(vero(root, &["run", "--manifest", "vero.toml"]));
}

fn reject(root: &Path, source: &str, site: &str, message: &str) {
    let path = root.join("main.vro");
    fs::write(&path, format!("{IMPORTS}{source}")).unwrap();
    let path = path.canonicalize().unwrap();
    let line = source.lines().position(|line| line.contains(site)).unwrap() + 2;
    let out = vero(root, &["check", "main.vro", "--message-format", "json"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "accepted {source}");
    assert!(
        stderr.lines().any(|json| {
            let d: Value = serde_json::from_str(json).unwrap();
            d["class"] == "invalid_source"
                && d["primary"]["file"].as_str() == path.to_str()
                && d["primary"]["line"].as_u64() == Some(line as u64)
                && d["message"].as_str().unwrap().contains(message)
        }),
        "expected {message:?} at {site:?} (line {line}), got {stderr}"
    );
}

#[test]
fn guard_escape_capture_and_release_are_checked() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    for (source, site, message) in [
        (
            r#"fn escape() -> MutexGuard[int] {
    let m = Mutex.new(1) catch _ => trap()
    return m.lock()
}
fn main() {}
"#,
            "return m.lock()",
            "returned view would escape",
        ),
        (
            r#"fn main() {
    let m = Mutex.new(1) catch _ => trap()
    let g = m.lock()
    drop(take m)
}
"#,
            "drop(take m)",
            "live loan",
        ),
        (
            r#"fn main() -> ! SpawnError {
    let m = Mutex.new(1) catch _ => trap()
    let g = m.lock()
    scope s { s.spawn(|| { if let value = g.inspect() { assert(value == 1) } })?; }
}
"#,
            "scope s",
            "Share",
        ),
        (
            r#"fn main() -> ! SpawnError {
    let m = Mutex.new(1) catch _ => trap()
    let g = m.lock()
    scope s { s.spawn(own || (take g).unlock())?; }
}
"#,
            "scope s",
            "Send",
        ),
        (
            r#"fn main() {
    let m = Mutex.new(Shared.new(1)?)?
    scope s { s.spawn(|| { let g = m.lock() }) catch _ => return; }
}
"#,
            "scope s",
            "Share",
        ),
        (
            r#"fn main() {
    let array = [1]
    let x = Mutex.new(array.span())
}
"#,
            "let x",
            "Span[int] does not implement Storable",
        ),
    ] {
        reject(root, source, site, message);
    }
    for (access, release) in [
        ("mut value = g.access()", "(take g).unlock()"),
        ("value = g.inspect()", "drop(take g)"),
    ] {
        reject(
            root,
            &format!(
                r#"fn main() {{
    let m = Mutex.new(1) catch _ => trap()
    var g = m.lock()
    if let {access} {{
        {release}
        assert(value == 1)
    }}
}}
"#
            ),
            release,
            "live loan",
        );
    }
    for transfer in ["m", "g"] {
        reject(
            root,
            &format!(
                r#"fn assert_send[T: Send](x: T) {{}}
fn main() {{
    let m = Mutex.new(Shared.new(1)?)?
    let g = m.lock()
    assert_send({transfer})
}}
"#
            ),
            "    assert_send(",
            "does not implement Send",
        );
    }
}

#[test]
fn channel_storage_and_endpoint_markers_are_checked() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("main.vro"),
        format!(
            r#"{IMPORTS}
fn both[T: Send + Share]() {{}}
fn send[T: Send]() {{}}
fn main() {{
    both[Mutex[Receiver[int]]]()
    both[Sender[Receiver[int]]]()
    send[Receiver[int]]()
    send[SendError[Receiver[int]]]()
    both[SendError[int]]()
    both[RecvError]()
}}
"#
        ),
    )
    .unwrap();
    success(vero(root, &["check", "main.vro"]));
    reject(
        root,
        r#"fn read_receiver(rx: Receiver[int]) {}
fn main() -> ! SpawnError {
    let (tx, rx) = Channel[int].bounded(1) catch _ => return
    scope s {
        s.spawn(|| read_receiver(rx))?;
        s.spawn(|| read_receiver(rx))?;
    }
}
"#,
        "        s.spawn",
        "Share",
    );
    reject(
        root,
        r#"fn main() {
    let x = Channel[Span[int]].bounded(1)
}
"#,
        "let x",
        "cannot store a dependent view",
    );
    for endpoint in ["Sender", "Receiver"] {
        reject(
            root,
            &format!(
                r#"fn send[T: Send]() {{}}
fn main() {{
    send[{endpoint}[Shared[int]]]()
}}
"#
            ),
            "    send[",
            "does not implement Send",
        );
    }
    reject(
        root,
        r#"fn share[T: Share]() {}
fn main() {
    share[SendError[Receiver[int]]]()
}
"#,
        "    share[",
        "does not implement Share",
    );
}

#[test]
fn only_the_blocking_operations_are_suspending() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    for (ty, operation) in [
        ("Mutex[int]", "let g = self.value.lock()"),
        ("Sender[int]", "self.value.send(1) catch _ => {}"),
        ("Receiver[int]", "let _ = self.value.recv()"),
    ] {
        reject(
            root,
            &format!(
                r#"struct Token {{ value: {ty} }}
impl Drop for Token {{
    fn drop(mut self) {{
        {operation}
    }}
}}
fn main() {{}}
"#
            ),
            operation,
            "Drop.drop must be non-suspending",
        );
    }
    fs::write(
        root.join("main.vro"),
        format!(
            r#"{IMPORTS}
pub fn blocking_lock(m: Mutex[int]) {{ let g = m.lock() }}
pub fn blocking_send(tx: Sender[int]) {{ tx.send(1) catch _ => {{}} }}
pub fn blocking_recv(mut rx: Receiver[int]) {{ let _ = rx.recv() }}
pub fn nonblocking(m: Mutex[int], take tx: Sender[int], rx: Receiver[int]) {{
    if let Some(g) = m.try_lock() {{ (take g).unlock() }}
    tx.clone().close()
    rx.close()
}}
fn main() {{}}
"#
        ),
    )
    .unwrap();
    let report = success(vero(root, &["inspect", "main.vro", "--api"]));
    let json: Value = serde_json::from_str(&report).unwrap();
    fn effect(node: &Value, name: &str) -> Option<bool> {
        if node["name"] == name {
            return node["may_suspend"].as_bool();
        }
        match node {
            Value::Array(xs) => xs.iter().find_map(|x| effect(x, name)),
            Value::Object(xs) => xs.values().find_map(|x| effect(x, name)),
            _ => None,
        }
    }
    for name in ["blocking_lock", "blocking_send", "blocking_recv"] {
        assert_eq!(effect(&json, name), Some(true), "{report}");
    }
    assert_eq!(effect(&json, "nonblocking"), Some(false), "{report}");
}
