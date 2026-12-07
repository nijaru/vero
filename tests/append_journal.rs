//! Single-writer JSON Lines journal. Cut the actual wire bytes, not Rust chars.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use vero::util::TempDir;

fn journal() -> TempDir {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = tmp.path();
    fs::create_dir_all(root.join("src/journal")).unwrap();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'journal'\nentry = 'src'\n",
    )
    .unwrap();
    fs::write(
        root.join("src/journal/lib.vro"),
        include_str!("fixtures/journal/journal.vro"),
    )
    .unwrap();
    fs::write(
        root.join("src/main.vro"),
        include_str!("fixtures/journal/main.vro"),
    )
    .unwrap();
    success(
        Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(root)
            .args(["build", "-o", "journal"])
            .output()
            .unwrap(),
    );
    tmp
}

fn run(root: &Path, args: &[&str]) -> Output {
    Command::new(root.join("journal"))
        .current_dir(root)
        .args(args)
        .output()
        .unwrap()
}

fn success(out: Output) -> Vec<u8> {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

fn refused(out: Output, reason: &str) {
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(out.stderr, format!("{reason}\n").as_bytes());
}

#[test]
fn journal_reopens_without_replacing_existing_records() {
    let tmp = journal();
    let root = tmp.path();
    let mut log = String::new();
    let mut replayed = String::new();
    for message in ["first", "line\nbreak, 🐦 and \"quotes\"", "", "\0tail"] {
        fs::write(root.join("message"), message).unwrap();
        success(run(root, &["append"]));
        log.push_str(&serde_json::to_string(message).unwrap());
        log.push('\n');
        assert_eq!(
            fs::read(root.join("journal.jsonl")).unwrap(),
            log.as_bytes()
        );
        replayed.push_str(&format!("{}:{message}\n", message.len()));
    }
    replayed.push_str("records: 4\n");
    assert_eq!(success(run(root, &[])), replayed.as_bytes());
}

#[test]
fn append_sync_acknowledges_only_after_success() {
    let tmp = journal();
    let root = tmp.path();
    let path = root.join("journal.jsonl");
    fs::write(&path, b"\"before\"\n").unwrap();
    fs::write(root.join("message"), "after").unwrap();
    assert_eq!(success(run(root, &["append-sync"])), b"file synced\n");
    assert_eq!(fs::read(&path).unwrap(), b"\"before\"\n\"after\"\n");
    fs::write(&path, b"\"unfinished\"").unwrap();
    let out = run(root, &["append-sync"]);
    assert!(out.stdout.is_empty());
    refused(out, "Tail(0)");

    // Linux /dev/null accepts writes but rejects fsync. Darwin accepts both.
    #[cfg(target_os = "linux")]
    {
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink("/dev/null", &path).unwrap();
        assert!(success(run(root, &["append"])).is_empty());
        let out = run(root, &["append-sync"]);
        assert!(out.stdout.is_empty());
        refused(out, "File(Sync)");
    }
}

#[test]
fn every_byte_cut_retains_only_committed_records_and_can_resume() {
    let tmp = journal();
    let root = tmp.path();
    let path = root.join("journal.jsonl");
    fs::write(root.join("message"), "next").unwrap();
    // Noncanonical spelling makes accidental decode-and-reencode repair observable.
    let first = b" \"\\u0061\"\r\n";
    let second = "\"🐦\\n\\\"\"\n".as_bytes();
    let original = [first.as_slice(), second].concat();
    for cut in 0..=original.len() {
        let bytes = &original[..cut];
        fs::write(&path, bytes).unwrap();
        let (end, mut messages, count) = if cut == original.len() {
            (cut, "1:a\n6:🐦\n\"\n".to_owned(), 2)
        } else if cut >= first.len() {
            (first.len(), "1:a\n".to_owned(), 1)
        } else {
            (0, String::new(), 0)
        };
        let mut report = format!("{messages}records: {count}\n");
        if cut != end {
            report.push_str(&format!("tail: {end}\n"));
        }
        assert_eq!(success(run(root, &[])), report.as_bytes(), "cut {cut}");
        if cut != end {
            refused(run(root, &["append"]), &format!("Tail({end})"));
        }
        assert_eq!(fs::read(&path).unwrap(), bytes, "cut {cut}");
        success(run(root, &["repair"]));
        assert_eq!(fs::read(&path).unwrap(), &bytes[..end]);
        success(run(root, &["append"]));
        assert_eq!(
            fs::read(&path).unwrap(),
            [&bytes[..end], b"\"next\"\n"].concat()
        );
        messages.push_str(&format!("4:next\nrecords: {}\n", count + 1));
        assert_eq!(success(run(root, &[])), messages.as_bytes());
    }
}

#[test]
fn committed_errors_and_size_refusals_never_repair_or_append() {
    let tmp = journal();
    let root = tmp.path();
    let path = root.join("journal.jsonl");
    fs::write(root.join("message"), "").unwrap();
    for bad in [b"\xff".as_slice(), b"\"bad\\q\"", b"", b"{}", b"42"] {
        let bytes = [b"\"ok\"\n", bad, b"\n\"looks torn"].concat();
        fs::write(&path, &bytes).unwrap();
        let out = run(root, &[]);
        assert_eq!(out.stdout, b"2:ok\n");
        refused(out, "BadRecord(5)");
        for op in ["repair", "append"] {
            refused(run(root, &[op]), "BadRecord(5)");
        }
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
    const LIMIT: usize = 65536;
    // Leave exactly enough room for an empty string's quotes and LF, not for a data byte.
    let prefix = format!("\"{}\"\n", "a".repeat(LIMIT - 6));
    fs::write(&path, &prefix).unwrap();
    fs::write(root.join("message"), "a").unwrap();
    refused(run(root, &["append"]), "Full");
    assert_eq!(fs::read(&path).unwrap(), prefix.as_bytes());
    fs::write(root.join("message"), "").unwrap();
    success(run(root, &["append"]));
    let full = format!("{prefix}\"\"\n");
    assert_eq!(fs::read(&path).unwrap(), full.as_bytes());
    success(run(root, &["repair"]));
    refused(run(root, &["append"]), "Full");
    // Force a short write while staging the committed prefix for repair. The
    // journal must still contain the original tail when replacement fails.
    let torn = format!("{prefix}!");
    fs::write(&path, &torn).unwrap();
    refused(
        Command::new("/bin/sh")
            .current_dir(root)
            .args([
                "-c",
                "trap '' XFSZ; ulimit -f 1 || exit; exec ./journal repair",
            ])
            .output()
            .unwrap(),
        "File(Write)",
    );
    assert_eq!(fs::read(&path).unwrap(), torn.as_bytes());
    let over = format!("{full}!");
    fs::write(&path, &over).unwrap();
    for args in [&[][..], &["repair"][..], &["append"][..]] {
        refused(run(root, args), "File(TooLarge)");
        assert_eq!(fs::read(&path).unwrap(), over.as_bytes());
    }
}
