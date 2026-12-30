//! Native publication witnesses for the hosted atomic write operations.

use std::fs;
use std::io::Read;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::{Command, Output};
use std::time::{Duration, Instant};
use vero::util::TempDir;

fn success(out: Output) {
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn no_staging_entries(root: &Path) {
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        assert!(
            !path
                .file_name()
                .unwrap()
                .as_encoded_bytes()
                .starts_with(b".vero-atomic-"),
            "left staged file {path:?}"
        );
    }
}

#[test]
fn publish_complete_snapshots_or_keep_the_previous_file() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'publisher'\nentry = 'src'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("src/publish")).unwrap();
    fs::write(
        root.join("src/publish/lib.vro"),
        r#"
import std.fs
import std.io.IoError

pub fn text(path: Str, content: Str) -> ! IoError {
    fs.write(text: content, path: path, atomic: true)?
}

pub fn binary(path: Str, content: [u8]) -> ! IoError {
    fs.write_bytes(path, content, atomic: true)?
}
"#,
    )
    .unwrap();
    fs::write(
        root.join("src/main.vro"),
        r#"
import .publish.{text, binary}
import std.env.args
import std.fs
import std.io.IoError

fn main() -> ! IoError {
    let mode = (args().get(0) catch _ => fail .Argument) ?? fail .Argument
    if mode == "normal" {
        text("manifest", "é\r\n")?
        binary("link", b"\xff\0")?
        text("alias/../manifest", "resolved parent")?
        text("created", "")?
        text("dropbox/published", "no directory listing needed")?
        return
    }
    if mode == "refuse" {
        for name in ["", ".", "..", "/", "manifest/", "dir/.", "dir/..", "bad\0name", "bad\0dir/name"] {
            let Err(.InvalidPath) = text(name, "rejected") else { assert(false); return }
        }
        let Err(.Open) = text("missing/manifest", "rejected") else { assert(false); return }
        let Err(.Open) = text("pipe/manifest", "rejected") else { assert(false); return }
        let Err(.Write) = text("dir", "rejected") else { assert(false); return }
        return
    }
    if mode == "limit" {
        let data = fs.read_bytes("snapshot-b")?
        let Err(.Write) = binary("manifest", data) else { assert(false); return }
        return
    }
    if mode == "snapshots" {
        let old = fs.read_bytes("snapshot-a")?
        let new = fs.read_bytes("snapshot-b")?
        for _ in 0..96 {
            binary("manifest", new)?
            binary("manifest", old)?
        }
        binary("manifest", new)?
        return
    }
    fail .Argument
}
"#,
    )
    .unwrap();
    success(
        Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(root)
            .args(["build", "-o", "publisher"])
            .output()
            .unwrap(),
    );
    let launch = |mode: &str| {
        Command::new(root.join("publisher"))
            .current_dir(root)
            .arg(mode)
            .output()
            .unwrap()
    };

    fs::write(root.join("snapshot-a"), vec![b'A'; 65536]).unwrap();
    fs::write(root.join("snapshot-b"), vec![b'B'; 65536]).unwrap();
    let manifest = root.join("manifest");
    fs::write(&manifest, b"previous").unwrap();
    fs::set_permissions(&manifest, fs::Permissions::from_mode(0o444)).unwrap();
    let mut original = fs::File::open(&manifest).unwrap();
    fs::hard_link(&manifest, root.join("hardlink")).unwrap();
    symlink("manifest", root.join("link")).unwrap();
    fs::create_dir_all(root.join("real/inner")).unwrap();
    symlink("real/inner", root.join("alias")).unwrap();
    let dropbox = root.join("dropbox");
    fs::create_dir(&dropbox).unwrap();
    fs::set_permissions(&dropbox, fs::Permissions::from_mode(0o300)).unwrap();
    let outcome = launch("normal");
    fs::set_permissions(&dropbox, fs::Permissions::from_mode(0o700)).unwrap();
    success(outcome);
    assert_eq!(
        fs::read(dropbox.join("published")).unwrap(),
        b"no directory listing needed"
    );
    no_staging_entries(&dropbox);
    assert_eq!(fs::read(&manifest).unwrap(), "é\r\n".as_bytes());
    assert_eq!(
        fs::metadata(&manifest).unwrap().permissions().mode() & 0o177,
        0
    );
    let mut old = Vec::new();
    original.read_to_end(&mut old).unwrap();
    assert_eq!(old, b"previous");
    assert_eq!(fs::read(root.join("hardlink")).unwrap(), old);
    let link = root.join("link");
    assert!(!fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(fs::read(link).unwrap(), b"\xff\0");
    assert_eq!(
        fs::read(root.join("real/manifest")).unwrap(),
        b"resolved parent"
    );
    assert_eq!(fs::metadata(root.join("created")).unwrap().len(), 0);
    no_staging_entries(root);
    no_staging_entries(&root.join("real"));

    fs::create_dir(root.join("dir")).unwrap();
    success(
        Command::new("mkfifo")
            .current_dir(root)
            .arg("pipe")
            .output()
            .unwrap(),
    );
    success(launch("refuse"));
    // Force the staging write to fail after a short write, without killing the child.
    success(
        Command::new("/bin/sh")
            .current_dir(root)
            .args([
                "-c",
                "trap '' XFSZ; ulimit -f 1 || exit; exec ./publisher limit",
            ])
            .output()
            .unwrap(),
    );
    assert_eq!(fs::read(&manifest).unwrap(), "é\r\n".as_bytes());
    assert!(root.join("dir").is_dir());
    no_staging_entries(root);

    fs::remove_file(&manifest).unwrap();
    fs::write(&manifest, vec![b'A'; 65536]).unwrap();
    let mut writer = Command::new(root.join("publisher"))
        .current_dir(root)
        .arg("snapshots")
        .spawn()
        .unwrap();
    let until = Instant::now() + Duration::from_secs(20);
    let mut bad = None;
    loop {
        match fs::read(&manifest) {
            Ok(snapshot)
                if snapshot.len() == 65536
                    && matches!(snapshot[0], b'A' | b'B')
                    && snapshot.iter().all(|b| *b == snapshot[0]) => {}
            other => {
                bad = Some(format!(
                    "partial snapshot: {:?}",
                    other.as_ref().map(Vec::len)
                ));
            }
        }
        if let Some(exit) = writer.try_wait().unwrap() {
            assert!(exit.success(), "publisher exited with {exit}");
            break;
        }
        if bad.is_some() || Instant::now() >= until {
            writer.kill().ok();
            writer.wait().unwrap();
            panic!("{}", bad.as_deref().unwrap_or("publisher timed out"));
        }
    }
    assert!(bad.is_none(), "{bad:?}");
    assert_eq!(fs::read(&manifest).unwrap(), vec![b'B'; 65536]);
    no_staging_entries(root);
}

#[test]
fn sync_dir_syncs_directories_and_rejects_files_and_missing_paths() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'syncer'\nentry = 'src'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(
        root.join("src/main.vro"),
        r#"
import std.fs
import std.io.IoError

fn main() -> ! IoError {
    fs.create_dir("sub")?
    fs.write("sub/data.txt", "x", atomic: true)?
    # Syncing the parent directory is the step file.sync_all does not do:
    # it asks the host to persist the directory entry just published.
    fs.sync_dir("sub")?
    fs.sync_dir(".")?
    let Err(.NotFound) = fs.sync_dir("missing") else { assert(false); return }
    let Err(.Read) = fs.sync_dir("sub/data.txt") else { assert(false); return }
    let Err(.Read) = fs.sync_dir("fifo") else { assert(false); return }
    let Err(.InvalidPath) = fs.sync_dir("") else { assert(false); return }
    let Err(.InvalidPath) = fs.sync_dir("sub\0ignored") else { assert(false); return }
}
"#,
    )
    .unwrap();
    #[cfg(unix)]
    assert!(
        Command::new("mkfifo")
            .arg(root.join("fifo"))
            .status()
            .unwrap()
            .success()
    );
    #[cfg(not(unix))]
    fs::write(root.join("fifo"), b"x").unwrap();
    for args in [&["check"][..], &["run"]] {
        success(
            Command::new(env!("CARGO_BIN_EXE_vero"))
                .current_dir(root)
                .args(args.iter().copied())
                .output()
                .unwrap(),
        );
    }
}
