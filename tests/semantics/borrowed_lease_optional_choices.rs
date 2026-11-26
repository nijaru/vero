use crate::support;

use std::process::Command;
use support::{Directory, expect};

const CHOOSER: &str = r#"
pub fn choose[T](keep:bool,left:T,first:bool,right:T,left_first:bool)->Result[T,i64]{
    if keep{Ok(if first{left}else{right})}else{
        if left_first{let _=left;let _=right}else{let _=right;let _=left}
        Err(0)
    }
}
pub fn relay[T](keep:bool,left:T,first:bool,right:T,left_first:bool)->Result[T,i64]{choose(keep,left,first,right,left_first)}
pub fn reverse[T](keep:bool,first:bool,left:T,right:T)->Result[i64,T]{
    match choose(keep,left,first,right,false){Ok(value)=>{Err(value)},Err(code)=>{Ok(code)}}
}
pub enum Maybe[T]{Kept(T),Empty}
impl[T] Drop for Maybe[T]{fn drop(self:mut Maybe[T])->void{let _=print_i64(707)}}
pub fn nominal[T](keep:bool,left:T,first:bool,right:T,left_first:bool)->Maybe[T]{
    match choose(keep,left,first,right,left_first){Ok(value)=>{Maybe.Kept(value)},Err(_)=>{Maybe.Empty}}
}
"#;

fn resources() -> Directory {
    let directory = Directory::new();
    directory.write(
        "pool.vro",
        include_str!("../../examples/resources/pool.vro"),
    );
    directory.write("chooser.vro", CHOOSER);
    directory
}

#[test]
fn optional_two_input_choices_retain_receiver_loans_and_published_backings() {
    let program = |inside, after| {
        format!(
            r#"{}
{CHOOSER}
fn exercise(first:bool)->Result[i64,IoError]{{
    var x=7;var y=9
    {{
        var a=Pool.new(mut x);var b=Pool.new(mut y)
        {{
            let left=match a.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(1)}}}}
            let right=match b.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(2)}}}}
            let result=relay(false,left,first,right,true)
            {inside}
        }}
        {after}
        {{let lease=match a.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(3)}}}};print_i64(deref deref lease.get())?}}
        {{let lease=match b.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(4)}}}};print_i64(deref deref lease.get())?}}
    }}
    Ok(0)
}}
fn main()->Result[i64,IoError]{{exercise(true)}}
"#,
            include_str!("../../examples/resources/pool.vro")
        )
    };
    vero::check_source(&program("", "")).expect("the complete two-input optional cleanup is valid");
    for (inside, after, access) in [
        ("let _=a.checkout()", "", "a.checkout"),
        ("let _=b.checkout()", "", "b.checkout"),
        ("", "x=21", "x"),
        ("", "y=23", "y"),
    ] {
        let source = program(inside, after);
        let operation = if inside.is_empty() { after } else { inside };
        let start = source.rfind(operation).unwrap() + operation.find(access).unwrap();
        let error = vero::check_source(&source)
            .err()
            .expect("literal false cannot select a fate or release a published backing");
        assert_eq!(error.code, "B002", "{error:?}");
        assert_eq!(error.span.start, start, "{error:?}");
        assert_eq!(error.span.end, start + access.len(), "{error:?}");
    }
}

#[test]
fn both_originals_require_readiness_and_external_shared_copies_survive() {
    let observed = |before: &str, after: &str| {
        format!(
            r#"
{CHOOSER}
struct Observe[origin a]{{p:mut[a] i64}}
impl[origin a] Drop for Observe[origin a]{{fn drop(self:mut Observe[origin a])->void{{let _=print_i64(deref self.p)}}}}
fn main()->i64{{
    var x=7;var y=9
    let left=Observe{{p:mut x}};let right=Observe{{p:mut y}}
    {before}
    let _=choose(false,left,true,right,true)
    {after}
    0
}}
"#
        )
    };
    vero::check_source(&observed("", "")).expect("both unsuspended originals can be disposed");
    for original in ["left", "right"] {
        let source = observed(
            &format!("let child=ref deref {original}.p"),
            "let _=print_i64(deref child)",
        );
        let error = vero::check_source(&source)
            .err()
            .expect("an absent-result helper must acquire both complete observing originals");
        assert_eq!(error.code, "B002", "{error:?}");
        let call = "choose(false,left,true,right,true)";
        let start = source.rfind(call).unwrap() + call.find(original).unwrap();
        assert_eq!(error.span.start, start, "{error:?}");
        assert_eq!(error.span.end, start + original.len(), "{error:?}");
    }
    let copied = |mutation| {
        format!(
            "{CHOOSER}\nfn main()->i64{{var x=7;var y=9;let left=ref x;let right=ref y;let _=choose(false,left,true,right,true);{mutation};deref left+deref right}}"
        )
    };
    vero::check_source(&copied("")).expect("disposing acquired copies preserves their originals");
    for mutation in ["x=11", "y=13"] {
        let source = copied(mutation);
        let error = vero::check_source(&source)
            .err()
            .expect("discarding both acquired copies cannot expire either external shared loan");
        assert_eq!(error.code, "B002", "{error:?}");
        let start = source.rfind(mutation).unwrap();
        assert_eq!(error.span.start, start, "{error:?}");
        assert_eq!(error.span.end, start + 1, "{error:?}");
    }
}

#[test]
fn imported_choices_preserve_swapped_payloads_and_both_complete_disposal_orders() {
    let directory = resources();
    let binary = directory.build(
        include_str!("../fixtures/borrowed_lease_optional_choices/imported_choices_preserve_swapped_payloads_and_both_complete_disposal_orders.vro"),
        "optional-two-input-orders",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"202\n9\n101\n11\n303\n9\n7\n11\n27\n101\n9\n303\n202\n0\n7\n9\n11\n27\n101\n202\n0\n9\n7\n11\n27\n202\n101\n0\n7\n9\n11\n27\n",
        b"",
    );
}

#[test]
fn nominal_optional_choice_disposes_whole_lists_and_runs_its_own_hook_once() {
    let directory = resources();
    let binary = directory.build(
        include_str!("../fixtures/borrowed_lease_optional_choices/nominal_optional_choice_disposes_whole_lists_and_runs_its_own_hook_once.vro"),
        "optional-two-whole-lists",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n707\n7\n9\n11\n13\n40\n11\n13\n707\n7\n9\n11\n13\n40\n7\n9\n11\n13\n707\n7\n9\n11\n13\n40\n",
        b"",
    );
}

#[test]
fn optional_choices_do_not_infer_outer_absence_from_copy_or_empty_originals() {
    let directory = resources();
    let binary = directory.build(
        include_str!("../fixtures/borrowed_lease_optional_choices/optional_choices_do_not_infer_outer_absence_from_copy_or_empty_originals.vro"),
        "optional-two-empty-originals",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n5\n0\n0\n13\n707\n",
        b"",
    );
}
