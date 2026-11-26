use crate::support;

use std::process::Command;
use support::{Directory, expect};

const CHOOSER: &str = r#"
pub fn choose[T](keep:bool,left:Result[T,i64],first:bool,right:Result[T,i64],left_first:bool)->Result[T,i64]{
    if keep{if first{left}else{right}}else{
        if left_first{let _=left;let _=right}else{let _=right;let _=left}
        Err(0)
    }
}
pub fn relay[T](keep:bool,left:Result[T,i64],first:bool,right:Result[T,i64],left_first:bool)->Result[T,i64]{choose(keep,left,first,right,left_first)}
pub fn reverse[T](keep:bool,left:Result[i64,T],first:bool,right:Result[i64,T])->Result[i64,T]{
    if keep{if first{left}else{right}}else{Ok(0)}
}
pub enum Maybe[T]{Kept(T),Empty}
impl[T] Drop for Maybe[T]{fn drop(self:mut Maybe[T])->void{let _=print_i64(707)}}
pub fn nominal[T](swap_payloads:bool,keep:bool,var left:Maybe[T],first:bool,var right:Maybe[T],left_first:bool)->Maybe[T]{
    if swap_payloads{
        match mut left{Maybe.Kept(l)=>{match mut right{Maybe.Kept(r)=>{swap(l,r)},Maybe.Empty=>{}}},Maybe.Empty=>{}}
    }
    if keep{if first{left}else{right}}else{
        if left_first{let _=left;let _=right}else{let _=right;let _=left}
        Maybe.Empty
    }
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
fn optional_inputs_retain_possible_receivers_and_published_backings() {
    let program = |inside, after| {
        format!(
            r#"{}
{CHOOSER}
fn main()->Result[i64,IoError]{{
    var x=7;var y=9
    {{
        var a=Pool.new(mut x);var b=Pool.new(mut y)
        {{
            let left=match a.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(1)}}}}
            let right=match b.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(2)}}}}
            let result=relay(false,Ok(left),true,Ok(right),true)
            {inside}
        }}
        {after}
        {{let lease=match a.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(3)}}}};print_i64(deref deref lease.get())?}}
        {{let lease=match b.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(4)}}}};print_i64(deref deref lease.get())?}}
    }}
    Ok(0)
}}
"#,
            include_str!("../../examples/resources/pool.vro")
        )
    };
    vero::check_source(&program("", "")).expect("both optional originals receive complete cleanup");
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
            .expect("a literal false cannot choose an absent fate or release a published backing");
        assert_eq!(error.code, "B002", "{error:?}");
        assert_eq!(error.span.start, start, "{error:?}");
        assert_eq!(error.span.end, start + access.len(), "{error:?}");
    }
}

#[test]
fn optional_input_acquisition_and_outside_shared_copies_remain_checked() {
    let program = |before: &str, after: &str| {
        format!(
            r#"
{CHOOSER}
struct Observe[origin a]{{p:mut[a] i64}}
impl[origin a] Drop for Observe[origin a]{{fn drop(self:mut Observe[origin a])->void{{let _=print_i64(deref self.p)}}}}
fn main()->i64{{
    var x=7;var y=9
    let left:Result[Observe,i64]=Ok(Observe{{p:mut x}})
    let right:Result[Observe,i64]=Ok(Observe{{p:mut y}})
    {before}
    let _=choose(false,left,true,right,true)
    {after}
    0
}}
"#
        )
    };
    vero::check_source(&program("", "")).expect("ready optional observing owners can be acquired");
    for original in ["left", "right"] {
        let source = program(
            &format!(
                "let child=match ref {original}{{Ok(value)=>{{ref deref value.p}},Err(_)=>{{return 1}}}}"
            ),
            "let _=print_i64(deref child)",
        );
        let error = vero::check_source(&source)
            .err()
            .expect("both whole optional inputs must be ready, including a discarded input");
        let call = "choose(false,left,true,right,true)";
        let start = source.rfind(call).unwrap() + call.find(original).unwrap();
        assert_eq!(error.code, "B002", "{error:?}");
        assert_eq!(error.span.start, start, "{error:?}");
        assert_eq!(error.span.end, start + original.len(), "{error:?}");
    }
    let copied = |mutation| {
        format!(
            "{CHOOSER}\nfn main()->i64{{var x=7;var y=9;let left:Result[ref i64,i64]=Ok(ref x);let right:Result[ref i64,i64]=Ok(ref y);let _=choose(false,left,true,right,true);{mutation};match left{{Ok(l)=>{{match right{{Ok(r)=>{{deref l+deref r}},Err(_)=>{{1}}}}}},Err(_)=>{{2}}}}}}"
        )
    };
    vero::check_source(&copied(""))
        .expect("disposing copied sums preserves their outside originals");
    for mutation in ["x=11", "y=13"] {
        let source = copied(mutation);
        let error = vero::check_source(&source)
            .err()
            .expect("discarded input copies do not release outside shared descriptors");
        let start = source.rfind(mutation).unwrap();
        assert_eq!(error.code, "B002", "{error:?}");
        assert_eq!(error.span.start, start, "{error:?}");
        assert_eq!(error.span.end, start + 1, "{error:?}");
    }
}

#[test]
fn imported_optional_inputs_preserve_absent_entries_and_both_disposal_orders() {
    let directory = resources();
    let binary = directory.build(
        include_str!("../fixtures/borrowed_lease_optional_inputs/imported_optional_inputs_preserve_absent_entries_and_both_disposal_orders.vro"),
        "two-optional-inputs",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"202\n7\n101\n7\n9\n24\n101\n9\n202\n7\n9\n24\n101\n202\n0\n7\n9\n7\n9\n24\n202\n101\n0\n7\n9\n7\n9\n24\n202\n31\n7\n9\n7\n9\n24\n101\n37\n7\n9\n7\n9\n24\n31\n7\n9\n7\n9\n24\n0\n7\n9\n7\n9\n24\n",
        b"",
    );
}

#[test]
fn nominal_input_hooks_surround_whole_list_payload_cleanup() {
    let directory = resources();
    let binary = directory.build(
        include_str!("../fixtures/borrowed_lease_optional_inputs/nominal_input_hooks_surround_whole_list_payload_cleanup.vro"),
        "optional-input-list-hooks",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"707\n11\n13\n707\n7\n9\n11\n13\n40\n707\n11\n13\n707\n7\n9\n11\n13\n40\n707\n707\n7\n9\n11\n13\n707\n7\n9\n11\n13\n40\n",
        b"",
    );
}

#[test]
fn absent_sum_inputs_remain_distinct_from_empty_or_copy_payloads() {
    let directory = resources();
    let binary = directory.build(
        include_str!("../fixtures/borrowed_lease_optional_inputs/absent_sum_inputs_remain_distinct_from_empty_or_copy_payloads.vro"),
        "optional-input-empty-tags",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n37\n0\n5\n707\n0\n707\n",
        b"",
    );
}
