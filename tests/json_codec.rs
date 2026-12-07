//! Cross-module control for evaluating serialization derives: a hand-written codec.

use serde_json::{Value, json};
use std::fs;
use std::process::Command;
use vero::util::TempDir;

#[test]
fn nested_route_codec_preserves_the_wire_contract() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'json-codec'\nentry = 'src'\n",
    )
    .unwrap();
    for (path, source) in [
        ("src/main.vro", include_str!("fixtures/json_codec/main.vro")),
        (
            "src/route/lib.vro",
            include_str!("fixtures/json_codec/route.vro"),
        ),
        (
            "src/codec/lib.vro",
            include_str!("fixtures/json_codec/codec.vro"),
        ),
    ] {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }

    for args in [&["check"][..], &["build", "-o", "route-codec"][..]] {
        let out = Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(root)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "vero {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let run = |wire: &[u8]| {
        fs::write(root.join("input.json"), wire).unwrap();
        Command::new(root.join("route-codec"))
            .current_dir(root)
            .output()
            .unwrap()
    };
    for (wire, expected) in [
        (
            r#"{
                "deliv\u0065ry":{"\u0075pstream":{"p\u006frt":443,"host":"edge.example"}},
                "b\u0069nd":{"port":8443,"host":"localhost"},
                "n\u0061me":"primary \"blue\" \\\n雪\u0000"
            }"#,
            json!({
                "name": "primary \"blue\" \\\n雪\0",
                "bind": {"host": "localhost", "port": 8443},
                "delivery": {"upstream": {"host": "edge.example", "port": 443}}
            }),
        ),
        (
            r#"{
                "name":"old route","bind":{"host":"localhost","port":80},
                "delivery":{"redirect":"/status?from=\uD83D\uDC26"}
            }"#,
            json!({
                "name": "old route",
                "bind": {"host": "localhost", "port": 80},
                "delivery": {"redirect": "/status?from=🐦"}
            }),
        ),
    ] {
        let mut input = wire.as_bytes().to_vec();
        // First decode the legacy wire spelling, then decode the codec's own output.
        for _ in 0..2 {
            let out = run(&input);
            assert!(
                out.status.success(),
                "{wire}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert_eq!(
                serde_json::from_slice::<Value>(&out.stdout).unwrap(),
                expected
            );
            input = out.stdout;
        }
    }

    let reject = |wire: &str, error| {
        let out = run(wire.as_bytes());
        assert!(!out.status.success(), "accepted {wire}");
        assert!(out.stdout.is_empty(), "emitted output for {wire}");
        assert_eq!(
            String::from_utf8_lossy(&out.stderr),
            format!("Codec({error})\n"),
            "{wire}"
        );
    };

    reject(" []", "Fields(NotObject(1))");
    for (endpoint, error) in [
        ("[]", "Fields(NotObject(19))"),
        (r#"{"host":"localhost"}"#, "Missing"),
        (r#"{"host":"localhost","port":"80"}"#, "Shape"),
        (r#"{"host":"localhost","port":65536}"#, "Number(Overflow)"),
        (
            r#"{"host":"localhost","port":80,"p\u006frt":81}"#,
            "Fields(Duplicate(49))",
        ),
        // Validate the first value before advancing; reject a duplicate before reading its value.
        (
            r#"{"host":"localhost","port":65536,"p\u006frt":81}"#,
            "Number(Overflow)",
        ),
        (
            r#"{"host":"localhost","port":80,"p\u006frt":"wrong"}"#,
            "Fields(Duplicate(49))",
        ),
        (
            r#"{"host":"localhost","port":80,"tls":true}"#,
            "Fields(Unknown(49))",
        ),
        (r#"{"host":"localhost","port":0}"#, "Endpoint(ZeroPort)"),
    ] {
        reject(
            &format!(r#"{{"name":"r","bind":{endpoint},"delivery":{{"redirect":"/"}}}}"#),
            error,
        );
    }
    for (action, error) in [
        (r#"{}"#, "Missing"),
        (r#"{"redirect":[]}"#, "Shape"),
        (
            r#"{"redirect":"/","redirec\u0074":"/elsewhere"}"#,
            "Duplicate",
        ),
        (
            r#"{"redirect":"/","upstream":{"host":"edge","port":443}}"#,
            "Shape",
        ),
        (r#"{"redirect":"/","Moved":false}"#, "Shape"),
        (
            r#"{"upstream":{"host":"edge","port":0},"upstream":[]}"#,
            "Endpoint(ZeroPort)",
        ),
        (r#"{"Moved":"/"}"#, "Unknown"),
    ] {
        reject(
            &format!(
                r#"{{"name":"r","bind":{{"host":"localhost","port":80}},"delivery":{action}}}"#
            ),
            error,
        );
    }
    for (label, error) in [
        ("", "Missing"),
        (r#", "name":false"#, "Shape"),
        (r#", "name":"r", "n\u0061me":"s""#, "Fields(Duplicate(80))"),
        (r#", "label":"r""#, "Fields(Unknown(68))"),
    ] {
        reject(
            &format!(
                r#"{{"bind":{{"host":"localhost","port":80}},"delivery":{{"redirect":"/"}}{label}}}"#
            ),
            error,
        );
    }

    // A codec in a sibling module has no construction privilege. Check only.
    let codec = root.join("src/codec/lib.vro");
    let source = fs::read_to_string(&codec).unwrap();
    let constructor = "Endpoint.new(take host, port ?? fail .Missing)?";
    assert_eq!(source.matches(constructor).count(), 1);
    fs::write(
        &codec,
        source.replace(constructor, "Endpoint { host: take host, port: 0 }"),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(root)
        .args(["check", "--message-format", "json"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let diagnostic: Value = serde_json::from_slice(&out.stderr).unwrap();
    assert!(
        diagnostic["message"].as_str().unwrap().contains("private"),
        "{diagnostic}"
    );
    assert_eq!(
        diagnostic["primary"]["file"].as_str().unwrap(),
        codec.canonicalize().unwrap().to_str().unwrap()
    );
}
