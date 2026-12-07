//! Append and replay JSON Lines across independent process lifetimes.

use std::fs;
use std::process::Command;
use vero::util::TempDir;

#[test]
fn journal_reopens_without_replacing_existing_records() {
    let tmp = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = tmp.path();
    fs::create_dir_all(root.join("src/journal")).unwrap();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'journal'\nentry = 'src'\n",
    )
    .unwrap();
    fs::write(root.join("src/journal/lib.vro"), r#"
import std.fs.File
import std.io.{Write, IoError}
import std.json.{parse, quote, JsonError}

@derive(Debug)
pub enum Error { @from File(IoError), @from Json(JsonError), @from Alloc(AllocationError), NotString }

pub fn append(path: Str, message: Str) -> ! Error {
    let record = quote(message)?
    var log = File.open_append(path)?
    log.write_all(record.bytes())?
    log.write_all(b"\n")?
    log.close()?
}

pub fn replay(path: Str) -> int ! Error {
    var log = File.open(path)?
    var n = 0
    for line in mut log.lines() {
        let doc = parse(line, max_depth: 0, max_nodes: 1)?
        let value = doc.root()
        let message = value.decode_string()? ?? fail .NotString
        try_print(message.len(), ":", message, sep: "")?
        n += 1
    }?
    n
}
"#).unwrap();
    fs::write(
        root.join("src/main.vro"),
        r#"
import .journal.{Error, append, replay}
import std.env.args
import std.fs
fn main() -> ! Error {
    if args().len() == 0 {
        try_print("records:", replay("journal.jsonl")?)?
    } else {
        let message = fs.read("message")?
        append("journal.jsonl", message)?
    }
}
"#,
    )
    .unwrap();
    let run = |exe, args: &[&str]| {
        let out = Command::new(exe)
            .current_dir(root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    };
    run(env!("CARGO_BIN_EXE_vero"), &["build", "-o", "journal"]);
    let mut log = String::new();
    let mut replayed = String::new();
    for message in ["first", "line\nbreak, 🐦 and \"quotes\"", "", "\0tail"] {
        fs::write(root.join("message"), message).unwrap();
        run("./journal", &["append"]);
        log.push_str(&serde_json::to_string(message).unwrap());
        log.push('\n');
        assert_eq!(
            fs::read(root.join("journal.jsonl")).unwrap(),
            log.as_bytes()
        );
        replayed.push_str(&format!("{}:{message}\n", message.len()));
    }
    replayed.push_str("records: 4\n");
    assert_eq!(run("./journal", &[]), replayed.as_bytes());
}
