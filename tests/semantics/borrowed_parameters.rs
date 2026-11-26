use crate::rejected_at;
use crate::support::{Directory, expect};
use std::process::Command;

#[test]
fn target_parameters_share_the_reference_abi_and_preserve_replacement_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/borrowed_parameters.vro"),
        "borrowed-parameters",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"90\n1\n90\n2\n3\n",
        b"",
    );
}

#[test]
fn target_parameters_do_not_expose_the_hidden_slot_or_erase_loans() {
    for (source, code, message, operation) in [
        (
            "fn invalid(ref value: i64) { value = 3 }",
            "B004",
            "modification requires",
            "value = 3",
        ),
        (
            "fn invalid(mut value: Bytes) -> Bytes { value }",
            "B001",
            "cannot extract ownership from borrowed storage",
            "value }",
        ),
        (
            "fn invalid(ref slot: mut i64) { deref slot = 3 }",
            "B004",
            "modification requires",
            "deref slot = 3",
        ),
        (
            "fn invalid(mut value: int) { let child = mut value; value = 4; deref child = 2 }",
            "B002",
            "live loan",
            "value = 4",
        ),
        (
            "fn relay(ref x: int) -> ref int { ref x }; fn escape() -> ref[static] int { relay(42) }",
            "B003",
            "does not outlive",
            "relay(42)",
        ),
        (
            "fn invalid(mut value: int) -> mut int { value }",
            "T001",
            "found int",
            "value }",
        ),
    ] {
        rejected_at(source, code, message, operation);
    }
}

#[test]
fn formatter_preserves_the_side_of_the_colon_that_has_the_access_prefix() {
    let formatted = vero::format_source(
        "fn lend[origin a](mut[a]   value: int)->mut[a] int {mut value}\n\
         fn forward[origin a](value:mut[a]int)->mut[a]int{value}",
    )
    .unwrap();
    assert!(formatted.contains("(mut[a] value: int)"), "{formatted}");
    assert!(formatted.contains("(value: mut[a] int)"), "{formatted}");
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    vero::check_source(&formatted).unwrap();
}
