//! Strict field dispatch is lazy. Errors keep their position across a retry.

use std::fs;
use std::process::Command;
use vero::util::TempDir;

#[test]
fn fields_track_names_not_tags_and_preserve_schema_loans() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let path = temp.path().join("fields.vro");
    let program = r#"
import std.json.{parse, Fields, FieldsError, JsonError, Value}
@derive(Debug)
enum Error { @from Json(JsonError), @from Field(FieldsError) }

fn drain[K: Copy, const N: int](mut fields: Fields[K, N]) -> int ! FieldsError {
    var n = 0
    for pair in mut fields { n += 1 }?
    n
}
fn main() -> ! Error {
    let doc = parse("{\"🐦\":0,\"b\":null,\"\\uD83D\\uDC26\":1}")?
    let obj = doc.root()
    let name = Text.from("🐦")
    # The tag is metadata: two distinct declared names can share it.
    var cursor = obj.fields([(name.str(), true), ("b", true)])?
    var count = 0
    for pair in mut cursor {
        let (tag, value) = pair
        assert(tag and value.raw() == "0")
        count += 1
        break
    }?
    for pair in mut cursor {
        let (tag, value) = pair
        assert(tag and value.kind() == .Null)
        count += 1
        break
    }?
    assert(count == 2)
    for attempt in 0..2 {
        let Err(.Duplicate(19)) = drain(mut cursor) else { assert(false); return }
    }
    let Err(.Schema(1)) = obj.fields([(name.str(), 0), ("🐦", 1)]) else { assert(false); return }

    let scalar = parse("  null")?
    let s = scalar.root()
    let Err(.NotObject(2)) = s.fields([(name.str(), true)]) else { assert(false); return }
    let empty = parse("{}")?
    let e = empty.root()
    var none = e.fields[bool, 0]([])?
    assert(drain(mut none)? == 0)
    var reject = obj.fields[bool, 0]([])?
    let Err(.Unknown(1)) = drain(mut reject) else { assert(false); return }

    # Precomposed and decomposed names are distinct: matching never normalizes.
    let uni = parse("{\"é\":[{},0],\"e\\u0301\":true,\"?\":null}")?
    let u = uni.root()
    let tag = Text.from("accent")
    var unicode = u.fields([("é", tag.str()), ("e\u{301}", "sequence")])?
    for pair in mut unicode {
        let (k, v) = pair
        assert(k == "accent" and v.raw() == "[{},0]")
        break
    }?
    for pair in mut unicode {
        let (k, v) = pair
        assert(k == "sequence" and v.boolean() == Some(true))
        break
    }?
    for attempt in 0..2 {
        let Err(.Unknown(28)) = drain(mut unicode) else { assert(false); return }
    }
}
"#;
    fs::write(&path, program).unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(temp.path())
            .args(args)
            .output()
            .unwrap()
    };
    let out = run(&["run", "fields.vro"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    // The schema array is transferred, but its strings still borrow their owners.
    // Neither returning the cursor nor overwriting the borrowed text is safe.
    for (body, code) in [
        (
            r#"fn leak(obj: Value) -> Fields[bool, 1] ! FieldsError from obj {
    let key = Text.from("name")
    return obj.fields([(key.str(), true)])?
}"#,
            "V1005",
        ),
        (
            r#"fn tag_leak(obj: Value) -> Fields[Str, 1] ! FieldsError from obj {
    let tag = Text.from("label")
    return obj.fields([("key", tag.str())])?
}"#,
            "V1005",
        ),
        (
            r#"fn change(obj: Value) -> ! FieldsError {
    var key = Text.from("name")
    var fields = obj.fields([(key.str(), true)])?
    key = Text.from("other")
    let _ = drain(mut fields)?
}"#,
            "V1004",
        ),
    ] {
        fs::write(&path, format!("{program}\n{body}\n")).unwrap();
        let out = run(&["check", "fields.vro", "--message-format", "json"]);
        assert!(!out.status.success(), "accepted {body}");
        let diagnostic: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(diagnostic["code"], code, "{diagnostic}");
    }
}
