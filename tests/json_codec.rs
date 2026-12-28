//! A hand-written route codec and record updates across module boundaries.

use serde_json::{Value, json};
use std::fs;
use std::process::Command;
use vero::util::TempDir;

fn route_project() -> TempDir {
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
    dir
}

#[test]
fn nested_route_codec_preserves_the_wire_contract() {
    let dir = route_project();
    let root = dir.path();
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
    let constructor =
        "Endpoint.new(take host, port ?? fail .Missing) catch cause => fail .Endpoint(take cause)";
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

#[test]
fn route_updates_respect_ownership_and_field_visibility() {
    let dir = route_project();
    let root = dir.path();
    fs::create_dir(root.join("src/rehost")).unwrap();
    fs::write(
        root.join("src/rehost/lib.vro"),
        include_str!("fixtures/json_codec/rehost.vro"),
    )
    .unwrap();
    fs::write(
        root.join("src/rehost_test.vro"),
        include_str!("fixtures/json_codec/rehost_test.vro"),
    )
    .unwrap();
    let cli = |command| {
        Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(root)
            .args([command, "--message-format", "json"])
            .output()
            .unwrap()
    };
    let out = cli("test");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = std::str::from_utf8(&out.stdout).unwrap();
    let summary: Value = serde_json::from_str(stdout.lines().last().unwrap()).unwrap();
    assert_eq!(summary["passed"], 3, "{stdout}");

    // Ordinary client code, not proposed spread syntax. Never execute these edits.
    let client = root.join("src/client.vro");
    for (body, code, message, move_sites) in [
        (
            "fn bad(mut route: Route) { route.listener.port = 0 }",
            "V1010",
            "field port is private",
            None,
        ),
        (
            "fn bad(route: Route) -> Route { return route }",
            "V1002",
            "cannot move out of a borrowed parameter",
            None,
        ),
        (
            "fn bad(take route: Route) -> Route { return rehost(take route, text(route.listener.host.str()) catch _ => trap()) }",
            "V1001",
            "moved",
            Some(("route.listener.host", "route")),
        ),
        (
            "fn bad(take old: Route) -> Route { drop(take old.action); return take old }",
            "V1001",
            "partially moved",
            Some(("take old", "old.action")),
        ),
    ] {
        let source = format!("import .route.Route\nimport .rehost.rehost\n{body}\n");
        fs::write(&client, &source).unwrap();
        let out = cli("check");
        assert!(!out.status.success(), "accepted {body}");
        let diag: Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(diag["code"], code, "{diag}");
        assert!(
            diag["message"].as_str().unwrap().contains(message),
            "{diag}"
        );
        assert_eq!(
            diag["primary"]["file"],
            client.canonicalize().unwrap().to_str().unwrap()
        );
        assert_eq!(diag["primary"]["line"], 3);
        if let Some((used, moved)) = move_sites {
            let snippet = |span: &Value| {
                &source[span["byte_start"].as_u64().unwrap() as usize
                    ..span["byte_end"].as_u64().unwrap() as usize]
            };
            assert_eq!(snippet(&diag["primary"]), used);
            let cause = &diag["related"][0];
            assert_eq!(cause["label"], "value moved here");
            assert_eq!(snippet(cause), moved);
        }
    }
}
