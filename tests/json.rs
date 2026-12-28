//! Native validation and publication through an ordinary bundled module.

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

fn success(out: Output) -> Output {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

#[test]
fn json_pull_and_traversal_share_the_stop_boundary() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("src/scan")).unwrap();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'resume'\nentry = 'src'\n",
    )
    .unwrap();
    let library = r#"import std.json.{Items, Members}
pub fn discard(mut cursor: Members) { let _ = cursor.next() }
pub fn scan(mut cursor: Items, visit: (Str) -> Control) {
    for let Some(item) = cursor.next() {
        if let .Stop = visit(item.raw()) { return }
    }
}
"#;
    fs::write(root.join("src/scan/lib.vro"), library).unwrap();
    let source = r#"import std.json.{JsonError, Members, parse}
import .scan.{scan, discard}
struct Items { count: int }
impl Items { fn next(mut self) { self.count += 1 } }

fn keys(mut cursor: Members, mut log: Items, visit: (Str) -> Control) {
    defer { log.next() }
    for let Some((key, value)) = cursor.next() {
        if let .Stop = visit(key.raw()) { return }
    }
}
fn main() -> ! JsonError {
    let doc = parse("[0,[1,2],3]")?
    var cursor = doc.root().items() ?? fail .Argument
    scan(mut cursor, |text| if text == "[1,2]" { .Stop } else { .More })
    let last = cursor.next() ?? fail .Argument
    assert(last.raw() == "3")
    let object = parse("{\"a\":[],\"b\":false}")?
    var members = object.root().members() ?? fail .Argument
    var log = Items { count: 0 }
    keys(mut members, mut log, |key| .Stop)
    let (key, value) = members.next() ?? fail .Argument
    assert(key.string_view() == Some("b") and value.raw() == "false" and log.count == 1)
}
"#;
    let main = root.join("src/main.vro");
    fs::write(&main, source).unwrap();
    success(vero(root, &["run", "--no-cache"]));
    for (ty, item, call) in [
        ("JsonItems", "Value", "let _ = cursor.next()"),
        ("Members", "(Value, Value)", "discard(mut cursor)"),
    ] {
        let bad = format!(
            r#"import std.json.{{Items as JsonItems, Members, Value}}
import .scan.discard
fn produce(mut cursor: {ty}, visit: (int) -> Control) -> {item}? from cursor {{
    defer {{ {call} }}
    if let .Stop = visit(1) {{ return cursor.next() }}
    return None
}}"#
        );
        fs::write(&main, bad).unwrap();
        let out = vero(root, &["check", "--no-cache", "--message-format", "json"]);
        assert!(!out.status.success());
        let diag: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(diag["code"], "V1004", "{diag}");
        assert_eq!(diag["primary"]["line"], 4, "{diag}");
    }
}

#[test]
fn quote_matches_json_string_spelling() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("main.vro"),
        r#"
import std.fs
import std.io.IoError
import std.json.quote
@derive(Debug)
enum Error { File(IoError), Alloc(AllocationError) }
fn main() -> ! Error {
    let input = fs.read("input") catch cause => fail .File(take cause)
    print(quote(input) catch cause => fail .Alloc(take cause), end: "") catch cause => fail .File(take cause)
}
"#,
    )
    .unwrap();
    success(vero(root, &["build", "main.vro", "-o", "app"]));
    let controls: String = ('\0'..='\u{1f}').collect();
    for text in [
        "",
        "a/b",
        "é\"雪\\🐦",
        "\"\n\0\t/\u{7f}",
        &controls,
        &format!("{controls}🐦é{controls}"),
    ] {
        fs::write(root.join("input"), text).unwrap();
        let out = success(
            Command::new(root.join("app"))
                .current_dir(root)
                .output()
                .unwrap(),
        );
        assert_eq!(out.stdout, serde_json::to_vec(text).unwrap(), "{text:?}");
    }
}

// Refuse after exactly N accepted ASCII bytes, including inside a fragment.
// The writer must propagate this sink's error and stop, not retry or roll back.
#[test]
fn json_writer_preserves_sink_progress_on_refusal() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(
        dir.path().join("sink.vro"),
        r#"
import std.json.write_string

enum Stop { Full(int) }
struct Limited { capacity: int, accepted: TextBuilder, refused: bool }
impl TextSink for Limited {
    type Error = Stop
    fn write_str(mut self, fragment: Str) -> ! Stop {
        assert(not self.refused)
        let n = self.accepted.str().len()
        if fragment.len() > self.capacity - n {
            self.accepted.append(fragment.slice(0..self.capacity - n)) catch _ => assert(false)
            self.refused = true
            fail .Full(self.capacity)
        }
        self.accepted.append(fragment) catch _ => assert(false)
    }
}
fn main() {
    let expected = "\"xy\\n\\\"z\\u0000\""
    for n in 0..expected.len() + 1 {
        var sink = Limited { capacity: n, accepted: TextBuilder.new(), refused: false }
        match write_string(mut sink, "xy\n\"z\0") {
            .Ok(_) => assert(n == expected.len()),
            .Err(.Full(at)) => assert(at == n and n < expected.len()),
        }
        assert(sink.accepted.str() == expected.slice(0..n))
    }
}
"#,
    )
    .unwrap();
    success(vero(dir.path(), &["run", "sink.vro"]));
}

#[test]
fn surrogate_errors_agree_on_the_offending_escape_byte() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(
        dir.path().join("main.vro"),
        r#"
import std.json.{validate, parse}
fn reject(input: Str, offset: int) {
    let Err(.Syntax(a)) = validate(input) else { assert(false); return }
    let Err(.Syntax(b)) = parse(input) else { assert(false); return }
    assert(a == offset and b == offset)
}
fn main() {
    reject("\"\\uD800\\n\"", 7)
    reject("\"\\uD800\\t\"", 7)
    reject("\"\\uD800\\\\\"", 7)
    reject("\"\\uD800\\u0041\"", 7)
    reject("\"\\uDC00\"", 1)
    # Malformed escapes still point to the bad byte or EOF.
    reject("\"\\uD800\\z\"", 8)
    reject("\"\\uD800\\uDC0Z\"", 12)
    reject("\"\\uD800\\", 8)
}
"#,
    )
    .unwrap();
    success(vero(dir.path(), &["run", "main.vro"]));
}

#[test]
fn bounded_json_validation_precedes_snapshot_publication() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'json-check'\nentry = 'src'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("src/snapshot")).unwrap();
    fs::write(
        root.join("src/snapshot/lib.vro"),
        r#"
import std as bundled
import std.fs
import std.io.IoError
pub import std.json.JsonError

@derive(Debug)
pub enum Error { Json(JsonError), File(IoError) }

pub fn publish(path: Str, max_depth: int?) -> ! Error {
    let text = fs.read(path) catch e => fail .File(e)
    match max_depth {
        .Some(limit) => bundled.json.validate(max_depth: limit, input: text) catch e => fail .Json(take e),
        .None => bundled.json.validate(text) catch e => fail .Json(take e),
    }
    fs.write("current", text, atomic: true) catch e => fail .File(e)
}
"#,
    )
    .unwrap();
    fs::write(
        root.join("src/main.vro"),
        r#"
import .snapshot.{Error, publish}
import std.env.args
import std.text.ParseIntError

@derive(Debug)
enum Failure { Publish(Error), DepthArgument(ParseIntError), Arguments }

fn main() -> ! Failure {
    let argv = args()
    let path = (argv.get(0) catch _ => fail .Arguments) ?? fail .Arguments
    let depth = match argv.get(1) catch _ => fail .Arguments {
        .Some(raw) => Some(int.parse(raw) catch e => fail .DepthArgument(e)),
        .None => None,
    }
    publish(path, depth) catch e => fail .Publish(take e)
}
"#,
    )
    .unwrap();
    success(vero(root, &["check"]));
    let api = success(vero(root, &["inspect", "src/snapshot", "--api"]));
    let api: serde_json::Value = serde_json::from_slice(&api.stdout).unwrap();
    assert!(
        api["declarations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["name"] == "JsonError")
    );
    success(vero(root, &["build", "-o", "check-json"]));

    let run = |input: &[u8], depth: Option<&str>| {
        fs::write(root.join("input.json"), input).unwrap();
        Command::new(root.join("check-json"))
            .current_dir(root)
            .arg("input.json")
            .args(depth)
            .output()
            .unwrap()
    };
    let current = root.join("current");
    let accept = |input: &str, depth: Option<&str>| {
        success(run(input.as_bytes(), depth));
        assert_eq!(fs::read(&current).unwrap(), input.as_bytes());
    };
    for input in [
        " \t\n\r null \n",
        "true",
        "false",
        "0",
        "-0",
        "-0.5e+20",
        "1E-01",
        "-922337203685477580899999",
        "1e99999999999",
        "\"\"",
        "\"雪🐦\"",
        r#""\"\\\/\b\f\n\r\t\u0000\uD834\uDD1e""#,
        r#""\\uD800""#,
        "[]",
        "{}",
        r#"{"x":[{}, {"a":null}],"x":[]}"#,
    ] {
        accept(input, None);
    }
    accept(&format!("[{}]", ["null"; 260].join(",")), None);
    accept("true", Some("0"));
    accept("[{}]", Some("2"));
    let at_default = format!("{}null{}", "[".repeat(64), "]".repeat(64));
    accept(&at_default, None);

    let reject = |input: &[u8], depth: Option<&str>, error: &str| {
        let out = run(input, depth);
        assert!(
            !out.status.success(),
            "accepted {input:?} at depth {depth:?}"
        );
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            format!("Publish({error})\n"),
            "input {input:?}"
        );
        assert_eq!(
            fs::read(&current).unwrap(),
            at_default.as_bytes(),
            "failed input replaced the snapshot"
        );
    };
    for (input, offset) in [
        ("", 0),
        (" \t\r\n", 4),
        ("\u{feff}null", 0),
        ("\u{c}null", 0),
        ("[1,]", 3),
        (r#"{"a":1,}"#, 7),
        (r#"{"é": [0,]}"#, 10),
        ("[1 2]", 3),
        ("[1}", 2),
        ("[] null", 3),
        ("{a:1}", 1),
        (r#"{"k" 1}"#, 5),
        (r#"{"k":}"#, 5),
        ("null\0", 4),
        ("01", 1),
        ("-01", 2),
        ("+1", 0),
        ("1.", 2),
        ("1e+", 3),
        ("-.1", 1),
        ("trux", 3),
        ("fa", 2),
        ("\"a\0b\"", 2),
        ("\"é\n\"", 3),
        (r#""\z""#, 2),
        (r#""\uZ000""#, 3),
        (r#""\uDFFF""#, 1),
        (r#""\uD800""#, 7),
        (r#""\uD800\u0041""#, 7),
        ("\"\\u", 3),
        ("\"hi", 3),
    ] {
        reject(input.as_bytes(), None, &format!("Json(Syntax({offset}))"));
    }
    reject(b"\"\xff\"", None, "File(InvalidUtf8)");
    reject(b"[]", Some("0"), "Json(Depth(0))");
    reject(b"[{}]", Some("1"), "Json(Depth(1))");
    reject(
        format!("[{at_default}]").as_bytes(),
        None,
        "Json(Depth(64))",
    );
    reject(b"null", Some("-1"), "Json(Argument)");
    reject(b"null", Some("65"), "Json(Argument)");
}

#[test]
fn indexed_json_serves_typed_config_and_tracks_document_loans() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'json-config'\nentry = 'src'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("src/config")).unwrap();
    fs::write(
        root.join("src/config/lib.vro"),
        include_str!("fixtures/e2e_apps/json_config.vro"),
    )
    .unwrap();
    let main = root.join("src/main.vro");
    fs::write(
        &main,
        r#"
import .config.{load, ConfigError}
import std.json.{JsonError, parse}

@derive(Debug)
enum Error { Config(ConfigError), Json(JsonError) }

fn bounds() -> ! JsonError {
    let Err(.Nodes(7)) = parse("{\"a\": [1]}", max_nodes: 3) else { assert(false); return }
    let Err(.Nodes(1)) = parse(" true", max_nodes: 0) else { assert(false); return }
    let Err(.Argument) = parse("true", max_nodes: -1) else { assert(false); return }
    let Err(.Depth(1)) = parse("[[]]", max_depth: 1) else { assert(false); return }
    let doc = parse("{\"a\": [1]}", max_nodes: 4)?
    let root = doc.root()
    let members = root.members() ?? return
    var cursor = members
    let Some((key, value)) = cursor.next() else { assert(false); return }
    assert(key.string_view() == Some("a"))
    assert(value.raw() == "[1]")
    var children = value.items() ?? return
    var visits = 0
    for item in mut children {
        assert(item.raw() == "1" and item.boolean() == None)
        visits += 1
    }
    assert(visits == 1)
    let None = children.next() else { assert(false); return }
    let None = cursor.next() else { assert(false); return }
    let None = cursor.next() else { assert(false); return }

    let more = parse("{\"x\":[{},0],\"y\":false}")?
    let more_root = more.root()
    var pairs = more_root.members() ?? return
    let Some((k1, v1)) = pairs.next() else { assert(false); return }
    assert(k1.string_view() == Some("x"))
    var items = v1.items() ?? return
    let Some(first) = items.next() else { assert(false); return }
    assert(first.raw() == "{}")
    let Some(second) = items.next() else { assert(false); return }
    assert(second.raw() == "0")
    drop(take items)
    let Some((k2, v2)) = pairs.next() else { assert(false); return }
    assert(k2.string_view() == Some("y"))
    assert(v2.boolean() == Some(false))
    let None = pairs.next() else { assert(false); return }
    drop(take pairs)

    var rest = more_root.members() ?? return
    for pair in mut rest {
        let (first_key, item) = pair
        assert(first_key.string_view() == Some("x") and item.raw() == "[{},0]")
        break
    }
    let Some((last_key, item)) = rest.next() else { assert(false); return }
    assert(last_key.string_view() == Some("y") and item.boolean() == Some(false))
}

fn main() -> ! Error {
    bounds() catch e => fail .Json(take e)
    let cfg = load("config.json") catch e => fail .Config(take e)
    print(cfg.port, cfg.enabled, cfg.labels[0], cfg.labels[1], cfg.labels[2]) catch _ => assert(false)
}
"#,
    )
    .unwrap();
    success(vero(root, &["check"]));
    success(vero(root, &["build", "-o", "config-reader"]));
    let run = |text: &str| {
        fs::write(root.join("config.json"), text).unwrap();
        Command::new(root.join("config-reader"))
            .current_dir(root)
            .output()
            .unwrap()
    };
    assert_eq!(
        success(run(r#"{"labels":["西","\u00e9\u0000","\uD83D\uDC26\n\/\\\""],"enabled":true,"po\u0072t":8210}"#)).stdout,
        "8210 true 西 é\0 🐦\n/\\\"\n".as_bytes(),
    );
    for (input, error) in [
        (r#"{"port":99999}"#, "Config(Number(Overflow))\n"),
        (
            r#"{"port":80,"p\u006frt":81}"#,
            "Config(Fields(Duplicate(11)))\n",
        ),
        // Validate the first value before advancing; reject a duplicate before reading its value.
        (
            r#"{"port":99999,"p\u006frt":81}"#,
            "Config(Number(Overflow))\n",
        ),
        (
            r#"{"port":80,"p\u006frt":"wrong"}"#,
            "Config(Fields(Duplicate(11)))\n",
        ),
        (
            r#" {"labels":["雪"],"extra":0}"#,
            "Config(Fields(Unknown(19)))\n",
        ),
        (" []", "Config(Fields(NotObject(1)))\n"),
        (r#"{"enabled":0}"#, "Config(Shape(11))\n"),
        (r#"{"enabled":true}"#, "Config(Missing)\n"),
    ] {
        let out = run(input);
        assert!(!out.status.success());
        assert!(out.stdout.is_empty());
        assert_eq!(String::from_utf8_lossy(&out.stderr), error, "{input}");
    }

    let source = fs::read_to_string(&main).unwrap();
    for (action, later) in [
        (
            "backing = text(\"[]\") catch _ => trap()",
            "assert(value.raw() == \"[true]\")",
        ),
        ("drop(take doc)", "assert(value.raw() == \"[true]\")"),
        (
            "var cursor = value.items() ?? return\n    let Some(first) = cursor.next() else { return }\n    drop(take cursor)\n    drop(take doc)",
            "assert(first.raw() == \"true\")",
        ),
        (
            "var cursor = value.items() ?? return\n    let Some(first) = cursor.next() else { return }\n    drop(take cursor)\n    backing = text(\"[]\") catch _ => trap()",
            "assert(first.raw() == \"true\")",
        ),
    ] {
        fs::write(&main, format!("{source}\nfn overwrite() -> ! JsonError {{\n    var backing = text(\"[true]\") catch _ => trap()\n    let doc = parse(backing)?\n    let value = doc.root()\n    {action}\n    {later}\n}}\n")).unwrap();
        let out = vero(root, &["check", "--message-format", "json"]);
        assert!(
            !out.status.success(),
            "accepted {action} with later use {later}"
        );
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "V1004", "{error}");
    }
}
