use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn selected_heads_dispose_residue_but_keep_support_through_the_expression() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/match_temporaries/selected_heads_finish_before_bodies_without_dropping_outer_or_named_owners.vro"),
        "match-head-order",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"11\n10\n24\n22\n20\n31\n30\n41\n40\n60\n63\n61\n72\n1000\n70\n71\n80\n9\n90\n91\n110\n6\n120\n10\n130\n91\n142\n141\n140\n101\n102\n",
        b"",
    );
}

#[test]
fn independent_copies_survive_head_cleanup_and_cleanup_does_not_reselect() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/match_temporaries/independent_copies_survive_head_cleanup_and_cleanup_does_not_reselect.vro"),
        "match-head-copies",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"8\n200\n", b"");
}

#[test]
fn match_support_expires_at_the_surrounding_expression() {
    let source = "struct Pair{left:i64};fn f()->i64{let value=match (ref Pair{left:1}){Pair{left}=>left};deref value}";
    let error = check_source(source)
        .err()
        .expect("temporary escaped initializer");
    assert!(matches!(error.code, "B002" | "B003"), "{error:?}");
}

#[test]
fn borrowed_match_result_reaches_an_immediate_consumer_before_support_drops() {
    let source = r#"
struct Guard[origin a] { count: mut[a] i64, value: i64 }
impl[origin a] Drop for Guard[origin a] {
    fn drop(self: mut Guard[origin a]) { deref self.count = deref self.count + 1 }
}
impl[origin a] Guard[origin a] {
    fn peek(self: ref Guard[origin a]) -> Option[ref i64] { Some(ref self.value) }
}
fn read(value: ref i64) -> i64 { deref value }
fn main() -> Result[i64, IoError] {
    var count: i64 = 0
    let result = read(match (Guard { count: mut count, value: 7 }).peek() {
        Some(view) => view,
        .None => { return Ok(1) }
    })
    print_i64(result)?
    print_i64(count)?
    Ok(0)
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "match-support");
    expect(&Command::new(binary).output().unwrap(), 0, b"7\n1\n", b"");
    let conflict = source.replace("Some(view) => view,", "Some(_) => ref count,");
    assert_eq!(check_source(&conflict).err().unwrap().code, "B002");
}
