use crate::support::{Directory, expect};
use std::process::Command;

const SOURCE: &str = include_str!("../fixtures/list_clear.vro");

#[test]
fn list_clear_destroys_actual_members_before_backing_reuse() {
    let directory = Directory::new();
    let binary = directory.build(SOURCE, "list-clear");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n2\n3\n4\n5\n",
        b"",
    );
}

#[test]
fn list_clear_requires_exclusivity_and_does_not_release_extracted_owners() {
    let borrowed = r#"
fn main() {
    var work = List[int].new()
    work.push(1)
    let view = work.view()
    work.clear()
    assert(view[0] == 1)
}
"#;
    crate::rejected_at(borrowed, "B002", "live loan", "work.clear()");

    let extracted = SOURCE.replace(
        "    drop(last)\n    assert(first == 15)",
        "    work.clear()\n    first = 100\n    drop(last)",
    );
    assert_ne!(SOURCE, extracted);
    crate::rejected_at(&extracted, "B002", "live loan", "first = 100");
}

#[test]
fn a_saved_append_does_not_repopulate_a_cleared_list() {
    let source = r#"
fn main() {
    var first: int = 1
    var incoming: int = 2
    var later: int = 3
    var items = List[_].new()
    items.push(mut first)
    let saved = items.try_push(mut incoming)
    items.clear()
    first = 10
    items.push(mut later)
    match saved {
        Ok(()) => { incoming = 20 },
        Err(refused) => { deref refused.item = 20 },
    }
    assert(items.len() == 1)
    let actual = items.pop().unwrap()
    deref actual = 30
    assert(first == 10 and incoming == 20 and later == 30)
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "clear-saved-append");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");

    let invalid = source.replace("Err(refused) => {", "Err(refused) => { incoming = 200;");
    crate::rejected_at(&invalid, "B002", "live loan", "incoming = 200");
}
