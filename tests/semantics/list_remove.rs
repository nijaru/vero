use crate::support::{Directory, expect, trap};
use std::process::Command;

const OWNERS: &str = include_str!("../fixtures/list_remove.vro");

#[test]
fn indexed_removal_returns_the_actual_owner_and_keeps_the_right_peer_order() {
    let directory = Directory::new();
    let binary = directory.build(OWNERS, "list-remove");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"2\n1\n3\n4\n101\n202\n403\n401\n102\n203\n401\n202\n103\n",
        b"",
    );

    let retained = OWNERS.replace("    assert(b == 21)", "    c = 90");
    crate::rejected_at(&retained, "B002", "live loan", "c = 90");
}

#[test]
fn indexed_removal_cannot_invalidate_a_live_element_reference() {
    let source = r#"fn main() {
        var items = List[int].new()
        items.push(1)
        let held = items.get(0).unwrap()
        let _ = items.swap_remove(0)
        assert(deref held == 1)
    }"#;
    crate::rejected_at(source, "B002", "live loan", "items.swap_remove(0)");
}

#[test]
fn indexed_removal_traps_at_the_call_after_index_evaluation_without_unwinding() {
    for (method, index, element, setup) in [
        ("remove", "-1", "Token", "rows.push(Token {})"),
        ("swap_remove", "int.MAX", "Token", "rows.push(Token {})"),
        ("remove", "0", "never", ""),
    ] {
        let operation = format!("rows.{method}({{print_i64(1).unwrap();{index}}})");
        let source = format!(
            "struct Token{{}}; impl Drop for Token{{fn drop(self:mut Self){{print_i64(99).unwrap()}}}}
            fn main(){{var rows=List[{element}].new();{setup};let _ = {operation}}}"
        );
        let directory = Directory::new();
        let file = directory.write("bounds.vro", source);
        let binary = directory.build_file(&file, "remove-bounds");
        expect(
            &Command::new(binary).output().unwrap(),
            70,
            b"1\n",
            trap::message(&file, &operation, "index out of bounds").as_bytes(),
        );
    }
}
