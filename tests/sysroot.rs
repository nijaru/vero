use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use vero::util::TempDir;

fn cli(root: &Path, verb: &str) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_vero"));
    cmd.current_dir(root).args([verb, "main.vro", "--no-cache"]);
    cmd
}

fn success(out: Output) -> String {
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stderr).unwrap()
}

fn selected(source: &str, verb: &str, opt: &str, expected: &str) {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(dir.path().join("main.vro"), source).unwrap();
    let log = success(
        cli(dir.path(), verb)
            .env("VERO_TIMINGS", "1")
            .args(["--opt", opt])
            .output()
            .unwrap(),
    );
    let actual = log
        .lines()
        .find_map(|s| s.strip_prefix("[vero-sysroot] "))
        .unwrap();
    assert_eq!(actual, expected, "{source}");
}

#[test]
fn arithmetic_and_print_only_link_core() {
    selected("fn main() { assert(2 + 2 == 4) }", "build", "2", "core.a");
    selected(
        include_str!("../examples/hello.vro"),
        "build",
        "2",
        "core.a",
    );
}

#[test]
fn hot_imports_require_both_a_use_and_optimization() {
    let source = "fn main() { assert(\"abc\" == \"abc\") }";
    selected(source, "build", "0", "core.a");
    selected(source, "build", "1", "core.a hot.bc");
}

#[test]
fn file_io() {
    selected(
        "import std.fs\nfn main() { drop(fs.read(\"input\")?) }",
        "build",
        "2",
        "hosted.a rust-support.a core.a",
    );
}

#[test]
fn task_scope() {
    selected(
        "fn main() -> void ! SpawnError { scope s { s.spawn(|| { assert(true) })?; } }",
        "build",
        "2",
        "tasks.a hosted.a rust-support.a core.a",
    );
}

#[test]
fn tcp_listener() {
    selected(
        "import std.net.{SocketAddr, TcpListener}\nfn main() { drop(TcpListener.bind(SocketAddr.v4(127, 0, 0, 1, 0))?) }",
        "build",
        "2",
        "net.a tasks.a hosted.a rust-support.a core.a",
    );
}

#[test]
fn gpu_without_tasks() {
    selected(
        "import std.gpu\nfn main() { drop(gpu.open()?) }",
        "build",
        "2",
        "gpu.a hosted.a rust-support.a core.a",
    );
}

#[test]
fn harness() {
    selected(
        "fn main() {}",
        "test",
        "2",
        "test.a hosted.a rust-support.a core.a",
    );
}

#[test]
fn frontend_does_not_discover_native_tools() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(
        dir.path().join("main.vro"),
        include_str!("../examples/hello.vro"),
    )
    .unwrap();
    for (verb, extra) in [
        ("check", None),
        ("inspect", Some("--api")),
        ("fmt", Some("--check")),
    ] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_vero"));
        success(
            cmd.current_dir(dir.path())
                .env("PATH", "")
                .env("LLVM_BIN_DIR", "/nonexistent")
                .env("VERO_SYSROOT", "/nonexistent")
                .args([verb, "main.vro"])
                .args(extra)
                .output()
                .unwrap(),
        );
    }
}

fn installed_target() -> PathBuf {
    std::env::var_os("VERO_SYSROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("target/vero-sysroot"))
        .join("targets")
        .join(env!("VERO_TARGET"))
}

#[test]
fn warm_cache_checks_only_selected_artifacts() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let target = root.join("targets").join(env!("VERO_TARGET"));
    fs::create_dir_all(&target).unwrap();
    let real = installed_target();
    for name in [
        "manifest.json",
        "core.a",
        "hosted.a",
        "rust-support.a",
        "test.a",
        "hot.bc",
    ] {
        fs::copy(real.join(name), target.join(name)).unwrap();
    }
    fs::create_dir(root.join("src")).unwrap();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'warm'\nentry = 'src'\n",
    )
    .unwrap();
    fs::write(root.join("src/main.vro"), "import std.fs\nfn main() { drop(fs.read(\"vero.toml\")?); assert(\"abc\" == \"abc\") }\ntest \"warm\" { assert(true) }\n").unwrap();
    let invoke = |verb| {
        Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(root)
            .env_remove("VERO_NO_CACHE")
            .env_remove("VERO_SANITIZE")
            .env("VERO_TIMINGS", "1")
            .env("VERO_SYSROOT", root)
            .arg(verb)
            .output()
            .unwrap()
    };
    for verb in ["build", "test"] {
        success(invoke(verb));
    }
    fs::write(target.join("net.a"), "bad").unwrap();
    for verb in ["build", "run", "test"] {
        let log = success(invoke(verb));
        assert!(
            !log.contains("[vero-sysroot]"),
            "expected early restore: {log}"
        );
    }
    for (file, verb) in [
        ("hosted.a", "build"),
        ("hosted.a", "run"),
        ("rust-support.a", "run"),
        ("hot.bc", "build"),
        ("test.a", "test"),
    ] {
        fs::write(target.join(file), "bad").unwrap();
        let out = invoke(verb);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && err.contains("checksum mismatch") && err.contains(file),
            "{verb} {file}: {out:?}"
        );
        fs::copy(real.join(file), target.join(file)).unwrap();
    }

    fs::write(root.join("vero.toml"), "[package]\nname = 'warm'\n").unwrap();
    fs::remove_file(root.join("src/main.vro")).unwrap();
    fs::write(
        root.join("src/lib.vro"),
        "import std.env\nextern \"C\" fn count() -> int { return env.args().len() }",
    )
    .unwrap();
    success(invoke("build"));
    assert!(!success(invoke("build")).contains("[vero-sysroot]"));
    fs::remove_file(target.join("hosted.a")).unwrap();
    let out = invoke("build");
    assert!(
        !out.status.success() && String::from_utf8_lossy(&out.stderr).contains("hosted.a"),
        "{out:?}"
    );
}

#[test]
fn non_gpu_harness_does_not_create_receipts() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let receipt = dir.path().join("receipt");
    fs::write(
        dir.path().join("main.vro"),
        "fn main() {}\ntest \"cpu\" { assert(true) }",
    )
    .unwrap();
    success(
        cli(dir.path(), "test")
            .env("VERO_GATE4_RECEIPT", &receipt)
            .output()
            .unwrap(),
    );
    assert!(!receipt.exists());
}

#[cfg(target_os = "linux")]
#[test]
fn external_gpu_library_never_requires_asan() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("vero.toml"), "[package]\nname = 'external'\n").unwrap();
    fs::write(
        root.join("src/lib.vro"),
        r#"import std.gpu
extern "C" fn probe_gpu() -> int {
    let device = gpu.open() catch _ => return -1
    drop(take device)
    return 0
}"#,
    )
    .unwrap();
    success(
        Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(root)
            .env("VERO_SANITIZE", "address,undefined")
            .args(["build", "src", "-o", "gpu.a"])
            .output()
            .unwrap(),
    );
    fs::write(
        root.join("host.c"),
        "extern long probe_gpu(void); int main(void) { return probe_gpu(); }",
    )
    .unwrap();
    success(
        Command::new("cc")
            .current_dir(root)
            .args(["host.c", "gpu.a", "-lm", "-ldl", "-lpthread", "-o", "host"])
            .output()
            .unwrap(),
    );
    let symbols = Command::new("nm")
        .current_dir(root)
        .args(["-u", "gpu.a"])
        .output()
        .unwrap();
    assert!(symbols.status.success());
    assert!(!String::from_utf8_lossy(&symbols.stdout).contains("__interceptor_mmap"));
}

#[test]
fn broken_installations_fail_before_tool_discovery() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let relative = Path::new("targets").join(env!("VERO_TARGET"));
    let target = root.join(&relative);
    let real = installed_target();
    let manifest: Value =
        serde_json::from_slice(&fs::read(real.join("manifest.json")).unwrap()).unwrap();
    fs::create_dir_all(&target).unwrap();
    fs::write(
        root.join("main.vro"),
        "fn main() { assert(\"abc\" == \"abc\") }",
    )
    .unwrap();
    let reject = |reason: &str| {
        let out = cli(root, "build")
            .env_remove("VERO_SANITIZE")
            .env("VERO_SYSROOT", root)
            .env("PATH", "")
            .env("LLVM_BIN_DIR", "/nonexistent")
            .output()
            .unwrap();
        let error = String::from_utf8(out.stderr).unwrap();
        assert!(
            !out.status.success()
                && error.contains(reason)
                && error.contains("Reinstall Vero")
                && error.contains("build_sysroot.py"),
            "{error}"
        );
    };
    reject("manifest.json");
    let path = target.join("manifest.json");
    for field in [
        "format",
        "runtime_abi",
        "compiler_contract",
        "target",
        "llvm_version",
        "producer_key",
        "data_layout",
    ] {
        let mut bad = manifest.clone();
        bad[field] = if bad[field].is_number() {
            99.into()
        } else {
            "wrong".into()
        };
        fs::write(&path, bad.to_string()).unwrap();
        reject(field);
    }
    for (field, value) in [
        ("compiler_contract", Value::from("1")),
        ("compiler_contract", Value::from("2")),
        ("compiler_contract", Value::from("3")),
        ("features", serde_json::json!(["qualification"])),
        ("producer_key", Value::from("A".repeat(64))),
        (
            "data_layout",
            Value::from(
                manifest["data_layout"]
                    .as_str()
                    .unwrap()
                    .replacen("e-", "e-p:32:32-", 1),
            ),
        ),
        (
            "llvm_triple",
            Value::from(format!(
                "{}-linux-musl",
                manifest["llvm_triple"].as_str().unwrap()
            )),
        ),
    ] {
        let mut bad = manifest.clone();
        bad[field] = value;
        fs::write(&path, bad.to_string()).unwrap();
        reject(if field == "llvm_triple" {
            "runtime target"
        } else {
            field
        });
    }
    fs::write(path, manifest.to_string()).unwrap();
    fs::write(target.join("core.a"), "bad").unwrap();
    reject("checksum mismatch");
    fs::copy(real.join("core.a"), target.join("core.a")).unwrap();
    fs::write(target.join("hot.bc"), "bad").unwrap();
    reject("checksum mismatch");
}
