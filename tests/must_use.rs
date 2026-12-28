use std::{fs, process::Command};
use vero::util::TempDir;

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
