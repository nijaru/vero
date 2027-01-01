use std::{fs, process::Command};
use vero::util::TempDir;

#[test]
fn unread_initial_values_are_advisory_and_cleanup_is_not_a_read() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let source = r#"
@must_use
struct Token { n: int }
impl Drop for Token { fn drop(mut self) {} }
@must_use
fn request() -> int { return 7 }
fn discard[T](take x: T) {}
fn forward() -> Result[int, ParseIntError] {
    let pending = int.parse("0")
    return pending
}
fn example(flag: bool) -> ! ParseIntError {
    let ignored = int.parse("1")
    let stored = int.parse("2")
    stored?
    let one_branch = int.parse("3")
    if flag { let _ = one_branch? }
    var conditional = int.parse("3")
    if flag { conditional = int.parse("4") }
    conditional?
    let forwarded = int.parse("4")
    discard(take forwarded)
    let discarded = int.parse("5")
    let _ = discarded
    var replaced = int.parse("6")
    replaced = int.parse("7")
    replaced?
    let number = request()
    let _ = request()
    let _ = int.parse("8") catch _ => 0
    let held = Token { n: 1 }
    let deferred = Token { n: 2 }
    defer { assert(deferred.n == 2) }
    let captured = int.parse("9")
    let read = || { let _ = captured }
    read()
}
fn main() {}
"#;
    fs::write(dir.path().join("main.vro"), source).unwrap();
    let check = |flags: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(dir.path())
            .env_remove("VERO_NO_CACHE")
            .args(["check", "main.vro", "--message-format", "json"])
            .args(flags)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stderr).unwrap()
    };
    let cold = check(&[]);
    assert_eq!(cold, check(&[]));
    assert_eq!(cold, check(&["--no-cache"]));
    let warnings: Vec<serde_json::Value> = cold
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(warnings.len(), 4, "{cold}");
    for (warning, (binding, producer)) in warnings.iter().zip([
        ("ignored", r#"int.parse("1")"#),
        ("replaced", r#"int.parse("6")"#),
        ("number", "request()"),
        ("held", "Token { n: 1 }"),
    ]) {
        let excerpt = |span: &serde_json::Value| {
            &source[span["byte_start"].as_u64().unwrap() as usize
                ..span["byte_end"].as_u64().unwrap() as usize]
        };
        assert_eq!(warning["class"], "warning");
        assert_eq!(warning["code"], "V1012");
        assert_eq!(excerpt(&warning["primary"]), binding);
        assert_eq!(excerpt(&warning["related"][0]), producer);
        assert!(warning["hint"].as_str().unwrap().contains("destruction"));
    }
}

#[test]
fn must_use_follows_the_declaration_across_modules() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname='ack'\nentry='src'\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("src/api")).unwrap();
    fs::write(
        root.join("src/api/lib.vro"),
        r#"
@must_use
pub struct Ticket { pub id: int }
@must_use
pub enum Status { Done }
pub struct Job {}
pub trait Inspect {
    @must_use
    fn score(self) -> int
}
impl Inspect for Job { fn score(self) { return 9 } }
impl Job {
    @must_use
    pub fn code(self) -> int { return 123 }
}
@must_use
pub fn request() -> int { return 7 }
"#,
    )
    .unwrap();
    let check = |body: &str| {
        fs::write(
            root.join("src/main.vro"),
            format!(
                r#"import std.fs
import .api.{{Ticket, Status, Job, Inspect, request}}
fn main() -> ! ParseIntError {{
    {body}
    assert(true)
}}
"#
            ),
        )
        .unwrap();
        Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(root)
            .args(["check", "--manifest", "vero.toml"])
            .output()
            .unwrap()
    };
    for expression in [
        r#"fs.write("ignored", "data")"#,
        r#"int.parse("42")"#,
        "request()",
        "Job {}.code()",
        "Job {}.score()",
        "Ticket { id: 7 }",
        "Status.Done",
    ] {
        let rejected = check(expression);
        let err = String::from_utf8_lossy(&rejected.stderr);
        assert!(
            !rejected.status.success()
                && err.contains("must be used")
                && err.contains(expression)
                && err.contains("let _ ="),
            "{expression}: {err}"
        );
        let accepted = check(&format!("let _ = {expression}"));
        assert!(
            accepted.status.success(),
            "{}",
            String::from_utf8_lossy(&accepted.stderr)
        );
    }
    for (expr, propagates) in [
        (r#"int.parse("42")"#, true),
        (r#"fs.write("ignored", "data")"#, false),
    ] {
        let rejected = check(expr);
        let err = String::from_utf8_lossy(&rejected.stderr);
        assert!(err.contains("handle it with `catch` or `match`"), "{err}");
        assert_eq!(err.contains("propagate with `?`"), propagates, "{err}");
    }
    for tail in ["request()", "int.parse(\"42\")"] {
        let rejected = check(&format!("if true {{ {tail} }}"));
        let err = String::from_utf8_lossy(&rejected.stderr);
        assert!(
            !rejected.status.success() && err.contains("must be used") && err.contains(tail),
            "{err}"
        );
    }
    let accepted = check(
        r#"int.parse("42")?
    int.parse("42") catch _ => 0
    match int.parse("42") { Ok(n) => assert(n == 42), Err(_) => assert(false) }"#,
    );
    assert!(
        accepted.status.success(),
        "{}",
        String::from_utf8_lossy(&accepted.stderr)
    );
}
