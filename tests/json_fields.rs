//! Strict field dispatch is lazy. Errors keep their position across a retry.

use std::fs;
use std::process::Command;
use vero::util::TempDir;

#[test]
fn reuse_an_index_across_objects_and_interleave_independent_cursors() {
    const N: usize = 256;
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let entries = (0..N)
        .map(|i| format!(r#"("key{i}", {i})"#))
        .collect::<Vec<_>>()
        .join(", ");
    let members = (0..N)
        .rev()
        .map(|i| {
            let prefix = if i % 2 == 0 { "key" } else { r"\u006bey" };
            format!(r#""{prefix}{i}":{i}"#)
        })
        .collect::<Vec<_>>()
        .join(",");
    let input = format!(r#"[{{{members}}},{{"key255":1,"\u006bey255":2}}]"#);
    let program = format!(
        r#"
import std.json
@derive(Debug)
enum Error {{ Json(json.JsonError), Field(json.FieldsError), Int(ParseIntError) }}
fn main() -> ! Error {{
    let index = json.Schema.new([{entries}]) catch e => fail .Field(take e)
    let doc = json.parse({input:?}) catch e => fail .Json(take e)
    let root = doc.root()
    var items = root.items() ?? fail .Json(.Argument)
    var independent = root.items() ?? fail .Json(.Argument)
    let large = independent.next() ?? fail .Json(.Argument)
    let _ = items.next() ?? fail .Json(.Argument)
    let duplicate = items.next() ?? fail .Json(.Argument)
    var other = duplicate.fields_with(index) catch e => fail .Field(take e)
    for step in mut other {{ let pair = (take step) catch e => fail .Field(take e); assert(pair.0 == 255); break }}
    for pass in 0..16 {{
        var cursor = large.fields_with(index) catch e => fail .Field(take e)
        var remaining = {N}
        for step in mut cursor {{ let pair = (take step) catch e => fail .Field(take e)
            remaining -= 1
            assert(pair.0 == remaining and (int.parse(pair.1.raw()) catch e => fail .Int(e)) == remaining)
        }}
        assert(remaining == 0)
    }}
    let Err(.Duplicate(at)) = drain(mut other) else {{ assert(false); return }}
    assert(at == duplicate.offset() + 12)
    let Err(.Schema(3)) = json.Schema.new([("a", 0), ("b", 1), ("c", 2), ("b", 3), ("a", 4)]) else {{ assert(false); return }}
}}
fn drain(mut cursor: json.Fields[int, {N}]) -> ! json.FieldsError {{
    for step in mut cursor {{ let pair = (take step)?; assert(false) }}
}}
"#
    );
    fs::write(temp.path().join("schema.vro"), program).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(temp.path())
        .args(["run", "schema.vro"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn fields_track_names_not_tags_and_preserve_schema_loans() {
    let temp = TempDir::new(&std::env::temp_dir()).unwrap();
    let path = temp.path().join("fields.vro");
    let program = r#"
import std.json.{parse, Schema, Fields, FieldsError, JsonError, Value}
@derive(Debug)
enum Error { Json(JsonError), Field(FieldsError) }

fn drain[K: Copy, const N: int](mut fields: Fields[K, N]) -> int ! FieldsError {
    var n = 0
    for step in mut fields { let pair = (take step)?; n += 1 }
    return n
}
fn main() -> ! Error {
    let doc = parse("{\"🐦\":0,\"b\":null,\"\\uD83D\\uDC26\":1}") catch cause => fail .Json(take cause)
    let obj = doc.root()
    let name = text("🐦") catch _ => trap()
    # The tag is metadata: two distinct declared names can share it.
    var cursor = obj.fields([(name.str(), true), ("b", true)]) catch cause => fail .Field(take cause)
    var count = 0
    for step in mut cursor { let pair = (take step) catch cause => fail .Field(take cause)
        let (tag, value) = pair
        assert(tag and value.raw() == "0")
        count += 1
        break
    }
    for step in mut cursor { let pair = (take step) catch cause => fail .Field(take cause)
        let (tag, value) = pair
        assert(tag and value.kind() == .Null)
        count += 1
        break
    }
    assert(count == 2)
    let Err(.Duplicate(19)) = drain(mut cursor) else { assert(false); return }
    let Ok(0) = drain(mut cursor) else { assert(false); return }
    let Err(.Schema(1)) = obj.fields([(name.str(), 0), ("🐦", 1)]) else { assert(false); return }

    let scalar = parse("  null") catch cause => fail .Json(take cause)
    let s = scalar.root()
    let Err(.NotObject(2)) = s.fields([(name.str(), true)]) else { assert(false); return }
    let empty = parse("{}") catch cause => fail .Json(take cause)
    let e = empty.root()
    var none = e.fields.[bool, 0]([]) catch cause => fail .Field(take cause)
    assert((drain(mut none) catch cause => fail .Field(take cause)) == 0)
    var reject = obj.fields.[bool, 0]([]) catch cause => fail .Field(take cause)
    let Err(.Unknown(1)) = drain(mut reject) else { assert(false); return }

    # Precomposed and decomposed names are distinct: matching never normalizes.
    let uni = parse("{\"é\":[{},0],\"e\\u0301\":true,\"?\":null}") catch cause => fail .Json(take cause)
    let u = uni.root()
    let tag = text("accent") catch _ => trap()
    var unicode = u.fields([("é", tag.str()), ("e\u{301}", "sequence")]) catch cause => fail .Field(take cause)
    for step in mut unicode { let pair = (take step) catch cause => fail .Field(take cause)
        let (k, v) = pair
        assert(k == "accent" and v.raw() == "[{},0]")
        break
    }
    for step in mut unicode { let pair = (take step) catch cause => fail .Field(take cause)
        let (k, v) = pair
        assert(k == "sequence" and v.boolean() == Some(true))
        break
    }
    let Err(.Unknown(28)) = drain(mut unicode) else { assert(false); return }
    let Ok(0) = drain(mut unicode) else { assert(false); return }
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
    let key = text("name") catch _ => trap()
    return obj.fields([(key.str(), true)])?
}"#,
            "V1005",
        ),
        (
            r#"fn tag_leak(obj: Value) -> Fields[Str, 1] ! FieldsError from obj {
    let tag = text("label") catch _ => trap()
    return obj.fields([("key", tag.str())])?
}"#,
            "V1005",
        ),
        (
            r#"fn indexed(obj: Value) -> ! FieldsError {
    var key = text("name") catch _ => trap()
    let index = Schema.new([(key.str(), true)])?
    var fields = obj.fields_with(index)?
    key = text("other") catch _ => trap()
    let _ = drain(mut fields)?
}"#,
            "V1004",
        ),
        (
            r#"fn change(obj: Value) -> ! FieldsError {
    var key = text("name") catch _ => trap()
    var fields = obj.fields([(key.str(), true)])?
    key = text("other") catch _ => trap()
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
