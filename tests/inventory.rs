//! Native, multi-module inventory workload. The Rust harness only stages the
//! project, drives the real executable, and checks its wire output and errors.

use std::fs;
use std::os::unix::fs::symlink;
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use vero::util::TempDir;

struct Inventory(TempDir);

impl Inventory {
    fn stage() -> Self {
        let app = Self(TempDir::new(&std::env::temp_dir()).unwrap());
        let project = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/inventory");
        for file in [
            "vero.toml",
            "src/main.vro",
            "src/diff/lib.vro",
            "src/entries/lib.vro",
            "src/error/lib.vro",
            "src/manifest/lib.vro",
            "src/report/lib.vro",
            "src/report/report_test.vro",
            "src/wire/lib.vro",
            "src/wire/wire_test.vro",
        ] {
            let path = app.root().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::copy(project.join(file), path).unwrap();
        }
        app
    }

    fn build() -> Self {
        let app = Self::stage();
        app.vero(&["check"]);
        app.vero(&["build", "-o", "inventory"]);
        app
    }

    fn vero(&self, args: &[&str]) -> Output {
        let out = Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(self.root())
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "vero {args:?}: {out:?}");
        out
    }

    fn root(&self) -> &Path {
        self.0.path()
    }

    fn write(&self, name: &str, bytes: impl AsRef<[u8]>) {
        fs::write(self.root().join(name), bytes).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(self.root().join("inventory"));
        command.current_dir(self.root()).args(args);
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }
}

fn accepted(out: Output, expected: &str) -> Vec<u8> {
    assert!(out.status.success() && out.stderr.is_empty(), "{out:?}");
    assert_eq!(std::str::from_utf8(&out.stdout).unwrap(), expected);
    out.stdout
}

fn rejected(out: Output, expected: &str) {
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(out.stdout.is_empty(), "{out:?}");
    assert_eq!(String::from_utf8(out.stderr).unwrap(), expected);
}

#[test]
fn scan_and_diff_have_exact_byte_order_and_json_spelling() {
    let app = Inventory::build();
    let files = [
        ("雪🐦", "snow"),
        ("é", ""),
        ("a\"\\\n\t\x01", "data"),
        ("Z", "z"),
    ];
    // Do not assume the host iterator preserves creation order. Construct the
    // same set in opposite orders and require both scans to match exact bytes.
    fs::create_dir(app.root().join("left")).unwrap();
    fs::create_dir(app.root().join("right")).unwrap();
    for (name, text) in files {
        app.write(&format!("left/{name}"), text);
    }
    for (name, text) in files.into_iter().rev() {
        app.write(&format!("right/{name}"), text);
    }
    fs::create_dir(app.root().join("left/nested")).unwrap();
    app.write("left/nested/not-listed", "ignore");
    let wire = concat!(
        r#"[{"name":"Z","size":1},{"name":"a\"\\\n\t\u0001","size":4},"#,
        "{\"name\":\"é\",\"size\":0},{\"name\":\"雪🐦\",\"size\":4}]\n",
    );
    app.write("old.json", accepted(app.run(&["scan", "left"]), wire));
    app.write("same.json", accepted(app.run(&["scan", "right/"]), wire));
    accepted(app.run(&["diff", "old.json", "same.json"]), "[]\n");

    // Force differing row order independent of the filesystem, with escaped
    // names and keys and reversed member order. Unchanged decoded names match.
    app.write(
        "new.json",
        r#" [{"size":5,"name":"雪\uD83D\uDC26"},{"si\u007ae":0,"name":"新"},
            {"size":4,"na\u006de":"a\"\\\n\t\u0001"},{"size":0,"name":"\u00e9"}] "#,
    );
    accepted(
        app.run(&["diff", "old.json", "new.json"]),
        concat!(
            r#"[{"change":"removed","name":"Z","old":1,"new":null},"#,
            r#"{"change":"added","name":"新","old":null,"new":0},"#,
            "{\"change\":\"size-changed\",\"name\":\"雪🐦\",\"old\":4,\"new\":5}]\n",
        ),
    );

    fs::create_dir(app.root().join("empty")).unwrap();
    app.write("empty.json", accepted(app.run(&["scan", "empty"]), "[]\n"));
    app.write("zero.json", r#"[{"name":"empty","size":0}]"#);
    for (old, new, expected) in [
        (
            "empty.json",
            "zero.json",
            "[{\"change\":\"added\",\"name\":\"empty\",\"old\":null,\"new\":0}]\n",
        ),
        (
            "zero.json",
            "empty.json",
            "[{\"change\":\"removed\",\"name\":\"empty\",\"old\":0,\"new\":null}]\n",
        ),
    ] {
        accepted(app.run(&["diff", old, new]), expected);
    }
    app.write("composed.json", r#"[{"name":"é","size":0}]"#);
    app.write("decomposed.json", r#"[{"name":"e\u0301","size":0}]"#);
    accepted(
        app.run(&["diff", "composed.json", "decomposed.json"]),
        "[{\"change\":\"added\",\"name\":\"e\u{301}\",\"old\":null,\"new\":0},{\"change\":\"removed\",\"name\":\"é\",\"old\":0,\"new\":null}]\n",
    );
}

#[test]
fn report_aligns_decimal_byte_counts_and_streams_to_stdout() {
    let app = Inventory::build();
    fs::create_dir(app.root().join("dir")).unwrap();
    accepted(app.run(&["report", "dir"]), "");

    app.write("dir/雪\nbird", b"0123456789");
    app.write("dir/Z", b"");
    app.write("dir/a-longer-name", b"data");
    accepted(
        app.run(&["report", "dir"]),
        concat!(
            "                  0 \"Z\"\n",
            "                  4 \"a-longer-name\"\n",
            "                 10 \"雪\\nbird\"\n",
        ),
    );
    rejected(app.run(&["report"]), "Usage\n");
    let dangling = app.root().join("dir/zzz");
    symlink("missing", &dangling).unwrap();
    rejected(app.run(&["report", "dir"]), "Metadata(\"zzz\", NotFound)\n");
    fs::remove_file(dangling).unwrap();

    let read_only = fs::File::open(app.root().join("dir/Z")).unwrap();
    let out = app
        .command(&["report", "dir"])
        .stdout(Stdio::from(read_only))
        .output()
        .unwrap();
    rejected(out, "Output(Write)\n");
}

#[test]
fn report_stops_at_partial_sink_refusal() {
    let app = Inventory::stage();
    let out = app.vero(&["test"]);
    let report = std::str::from_utf8(&out.stdout).unwrap();
    assert!(report.contains("4 passed, 0 failed"), "{report}");
}

#[test]
fn scan_follows_links_and_refuses_unavailable_or_nonregular_metadata() {
    let app = Inventory::build();
    fs::create_dir(app.root().join("dir")).unwrap();
    fs::create_dir(app.root().join("elsewhere")).unwrap();
    app.write("external", "outside");
    app.write("elsewhere/omitted", "not recursive");
    symlink("../external", app.root().join("dir/file-link")).unwrap();
    symlink("../elsewhere", app.root().join("dir/dir-link")).unwrap();
    symlink("dir", app.root().join("dir-alias")).unwrap();
    for dir in ["dir", "dir-alias"] {
        accepted(
            app.run(&["scan", dir]),
            "[{\"name\":\"file-link\",\"size\":7}]\n",
        );
    }
    let dangling = app.root().join("dir/dangling");
    symlink("../missing", &dangling).unwrap();
    rejected(
        app.run(&["scan", "dir"]),
        "Metadata(\"dangling\", NotFound)\n",
    );
    fs::remove_file(dangling).unwrap();
    // sockaddr_un has a short path limit independent of the project's TMPDIR.
    let socket_dir = TempDir::new(Path::new("/tmp")).unwrap();
    let socket = socket_dir.path().join("s");
    let _listener = UnixListener::bind(&socket).unwrap();
    symlink(socket, app.root().join("dir/s")).unwrap();
    rejected(app.run(&["scan", "dir"]), "Metadata(\"s\", Read)\n");
    rejected(app.run(&["scan", "missing"]), "Directory(NotFound)\n");
    rejected(app.run(&["scan", "external"]), "Directory(Open)\n");
    rejected(app.run(&["scan", ""]), "Directory(InvalidPath)\n");
    rejected(
        app.run(&["diff", "dir/s", "external"]),
        "ManifestFile(Read)\n",
    );
    rejected(
        app.run(&["diff", "missing", "external"]),
        "ManifestFile(NotFound)\n",
    );

    #[cfg(target_os = "linux")]
    {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        fs::create_dir(app.root().join("bad-name")).unwrap();
        fs::write(
            app.root()
                .join("bad-name")
                .join(OsStr::from_bytes(b"a\xff")),
            b"",
        )
        .unwrap();
        rejected(app.run(&["scan", "bad-name"]), "Directory(InvalidUtf8)\n");
    }

    for args in [
        &[][..],
        &["list", "dir"],
        &["scan"],
        &["diff", "old"],
        &["scan", "dir", "extra"],
    ] {
        rejected(app.run(args), "Usage\n");
    }
    // A descriptor open for reading only makes the first stdout write fail.
    let read_only = fs::File::open(app.root().join("external")).unwrap();
    let out = app
        .command(&["scan", "elsewhere"])
        .stdout(Stdio::from(read_only))
        .output()
        .unwrap();
    rejected(out, "Output(Write)\n");
}

#[test]
fn malformed_manifests_and_bounds_are_typed_and_never_publish_json() {
    let app = Inventory::build();
    app.write("old.json", r#"[{"name":"removed","size":0}]"#);
    let diff = || app.run(&["diff", "old.json", "new.json"]);
    for (input, expected) in [
        (b"\xff".as_slice(), "ManifestFile(InvalidUtf8)\n"),
        (b"[1,]", "Json(Syntax(3))\n"),
        (b" [[[]]]", "Json(Depth(3))\n"),
        (b" {}", "ArrayRequired(1)\n"),
        (b"[0]", "Fields(NotObject(1))\n"),
        (br#"[{"name":"x"}]"#, "MissingField(1)\n"),
        (br#"[{"size":1}]"#, "MissingField(1)\n"),
        (br#"[{"name":null,"size":0}]"#, "NameRequired(9)\n"),
        (br#"[{"name":"x","size":"1"}]"#, "SizeRequired(20)\n"),
        (br#"[{"name":"x","size":-0}]"#, "SizeRequired(20)\n"),
        (br#"[{"name":"x","size":1.0}]"#, "SizeRequired(20)\n"),
        (br#"[{"name":"x","size":1e1}]"#, "SizeRequired(20)\n"),
        (
            br#"[{"name":"x","size":9223372036854775808}]"#,
            "Number(20, Overflow)\n",
        ),
        (
            "[{\"name\":\"茶\",\"size\":9223372036854775808}]".as_bytes(),
            "Number(22, Overflow)\n",
        ),
        (
            br#"[{"name":"x","size":0,"extra":0}]"#,
            "Fields(Unknown(22))\n",
        ),
        (
            br#"[{"name":"x","size":0,"si\u007ae":1}]"#,
            "Fields(Duplicate(22))\n",
        ),
        (
            br#"[{"name":"x","size":0},{"name":"y","size":0},{"name":"\u0078","size":1}]"#,
            "DuplicateName(\"x\")\n",
        ),
    ] {
        app.write("new.json", input);
        rejected(diff(), expected);
    }
    for name in ["", ".", "..", "a/b", "a\0b", &"é".repeat(128)] {
        app.write(
            "new.json",
            serde_json::json!([{ "name": name, "size": 0 }]).to_string(),
        );
        rejected(diff(), "InvalidName(9)\n");
    }
    let max_name = "a".repeat(255);
    app.write(
        "new.json",
        format!(r#"[{{"name":"{max_name}","size":9223372036854775807}}]"#),
    );
    accepted(
        diff(),
        &format!(
            "[{{\"change\":\"added\",\"name\":\"{max_name}\",\"old\":null,\"new\":9223372036854775807}},{{\"change\":\"removed\",\"name\":\"removed\",\"old\":0,\"new\":null}}]\n"
        ),
    );

    let mut bytes = b"[]".to_vec();
    bytes.resize(512 * 1024, b' ');
    app.write("new.json", &bytes);
    accepted(
        diff(),
        "[{\"change\":\"removed\",\"name\":\"removed\",\"old\":0,\"new\":null}]\n",
    );
    bytes.push(b' ');
    app.write("new.json", bytes);
    rejected(diff(), "ManifestFile(TooLarge)\n");
    app.write("new.json", format!("[{}0]", "0,".repeat(2047)));
    rejected(diff(), "Json(Nodes(4095))\n");

    fs::create_dir(app.root().join("many")).unwrap();
    let rows: Vec<_> = (0..256)
        .map(|i| format!(r#"{{"name":"{i:03}","size":0}}"#))
        .collect();
    for i in (0..256).rev() {
        app.write(&format!("many/{i:03}"), b"");
    }
    let wire = format!("[{}]\n", rows.join(","));
    app.write("old.json", accepted(app.run(&["scan", "many"]), &wire));
    app.write("new.json", &wire);
    accepted(diff(), "[]\n");
    app.write(
        "new.json",
        format!("[{},{{\"name\":\"extra\",\"size\":0}}]", rows.join(",")),
    );
    let too_many_offset = 1 + rows.join(",").len() + 1;
    rejected(diff(), &format!("TooManyRows({too_many_offset})\n"));
    // Skipped directories still count toward the scan enumeration bound.
    fs::create_dir(app.root().join("many/extra")).unwrap();
    rejected(app.run(&["scan", "many"]), "Directory(TooLarge)\n");
}
