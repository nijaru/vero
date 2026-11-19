use crate::support;

use std::process::Command;
use support::{Directory, expect};

const CHOOSER: &str = r#"
pub fn choose[T](first:Bool,left:T,right:T)->T{if first{left}else{right}}
pub fn relay[T](first:Bool,left:T,right:T)->T{choose(first,left,right)}
"#;

#[test]
fn choices_keep_survivor_receiver_loans_and_disposed_payload_backings() {
    let program = |inside, after| {
        format!(
            r#"{}
{CHOOSER}
fn exercise(keep:Bool)->Result[I64,IoError]{{
    var x=7;var y=9
    {{
        var first=Pool.new(&mut x);var second=Pool.new(&mut y)
        {{
            let left=match first.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(1)}}}}
            let right=match second.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(2)}}}}
            let selected=relay(keep,left,right)
            {inside}
        }}
        {after}
        {{let lease=match first.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(3)}}}};print_i64(deref deref lease.get())?}}
        {{let lease=match second.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(4)}}}};print_i64(deref deref lease.get())?}}
    }}
    Ok(0)
}}
fn main()->Result[I64,IoError]{{exercise(false)}}
"#,
            include_str!("../../examples/resources/pool.vro")
        )
    };
    vero::check_source(&program("", "")).expect("the complete choice and cleanup prefix is valid");
    for (inside, after, access) in [
        ("let _=first.checkout()", "", "first.checkout"),
        ("let _=second.checkout()", "", "second.checkout"),
        ("", "x=21", "x"),
        ("", "y=23", "y"),
    ] {
        let source = program(inside, after);
        let operation = if inside.is_empty() { after } else { inside };
        let start = source.rfind(operation).unwrap() + operation.find(access).unwrap();
        let error = vero::check_source(&source)
            .err()
            .expect("a choice cannot end a survivor's loan or a published backing loan");
        assert_eq!(error.code, "B002", "{error:?}");
        assert_eq!(error.span.start, start, "{error:?}");
        assert_eq!(error.span.end, start + access.len(), "{error:?}");
    }
}

#[test]
fn generic_choices_preserve_survivors_and_dispose_complements_through_repeated_calls() {
    let directory = Directory::new();
    directory.write(
        "pool.vro",
        include_str!("../../examples/resources/pool.vro"),
    );
    directory.write("chooser.vro", CHOOSER);
    let binary = directory.build(
        include_str!("../fixtures/borrowed_lease_choices/generic_choices_preserve_survivors_and_dispose_complements_through_repeated_calls.vro"),
        "borrowed-lease-choices",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n11\n7\n9\n11\n27\n7\n7\n9\n7\n11\n27\n",
        b"",
    );
}

#[test]
fn whole_value_choice_can_dispose_one_owned_collection_and_return_the_other() {
    let directory = Directory::new();
    directory.write(
        "pool.vro",
        include_str!("../../examples/resources/pool.vro"),
    );
    directory.write("chooser.vro", CHOOSER);
    let binary = directory.build(
        include_str!("../fixtures/borrowed_lease_choices/whole_value_choice_can_dispose_one_owned_collection_and_return_the_other.vro"),
        "borrowed-collection-choice",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n7\n9\n11\n13\n40\n11\n13\n7\n9\n11\n13\n40\n",
        b"",
    );
}
