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
pub enum Error { @from Json(JsonError), @from File(IoError) }

pub fn publish(path: Str, max_depth: int?) -> ! Error {
    let text = fs.read(path)?
    match max_depth {
        .Some(limit) => bundled.json.validate(max_depth: limit, input: text)?,
        .None => bundled.json.validate(text)?,
    }
    fs.write_atomic("current", text)?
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
enum Failure { @from Publish(Error), @from DepthArgument(ParseIntError), Arguments }

fn main() -> ! Failure {
    let argv = args()
    let path = (argv.get(0) catch _ => fail .Arguments) ?? fail .Arguments
    let depth = match argv.get(1) catch _ => fail .Arguments {
        .Some(raw) => Some(int.parse(raw)?),
        .None => None,
    }
    publish(path, depth)?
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
enum Error { @from Config(ConfigError), @from Json(JsonError) }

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
    let items = value.items() ?? return
    var children = items
    let Some(item) = children.next() else { assert(false); return }
    assert(item.raw() == "1" and item.boolean() == None)
    let None = children.next() else { assert(false); return }
    let None = cursor.next() else { assert(false); return }
    let None = cursor.next() else { assert(false); return }
}

fn main() -> ! Error {
    bounds()?
    let cfg = load("config.json")?
    print(cfg.port, cfg.enabled, cfg.labels[0], cfg.labels[1], cfg.labels[2])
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
        (r#"{"port":80,"p\u006frt":81}"#, "Config(Duplicate(11))\n"),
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
            "text = Text.from(\"[]\")",
            "assert(value.raw() == \"[true]\")",
        ),
        ("drop(take doc)", "assert(value.raw() == \"[true]\")"),
    ] {
        fs::write(&main, format!("{source}\nfn overwrite() -> ! JsonError {{\n    var text = Text.from(\"[true]\")\n    let doc = parse(text)?\n    let value = doc.root()\n    {action}\n    {later}\n}}\n")).unwrap();
        let out = vero(root, &["check", "--message-format", "json"]);
        assert!(
            !out.status.success(),
            "accepted {action} with later use {later}"
        );
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["code"], "V1004", "{error}");
    }
}
