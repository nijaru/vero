#![cfg(unix)]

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

fn success(out: Output) -> String {
    assert!(out.status.success(), "{out:?}");
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn streams_binary_pipes_to_files_through_an_imported_helper() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("app/sink")).unwrap();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'process-stream'\nroot = '.'\nentry = 'app'\n",
    )
    .unwrap();
    // More than a pipe buffer on each channel. Draining either pipe to EOF
    // before reading the other would deadlock. Include NUL and invalid UTF-8.
    fs::write(
        root.join("producer.sh"),
        "if read x; then exit 90; fi\nhead -c 262144 /dev/zero >&2\nhead -c 262144 /dev/zero\nprintf '\\377'\nprintf '\\376' >&2\nexit 23\n",
    )
    .unwrap();
    fs::write(
        root.join("app/sink/lib.vro"),
        r#"
import std.collections.Control
import std.fs.File
import std.io.{IoError, Write}
import std.process.{Command, OutputChannel}

pub fn forward(cmd: Command, visit: (OutputChannel, view [u8]) -> Result[Control, IoError]) -> Option[i32] ! IoError {
    return cmd.stream(visit)?
}

pub fn stream_to_files(cmd: Command) -> i32 ! IoError {
    var out = File.create("stream.out")?
    var err = File.create("stream.err")?
    var out_count = 0
    var err_count = 0
    var out_nonzero = 0
    var err_nonzero = 0
    let status = forward(cmd, |channel, chunk| {
        assert(chunk.len() > 0 and chunk.len() <= 8192)
        var nonzero = 0
        for byte in chunk { if byte != 0 { nonzero += 1 } }
        match channel {
            .Stdout => { out_count += chunk.len(); out_nonzero += nonzero; out.write_all(chunk)? },
            .Stderr => { err_count += chunk.len(); err_nonzero += nonzero; err.write_all(chunk)? },
        }
        return Ok(.More)
    })?
    out.close()?
    err.close()?
    assert(out_count == 262145 and err_count == 262145)
    assert(out_nonzero == 1 and err_nonzero == 1)
    let Some(code) = status else { assert(false); return -1 }
    return code
}

pub fn collect_to_files(cmd: Command) -> i32 ! IoError {
    let Err(.TooLarge) = cmd.capture(max_bytes: 262144) else { assert(false); return -1 }
    let output = cmd.capture(max_bytes: 524290)?
    var out = File.create("collect.out")?
    var err = File.create("collect.err")?
    out.write_all(output.stdout)?
    err.write_all(output.stderr)?
    out.close()?
    err.close()?
    return output.status
}
"#,
    )
    .unwrap();
    fs::write(
        root.join("app/main.vro"),
        r#"
import .sink.{stream_to_files, collect_to_files}
import std.io.IoError
import std.process.Command

fn main() -> void ! IoError {
    let script = text("producer.sh") catch _ => fail .Allocation
    let cmd = Command.new("/bin/sh", [script.str()])?
    drop(take script)
    assert(stream_to_files(cmd)? == 23)
    assert(collect_to_files(cmd)? == 23)
}
"#,
    )
    .unwrap();
    fs::write(
        root.join("app/process_test.vro"),
        "import std.io.IoError\ntest \"stream\" -> ! IoError { main()? }\n",
    )
    .unwrap();
    success(vero(root, &["fmt"]));
    success(vero(root, &["fmt", "--check"]));
    success(vero(root, &["check", "--manifest", "vero.toml"]));
    let api = success(vero(root, &["inspect", "app/sink", "--api"]));
    assert!(
        api.contains("OutputChannel") && api.contains("IoError"),
        "{api}"
    );
    success(vero(root, &["test", "--manifest", "vero.toml"]));
    success(vero(root, &["run", "--manifest", "vero.toml"]));

    let status = Command::new("/bin/sh")
        .current_dir(root)
        .args(["producer.sh"])
        .stdin(fs::File::open("/dev/null").unwrap())
        .stdout(fs::File::create(root.join("redirect.out")).unwrap())
        .stderr(fs::File::create(root.join("redirect.err")).unwrap())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(23));
    for (channel, marker) in [("out", 255), ("err", 254)] {
        let mut expected = vec![0; 262145];
        expected[262144] = marker;
        for route in ["stream", "collect", "redirect"] {
            assert_eq!(
                fs::read(root.join(format!("{route}.{channel}"))).unwrap(),
                expected
            );
        }
    }
}

#[test]
fn stop_and_visitor_error_close_and_reap_without_rolling_back() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("main.vro"),
        r#"
import std.collections.Control
import std.fs.{exists, File, write}
import std.io.{IoError, Write}
import std.process.{Command, OutputChannel}

fn only_stop(channel: OutputChannel, chunk: [u8]) -> Control { return .Stop }
fn unexpected_chunk(channel: OutputChannel, chunk: view [u8]) -> Result[Control, IoError] {
    assert(false)
    return Ok(.More)
}

fn child_alive() -> bool ! IoError {
    let probe = Command.new("/bin/sh", ["-c", "read pid < child.pid && [ -n \"$pid\" ] || exit 2; kill -0 \"$pid\" 2>/dev/null"])?
    let output = probe.capture()?
    assert(output.status == 0 or output.status == 1)
    return output.success()
}

fn main() -> void ! IoError {
    let cmd = Command.new("/bin/sh", ["-c", "echo $$ > child.pid; if [ -f finish ]; then exit 19; fi; printf x; exec /bin/sleep 6"])?
    let Err(.Argument) = cmd.stream(|channel, chunk| Ok(.More), timeout_ms: -1) else { assert(false); return }
    let Err(.Timeout) = cmd.stream(|channel, chunk| Ok(.More), timeout_ms: 0) else { assert(false); return }
    assert(not exists("child.pid"))

    assert(cmd.stream(|channel, chunk| {
        assert(child_alive()?)
        return Ok(only_stop(channel, chunk))
    })? == None)
    assert(not child_alive()?)

    var file = File.create("visited")?
    let Err(.InvalidUtf8) = cmd.stream(|channel, chunk| -> Result[Control, IoError] {
        assert(channel == .Stdout)
        file.write_all(chunk) catch e => return Err(e)
        return Err(.InvalidUtf8)
    }) else { assert(false); return }
    file.close()?
    assert(not child_alive()?)

    write("finish", "")?
    assert(cmd.stream(unexpected_chunk)? == Some(19))
    assert(not child_alive()?)

    let signal = Command.new("/bin/sh", ["-c", "kill -TERM $$"])?
    assert(signal.stream(unexpected_chunk)? == Some(143))
}
"#,
    )
    .unwrap();
    success(vero(root, &["run", "main.vro"]));
    assert_eq!(fs::read(root.join("visited")).unwrap(), b"x");
}

#[test]
fn deadline_covers_pipe_drain_child_wait_and_resuming_after_visit() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("main.vro"),
        r#"
import std.fs.{remove_file, write}
import std.io.IoError
import std.process.Command

fn pause() -> void ! IoError {
    let sleepy = Command.new("/bin/sleep", ["1"])?
    assert(sleepy.capture()?.success())
}

fn main() -> void ! IoError {
    let cmd = Command.new("/bin/sh", ["-c", "echo $$ > child.pid; if [ -f wait ]; then exec /bin/sleep 6 >&- 2>&-; fi; if [ -f visit ]; then printf x; printf y >&2; exit 0; fi; if [ -f finish ]; then exit 19; fi; exec /bin/sleep 6"])?
    let probe = Command.new("/bin/sh", ["-c", "read pid < child.pid && [ -n \"$pid\" ] && ! kill -0 \"$pid\" 2>/dev/null"])?

    let Err(.Timeout) = cmd.stream(|channel, chunk| Ok(.More), timeout_ms: 500) else { assert(false); return }
    assert(probe.capture()?.success())
    remove_file("child.pid")?
    write("wait", "")?
    let Err(.Timeout) = cmd.stream(|channel, chunk| Ok(.More), timeout_ms: 500) else { assert(false); return }
    assert(probe.capture()?.success())

    remove_file("wait")?
    remove_file("child.pid")?
    write("visit", "")?
    var calls = 0
    let Err(.Timeout) = cmd.stream(|channel, chunk| {
        calls += 1
        pause()?
        return Ok(.More)
    }, timeout_ms: 750) else { assert(false); return }
    assert(calls == 1 and probe.capture()?.success())

    remove_file("visit")?
    write("finish", "")?
    assert(cmd.stream(|channel, chunk| { assert(false); return Ok(.More) })? == Some(19))
}
"#,
    )
    .unwrap();
    success(vero(root, &["build", "main.vro", "-o", "native"]));
    success(
        Command::new(root.join("native"))
            .current_dir(root)
            .output()
            .unwrap(),
    );
}

#[test]
fn checker_rejects_escaping_chunk_and_private_stream_entry_points() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let template = r#"
import std.io.IoError
import std.process.Command
fn main() -> void ! IoError {
    var cmd = Command.new("/usr/bin/true", [])?
    var saved = b"initial"
    BODY
    assert(saved.len() != 0)
}
"#;
    for (body, cause, span) in [
        (
            "let _ = cmd.stream(|channel, chunk| { saved = chunk; return Ok(.More) })?",
            "cannot retain a view of 'chunk' in 'saved'",
            "saved",
        ),
        (
            "let _ = cmd.stream(|channel, chunk| { cmd.set_stdin(chunk)?; return Ok(.More) })?",
            "access conflicts with a live loan",
            "cmd",
        ),
        (
            "let _ = cmd.start_stream(1)?",
            "start_stream",
            "cmd.start_stream(1)",
        ),
        (
            "let _ = Command.start_stream(cmd, 1)?",
            "start_stream",
            "Command.start_stream(cmd, 1)",
        ),
    ] {
        let source = template.replace("BODY", body);
        fs::write(root.join("main.vro"), &source).unwrap();
        let out = vero(root, &["check", "main.vro", "--message-format", "json"]);
        assert!(!out.status.success(), "{out:?}");
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["class"], "invalid_source", "{error}");
        assert!(
            error["message"].as_str().unwrap().contains(cause),
            "{error}"
        );
        let primary = &error["primary"];
        let start = primary["byte_start"].as_u64().unwrap() as usize;
        let end = primary["byte_end"].as_u64().unwrap() as usize;
        assert_eq!(&source[start..end], span, "{error}");
        if span == "saved" {
            assert_eq!(error["code"], "V1005", "{error}");
        }
    }
}
