#[cfg(target_os = "linux")]
use std::ffi::OsString;
use std::fs;
#[cfg(target_os = "linux")]
use std::os::unix::ffi::OsStringExt;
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

fn success(out: Output) {
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
}

const SELECTOR: &str = r#"
import std.io.IoError

pub fn first_fixture[S: Cursor[Result[Str, IoError]]](mut cursor: S) -> Option[Text] ! IoError {
    var selected: Option[Text] = None
    for step in mut cursor {
        let name = step?
        if not name.ends_with(".fixture") { continue }
        selected = Some(text(name) catch _ => trap())
        break
    }
    return selected
}
"#;

const APP: &str = r#"
import .selector.first_fixture
import std.fs.{DirEntries, entries}
import std.io.IoError

fn fixture_id(name: Str) -> int {
    if name == "one.fixture" { return 1 }
    if name == "two.fixture" { return 2 }
    assert(name == "三.fixture")
    return 3
}

fn exercise() -> ! IoError {
    var cursor: DirEntries = entries("fixtures")?
    let Some(first) = first_fixture(mut cursor)? else { assert(false); return }
    var second = text("") catch _ => trap()
    for step in mut cursor { let name = step?
        if name == "README" { continue }
        second = text(name) catch _ => trap()
        break
    }
    let a = fixture_id(first.str())
    let b = fixture_id(second.str())
    assert(a != b)
    var remaining = 0
    for step in mut cursor { let name = step?
        if name == "README" { continue }
        let c = fixture_id(name)
        assert(c != a and c != b)
        remaining += 1
    }
    assert(remaining == 1)
    for step in mut cursor { let _ = step?; assert(false) }
    assert(cursor.next() == None)

    var empty = entries("empty")?
    for step in mut empty { let _ = step?; assert(false) }
    for step in mut empty { let _ = step?; assert(false) }

    let Err(.InvalidPath) = entries("") else { assert(false); return }
    let Err(.InvalidPath) = entries("fixtures\0ignored") else { assert(false); return }
    let Err(.NotFound) = entries("missing") else { assert(false); return }
    let Err(.Open) = entries("fixtures/README") else { assert(false); return }
}

fn main() -> ! IoError { exercise()? }
test "directory cursor" -> ! IoError { exercise()? }
"#;

#[test]
fn directory_cursor_cross_module_stop_resume_and_escape() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'dir_entries'\nroot = '.'\nentry = 'app'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("app/selector")).unwrap();
    fs::write(root.join("app/selector/lib.vro"), SELECTOR).unwrap();
    fs::write(root.join("app/main.vro"), APP).unwrap();
    fs::create_dir(root.join("fixtures")).unwrap();
    fs::create_dir(root.join("empty")).unwrap();
    for name in ["one.fixture", "two.fixture", "三.fixture", "README"] {
        fs::write(root.join("fixtures").join(name), b"").unwrap();
    }
    for args in [
        &["check"][..],
        &["run"],
        &["test"],
        &[
            "inspect",
            "app/selector",
            "--decl",
            "first_fixture",
            "--json",
        ],
    ] {
        success(vero(root, args));
    }

    fs::write(
        root.join("app/selector/lib.vro"),
        SELECTOR.replace(
            "    return selected\n",
            "    var retained = \"\"\n    for step in mut cursor { let name = step?; retained = name }\n    assert(retained.is_empty())\n    return selected\n",
        ),
    )
    .unwrap();
    let out = vero(root, &["check"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success()
            && stderr.contains("retained = name")
            && stderr.contains("access conflicts with a live loan")
            && stderr.contains("still held by 'retained'"),
        "{stderr}"
    );
}

#[cfg(target_os = "linux")]
const RECOVERY: &str = r#"
import std.fs.{entries, read_dir}
import std.io.IoError

fn read_bad() -> ! IoError {
    var cursor = entries("%BAD%")?
    for step in mut cursor { let _ = step?}
    assert(false)
}

fn count_valid(mut cursor: some Cursor[Result[Str, IoError]], mut before: int) -> ! IoError {
    for step in mut cursor { let name = step?
        assert(name.starts_with("fixture-"))
        before += 1
    }
}

fn main() -> ! IoError {
    var cursor = entries("%BAD%")?
    var before = 0
    let Err(.InvalidUtf8) = count_valid(mut cursor, mut before) else { assert(false); return }
    assert(before == %BEFORE%)
    var after = 0
    for step in mut cursor { let name = step?
        assert(name.starts_with("fixture-"))
        after += 1
    }
    assert(after == %AFTER%)
    for step in mut cursor { let _ = step?; assert(false) }
    drop(take cursor)

    let baseline = read_dir("/dev/fd")?.len()
    let Err(.InvalidUtf8) = read_bad() else { assert(false); return }
    assert(read_dir("/dev/fd")?.len() == baseline)
}
"#;

#[cfg(unix)]
#[test]
fn entry_kinds_do_not_follow_links_and_share_the_name_cursor() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let items = root.join("items");
    fs::create_dir(&items).unwrap();
    fs::write(items.join("file"), b"").unwrap();
    fs::create_dir(items.join("dir")).unwrap();
    std::os::unix::fs::symlink("file", items.join("link")).unwrap();
    std::os::unix::fs::symlink("missing", items.join("dangling")).unwrap();
    let _socket = std::os::unix::net::UnixListener::bind(items.join("sock")).unwrap();
    fs::write(
        root.join("main.vro"),
        r#"
import std.fs.{EntryKind, entries, entries_bytes}
import std.io.IoError

fn expected(name: Str) -> EntryKind {
    if name == "file" { return .File }
    if name == "dir" { return .Directory }
    if name == "sock" { return .Other }
    assert(name == "link" or name == "dangling")
    return .Symlink
}

fn main() -> ! IoError {
    var cursor = entries("items")?
    var count = 0
    for let Some((name, kind)) = cursor.next_with_kind()? {
        assert(kind == expected(name))
        count += 1
    }
    assert(count == 5)
    assert(cursor.next() == None)

    var raw = entries_bytes("items")?
    let Some(Ok(_)) = raw.next() else { trap() }
    var saved = EntryKind.Unknown
    for let Some((name, kind)) = raw.next_with_kind()? {
        assert(name.len() > 0)
        saved = kind
        count -= 1
    }
    assert(count == 1 and saved != .Unknown)
}
"#,
    )
    .unwrap();
    success(vero(root, &["run", "main.vro"]));

    fs::write(
        root.join("bad.vro"),
        r#"
import std.fs.entries
import std.io.IoError

fn main() -> ! IoError {
    var cursor = entries("items")?
    let Some((name, _)) = cursor.next_with_kind()? else { return }
    let _ = cursor.next()
    assert(name.len() > 0)
}
"#,
    )
    .unwrap();
    let out = vero(root, &["check", "bad.vro"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && stderr.contains("cursor.next()") && stderr.contains("live loan"),
        "{stderr}"
    );
}

const CLEANUP: &str = r#"
import std.fs.{entries, read_dir}
import std.fs.File
import std.io.IoError

fn descriptors() -> int ! IoError {
    return read_dir("/dev/fd")?.len()
}

fn main() -> ! IoError {
    var guard = File.open("guard")?
    let baseline = descriptors()?
    for _ in 0..3 {
        {
            var scoped = entries("fixtures")?
            assert(descriptors()? == baseline + 1)
            for step in mut scoped { let name = step?
                assert(name == "fixture")
                break
            }
            assert(descriptors()? == baseline + 1)
        }
        assert(descriptors()? == baseline)
        let explicit = entries("fixtures")?
        assert(descriptors()? == baseline + 1)
        drop(take explicit)
        assert(descriptors()? == baseline)
    }
    var buf: Array[u8, 1] = [0]
    assert(guard.read(mut buf)? == 1 and buf[0] == b'g')
}
"#;

#[test]
fn directory_cursor_exact_descriptor_cleanup() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::create_dir(root.join("fixtures")).unwrap();
    fs::write(root.join("fixtures/fixture"), b"").unwrap();
    fs::write(root.join("guard"), b"g").unwrap();
    fs::write(root.join("cleanup.vro"), CLEANUP).unwrap();
    success(vero(root, &["run", "cleanup.vro"]));
}

// Darwin's default APFS rejects invalid UTF-8 names at creation. On Linux,
// find a fixture with a valid entry on both sides of the invalid one, as
// observed through the host iterator rather than assuming insertion or sort order.
#[cfg(target_os = "linux")]
fn bad_fixture(root: &Path) -> (String, usize, usize) {
    for invalid in 1..12 {
        let name = format!("bad-{invalid}");
        let dir = root.join(&name);
        fs::create_dir(&dir).unwrap();
        for i in 0..13 {
            let mut entry = format!("fixture-{i:02}").into_bytes();
            if i == invalid {
                entry.push(0xff);
            }
            fs::write(dir.join(OsString::from_vec(entry)), b"").unwrap();
        }
        let before = fs::read_dir(dir)
            .unwrap()
            .position(|entry| entry.unwrap().file_name().into_string().is_err())
            .expect("invalid filename in fixture");
        if (1..12).contains(&before) {
            return (name, before, 12 - before);
        }
    }
    panic!("no fixture had valid entries on both sides of the invalid name");
}

#[cfg(target_os = "linux")]
#[test]
fn directory_cursor_utf8_retry_and_cleanup_on_propagation() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let (name, before, after) = bad_fixture(root);
    fs::write(
        root.join("recovery.vro"),
        RECOVERY
            .replace("%BAD%", &name)
            .replace("%BEFORE%", &before.to_string())
            .replace("%AFTER%", &after.to_string()),
    )
    .unwrap();
    success(vero(root, &["run", "recovery.vro"]));
}

#[cfg(target_os = "linux")]
#[test]
fn raw_entries_yield_non_utf8_names_while_text_entries_reject_them() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::create_dir(root.join("fixtures")).unwrap();
    fs::write(root.join("fixtures/good.txt"), b"").unwrap();
    // A name that is not valid UTF-8: 0xFF followed by ".txt".
    let bad = OsString::from_vec(vec![0xFF, b'.', b't', b'x', b't']);
    fs::write(root.join("fixtures").join(bad), b"").unwrap();
    fs::write(
        root.join("main.vro"),
        r#"
import std.fs.{entries, entries_bytes}
import std.io.IoError

fn count_valid(mut text: some Cursor[Result[Str, IoError]], mut seen: int) -> ! IoError {
    for step in mut text { let name = step?; seen += 1 }
}

fn main() -> ! IoError {
    var raw = entries_bytes("fixtures")?
    var count = 0
    var saw_bad = false
    for step in mut raw { let name = step?
        count += 1
        if name.len() == 5 and name[0] == 255 { saw_bad = true }
    }
    assert(count == 2 and saw_bad)

    var hints = entries_bytes("fixtures")?
    saw_bad = false
    for let Some((name, kind)) = hints.next_with_kind()? {
        assert(kind == .File)
        if name.len() == 5 and name[0] == 255 { saw_bad = true }
    }
    assert(saw_bad)

    var text = entries("fixtures")?
    var seen = 0
    let Err(.InvalidUtf8) = count_valid(mut text, mut seen) else { assert(false); return }
    # The invalid entry is consumed; the remaining name still visits.
    for step in mut text { let _ = step?; seen += 1 }
    assert(seen == 1)
    for step in mut text { let _ = step?; assert(false) }
}
"#,
    )
    .unwrap();
    success(vero(root, &["check", "main.vro"]));
    success(vero(root, &["run", "main.vro"]));
}
