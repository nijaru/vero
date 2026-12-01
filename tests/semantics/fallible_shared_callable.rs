use crate::support::{Directory, expect};
use std::process::Command;
use vero::check_source;

#[test]
fn a_refusal_retains_its_owner_and_stops_later_invocations() {
    let directory = Directory::new();
    let source = include_str!("../fixtures/function_values/fallible_shared.vro");
    let binary = directory.build(source, "fallible-shared");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"66\n33\n33\n99\n33\n33\n99\n66\n66\n",
        b"",
    );

    let early = source.replace(
        "    drop(error)\n    let named",
        "    drop(error)\n    assert(message.at(10) == b'r')\n    let named",
    );
    assert_ne!(early, source);
    let error = check_source(&early)
        .err()
        .expect("refusal still owns its backing");
    assert_eq!(error.code, "B002", "{error:?}");
}

#[test]
fn public_callback_bounds_cannot_expose_a_private_error() {
    let source = "struct Hidden {}; pub fn reject[F: fn(i64) -> Result[bool, Hidden]](f: ref F) -> bool { true }";
    let error = check_source(source).err().expect("private result type");
    assert_eq!(error.code, "N003", "{error:?}");
    assert!(
        error
            .message
            .contains("public contract names private type Hidden"),
        "{error:?}"
    );
}

#[test]
fn borrowed_and_opaque_errors_need_an_additional_supply_contract() {
    for source in [
        r#"
struct Refusal[origin backing] { message: ByteView[origin backing] }
fn invoke[origin message, F](rule: ref F, bytes: ref Slice[u8]) -> Result[bool, Refusal[origin message]]
where F: fn(ref Slice[u8]) -> Result[bool, Refusal[origin message]] {
    rule(bytes)
}
"#,
        r#"
fn invoke[F, E](rule: ref F, bytes: ref Slice[u8]) -> Result[bool, E]
where F: fn(ref Slice[u8]) -> Result[bool, E] {
    rule(bytes)
}
"#,
    ] {
        let error = check_source(source)
            .err()
            .expect("unqualified callback result");
        assert_eq!(error.code, "T010", "{error:?}");
        assert!(
            error.message.contains("closed error without loans"),
            "{error:?}"
        );
    }
}
