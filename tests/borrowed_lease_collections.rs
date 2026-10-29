mod support;

use std::process::Command;
use support::{Directory, expect};

#[test]
fn collection_cleanup_returns_exclusive_borrowed_buffers_to_usable_pools() {
    let directory = Directory::new();
    directory.write("pool.vro", include_str!("../examples/resources/pool.vro"));
    let binary = directory.build(
        include_str!("../examples/resources/borrowed_leases.vro"),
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
    directory.write("pool.vro", include_str!("../examples/resources/pool.vro"));
    directory.write(
        "dispose.vro",
        r#"
pub fn clear[T](items:List[T])->Unit{}
pub fn finish[T](items:List[T])->Unit{clear(items)}
"#,
    );
    let binary = directory.build(
        r#"
import "pool.vro"
import "dispose.vro"
struct Wrap[T]{item:T}
impl[T] Drop for Wrap[T]{fn drop(self:&mut Wrap[T])->Unit{}}
fn main()->Result[I64,IoError]{
    var x=7;var y=9
    {
        var first=pool.Pool.new(&mut x);var second=pool.Pool.new(&mut y)
        var empty:List[Wrap[pool.Lease['static,&'static mut I64]]]=list()
        dispose.finish(empty)
        var round=0
        while round<3{
            {
                var left=match first.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(1)}}
                var right=match second.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(2)}}
                if round!=0{swap(left.get_mut(),right.get_mut())}
                var items:List[Wrap[pool.Lease[&mut I64]]]=list()
                if round<2{items.push(Wrap{item:right});items.push(Wrap{item:left})}
                if round==0{dispose.clear(items)}else{dispose.finish(items)}
            }
            {
                let left=match first.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(3)}}
                print_i64(**left.get())?
            }
            {
                let right=match second.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(4)}}
                print_i64(**right.get())?
            }
            round=round+1
        }
    }
    x=11;y=13;print_i64(x+y)?;Ok(0)
}
"#,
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
    directory.write("pool.vro", include_str!("../examples/resources/pool.vro"));
    let binary = directory.build(
        r#"
import "pool.vro"
fn dispose[T](items:List[T])->Unit{}
fn exercise(keep:Bool)->Result[I64,IoError]{
    var x=7;var y=9;var z=11
    {
        var first=pool.Pool.new(&mut x);var second=pool.Pool.new(&mut y)
        var third=pool.Pool.new(&mut z)
        {
            var left=match first.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(1)}}
            let right=match second.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(2)}}
            var items:List[pool.Lease[&mut I64]]=list()
            if keep{items.push(right);items.push(left)}
            dispose(items)
            left=match third.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(3)}}
        }
        {
            let lease=match first.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(4)}}
            print_i64(**lease.get())?
        }
        {
            let lease=match second.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(5)}}
            print_i64(**lease.get())?
        }
        {
            let lease=match third.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(6)}}
            print_i64(**lease.get())?
        }
    }
    print_i64(x+y+z)?;Ok(0)
}
fn main()->Result[I64,IoError]{let _=exercise(true)?;exercise(false)}
"#,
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
    let declarations = include_str!("../examples/resources/pool.vro");
    let setup = r#"
var x=7;var y=9
var first=Pool.new(&mut x);var second=Pool.new(&mut y)
let left=match first.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(1)}}
let right=match second.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(2)}}
var items:List[Lease[&mut I64]]=list()
if keep{items.push(right);items.push(left)}
let _=items
"#;
    let program = |operation| {
        format!(
            "{declarations}\nfn exercise(keep:Bool)->Result[I64,IoError]{{\n{setup}\n{operation}\nOk(0)\n}}\nfn main()->Result[I64,IoError]{{exercise(false)}}"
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
        "{}\nfn dispose[T](items:List[T])->Unit{{}}",
        include_str!("../examples/resources/pool.vro")
    );
    let setup = r#"
var a=bytes();a.push(65);var b=bytes();b.push(66)
var first=Pool.new(&mut a);var second=Pool.new(&mut b)
var items:List[Lease[&mut Bytes]]=list()
let left=match first.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(1)}}
let right=match second.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(2)}}
items.push(left);items.push(right)
"#;
    for (operation, conflicting_use) in [
        (
            "dispose(items);a.push(67);let _=first.checkout();Ok(0)",
            "a.push(67)",
        ),
        (
            "let held=items.at(0).get().view();dispose(items);print_view(held)?;Ok(0)",
            "items",
        ),
    ] {
        let source =
            format!("{declarations}\nfn main()->Result[I64,IoError]{{\n{setup}\n{operation}\n}}");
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
    directory.write("pool.vro", include_str!("../examples/resources/pool.vro"));
    directory.write(
        "helpers.vro",
        r#"
import "pool.vro"
pub fn identity[T](value:T)->T{value}
pub fn forward['p,'d](items:List[pool.Lease['p,&'d mut I64]])->List[pool.Lease['p,&'d mut I64]]{items}
pub fn relay['p,'d](items:List[pool.Lease['p,&'d mut I64]])->List[pool.Lease['p,&'d mut I64]]{identity(forward(items))}
pub fn clear['p,'d](items:List[pool.Lease['p,&'d mut I64]])->List[pool.Lease['p,&'d mut I64]]{list()}
pub fn collect['p,'d](var first:pool.Lease['p,&'d mut I64],var second:pool.Lease['p,&'d mut I64],keep:Bool)->List[pool.Lease['p,&'d mut I64]]{
    swap(first.get_mut(),second.get_mut())
    var items:List[pool.Lease[&mut I64]]=list()
    if keep{items.push(second);items.push(first)}
    items
}
"#,
    );
    let binary = directory.build(
        r#"
import "pool.vro"
import "helpers.vro"
fn main()->Result[I64,IoError]{
    var x=7;var y=9
    {
        var first=pool.Pool.new(&mut x);var second=pool.Pool.new(&mut y)
        var round=0
        while round<3{
            {
                let left=match first.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(1)}}
                let right=match second.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(2)}}
                var items=helpers.collect(left,right,round!=2)
                if round==1{items=helpers.clear(items)}
                items=helpers.relay(items)
                items=helpers.relay(items)
                if round==0{print_i64(**items.at(0).get())?;print_i64(**items.at(1).get())?}
                else{print_u64(items.len())?}
            }
            {
                let left=match first.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(3)}}
                print_i64(**left.get())?
            }
            {
                let right=match second.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(4)}}
                print_i64(**right.get())?
            }
            round=round+1
        }
    }
    x=11;y=13;print_i64(x+y)?;Ok(0)
}
"#,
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
fn detach['s,'d](slot:&'s mut &'d mut I64,spare:&'d mut I64)->&'d mut I64{
    let old=replace(slot,spare)
    &mut *old
}
fn main()->Result[I64,IoError]{
    var x=7;var y=9
    {
        var slot=&mut x
        {
            let child=detach(&mut slot,&mut y)
            print_i64(*slot)?
            *child=8;print_i64(*child)?
        }
        print_i64(*slot)?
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
        "    &mut *old",
        "    let child=&mut *old\n    *slot=old\n    child",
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
        include_str!("../examples/resources/pool.vro"),
        "fn forward['p,'d](items:List[Lease['p,&'d mut Bytes]])->List[Lease['p,&'d mut Bytes]]{items}"
    );
    let checkout = r#"
var items:List[Lease[&mut Bytes]]=list()
let left=match first.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(1)}}
let right=match second.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(2)}}
items.push(left);items.push(right)
let forwarded=forward(items)
"#;
    let backing = format!(
        r#"{declarations}
fn main()->Result[I64,IoError]{{
    var a=bytes();a.push(65);var b=bytes();b.push(66)
    var first=Pool.new(&mut a);var second=Pool.new(&mut b)
    {{{checkout}}}
    a.push(67)
    let lease=first.checkout()
    Ok(0)
}}
"#
    );
    let getter = format!(
        r#"{declarations}
fn main()->Result[I64,IoError]{{
    var a=bytes();a.push(65);var b=bytes();b.push(66)
    var first=Pool.new(&mut a);var second=Pool.new(&mut b)
    {checkout}
    let held=forwarded.at(0).get().view()
    let _=forwarded
    print_view(held)?
    Ok(0)
}}
"#
    );
    let outside = r#"
struct Arguments['slot,'data]{slot:&'slot mut &'data mut I64,child:&'data mut I64}
fn relay['slot,'data](slot:&'slot mut &'data mut I64,child:&'data mut I64)->&'data mut I64{child}
fn exercise(first:Bool)->I64{
    var x=1;var y=2;var a=&mut x;var b=&mut y
    let args=if first{
        Arguments{slot:&mut b,child:&mut *a}
    }else{
        Arguments{slot:&mut a,child:&mut *b}
    }
    let Arguments{slot:slot,child:child}=args
    let result=relay(slot,child)
    let observed=*a
    *result=3
    observed
}
fn main()->I64{exercise(true)}
"#;
    for (source, conflicting_use) in [
        (backing.as_str(), "a.push(67)"),
        (getter.as_str(), "forwarded"),
        (outside, "*a"),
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
