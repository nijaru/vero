use crate::support::{Directory, expect};
use std::process::Command;
use vero::check_source;

const DEBUG_ROW: &str = include_str!("../../examples/basics/debug_row.vro");
const REFUSAL: &str = include_str!("../fixtures/traits/generic_debug_refusal.vro");

fn run(source: &str, stdout: &[u8]) {
    let directory = Directory::new();
    let binary = directory.build(source, "generic-trait-method");
    expect(&Command::new(binary).output().unwrap(), 0, stdout, b"");
}

#[test]
fn concrete_trait_calls_keep_implementation_and_method_binders_distinct() {
    run(
        r#"
pub trait WithSource {
    fn attach[T](self: ref Self, payload: T, line: int = 1) -> (int, T, int)
}

pub struct Source[Tag] { id: int, tag: Tag }

impl [Tag] WithSource for Source[Tag] {
    fn attach(self, payload, line) { (self.id, payload, line) }
}

fn main() -> Result[void, IoError] {
    let log = Source {id: 7, tag: true}
    var owned = Bytes.new()
    owned.push(b'A').unwrap()
    let (id, item, line) = log.attach(owned)
    print_int(id)?
    print_int(line)?
    print_view(item.view())?;
    let (id, item, line) = WithSource.attach[int](ref log, 9, line: 10)
    print_int(id)?
    print_int(item)?
    print_int(line)
}
"#,
        b"7\n1\nA7\n9\n10\n",
    );
}

#[test]
fn an_inherited_generic_debug_method_can_use_a_closed_nominal_receiver() {
    run(DEBUG_ROW, b"Row { code: 13, bytes: 1 }\n");
    run(
        &DEBUG_ROW.replace(
            "row.debug(mut output)?",
            "Debug.debug(ref row, mut output)?",
        ),
        b"Row { code: 13, bytes: 1 }\n",
    );
    for (method, message) in [
        (
            "fn debug[W: Write](self, writer) where W: Copy {",
            "adds an input requirement",
        ),
        (
            "fn debug(self, writer) -> Result[void, IoError] {",
            "does not match the trait signature",
        ),
    ] {
        let source = DEBUG_ROW.replace("fn debug(self, writer) {", method);
        let error = check_source(&source)
            .err()
            .expect("trait contract mismatch");
        assert_eq!(error.code, "T001", "{error:?}");
        assert!(error.message.contains(message), "{error:?}");
    }
}

#[test]
fn generic_debug_preserves_the_sinks_projected_refusal_not_the_input() {
    run(REFUSAL, b"3\n4\nXYZ\nA\nAaBb");
    for (backing, byte) in [("a", 97), ("b", 98)] {
        let grow = format!("    {backing}.push({byte}).unwrap()\n");
        let source = REFUSAL.replace(&grow, "").replace(
            "    print_view(message)?",
            &format!("{grow}    print_view(message)?"),
        );
        let error = check_source(&source)
            .err()
            .expect("the returned refusal keeps its backing");
        assert_eq!(error.code, "B002", "{error:?}");
        assert!(error.message.contains("live loan"), "{error:?}");
    }
}
