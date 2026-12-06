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
import std.collections.EachStream
import std.io.IoError

pub fn first_fixture[S: EachStream[Str, IoError]](mut cursor: S) -> Option[Text] ! IoError {
    var selected: Option[Text] = None
    let _ = cursor.find(|name| name.ends_with(".fixture"), |name| { selected = Some(Text.from(name)) })?
    selected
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
    3
}

fn exercise() -> ! IoError {
    var cursor: DirEntries = entries("fixtures")?
    let Some(first) = first_fixture(mut cursor)? else { assert(false); return }
    var second = Text.from("")
    for name in mut cursor {
        if name == "README" { continue }
        second = Text.from(name)
        break
    }?
    let a = fixture_id(first.str())
    let b = fixture_id(second.str())
    assert(a != b)
    var remaining = 0
    for name in mut cursor {
        if name == "README" { continue }
        let c = fixture_id(name)
        assert(c != a and c != b)
        remaining += 1
    }?
    assert(remaining == 1)
    for _ in mut cursor { assert(false) }?
    assert(not cursor.find(|_| true, |_| {})?)

    var empty = entries("empty")?
    for _ in mut empty { assert(false) }?
    for _ in mut empty { assert(false) }?

    let Err(.InvalidPath) = entries("") else { assert(false); return }
    let Err(.InvalidPath) = entries("fixtures\0ignored") else { assert(false); return }
    let Err(.Open) = entries("missing") else { assert(false); return }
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
            "    selected\n",
            "    var retained = \"\"\n    for name in mut cursor { retained = name }?\n    assert(retained.is_empty())\n    selected\n",
        ),
    )
    .unwrap();
    let out = vero(root, &["check"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success()
            && stderr.contains("retained = name")
            && stderr.contains("view dependency"),
        "{stderr}"
    );
}

#[cfg(target_os = "linux")]
const RECOVERY: &str = r#"
import std.fs.{entries, read_dir}
import std.io.IoError

fn read_bad() -> ! IoError {
    var cursor = entries("%BAD%")?
    for _ in mut cursor {}?
    assert(false)
}

fn main() -> ! IoError {
    var cursor = entries("%BAD%")?
    var before = 0
    let Err(.InvalidUtf8) = (for name in mut cursor {
        assert(name.starts_with("fixture-"))
        before += 1
    }) else { assert(false); return }
    assert(before == %BEFORE%)
    var after = 0
    for name in mut cursor {
        assert(name.starts_with("fixture-"))
        after += 1
    }?
    assert(after == %AFTER%)
    for _ in mut cursor { assert(false) }?
    drop(take cursor)

    let baseline = read_dir("/dev/fd")?.len()
    let Err(.InvalidUtf8) = read_bad() else { assert(false); return }
    assert(read_dir("/dev/fd")?.len() == baseline)
}
"#;

const CLEANUP: &str = r#"
import std.fs.{entries, read_dir}
import std.io.{File, IoError}

fn descriptors() -> int ! IoError {
    read_dir("/dev/fd")?.len()
}

fn main() -> ! IoError {
    var guard = File.open("guard")?
    let baseline = descriptors()?
    for _ in 0..3 {
        {
            var scoped = entries("fixtures")?
            assert(descriptors()? == baseline + 1)
            for name in mut scoped {
                assert(name == "fixture")
                break
            }?
            assert(descriptors()? == baseline + 1)
        }
        assert(descriptors()? == baseline)
        let explicit = entries("fixtures")?
        assert(descriptors()? == baseline + 1)
        drop(take explicit)
        assert(descriptors()? == baseline)
    }
    var buf: Array[u8, 1] = [0]
    assert(guard.read_into(mut buf)? == 1 and buf[0] == b'g')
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
