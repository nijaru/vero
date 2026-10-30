mod support;

use std::process::Command;
use support::{Directory, expect};

const RETAINER: &str = r#"
pub fn retain[T](keep:Bool,slot:&mut Result[T,I64])->Unit{if !keep{*slot=Err(0)}}
pub fn relay[T](keep:Bool,slot:&mut Result[T,I64])->Unit{retain(keep,slot)}
pub fn reverse[T](keep:Bool,slot:&mut Result[I64,T])->Unit{if !keep{*slot=Ok(0)}}
pub fn ignore[T](slot:&mut Result[T,I64])->Unit{let moved=slot;let _=moved}
pub enum Maybe[T]{Kept(T),Empty}
impl[T] Drop for Maybe[T]{fn drop(self:&mut Maybe[T])->Unit{let _=print_i64(101)}}
pub fn nominal[T](keep:Bool,slot:&mut Maybe[T])->Unit{if !keep{*slot=Maybe.Empty}}
"#;

fn resources() -> Directory {
    let directory = Directory::new();
    directory.write("pool.vro", include_str!("../examples/resources/pool.vro"));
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
fn exercise()->Result[I64,IoError]{{
    var x=7;var y=9
    {{
        var first=Pool.new(&mut x);var second=Pool.new(&mut y)
        {{
            let left=match first.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(1)}}}}
            let right=match second.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(2)}}}}
            var slot:Result[Pair[Lease[&mut I64]],I64]=Ok(Pair{{left:left,right:right}})
            ignore(&mut slot);relay(false,&mut slot)
            {inside}
        }}
        {after}
        {{let lease=match first.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(3)}}}};print_i64(**lease.get())?}}
        {{let lease=match second.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(4)}}}};print_i64(**lease.get())?}}
    }}
    Ok(0)
}}
fn main()->Result[I64,IoError]{{exercise()}}
"#,
            include_str!("../examples/resources/pool.vro")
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
            .expect("Unit cannot release a possibly retained lease or a published backing");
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
struct Observe['a]{{p:&'a mut I64}}
impl['a] Drop for Observe['a]{{fn drop(self:&mut Observe['a])->Unit{{let _=print_i64(*self.p)}}}}
fn main()->I64{{
    var n=7
    var slot:Result[Observe,I64]=Ok(Observe{{p:&mut n}})
    {before}
    retain(false,&mut slot)
    {after}
    0
}}
"#
        )
    };
    vero::check_source(&observed("", "")).expect("an unsuspended observing payload is valid");
    let source = observed(
        "let child=match &slot{Ok(value)=>{&*value.p},Err(_)=>{return 1}}",
        "let _=print_i64(*child)",
    );
    let error = vero::check_source(&source)
        .err()
        .expect("a slot helper cannot acquire a suspended observing payload");
    assert_eq!(error.code, "B002", "{error:?}");
    let start = source.find("&mut slot").unwrap();
    assert_eq!(error.span.start, start, "{error:?}");
    assert_eq!(error.span.end, start + "&mut slot".len(), "{error:?}");

    let program = |mutation| {
        format!(
            "{RETAINER}\nfn main()->I64{{var n=7;let original=&n;var slot:Result[&I64,I64]=Ok(original);retain(false,&mut slot);{mutation};*original}}"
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
        r#"
import "pool.vro"
import "retainer.vro"
struct Pair[T]{left:T,right:T}
struct Wrap[T]{item:T}
impl[T] Drop for Wrap[T]{fn drop(self:&mut Wrap[T])->Unit{let _=print_i64(202)}}
fn exercise(swap_payloads:Bool,keep:Bool,keep_again:Bool)->Result[I64,IoError]{
    var x=7;var y=9
    {
        var a=pool.Pool.new(&mut x);var b=pool.Pool.new(&mut y)
        {
            var left=match a.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(1)}}
            var right=match b.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(2)}}
            if swap_payloads{swap(left.get_mut(),right.get_mut())}
            var slot:Result[Wrap[Pair[pool.Lease[&mut I64]]],I64]=Ok(Wrap{item:Pair{left:left,right:right}})
            retainer.ignore(&mut slot);retainer.relay(keep,&mut slot);retainer.relay(true,&mut slot)
            match slot{
                Ok(value)=>{
                    print_i64(**value.item.left.get())?;print_i64(**value.item.right.get())?
                    var mirrored:Result[I64,Wrap[Pair[pool.Lease[&mut I64]]]]=Err(value)
                    retainer.reverse(keep_again,&mut mirrored);retainer.reverse(true,&mut mirrored)
                    match &mirrored{
                        Ok(_)=>{print_i64(0)?},
                        Err(value)=>{print_i64(**value.item.left.get())?;print_i64(**value.item.right.get())?}
                    }
                },
                Err(_)=>{print_i64(0)?}
            }
        }
        {let lease=match a.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(3)}};print_i64(**lease.get())?}
        {let lease=match b.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(4)}};print_i64(**lease.get())?}
    }
    print_i64(x+y)?;Ok(0)
}
fn main()->Result[I64,IoError]{let _=exercise(true,true,true)?;let _=exercise(false,true,false)?;exercise(true,false,true)}
"#,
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
        r#"
import "pool.vro"
import "retainer.vro"
fn exercise(keep:Bool)->Result[I64,IoError]{
    var x=7;var y=9
    {
        var a=pool.Pool.new(&mut x);var b=pool.Pool.new(&mut y)
        {
            let left=match a.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(1)}}
            let right=match b.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(2)}}
            var values:List[pool.Lease[&mut I64]]=list();values.push(left);values.push(right)
            var slot=retainer.Maybe.Kept(values)
            retainer.nominal(keep,&mut slot)
            match &slot{
                retainer.Maybe.Kept(_)=>{print_i64(1)?},
                retainer.Maybe.Empty=>{
                    {let lease=match a.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(3)}};print_i64(**lease.get())?}
                    {let lease=match b.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(4)}};print_i64(**lease.get())?}
                }
            }
        }
        {let lease=match a.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(5)}};print_i64(**lease.get())?}
        {let lease=match b.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(6)}};print_i64(**lease.get())?}
    }
    print_i64(x+y)?;Ok(0)
}
fn main()->Result[I64,IoError]{let _=exercise(true)?;exercise(false)}
"#,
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
        r#"
import "retainer.vro"
fn main()->Result[I64,IoError]{
    let original=7
    var copied:Result[I64,I64]=Ok(original)
    retainer.relay(false,&mut copied);print_i64(original)?
    let item=9;let shared=&item
    var shared_slot:Result[&I64,I64]=Ok(shared)
    retainer.relay(false,&mut shared_slot);print_i64(*shared)?
    let inner:Result[&'static mut I64,I64]=Err(3)
    var nested:Result[Result[&'static mut I64,I64],I64]=Ok(inner)
    retainer.ignore(&mut nested);retainer.relay(true,&mut nested)
    match nested{
        Ok(value)=>{match value{Err(code)=>{print_i64(code)?},Ok(_)=>{return Ok(1)}}},
        Err(_)=>{return Ok(2)}
    }
    let empty:List[&'static mut I64]=list()
    var collection:Result[List[&'static mut I64],I64]=Ok(empty)
    retainer.relay(true,&mut collection)
    match collection{Ok(value)=>{print_i64(if value.len()==0{0}else{9})?},Err(_)=>{return Ok(3)}}
    var absent:Result[List[&'static mut I64],I64]=Err(5)
    retainer.relay(true,&mut absent)
    match &absent{Err(code)=>{print_i64(*code)?},Ok(_)=>{return Ok(4)}}
    retainer.relay(false,&mut absent)
    match absent{Err(code)=>{print_i64(code)?},Ok(_)=>{return Ok(5)}}
    Ok(0)
}
"#,
        "optional-slot-empty-values",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n3\n0\n5\n0\n",
        b"",
    );
}
