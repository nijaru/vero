use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use vero::util::TempDir;

fn vero(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(root)
        .args(args)
        .output()
        .unwrap()
}

fn success(out: Output) -> Vec<u8> {
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    out.stdout
}

fn copy_dir(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let ty = entry.file_type().unwrap();
        let target = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn kv_server_all_packages_check_test_run_and_build() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let specimen = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/specimens/kv-server");
    let kv = root.join("specimen");
    copy_dir(&specimen, &kv);

    let checksum = kv.join("checksum/vero.toml");
    let storage = kv.join("storage/vero.toml");
    let server = kv.join("server/vero.toml");

    // checksum package
    success(vero(
        root,
        &["check", "--manifest", checksum.to_str().unwrap()],
    ));
    let checksum_tests = String::from_utf8(success(vero(
        root,
        &["test", "--manifest", checksum.to_str().unwrap()],
    )))
    .unwrap();
    assert!(
        checksum_tests.contains("empty_crc32") && checksum_tests.contains("1 passed, 0 failed"),
        "{checksum_tests}"
    );

    // storage package
    success(vero(
        root,
        &["check", "--manifest", storage.to_str().unwrap()],
    ));
    let storage_tests = String::from_utf8(success(vero(
        root,
        &["test", "--manifest", storage.to_str().unwrap()],
    )))
    .unwrap();
    assert!(
        storage_tests.contains("codec_frame_roundtrip")
            && storage_tests.contains("memory_store_roundtrip")
            && storage_tests.contains("oversized_replacement_preserves_record")
            && storage_tests.contains("3 passed, 0 failed"),
        "{storage_tests}"
    );

    // server package: check, test, run, build, and execute built binary under default and single worker
    success(vero(
        root,
        &["check", "--manifest", server.to_str().unwrap()],
    ));
    let server_tests = String::from_utf8(success(vero(
        root,
        &["test", "--manifest", server.to_str().unwrap()],
    )))
    .unwrap();
    assert!(
        server_tests.contains("server_put_get_flow")
            && server_tests.contains("deadline_cancels_blocked_send")
            && server_tests.contains("2 passed, 0 failed"),
        "{server_tests}"
    );

    assert!(
        success(vero(root, &["run", "--manifest", server.to_str().unwrap()])).is_empty(),
        "kv-server normal completion must produce no stdout"
    );

    let bin = root.join("kv-server");
    success(vero(
        root,
        &[
            "build",
            "--manifest",
            server.to_str().unwrap(),
            "-o",
            bin.to_str().unwrap(),
        ],
    ));

    let out = Command::new(&bin).current_dir(root).output().unwrap();
    assert!(success(out).is_empty());

    let out_single = Command::new(&bin)
        .current_dir(root)
        .env("VERO_WORKERS", "1")
        .output()
        .unwrap();
    assert!(success(out_single).is_empty());
}

#[test]
fn kv_server_client_error_wakes_parked_worker_with_outer_sender_live() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let kv = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/specimens/kv-server");
    let dst = root.join("kv-server");
    copy_dir(&kv, &dst);

    let main_path = dst.join("server/src/main.vro");
    let mut main_src = format!(
        "import std.time.sleep\n{}",
        fs::read_to_string(&main_path).unwrap()
    );
    main_src.push_str(
        r#"
fn exit_while_worker_parked() -> void ! FlowError {
    var store: Box[dyn Store[Error = StoreError] + Send] = Box.new(MemoryStore.new())
    var (cmd_tx, cmd_rx) = Channel[Command].bounded(2) catch _ => fail .Channel
    var (rep_tx, rep_rx) = Channel[Reply].bounded(2) catch _ => fail .Channel
    scope s {
        let worker = s.spawn(own || {
            var store = take store
            var cmd_rx = take cmd_rx
            while let Some(cmd) = cmd_rx.recv() catch _ => break {
                if let .Stop = cmd {
                    break
                }
                let reply = handle_command(mut store, take cmd)
                rep_tx.send(take reply) catch _ => break
            }
        }) catch _ => fail .Admission
        let _ = worker
        sleep(Duration.ms(2)) catch _ => {}
        # Propagate an error while cmd_tx stays live in the enclosing block and worker is parked in recv.
        fail .UnexpectedReply
    }
    let _ = cmd_tx
    let _ = rep_rx
}

test "client_error_wakes_parked_worker_with_outer_sender_live" {
    let Err(.UnexpectedReply) = exit_while_worker_parked() else {
        assert(false)
        return
    }
}
"#,
    );
    fs::write(&main_path, main_src).unwrap();

    let server_manifest = dst.join("server/vero.toml");
    let out = String::from_utf8(success(vero(
        root,
        &[
            "test",
            "--manifest",
            server_manifest.to_str().unwrap(),
            "--filter",
            "client_error_wakes_parked_worker_with_outer_sender_live",
        ],
    )))
    .unwrap();
    assert!(out.contains("1 passed, 0 failed"), "{out}");
}

#[test]
fn kv_server_and_log_aggregator_readme_rejection_witnesses() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let specimens = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/specimens");

    // 1. Private helper import across package boundary rejects.
    let priv_case = root.join("private-import");
    copy_dir(&specimens.join("kv-server"), &priv_case);
    let main_path = priv_case.join("server/src/main.vro");
    let main_src = fs::read_to_string(&main_path).unwrap();
    fs::write(
        &main_path,
        format!("import storage.encode_record\n{main_src}"),
    )
    .unwrap();
    let out = vero(
        root,
        &[
            "check",
            "--manifest",
            priv_case.join("server/vero.toml").to_str().unwrap(),
        ],
    );
    assert!(!out.status.success(), "private helper import must reject");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("encode_record")
            || stderr.contains("private")
            || stderr.contains("unresolved"),
        "{stderr}"
    );

    // A client cannot bypass put's length checks by replacing a stored slot.
    let bypass = root.join("bypass");
    copy_dir(&specimens.join("kv-server"), &bypass);
    fs::write(
        bypass.join("server/src/bypass.vro"),
        r#"import storage.MemoryStore
fn bypass(mut store: MemoryStore, take replacement: Text) {
    if let mut value = store.entry_mut("city") { value = take replacement }
}
"#,
    )
    .unwrap();
    let out = vero(
        &bypass.join("server"),
        &["check", "--message-format", "json"],
    );
    assert!(!out.status.success());
    let diag: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(diag["code"], "V1010", "{diag}");
    assert_eq!(diag["message"], "unknown method entry_mut for MemoryStore");
    assert_eq!(diag["primary"]["line"], 3, "{diag}");

    // 2. The ordinary enum itself rejects a dependent view, before any send.
    let view_case = root.join("channel-view");
    copy_dir(&specimens.join("kv-server"), &view_case);
    let handler_path = view_case.join("server/src/handler.vro");
    let handler_src = fs::read_to_string(&handler_path).unwrap();
    let mutated_handler = handler_src.replace("Get { key: Text }", "Get { key: Str }");
    assert_ne!(mutated_handler, handler_src);
    fs::write(&handler_path, mutated_handler).unwrap();
    let out = vero(
        &view_case.join("server"),
        &["check", "--message-format", "json"],
    );
    assert!(!out.status.success());
    let diag: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(diag["code"], "V1006", "{diag}");
    assert_eq!(diag["message"], "an enum cannot store a dependent view");
    assert_eq!(
        diag["primary"]["file"],
        handler_path.canonicalize().unwrap().to_str().unwrap()
    );
    assert_eq!(diag["primary"]["line"], 4, "{diag}");

    // 3. Calling extern "C" crc32_z outside unsafe rejects.
    let unsafe_case = root.join("missing-unsafe");
    copy_dir(&specimens.join("kv-server"), &unsafe_case);
    let checksum_lib = unsafe_case.join("checksum/src/lib.vro");
    let checksum_src = fs::read_to_string(&checksum_lib).unwrap();
    let mutated_checksum = checksum_src.replace("unsafe {", "{");
    assert_ne!(mutated_checksum, checksum_src);
    fs::write(&checksum_lib, mutated_checksum).unwrap();
    let out = vero(
        root,
        &[
            "check",
            "--manifest",
            unsafe_case.join("checksum/vero.toml").to_str().unwrap(),
        ],
    );
    assert!(
        !out.status.success(),
        "extern C call outside unsafe must reject"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("unsafe"), "{stderr}");

    // 4. log-aggregator Gate 2 README witness: structural insert during entry_mut projection rejects.
    let log_case = root.join("log-overlap");
    copy_dir(&specimens.join("log-aggregator"), &log_case);
    let log_main = log_case.join("main.vro");
    let log_src = fs::read_to_string(&log_main).unwrap();
    let mutated_log = log_src.replace(
        "n = checked_total(n, 1)?",
        "counts.try_insert(level, 0)?\n        n = checked_total(n, 1)?",
    );
    assert_ne!(mutated_log, log_src);
    fs::write(&log_main, mutated_log).unwrap();
    let out = vero(
        root,
        &[
            "check",
            "--manifest",
            log_case.join("vero.toml").to_str().unwrap(),
        ],
    );
    assert!(
        !out.status.success(),
        "overlapping counts.try_insert during entry_mut must reject"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("V1004")
            && stderr.contains("counts.try_insert(level, 0)?")
            && stderr.contains("counts.entry_mut(level)"),
        "{stderr}"
    );
}
