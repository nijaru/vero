use crate::{
    rejected_at,
    support::{Directory, expect},
};
use std::process::Command;

#[test]
fn omitted_results_and_void_are_ordinary_across_imports_calls_and_cleanup() {
    let directory = Directory::new();
    directory.write("helpers.vro", include_str!("../fixtures/void/helpers.vro"));
    let source = directory.write("main.vro", include_str!("../fixtures/void/main.vro"));
    let binary = directory.build_file(&source, "void");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n11\n12\n4\n",
        b"",
    );
}

#[test]
fn omitted_results_are_fixed_before_bodies_and_callers_are_checked() {
    for (source, operation) in [
        ("fn action(){let value:i64=1;value}", ";value}"),
        ("fn action(){let value:i64=1;return value}", "return value"),
        ("fn action(){};fn caller()->i64{action()}", "{action()}"),
        (
            "fn action(){};fn caller(){let f:fnptr()->i64=action;let _=f}",
            "=action",
        ),
    ] {
        rejected_at(source, "T001", "void", operation);
    }
    rejected_at("fn action()->never{()}", "T001", "void", "()}");
}

#[test]
fn void_and_empty_tuple_have_one_identity_not_a_no_argument_exception() {
    vero::check_source("type Unit=();fn empty(){};fn echo(value:void)->Unit{value};fn caller(){let f:fnptr(Unit)->()=echo;f(empty());let _:void=()}").unwrap();
    for (source, operation) in [
        (
            "fn target(value:void){};fn caller(){target()}",
            "{target()}",
        ),
        ("fn target(){};fn caller(){target(())}", "target(())"),
    ] {
        rejected_at(source, "T001", "argument", operation);
    }
    rejected_at("fn action()->Unit{}", "N002", "unknown", "Unit");
    let error = vero::check_source("struct void{};fn caller(){}")
        .err()
        .expect("rejected source");
    assert_eq!(error.code, "N001");
    assert!(error.message.contains("reserved"), "{error:?}");
}
