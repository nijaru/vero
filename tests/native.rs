use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use vero::pkg::Target;
use vero::util::{TempDir, base64_encode, sha256_hex16};

const FIXED_PAGE: &str = include_str!("specimens/fixed-page/main.vro");

fn temp() -> TempDir {
    TempDir::new(&std::env::temp_dir()).unwrap()
}

fn write(root: &Path, path: &str, text: &str) -> PathBuf {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

fn vero(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vero"));
    command.current_dir(root).args(args);
    command
}

fn output(command: &mut Command) -> Output {
    command.output().unwrap()
}

fn expect_code(output: &Output, code: i32) {
    assert_eq!(
        output.status.code(),
        Some(code),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

fn silent_success(output: Output) {
    expect_code(&output, 0);
    assert!(output.stdout.is_empty());
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn relative_library_search_paths_follow_the_invocation_directory() {
    let directory = temp();
    let root = directory.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'probe'\nentry = 'src'\n[ffi]\nlinks = ['verovalue']\n",
    );
    write(
        root,
        "src/main.vro",
        r#"
extern "C" fn verovalue() -> i64
fn main() -> i64 { unsafe { return verovalue() } }
"#,
    );
    for value in [31, 32] {
        let cwd = root.join(value.to_string());
        let lib = cwd.join("lib");
        write(
            &lib,
            "value.c",
            &format!("long long verovalue(void) {{ return {value}; }}"),
        );
        silent_success(output(
            Command::new("cc").current_dir(&lib).args(["-c", "value.c"]),
        ));
        silent_success(output(Command::new("ar").current_dir(&lib).args([
            "rcs",
            "libverovalue.a",
            "value.o",
        ])));
        for args in [&["run"][..], &["run", "--no-cache"]] {
            let result = output(
                vero(&cwd, args)
                    .env("LIBRARY_PATH", "lib")
                    .env_remove("VERO_NO_CACHE"),
            );
            expect_code(&result, value);
        }
    }
}

#[cfg(target_os = "macos")]
#[test]
fn native_cache_tracks_macos_deployment_target() {
    let directory = temp();
    let root = directory.path();
    write(root, "main.vro", "fn main() { print(42)? }");
    for version in ["15.0", "13.0"] {
        silent_success(output(
            vero(root, &["build", "main.vro", "-o", "app"])
                .env("TMPDIR", root)
                .env("MACOSX_DEPLOYMENT_TARGET", version),
        ));
        let load_commands = output(Command::new("otool").arg("-l").arg(root.join("app")));
        expect_code(&load_commands, 0);
        let text = String::from_utf8(load_commands.stdout).unwrap();
        assert!(
            text.lines()
                .any(|line| line.trim() == format!("minos {version}")),
            "{text}"
        );
    }
}

#[test]
fn fixed_page_runs_and_installs_a_native_executable() {
    let directory = temp();
    let root = directory.path();
    let source = "main.vro";
    write(root, source, FIXED_PAGE);
    let binary = root.join("nested/fixed-page");
    silent_success(output(&mut vero(root, &["run", source])));
    silent_success(output(&mut vero(
        root,
        &["build", source, "-o", binary.to_str().unwrap()],
    )));
    silent_success(output(&mut Command::new(binary)));
}

#[test]
fn fixed_page_error_paths_and_payload() {
    let directory = temp();
    let root = directory.path();
    let (source, _) = FIXED_PAGE.split_once("fn main()").unwrap();
    write(
        root,
        "page.vro",
        &format!(
            r#"{source}
test "wrong size" {{
    let bytes: Array[u8, 2] = [b'P', 0]
    match decode(bytes) {{
        .Err(.WrongSize) => {{}},
        _ => assert(false),
    }}
}}
test "bad tag" {{
    let bytes: Array[u8, 8] = [b'X', 0, 2, b'A', b'B', 0, 0, 0]
    match decode(bytes) {{
        .Err(.BadTag) => {{}},
        _ => assert(false),
    }}
}}
test "short payload" {{
    let bytes: Array[u8, 8] = [b'P', 0, 6, b'A', b'B', 0, 0, 0]
    match decode(bytes) {{
        .Err(.ShortPayload) => {{}},
        _ => assert(false),
    }}
}}
test "valid payload" {{
    let bytes: Array[u8, 8] = [b'P', 0, 2, b'A', b'B', 0, 0, 0]
    let .Ok(page) = decode(bytes) else {{ assert(false); return }}
    assert(page.payload.len() == 2)
    assert(page.payload[0] == b'A')
    assert(page.payload[1] == b'B')
    assert(page.padding == 3)
}}
test "assertion" {{ assert(false) }}
"#
        ),
    );
    let events = events(
        output(&mut vero(
            root,
            &["test", "page.vro", "--message-format", "json"],
        )),
        1,
    );
    let summary = events.last().unwrap();
    assert_eq!(summary["passed"], 4);
    assert_eq!(summary["failed"], 0);
    assert_eq!(summary["trapped"], 1);
    assert!(events.iter().any(|event| {
        event["error"]
            .as_str()
            .is_some_and(|error| error.contains("trap: assertion failed"))
    }));
}

#[test]
fn checked_native_operations_trap_at_their_source_location() {
    let directory = temp();
    let root = directory.path();
    let source = write(
        root,
        "ops.vro",
        r#"
test "i64 overflow" { let x: i64 = 9223372036854775807; let y = x + 1 }
test "u8 overflow" { let x: u8 = 255; let y = x + 1 }
test "signed division overflow" { let x: i64 = -9223372036854775808; let y = x / -1 }
test "zero divisor" { let x: i64 = 7; let y = x % 0 }
test "negative array index" { let a = [4, 5]; let b = a[-1] }
test "span index at length" { let a = [4, 5]; let b = a[..][2] }
test "reversed inclusive slice" { let a = [4, 5]; let b = a[1..=0] }
test "inclusive slice too long" { var a = [4, 5]; let b = mut a[..=2] }
test "open slice out of bounds" { let a = [4, 5]; let b = a[3..] }
test "narrowing" { let byte = 256.exact.[u8]().or_trap() }
test "shift count" { let x: u8 = 5; let y = x >> 8 }
test "left shift overflow" { let x: i8 = 64; let y = x << 1 }
test "explicit trap" { let absent: Result[int, int] = Err(1); let _ = absent catch _ => trap() }
"#,
    )
    .canonicalize()
    .unwrap();
    let values = events(
        output(&mut vero(
            root,
            &["test", "ops.vro", "--message-format", "json"],
        )),
        1,
    );
    let expectations = [
        "integer overflow",
        "integer overflow",
        "integer division overflow",
        "division by zero",
        "index out of bounds",
        "index out of bounds",
        "slice bounds out of range",
        "slice bounds out of range",
        "slice bounds out of range",
        "explicit trap",
        "shift count out of bounds",
        "left shift overflow",
        "explicit trap",
    ];
    assert_eq!(values.len(), expectations.len() + 1);
    for (index, (value, message)) in values.iter().zip(expectations).enumerate() {
        assert_eq!(value["status"], "trap");
        assert_eq!(value["stdout_b64"], "");
        let error = value["error"].as_str().unwrap();
        assert!(
            error.starts_with(&format!("{}:{}:", source.display(), index + 2)),
            "{error}"
        );
        assert!(error.ends_with(&format!(": trap: {message}")), "{error}");
        assert_eq!(
            value["stderr_b64"],
            base64_encode(format!("{error}\n").as_bytes())
        );
    }
    assert_eq!(values.last().unwrap()["trapped"], expectations.len());
}

#[test]
fn signed_minimum_remainder_is_zero_but_division_traps() {
    let directory = temp();
    let root = directory.path();
    for (ty, min) in [("i8", i8::MIN as i64), ("i64", i64::MIN)] {
        write(
            root,
            "main.vro",
            &format!(
                r#"
import std.env.args
fn main() {{
    let x = {ty}.parse((args().get(0)?).or_trap())?
    let y = {ty}.parse((args().get(1)?).or_trap())?
    if (args().get(2)?).or_trap() == "%" {{ print(x % y)? }} else {{ print(x / y)? }}
}}
"#
            ),
        );
        for opt in ["0", "3"] {
            silent_success(output(&mut vero(
                root,
                &["build", "main.vro", "--opt", opt, "-o", "app"],
            )));
            let run = |x: i64, y: &str, op: &str| {
                output(
                    Command::new(root.join("app"))
                        .arg(x.to_string())
                        .args([y, op]),
                )
            };
            for (x, y, op, expected) in [
                (min, "-1", "%", 0),
                (min + 1, "-2", "%", -1),
                (min + 1, "-1", "/", -(min + 1)),
                (min, "-2", "/", min / -2),
            ] {
                let result = run(x, y, op);
                expect_code(&result, 0);
                assert_eq!(result.stdout, format!("{expected}\n").as_bytes());
            }
            let trap = run(min, "-1", "/");
            assert!(!trap.status.success());
            let error = String::from_utf8(trap.stderr).unwrap();
            assert!(error.contains("trap: integer division overflow"), "{error}");
        }
    }
}

#[test]
fn defer_order_and_outgoing_payload_survive_every_exit() {
    let directory = temp();
    let root = directory.path();
    write(
        root,
        "cleanup.vro",
        r#"
@derive(Debug)
enum Error { Refused(int) }

fn returned(mut log: int) -> int {
    var value = 7
    defer { log = log * 10 + 1 }
    defer { value = 99; log = log * 10 + 2 }
    return value
}

fn failed(mut log: int) -> void ! Error {
    var value = 8
    defer { log = log * 10 + 3 }
    defer { value = 99; log = log * 10 + 4 }
    fail .Refused(value)
}

fn propagated(mut log: int) -> void ! Error {
    defer { log = log * 10 + 5 }
    failed(mut log)?
}

fn main() {
    var log = 0
    let captured = returned(mut log)
    assert(captured == 7)
    assert(log == 21)
    propagated(mut log) catch .Refused(n) => { assert(n == 8) }
    assert(log == 21435)
    let normal = {
        var n = 11
        defer { n = 0 }
        n
    }
    assert(normal == 11)
    for i in 0..3 {
        let looping = for {
            var n = 6
            defer { n = 99; log = 1 }
            if i == 0 { break text("first")? }
            break match i {
                1 => text("second")?,
                _ => text(n)?,
            }
        }
        assert(looping.str() == ["first", "second", "6"][i] and log == 1)
    }
    for i in 0..3 {
        defer { log += 1 }
        if i < 2 { continue }
        break
    }
    assert(log == 4)
}
"#,
    );
    for opt in ["0", "2"] {
        silent_success(output(&mut vero(
            root,
            &["run", "--opt", opt, "cleanup.vro"],
        )));
    }
}

#[test]
fn views_checked_builtins_and_control_flow_run_natively() {
    let directory = temp();
    let root = directory.path();
    write(
        root,
        "main.vro",
        r#"
struct Record { bytes: Array[u8, 8], id: i64 }
enum Choice { Empty, Data(Record) }
fn borrow(value: Choice) -> view [u8] from value {
    return match value {
        .Data(record) => record.bytes[..],
        .Empty => "".bytes(),
    }
}
fn set_first(mut bytes: [u8]) {
    var (left, right) = mut bytes.split_at(2)
    left[0] = 3
    right[0] = 9
    drop(take left)
    drop(take right)
}
fn missing(data: [u8]) -> Option[u8] {
    let value = data.get(80)?
    return Some(value)
}
fn main() {
    let record = Record { id: 8, bytes: [1, 2, 3, 4, 5, 6, 7, 8] }
    let choice: Choice = .Data(take record)
    let data = borrow(choice)
    assert(data.read_be.[u16](1).or_trap() == 0x0203)
    assert(data.read_le.[u16](1).or_trap() == 0x0302)
    assert(data.read_be.[u32](0).or_trap() == 0x01020304)
    assert(data.read_le.[u32](0).or_trap() == 0x04030201)
    assert(data.read_be.[u64](0).or_trap() == 0x0102030405060708)
    assert(data.read_le.[u64](0).or_trap() == 0x0807060504030201)
    assert((data.read_be.[u64](1) catch _ => 9) == 9)
    assert((data.read_le.[u16](0) catch _ => 0) == 513)
    assert(data[1..=2].len() == 2)
    assert(data[8..].is_empty())
    assert(data[3..].len() == 5)
    assert((data.try_slice(-1..) catch _ => data[..0]).len() == 0)
    assert((data.get(7) ?? 0) == 8)
    assert((missing(data) ?? 6) == 6)
    assert((256.exact.[u8]() catch _ => 5) == 5)
    assert((255.exact.[u8]() catch _ => 0) == 255)
    let label = "éclair"
    assert(label.len() == 7 and not label.is_empty())
    assert(label.slice(0..2) == "é")
    assert((label.try_slice(1..2) catch _ => label.slice(7..)).is_empty())
    assert(label.bytes()[0] == 195)
    assert("a" < "b")
    var values: Array[u8, 4] = [5; 4]
    set_first(mut values)
    assert(values[0] == 3 and values[1] == 5 and values[2] == 9)
    let descriptor = mut values[..]
    drop(take descriptor)
    var sum = 0
    for i in 1..=3 { sum += i }
    for sum < 8 { sum += 1 }
    var i = 0
    for let Some(byte) = values.get(i) {
        sum += byte.widen.[int]()
        i += 1
    }
    assert(sum == 30)
    let number = if let Some(n) = values.get(2) { n } else { 0 }
    let matched = match number {
        n if n > 7 => n + 1,
        _ => 0,
    }
    assert(matched == 10)
    assert(false and { assert(false); true } or true)
    assert(max(min(5, 6), 4) == 5)
    let tiny: i8 = -8
    assert(tiny >> 2 == -2)
    assert(tiny << 1 == -16)
    assert(~tiny == 7)
    let num: i64 = -9223372036854775808
    assert(num % -1 == 0)
    let large: u64 = 18446744073709551615
    assert(large & 255 == 255)
    let rendered = text(f"{num} {large} {tiny} {0} {false}")?
    assert(rendered.str() == "-9223372036854775808 18446744073709551615 -8 0 false")
    let real: f32 = 1.5
    assert(-real * 2.0 == -3.0)
}
"#,
    );
    silent_success(output(&mut vero(root, &["run", "main.vro"])));
}

fn events(output: Output, code: i32) -> Vec<Value> {
    expect_code(&output, code);
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| {
            let event: Value = serde_json::from_str(line).unwrap();
            assert_eq!(event["schema_version"], 1);
            assert!(event["duration_ms"].as_u64().is_some());
            event
        })
        .collect()
}

#[test]
fn entry_errors_use_the_same_custom_debug_as_explicit_sinks() {
    let directory = temp();
    let root = directory.path();
    write(
        root,
        "vero.toml",
        "[package]\nname='report'\nroot='src'\nentry='src'\n",
    );
    write(
        root,
        "src/detail/lib.vro",
        r#"
import std.text.TextSink
pub struct Detail { hidden: Text }
impl Debug for Detail {
    fn debug[S: TextSink](self, mut sink: S) -> ! S.Error {
        sink.write_str("redacted")?
    }
}
pub fn detail() -> Detail { return Detail { hidden: text("private") catch _ => trap() } }
"#,
    );
    write(
        root,
        "src/main.vro",
        r#"
import .detail.{Detail, detail}
@derive(Debug)
enum Report { Invalid(Detail) }
fn main() -> ! Detail { fail detail() }
test "nested failure" -> ! Report { fail .Invalid(detail()) }
test "explicit sink" -> ! AllocationError {
    var sink = TextBuilder.new()
    let report = Report.Invalid(detail())
    report.debug(mut sink)?
    assert(sink.str() == "Invalid(redacted)")
}
"#,
    );
    let run = output(&mut vero(root, &["run"]));
    expect_code(&run, 1);
    assert_eq!(String::from_utf8(run.stderr).unwrap(), "redacted\n");
    let results = events(
        output(&mut vero(root, &["test", "--message-format", "json"])),
        1,
    );
    assert_eq!(results[0]["error"], "Invalid(redacted)");
    assert_eq!(results[1]["status"], "pass");
}

#[test]
fn test_runner_confirms_passes_and_typed_failures_and_continues_after_trap() {
    let directory = temp();
    let root = directory.path();
    let file = write(
        root,
        "suite.vro",
        r#"
@derive(Debug)
enum MyErr { Bad { count: i64, flags: Array[u8, 2] }, Other(u64) }
test "boom" { assert(false) }
test "pass" {}
test "ok" -> void ! MyErr { return }
test "err" -> void ! MyErr { fail .Bad { count: -17, flags: [1, 255] } }
"#,
    )
    .canonicalize()
    .unwrap();
    let values = events(
        output(&mut vero(
            root,
            &["test", "suite.vro", "--message-format", "json"],
        )),
        1,
    );
    assert_eq!(values.len(), 5);
    for (value, (name, status)) in values.iter().zip([
        ("boom", "trap"),
        ("pass", "pass"),
        ("ok", "pass"),
        ("err", "fail"),
    ]) {
        assert_eq!(value["event"], "test_result");
        assert_eq!(value["status"], status);
        let id: Value = serde_json::from_str(value["id"].as_str().unwrap()).unwrap();
        assert_eq!(id, json!([file, file, name]));
        assert_eq!(value["stdout_b64"], "");
        if status == "trap" {
            let error = value["error"].as_str().unwrap();
            assert!(error.ends_with("trap: assertion failed"));
            assert_eq!(
                value["stderr_b64"],
                base64_encode(format!("{error}\n").as_bytes())
            );
        } else {
            assert_eq!(value["stderr_b64"], "");
        }
        if status == "pass" {
            assert!(value.get("error").is_none());
        }
    }
    assert_eq!(values[3]["error"], r#"Bad { count: -17, flags: [1, 255] }"#);
    let summary = values.last().unwrap();
    assert_eq!(summary["event"], "summary");
    assert_eq!(summary["passed"], 2);
    assert_eq!(summary["failed"], 1);
    assert_eq!(summary["trapped"], 1);

    let human = output(&mut vero(root, &["test", "suite.vro"]));
    expect_code(&human, 1);
    let text = String::from_utf8(human.stdout).unwrap();
    assert!(
        text.contains("pass [") && text.contains("trap [") && text.contains("fail ["),
        "{text}"
    );
    assert!(text.contains("2 passed, 1 failed, 1 trapped"), "{text}");

    let filtered = events(
        output(&mut vero(
            root,
            &[
                "test",
                "suite.vro",
                "--filter",
                "suite.vro\",\"ok",
                "--message-format",
                "json",
            ],
        )),
        0,
    );
    assert_eq!(filtered.len(), 2);
    assert_eq!(filtered[0]["status"], "pass");
    assert_eq!(filtered[1]["passed"], 1);
}

#[test]
fn build_default_library_and_executable_outputs() {
    let directory = temp();
    let root = directory.path();
    write(
        root,
        "vero.toml",
        "[package]\nname = 'native'\nentry = 'src'\n",
    );
    write(
        root,
        "src/main.vro",
        "import .helper.{answer}\nfn main() { assert(answer() == 42) }",
    );
    write(
        root,
        "src/helper/lib.vro",
        "pub fn answer() -> i64 { return 42 }",
    );
    silent_success(output(&mut vero(root, &["build", "src/helper"])));
    let hash = sha256_hex16(format!("{}\0helper", Target::host().triple).as_bytes());
    let archive = root.join(format!("build/lib/native-{hash}.a"));
    let data = fs::read(archive).unwrap();
    assert!(data.starts_with(b"!<arch>\n"));
    assert!(
        data.windows(b"program.o".len())
            .any(|byte| byte == b"program.o")
    );
    silent_success(output(&mut vero(root, &["build"])));
    silent_success(output(&mut Command::new(root.join("build/bin/native"))));
}

#[test]
fn explicit_and_implicit_reports_preserve_cleanup_order_and_stop_iteration() {
    let directory = temp();
    let root = directory.path();
    write(root, "vero.toml", "[package]\nname='report'\nentry='src'\n");
    write(
        root,
        "src/service/lib.vro",
        r#"
pub view enum Rejected { Bad(Str, int) }
pub fn check(input: Str) -> ! Rejected from input {
    if not input.is_empty() { fail .Bad(input, -42) }
}
pub enum Problem { Refused(Text) }
impl Drop for Problem { fn drop(mut self) {} }
pub fn save() -> ! Problem { fail .Refused(text("sensitive") catch _ => trap()) }
"#,
    );
    let main = r#"
import .service.{check, save}
import std.process.report
fn accepted(input: Str) -> bool {
    check(input) catch e => { report(e); return false }
    return true
}
fn main() {
    defer print("outer") catch _ => assert(false)
    if not accepted(text("")?.str()) { return }
    for i in [1, 2] {
        defer print(i) catch _ => assert(false)
        save() catch problem => { report(problem); return }
    }
    print("unreachable")?
}
"#;
    write(root, "src/main.vro", main);
    let result = output(&mut vero(root, &["run"]));
    expect_code(&result, 1);
    assert_eq!(result.stderr, b"Refused(<text>)\n");
    assert_eq!(result.stdout, b"1\nouter\n");

    // An implicit entry report protects its owned payload across cleanup.
    let explicit = "save() catch problem => { report(problem); return }";
    write(root, "src/main.vro", &main.replace(explicit, "save()?"));
    let result = output(&mut vero(root, &["run"]));
    expect_code(&result, 1);
    assert_eq!(result.stderr, b"Refused(<text>)\n");
    assert_eq!(result.stdout, b"1\nouter\n");
    write(
        root,
        "src/main.vro",
        &main.replace("text(\"\")?", "text(\"secret\")?"),
    );
    let result = output(&mut vero(root, &["run"]));
    expect_code(&result, 1);
    assert_eq!(result.stderr, b"Bad(<text>, -42)\n");
    assert_eq!(result.stdout, b"outer\n");

    // Report the borrowed error within the call, before its temporary expires.
    write(
        root,
        "src/main.vro",
        &main.replace(
            explicit,
            "if not accepted(text(\"secret\")?.str()) { return }",
        ),
    );
    let result = output(&mut vero(root, &["run"]));
    expect_code(&result, 1);
    assert_eq!(result.stderr, b"Bad(<text>, -42)\n");
    assert_eq!(result.stdout, b"1\nouter\n");
}

#[test]
fn named_format_captures_once_and_borrows_through_an_imported_writer() {
    let directory = temp();
    let root = directory.path();
    write(
        root,
        "vero.toml",
        "[package]\nname='receipt'\nentry='src'\n",
    );
    write(
        root,
        "src/output/lib.vro",
        r#"
import std.io.IoError
pub fn announce[T: Display](line: T) -> ! IoError {
    print(line)?
}
"#,
    );
    write(
        root,
        "src/main.vro",
        r#"
import .output.announce
fn count(n: int) -> int { print("capture") catch _ => assert(false); return n }
fn main() {
    var city = text("Lima")?
    var left = 2
    let line = f"{city}: {count(left)} left"
    left = 1
    announce(line)?
    announce(line)?
    let saved = text(f"{city}: {left} left")?
    city = text("Rome")?
    announce(saved)?
    let next = f"{city}"
    announce(next)?
    let blank = f""
    announce(blank)?
}
"#,
    );
    let result = output(&mut vero(root, &["run"]));
    expect_code(&result, 0);
    assert_eq!(
        result.stdout,
        b"capture\nLima: 2 left\nLima: 2 left\nLima: 1 left\nRome\n\n"
    );
}

#[test]
fn generic_reporting_checks_the_provider_and_specializes_public_payloads() {
    let directory = temp();
    let root = directory.path();
    write(root, "vero.toml", "[package]\nname='notify'\nentry='src'\n");
    write(
        root,
        "src/alerts/lib.vro",
        r#"
import std.process.report as emit
pub fn note[E: Diagnostic](problem: E) {
    emit(context: "reading", problem: problem)
}
"#,
    );
    write(
        root,
        "src/main.vro",
        r#"
import .alerts.note
view enum Issue { Rejected(Str) }
fn main() {
    note(Issue.Rejected(text("secret")?.str()))
    note((3, 42))
    print("done")?
}
"#,
    );
    let result = output(&mut vero(root, &["run"]));
    expect_code(&result, 1);
    assert_eq!(
        result.stderr,
        b"Rejected(<text>): reading\n(3, 42): reading\n"
    );
    assert_eq!(result.stdout, b"done\n");
}

#[test]
fn report_continues_redacts_and_preserves_nonzero_status() {
    let directory = temp();
    let root = directory.path();
    let src = r#"
import std.process.report
view enum Problem { Invalid(Str, int) }
fn record(path: Str) {
    report(Problem.Invalid("sensitive", 3), context: path)
}
fn main() {
    let path = text("input.txt")?
    record(path.str())
    drop(take path)
    report(false)
    print("kept", 2)?
}
"#;
    write(root, "main.vro", src);
    let result = output(&mut vero(root, &["run", "main.vro"]));
    expect_code(&result, 1);
    assert_eq!(result.stdout, b"kept 2\n");
    assert_eq!(result.stderr, b"Invalid(<text>, 3): input.txt\nfalse\n");
    for (code, expected) in [(0, 1), (7, 7)] {
        write(
            root,
            "main.vro",
            &format!("import std.process.report\nfn main() -> i64 {{ report(1); return {code} }}"),
        );
        expect_code(&output(&mut vero(root, &["run", "main.vro"])), expected);
    }
}

#[test]
fn untyped_main_bounds_diagnostics_and_fails_even_when_stderr_is_closed() {
    let directory = temp();
    let root = directory.path();
    let case = "Long".repeat(300);
    write(
        root,
        "main.vro",
        &format!(
            "enum E {{ {case} }}\nfn bad() -> ! E {{ fail .{case} }}\nfn main() {{ defer print(7) catch _ => assert(false); bad()? }}"
        ),
    );
    silent_success(output(&mut vero(root, &["build", "main.vro", "-o", "app"])));
    let result = output(&mut Command::new(root.join("app")));
    expect_code(&result, 1);
    assert_eq!(result.stderr, format!("{}\n", &case[..1023]).as_bytes());
    let read_only = fs::File::open(root.join("main.vro")).unwrap();
    let result = output(Command::new(root.join("app")).stderr(read_only));
    expect_code(&result, 1);
    assert_eq!(result.stdout, b"7\n");
}

#[test]
fn native_main_exit_and_debug_error_reporting() {
    let directory = temp();
    let root = directory.path();
    write(root, "code.vro", "fn main() -> i64 { return 37 }");
    let result = output(&mut vero(root, &["run", "code.vro", "--", "arg1", "arg2"]));
    expect_code(&result, 37);
    assert!(result.stdout.is_empty() && result.stderr.is_empty());
    write(
        root,
        "failure.vro",
        r#"
@derive(Debug)
enum E { Bad(i64, u64) }
fn main() -> void ! E { fail .Bad(-42, 18446744073709551615) }
"#,
    );
    let result = output(&mut vero(
        root,
        &["run", "failure.vro", "--message-format", "json"],
    ));
    expect_code(&result, 1);
    assert!(result.stdout.is_empty());
    assert_eq!(result.stderr, b"Bad(-42, 18446744073709551615)\n");
    write(
        root,
        "text.vro",
        r#"fn main() -> void ! Str { fail "bad\nread" }"#,
    );
    let result = output(&mut vero(root, &["run", "text.vro"]));
    expect_code(&result, 1);
    assert!(result.stdout.is_empty());
    assert_eq!(result.stderr, b"\"bad\\nread\"\n");
    write(root, "ok.vro", "fn main() -> i64 ! u8 { return 49 }");
    expect_code(&output(&mut vero(root, &["run", "ok.vro"])), 49);
}

// The scalar checked subset has no process-argument or raw I/O API. A linked
// native constructor observes the real child at its process boundary.
#[cfg(any(target_os = "macos", all(target_os = "linux", target_env = "gnu")))]
#[test]
fn process_boundary_preserves_argv_and_bytes_and_detects_premature_exit() {
    let directory = temp();
    let root = directory.path();
    let c = write(
        root,
        "probe.c",
        r#"
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#ifdef __APPLE__
#include <crt_externs.h>
#endif

#ifdef __APPLE__
__attribute__((constructor)) static void probe(void) {
    int argc = *_NSGetArgc();
    char **argv = *_NSGetArgv();
#else
__attribute__((constructor)) static void probe(int argc, char **argv) {
#endif
    const char *index = getenv("VERO_TEST_INDEX");
    if (index) {
        if (strcmp(index, "0") == 0) {
            write(1, "\x00\xff\x0a", 3);
            write(2, "\xfe\x00", 2);
            _Exit(0);
        }
        return;
    }
    if (argc != 4 || strcmp(argv[1], "arg1") != 0 ||
        strcmp(argv[2], "arg two") != 0 || strcmp(argv[3], "--arg3") != 0)
        _Exit(98);
}
"#,
    );
    let library = if cfg!(target_os = "macos") {
        "libveroprobe.dylib"
    } else {
        "libveroprobe.so"
    };
    let path = root.join(library);
    let mut cc = Command::new("cc");
    if cfg!(target_os = "macos") {
        cc.arg("-dynamiclib")
            .arg(format!("-Wl,-install_name,{}", path.display()));
    } else {
        cc.args(["-shared", "-fPIC"])
            .arg(format!("-Wl,-soname,{}", path.display()));
    }
    silent_success(output(cc.arg(c).arg("-o").arg(path)));
    write(
        root,
        "vero.toml",
        "[package]\nname = 'probe'\nentry = 'src'\n[ffi]\nlinks = ['veroprobe']\n",
    );
    write(root, "src/main.vro", "fn main() -> i64 { return 37 }");
    write(
        root,
        "src/probe_test.vro",
        "test \"exits early\" {}\ntest \"after early exit\" {}\n",
    );
    let execution = output(
        vero(root, &["run", "--", "arg1", "arg two", "--arg3"])
            .env("LIBRARY_PATH", root)
            .env_remove("VERO_TEST_INDEX"),
    );
    expect_code(&execution, 37);
    assert!(execution.stdout.is_empty() && execution.stderr.is_empty());
    let values = events(
        output(vero(root, &["test", "--message-format", "json"]).env("LIBRARY_PATH", root)),
        1,
    );
    assert_eq!(values.len(), 3);
    assert_eq!(values[0]["status"], "trap");
    assert!(
        values[0]["error"]
            .as_str()
            .unwrap()
            .contains("before harness confirmation")
    );
    assert_eq!(values[0]["stdout_b64"], "AP8K");
    assert_eq!(values[0]["stderr_b64"], "/gA=");
    assert_eq!(values[1]["status"], "pass");
    assert_eq!(values[2]["passed"], 1);
    assert_eq!(values[2]["failed"], 0);
    assert_eq!(values[2]["trapped"], 1);
}

#[test]
fn byte_literals_span_patterns_and_empty_debug_enum_run_natively() {
    let directory = temp();
    let root = directory.path();
    write(
        root,
        "bytes.vro",
        r#"
@derive(Debug)
enum Empty {}

fn main() -> void ! Empty {
    let data = b"hello"
    assert(data.len() == 5)
    assert(data[0] == b'h' and data[4] == b'o')
    match data {
        b"hello" => {},
        _ => assert(false),
    }
    let slice: view [u8] = "hi".bytes()
    match slice {
        b"hi" => {},
        _ => assert(false),
    }
}
"#,
    );
    silent_success(output(&mut vero(root, &["run", "bytes.vro"])));
}

#[test]
fn narrow_aggregate_arguments_across_native_calls() {
    // LLVM 23 can select the caller and callee differently on Darwin arm64.
    // Two four-byte arrays fill eight argument registers; the remaining
    // lanes used to be read at the wrong stack offsets, even within one CGU.
    let directory = temp();
    let root = directory.path();
    write(root, "vero.toml", "[package]\nname='narrow'\nentry='src'\n");
    write(
        root,
        "src/lanes/lib.vro",
        r#"import std.simd.Simd

pub fn mix[const W: int](c: Simd[u8, W], a: Simd[u8, W], b: Simd[u8, W],
                         d: Simd[u8, W], e: Simd[u8, W]) -> Simd[u32, W] {
    return d.widen.[u32]() + e.widen.[u32]()
}

pub struct Row { pub cells: Array[u16, 4] }
pub trait Sum {
    fn add(self, take a: Row, take b: Row, take c: Row) -> Simd[u32, 4]
}
pub struct Adder {}
impl Sum for Adder {
    fn add(self, take a: Row, take b: Row, take c: Row) -> Simd[u32, 4] {
        return Simd.from(a.cells).widen.[u32]() + Simd.from(b.cells).widen.[u32]() +
            Simd.from(c.cells).widen.[u32]()
    }
}
"#,
    );
    write(
        root,
        "src/main.vro",
        r#"import std.env.args
import std.simd.Simd
import .lanes.{mix, Adder, Row, Sum}

fn check(sum: dyn Sum, n: u16) {
    let a = Row { cells: [n, 2, 3, 4] }
    let b = Row { cells: [100, 200, 300, 400] }
    let c = Row { cells: [1010, 2020, 3030, 4040] }
    let values = sum.add(take a, take b, take c).to_array()
    assert(values[0] == 1111 and values[1] == 2222 and values[2] == 3333 and values[3] == 4444)
}

fn main() {
    let n = args().len().exact.[u8]().or_trap()
    let x = Simd.from([71u8, 89, 107, 125])
    let y = Simd.from([53u8, 71, 89, 107])
    let z = Simd.from([89u8, 107, 125, 143])
    let t = Simd.from([16u8 + n, 34, 51, 68])
    let u = Simd.from([125u8, 144, 163, 182])
    let values = mix(x, y, z, t, u).to_array()
    assert(values[0] == 142 and values[1] == 178 and values[2] == 214 and values[3] == 250)
    check(Adder {}, n.widen.[u16]())
}
"#,
    );
    for opt in ["0", "1", "2", "3"] {
        silent_success(output(&mut vero(
            root,
            &["run", "--opt", opt, "--", "extra"],
        )));
    }
}

#[test]
fn native_parameter_storage_constants_and_alignment() {
    let directory = temp();
    let root = directory.path();
    let file = write(
        root,
        "noalias.vro",
        r#"
import std.simd.Simd
import std.sync.Atomic
import std.ffi.Ptr

struct Pair {
    pub left: int
    pub right: int
    region a { left }
}

impl Pair {
    fn bump_left(mut(a) self, mut other: int) {
        self.left += other
        other += 1
    }
}

fn safe_add(mut dst: Array[int, 2], src: [int]) {
    dst[0] += src[0]
    dst[1] += src[1]
}

fn with_raw_param(mut dst: Array[int, 2], _p: Ptr[int]) {
    dst[0] += 1
}

fn with_atomic(mut counter: Atomic[int]) {
    let _ = counter.fetch_add(1)
}

unsafe fn unsafe_add(mut dst: Array[int, 2], p: Ptr[int]) {
    dst[0] += p.read()
}

unsafe fn unsafe_inc(x: int) -> int {
    return x + 1
}

fn with_inline_unsafe(mut dst: Array[int, 2], src: [int]) {
    unsafe { dst[0] += src.as_ptr().read() }
}

fn with_unsafe_fn_ptr(mut dst: Array[int, 2], f: unsafe fn(int) -> int) {
    dst[0] += unsafe { f(2) }
}

fn score(xs: List[int]) -> int {
    return if xs.len() == 0 { 37 } else { xs.len() + 37 }
}

fn uses_simd_stack() -> u64 {
    var lanes: Array[Simd[u64, 4], 2] = [Simd.[u64, 4].splat(3); 2]
    lanes[0] = lanes[0].wrapping_add(lanes[1])
    return lanes[0].reduce_min()
}

fn main() {
    var a = [10, 20]
    let b = [1, 2]
    safe_add(mut a, b[..])
    assert(a[0] == 11 and a[1] == 22)
    let p = Ptr.[int].null()
    with_raw_param(mut a, p)
    assert(a[0] == 12)
    var c = Atomic.new(0)
    with_atomic(mut c)
    assert(c.load() == 1)
    let xs = [5]
    unsafe { unsafe_add(mut a, xs[..].as_ptr()) }
    assert(a[0] == 17)
    with_inline_unsafe(mut a, xs[..])
    assert(a[0] == 22)
    with_unsafe_fn_ptr(mut a, unsafe_inc)
    assert(a[0] == 25)
    var pair = Pair { left: 10, right: 4 }
    pair.bump_left(mut pair.right)
    assert(pair.left == 14 and pair.right == 5)
    assert(uses_simd_stack() == 6)
    assert(score(List.[int].new()) == 37)
}
"#,
    );
    silent_success(output(&mut vero(root, &["run", "noalias.vro"])));

    let graph = vero::pkg::load(
        root,
        Some(&file),
        None,
        vero::pkg::Target::host(),
        vero::pkg::Mode::Compile,
    )
    .unwrap();
    let mut sources = vero::diag::SourceMap::default();
    let hir = vero::hir::build(&graph, &mut sources).unwrap();
    let checked = vero::checked::check_package(&hir, &graph).unwrap();
    let mono = vero::lower::specialize(&checked).unwrap();
    let ir = vero::backend::emit_llvm_ir(&checked, &sources).unwrap();

    let fn_line = |name: &str| {
        let index = mono
            .checked
            .functions
            .iter()
            .position(|f| f.name == name)
            .unwrap_or_else(|| panic!("missing lowered function {name}"));
        let needle = format!("@vero_fn_{index}(");
        ir.lines()
            .find(|line| line.trim_start().starts_with("define ") && line.contains(&needle))
            .unwrap_or_else(|| panic!("missing LLVM IR signature for {name} ({needle})"))
    };
    assert!(
        fn_line("safe_add").contains("ptr noalias %arg0"),
        "safe mut param should carry noalias: {}",
        fn_line("safe_add")
    );
    for name in [
        "with_raw_param",
        "with_atomic",
        "unsafe_add",
        "with_inline_unsafe",
        "with_unsafe_fn_ptr",
    ] {
        assert!(
            !fn_line(name).contains("noalias"),
            "{name} must not emit noalias: {}",
            fn_line(name)
        );
    }
    // A read-only list already arrives by address. Neither a duplicate list
    // slot nor an ownership flag is needed. The literal is an immediate.
    let score = ir
        .split_once(fn_line("score"))
        .unwrap()
        .1
        .split_once("\n}")
        .unwrap()
        .0;
    assert!(!score.contains("alloca"), "{score}");
    assert!(score.contains("37"), "{score}");
    let bump = fn_line("bump_left");
    assert!(
        !bump.contains("ptr noalias %arg0") && bump.contains("ptr noalias %arg1"),
        "regional receiver must omit whole-object noalias while non-regional mut param keeps it: {bump}"
    );
    assert!(
        ir.lines()
            .any(|l| l.contains("alloca [") && l.ends_with(", align 16")),
        "SIMD stack alloca should align to 16 bytes"
    );
}

#[test]
fn cgu_cache_reuses_unchanged_module_objects_across_body_edits() {
    let directory = temp();
    let root = directory.path();
    write(root, "vero.toml", "[package]\nname='cgu'\nentry='src'\n");
    write(
        root,
        "src/alpha/lib.vro",
        "pub fn left() -> int { return 10 }\n",
    );
    write(
        root,
        "src/beta/lib.vro",
        "pub fn right() -> int { return 20 }\n",
    );
    write(
        root,
        "src/main.vro",
        "import .alpha.left\nimport .beta.right\nfn main() {\n    print(left() + right())?\n}\n",
    );
    let mut cmd = vero(root, &["build", "--opt", "0"]);
    cmd.env("VERO_TIMINGS", "1");
    let first = output(&mut cmd);
    assert!(first.status.success(), "{first:?}");
    let run1 = output(&mut Command::new(root.join("build/bin/cgu")));
    assert!(run1.status.success(), "{run1:?}");
    assert_eq!(run1.stdout, b"30\n");

    let cgu_dir = root.join(".vero-cache/v1/cgu");
    let initial_objs: Vec<_> = fs::read_dir(&cgu_dir)
        .expect("cgu object cache directory created")
        .flatten()
        .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("o"))
        .collect();
    assert!(
        initial_objs.len() >= 4,
        "expected per-module + glue CGU objects, found {}",
        initial_objs.len()
    );

    // Edit only src/beta/lib.vro; alpha, main, and glue CGUs must hit the `.o` cache.
    write(
        root,
        "src/beta/lib.vro",
        "pub fn right() -> int { return 25 }\n",
    );
    let mut cmd2 = vero(root, &["build", "--opt", "0"]);
    cmd2.env("VERO_TIMINGS", "1");
    let second = output(&mut cmd2);
    assert!(second.status.success(), "{second:?}");
    let stderr = String::from_utf8_lossy(&second.stderr);
    assert!(
        stderr.contains("1 misses"),
        "expected exactly 1 CGU cache miss on single-module body edit, got:\n{stderr}"
    );
    let run2 = output(&mut Command::new(root.join("build/bin/cgu")));
    assert!(run2.status.success(), "{run2:?}");
    assert_eq!(run2.stdout, b"35\n");
}
