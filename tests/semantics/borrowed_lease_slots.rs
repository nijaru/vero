use crate::support;

use std::process::Command;
use support::{Directory, expect};

const RETAINER: &str = r#"
pub fn retain[T](keep:bool,slot:mut Result[T,i64])->void{if not keep{deref slot=Err(0)}}
pub fn relay[T](keep:bool,slot:mut Result[T,i64])->void{retain(keep,slot)}
pub fn reverse[T](keep:bool,slot:mut Result[i64,T])->void{if not keep{deref slot=Ok(0)}}
pub fn ignore[T](slot:mut Result[T,i64])->void{let moved=slot;let _=moved}
pub enum Maybe[T]{Kept(T),Empty}
impl[T] Drop for Maybe[T]{fn drop(self:mut Maybe[T])->void{let _=print_i64(101)}}
pub fn nominal[T](keep:bool,slot:mut Maybe[T])->void{if not keep{deref slot=Maybe.Empty}}
"#;

fn resources() -> Directory {
    let directory = Directory::new();
    directory.write(
        "pool.vro",
        include_str!("../../examples/resources/pool.vro"),
    );
    directory.write("retainer.vro", RETAINER);
    directory
}

#[test]
fn optional_slots_keep_receiver_loans_and_republished_backings() {
    let program = |inside, after| {
        format!(
            r#"{}
{RETAINER}
struct Pair[T]{{left:T,right:T}}
fn exercise()->Result[i64,IoError]{{
    var x=7;var y=9
    {{
        var first=Pool.new(mut x);var second=Pool.new(mut y)
        {{
            let left=match first.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(1)}}}}
            let right=match second.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(2)}}}}
            var slot:Result[Pair[Lease[mut i64]],i64]=Ok(Pair{{left:left,right:right}})
            ignore(mut slot);relay(false,mut slot)
            {inside}
        }}
        {after}
        {{let lease=match first.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(3)}}}};print_i64(deref deref lease.get())?}}
        {{let lease=match second.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(4)}}}};print_i64(deref deref lease.get())?}}
    }}
    Ok(0)
}}
fn main()->Result[i64,IoError]{{exercise()}}
"#,
            include_str!("../../examples/resources/pool.vro")
        )
    };
    vero::check_source(&program("", "")).expect("the complete slot and cleanup prefix is valid");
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
            .expect("void cannot release a possibly retained lease or a published backing");
        assert_eq!(error.code, "B002", "{error:?}");
        assert_eq!(error.span.start, start, "{error:?}");
        assert_eq!(error.span.end, start + access.len(), "{error:?}");
    }
}

#[test]
fn slot_calls_require_ready_payloads_and_preserve_external_shared_copies() {
    let observed = |before, after| {
        format!(
            r#"
{RETAINER}
struct Observe[origin a]{{p:mut[a] i64}}
impl[origin a] Drop for Observe[origin a]{{fn drop(self:mut Observe[origin a])->void{{let _=print_i64(deref self.p)}}}}
fn main()->i64{{
    var n=7
    var slot:Result[Observe,i64]=Ok(Observe{{p:mut n}})
    {before}
    retain(false,mut slot)
    {after}
    0
}}
"#
        )
    };
    vero::check_source(&observed("", "")).expect("an unsuspended observing payload is valid");
    let source = observed(
        "let child=match ref slot{Ok(value)=>{ref deref value.p},Err(_)=>{return 1}}",
        "let _=print_i64(deref child)",
    );
    let error = vero::check_source(&source)
        .err()
        .expect("a slot helper cannot acquire a suspended observing payload");
    assert_eq!(error.code, "B002", "{error:?}");
    let start = source.find("mut slot").unwrap();
    assert_eq!(error.span.start, start, "{error:?}");
    assert_eq!(error.span.end, start + "mut slot".len(), "{error:?}");

    let program = |mutation| {
        format!(
            "{RETAINER}\nfn main()->i64{{var n=7;let original=ref n;var slot:Result[ref i64,i64]=Ok(original);retain(false,mut slot);{mutation};deref original}}"
        )
    };
    vero::check_source(&program("")).expect("discarding a copied payload preserves its original");
    let source = program("n=9");
    let error = vero::check_source(&source)
        .err()
        .expect("discarding the slot's copy cannot expire an external shared loan");
    assert_eq!(error.code, "B002", "{error:?}");
    let start = source.rfind("n=9").unwrap();
    assert_eq!(error.span.start, start, "{error:?}");
    assert_eq!(error.span.end, start + 1, "{error:?}");
}

#[test]
fn imported_slot_helpers_preserve_swaps_repeated_calls_and_mirrored_payloads() {
    let directory = resources();
    let binary = directory.build(
        include_str!("../fixtures/borrowed_lease_slots/imported_slot_helpers_preserve_swaps_repeated_calls_and_mirrored_payloads.vro"),
        "optional-slot-pairs",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"9\n7\n9\n7\n202\n9\n7\n16\n7\n9\n202\n0\n7\n9\n16\n202\n0\n9\n7\n16\n",
        b"",
    );
}

#[test]
fn nominal_slot_hooks_precede_whole_collection_cleanup_and_empty_arm_reuse() {
    let directory = resources();
    let binary = directory.build(
        include_str!("../fixtures/borrowed_lease_slots/nominal_slot_hooks_precede_whole_collection_cleanup_and_empty_arm_reuse.vro"),
        "nominal-slot-list",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n101\n7\n9\n16\n101\n7\n9\n101\n7\n9\n16\n",
        b"",
    );
}

#[test]
fn optional_slots_distinguish_absent_entries_from_empty_inactive_and_copy_payloads() {
    let directory = resources();
    let binary = directory.build(
        include_str!("../fixtures/borrowed_lease_slots/optional_slots_distinguish_absent_entries_from_empty_inactive_and_copy_payloads.vro"),
        "optional-slot-empty-values",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n3\n0\n5\n0\n",
        b"",
    );
}
