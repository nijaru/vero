use std::fs;
use std::process::Command;
use vero::util::TempDir;

#[test]
fn json_patch_updates_owned_config_only_after_decode() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(
        dir.path().join("json_patch.vro"),
        include_str!("fixtures/json_patch.vro"),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(dir.path())
        .args(["run", "json_patch.vro"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "vero run json_patch.vro ({}):\n{}{}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
}
