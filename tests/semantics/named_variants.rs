use crate::support::{Directory, expect};
use std::process::Command;
use vero::check_source;

const CLEANUP: &str = include_str!("../fixtures/named_variants/cleanup.vro");

#[test]
fn named_initializers_evaluate_in_written_order_and_omitted_fields_drop_in_declaration_order() {
    let directory = Directory::new();
    let binary = directory.build(CLEANUP, "named-cleanup");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"21\n1\n2\nAAB",
        b"",
    );

    let early = CLEANUP.replace(
        "print_view(data)?\n    input.push(66).unwrap()",
        "input.push(66).unwrap()\n    print_view(data)?",
    );
    assert_ne!(early, CLEANUP);
    let error = check_source(&early).err().expect("live extracted backing");
    assert_eq!(error.code, "B002", "{error:?}");
    assert!(
        error.message.contains("conflicting storage access"),
        "{error:?}"
    );
    assert_eq!(
        &early[error.span.start..error.span.end],
        "input.push",
        "{error:?}"
    );
    assert_eq!(error.span.start, early.find("input.push(66)").unwrap());
}

#[test]
fn propagation_disposes_only_prepared_fields_before_a_tag_exists() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/named_variants/cancellation.vro"),
        "named-cancellation",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"3\n7\n4\n5\n",
        b"",
    );
}

#[test]
fn imported_alias_named_patterns_use_reference_adjustment_and_retry_the_actual_variant() {
    let directory = Directory::new();
    directory.write(
        "packet.vro",
        include_str!("../fixtures/named_variants/packet.vro"),
    );
    let source = directory.write(
        "main.vro",
        include_str!("../fixtures/named_variants/selection.vro"),
    );
    let binary = directory.build_file(&source, "named-selection");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"12\n8\n2\n8\n0\n",
        b"",
    );
}

#[test]
fn named_syntax_waits_for_independent_nominal_context() {
    let data = "@derive(Copy) enum Data { Pair { left: bool, right: int }, Unit }";
    for body in [
        "let value = .Pair { left: true, right: 1 }; let result = match value { .Pair { right, .. } => right, .Unit => 0 }; let _: Data = value; result",
        "let value = .Pair { left: true, right: 1 }; match value { Data.Pair { right, .. } => right, .Unit => 0 }",
    ] {
        let source = format!("{data}\nfn read() -> int {{ {body} }}");
        check_source(&source).unwrap_or_else(|error| panic!("{source}: {error:?}"));
    }
}

#[test]
fn named_patterns_and_expressions_do_not_select_other_forms_or_infer_an_enum_name() {
    let variants = "enum Data { Pair { left: bool, right: int }, Unit, Pos(int) };";
    for (source, code, message) in [
        (
            "enum Duplicate { Pair { left: bool, left: bool } }",
            "N001",
            "duplicate",
        ),
        (
            "fn f() -> Data { .Pair { left: true } }",
            "T001",
            "missing fields: right",
        ),
        (
            "fn f() -> Data { .Pair { left: true, right: 1, other: 2 } }",
            "N002",
            "unknown variant field other",
        ),
        (
            "fn f() -> Data { .Pair { left: true, left: false, right: 1 } }",
            "N001",
            "duplicate field initializer",
        ),
        (
            "fn f() -> Data { Data.Pair((true, 1)) }",
            "T001",
            "brace-delimited fields",
        ),
        (
            "fn f() -> Data { Data.Pos { value: 1 } }",
            "T001",
            "no named fields",
        ),
        (
            "fn f() { let item = .Pair { left: true, right: 1 } }",
            "T001",
            "contextual",
        ),
        (
            "fn f(v: Data) { match v { .Pair((_, _)) => {}, _ => {} } }",
            "T001",
            "brace-delimited fields",
        ),
        (
            "fn f(v: Data) { match v { .Pair { right } => {}, _ => {} } }",
            "T001",
            "every field",
        ),
        (
            "fn f(v: Data) { match v { .Pair { left: true, .. } => {}, .Unit => {}, .Pos(_) => {} } }",
            "T004",
            "every case",
        ),
    ] {
        let error = check_source(&format!("{variants}\n{source}"))
            .err()
            .expect(source);
        assert_eq!(error.code, code, "{source}: {error:?}");
        assert!(error.message.contains(message), "{source}: {error:?}");
    }
}
