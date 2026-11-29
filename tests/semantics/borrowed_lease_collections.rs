use crate::support;

use std::process::Command;
use support::{Directory, expect};

#[test]
fn legacy_collection_cleanup_returns_exclusive_borrowed_buffers_to_usable_pools() {
    let directory = Directory::new();
    directory.write(
        "pool.vro",
        include_str!("../../examples/resources/pool.vro"),
    );
    let binary = directory.build(
        include_str!("../fixtures/borrowed_lease_collections/legacy_borrowed_buffers.vro"),
        "borrowed-lease-collection",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"A\nA\nB\nAC\nBD\n",
        b"",
    );
}

#[test]
fn generic_disposal_preserves_conditional_scalar_and_member_publication() {
    let directory = Directory::new();
    directory.write(
        "pool.vro",
        include_str!("../../examples/resources/pool.vro"),
    );
    directory.write(
        "dispose.vro",
        r#"
pub fn clear[T](items:List[T])->void{}
pub fn finish[T](items:List[T])->void{clear(items)}
"#,
    );
    let binary = directory.build(
        include_str!("../fixtures/borrowed_lease_collections/generic_disposal_preserves_conditional_scalar_and_member_publication.vro"),
        "generic-lease-disposal",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n9\n7\n7\n9\n24\n",
        b"",
    );
}

#[test]
fn replacement_after_conditional_collection_cleanup_returns_each_old_owner_once() {
    let directory = Directory::new();
    directory.write(
        "pool.vro",
        include_str!("../../examples/resources/pool.vro"),
    );
    let binary = directory.build(
        include_str!("../fixtures/borrowed_lease_collections/replacement_after_conditional_collection_cleanup_returns_each_old_owner_once.vro"),
        "conditional-lease-replacement",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n11\n27\n7\n9\n11\n27\n",
        b"",
    );
}

#[test]
fn conditional_collection_cleanup_preserves_unmoved_scalar_loans() {
    let declarations = include_str!("../../examples/resources/pool.vro");
    let setup = r#"
var x=7;var y=9
var first=Pool.new(mut x);var second=Pool.new(mut y)
let left=match first.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(1)}}
let right=match second.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(2)}}
var items:List[Lease[mut i64]]=List[_].new()
if keep{items.try_push(right).unwrap();items.try_push(left).unwrap()}
let _=items
"#;
    let program = |operation| {
        format!(
            "{declarations}\nfn exercise(keep:bool)->Result[i64,IoError]{{\n{setup}\n{operation}\nOk(0)\n}}\nfn main()->Result[i64,IoError]{{exercise(false)}}"
        )
    };
    vero::check_source(&program("")).expect("the complete cleanup prefix is valid");
    for (operation, conflicting_use) in [
        ("let _=first.checkout()", "first.checkout"),
        ("let _=second.checkout()", "second.checkout"),
    ] {
        let source = program(operation);
        let error = vero::check_source(&source)
            .err()
            .expect("empty-member worlds still own their scalar leases until scope cleanup");
        assert_eq!(error.code, "B002", "{error:?}");
        assert_eq!(
            &source[error.span.start..error.span.end],
            conflicting_use,
            "{error:?}"
        );
    }
}

#[test]
fn generic_disposal_retains_published_backing_and_requires_ready_owners() {
    let declarations = format!(
        "{}\nfn dispose[T](items:List[T])->void{{}}",
        include_str!("../../examples/resources/pool.vro")
    );
    let setup = r#"
var a=Bytes.new();a.push(65).unwrap();var b=Bytes.new();b.push(66).unwrap()
var first=Pool.new(mut a);var second=Pool.new(mut b)
var items:List[Lease[mut Bytes]]=List[_].new()
let left=match first.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(1)}}
let right=match second.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(2)}}
items.try_push(left).unwrap();items.try_push(right).unwrap()
"#;
    for (operation, conflicting_use) in [
        (
            "dispose(items);a.push(67).unwrap();let _=first.checkout();Ok(0)",
            "a.push",
        ),
        (
            "let held=items[0].get().view();dispose(items);print_view(held)?;Ok(0)",
            "items",
        ),
    ] {
        let source =
            format!("{declarations}\nfn main()->Result[i64,IoError]{{\n{setup}\n{operation}\n}}");
        let error = vero::check_source(&source).err().expect(
            "complete disposal cannot release published backing or acquire a suspended owner",
        );
        assert_eq!(error.code, "B002", "{error:?}");
        assert_eq!(
            &source[error.span.start..error.span.end],
            conflicting_use,
            "{error:?}"
        );
    }
}

#[test]
fn imported_helpers_can_swap_payloads_forward_repeatedly_or_return_no_members() {
    let directory = Directory::new();
    directory.write(
        "pool.vro",
        include_str!("../../examples/resources/pool.vro"),
    );
    directory.write(
        "helpers.vro",
        include_str!("../fixtures/borrowed_lease_collections/imported_helpers_can_swap_payloads_forward_repeatedly_or_return_no_members.vro"),
    );
    let binary = directory.build(
        include_str!("../fixtures/borrowed_lease_collections/imported_helpers_can_swap_payloads_forward_repeatedly_or_return_no_members-2.vro"),
        "borrowed-lease-permutations",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n9\n7\n0\n7\n9\n0\n9\n7\n24\n",
        b"",
    );
}

#[test]
fn detached_long_child_is_independent_of_the_replaced_current_slot() {
    let source = r#"
fn detach[origin s,origin d](slot:mut[s] mut[d] i64,spare:mut[d] i64)->mut[d] i64{
    let old=replace(slot,spare)
    mut deref old
}
fn main()->Result[i64,IoError]{
    var x=7;var y=9
    {
        var slot=mut x
        {
            let child=detach(mut slot,mut y)
            print_i64(deref slot)?
            deref child=8;print_i64(deref child)?
        }
        print_i64(deref slot)?
    }
    print_i64(x+y)?;Ok(0)
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "detached-long-child");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"9\n8\n9\n17\n",
        b"",
    );
    let invalid = source.replace(
        "    mut deref old",
        "    let child=mut deref old\n    deref slot=old\n    child",
    );
    let error = vero::check_source(&invalid)
        .err()
        .expect("a suspended parent cannot be reinstalled");
    assert_eq!(error.code, "B002", "{error:?}");
    assert_eq!(
        &invalid[error.span.start..error.span.end],
        "old",
        "{error:?}"
    );
}

#[test]
fn collection_publication_and_long_results_preserve_real_retention() {
    let declarations = format!(
        "{}\n{}",
        include_str!("../../examples/resources/pool.vro"),
        "fn forward[origin p,origin d](items:List[Lease[origin p,mut[d] Bytes]])->List[Lease[origin p,mut[d] Bytes]]{items}"
    );
    let checkout = r#"
var items:List[Lease[mut Bytes]]=List[_].new()
let left=match first.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(1)}}
let right=match second.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(2)}}
items.try_push(left).unwrap();items.try_push(right).unwrap()
let forwarded=forward(items)
"#;
    let backing = format!(
        r#"{declarations}
fn main()->Result[i64,IoError]{{
    var a=Bytes.new();a.push(65).unwrap();var b=Bytes.new();b.push(66).unwrap()
    var first=Pool.new(mut a);var second=Pool.new(mut b)
    {{{checkout}}}
    a.push(67).unwrap()
    let lease=first.checkout()
    Ok(0)
}}
"#
    );
    let getter = format!(
        r#"{declarations}
fn main()->Result[i64,IoError]{{
    var a=Bytes.new();a.push(65).unwrap();var b=Bytes.new();b.push(66).unwrap()
    var first=Pool.new(mut a);var second=Pool.new(mut b)
    {checkout}
    let held=forwarded[0].get().view()
    let _=forwarded
    print_view(held)?
    Ok(0)
}}
"#
    );
    let outside = r#"
struct Arguments[origin slot,origin data]{slot:mut[slot] mut[data] i64,child:mut[data] i64}
fn relay[origin slot,origin data](slot:mut[slot] mut[data] i64,child:mut[data] i64)->mut[data] i64{child}
fn exercise(first:bool)->i64{
    var x=1;var y=2;var a=mut x;var b=mut y
    let args=if first{
        Arguments{slot:mut b,child:mut deref a}
    }else{
        Arguments{slot:mut a,child:mut deref b}
    }
    let Arguments{slot:slot,child:child}=args
    let result=relay(slot,child)
    let observed=deref a
    deref result=3
    observed
}
fn main()->i64{exercise(true)}
"#;
    for (source, conflicting_use) in [
        (backing.as_str(), "a.push"),
        (getter.as_str(), "forwarded"),
        (outside, "deref a"),
    ] {
        let error = vero::check_source(source)
            .err()
            .expect("publication cannot erase a surviving backing or storage loan");
        assert_eq!(error.code, "B002", "{error:?}");
        assert_eq!(
            &source[error.span.start..error.span.end],
            conflicting_use,
            "{error:?}"
        );
    }
}
