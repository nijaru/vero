//! The standalone runtime must be tested as its own crate, not linked into the
//! compiler (which forbids unsafe code and must not export runtime symbols).
use std::fs;
use std::path::Path;
use std::process::Command;

#[test]
fn standalone_runtime_allocator_and_io_contracts() {
    let directory = std::env::temp_dir().join(format!("kero-runtime-test-{}", std::process::id()));
    fs::create_dir(&directory).unwrap();
    let binary = directory.join("runtime-tests");
    let compiler = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .args(["--edition=2024", "--test", "-Copt-level=2"])
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/runtime.rs"))
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    let tests = compiler.status.success().then(|| {
        Command::new(&binary)
            .output()
            .expect("compiled runtime test executable")
    });
    fs::remove_dir_all(directory).unwrap();
    assert!(compiler.status.success(), "{compiler:?}");
    let tests = tests.unwrap();
    assert!(tests.status.success(), "{tests:?}");
}
