mod support;

use std::process::Command;
use support::{Directory, expect};

const KEEPER: &str = r#"
pub fn keep[T](keep:Bool,value:T)->Result[T,I64]{if keep{Ok(value)}else{Err(0)}}
pub fn relay[T](retain:Bool,value:T)->Result[T,I64]{keep(retain,value)}
pub fn reverse[T](keep:Bool,value:T)->Result[I64,T]{if keep{Err(value)}else{Ok(0)}}
pub enum Maybe[T]{Kept(T),Empty}
pub fn nominal[T](keep:Bool,value:T)->Maybe[T]{if keep{Maybe.Kept(value)}else{Maybe.Empty}}
"#;

fn resources() -> Directory {
    let directory = Directory::new();
    directory.write("pool.vro", include_str!("../examples/resources/pool.vro"));
    directory.write("keeper.vro", KEEPER);
    directory
}

#[test]
fn optional_choices_keep_retained_leases_and_republished_backings() {
    let program = |inside, after| {
        format!(
            r#"{}
{KEEPER}
struct Pair[T]{{left:T,right:T}}
fn exercise(keep:Bool)->Result[I64,IoError]{{
    var x=7;var y=9
    {{
        var first=Pool.new(&mut x);var second=Pool.new(&mut y)
        {{
            let left=match first.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(1)}}}}
            let right=match second.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(2)}}}}
            let result=relay(keep,Pair{{left:left,right:right}})
            {inside}
        }}
        {after}
        {{let lease=match first.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(3)}}}};print_i64(**lease.get())?}}
        {{let lease=match second.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(4)}}}};print_i64(**lease.get())?}}
    }}
    Ok(0)
}}
fn main()->Result[I64,IoError]{{exercise(false)}}
"#,
            include_str!("../examples/resources/pool.vro")
        )
    };
    vero::check_source(&program("", ""))
        .expect("the complete optional choice and cleanup prefix is valid");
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
            .expect("an optional result cannot release a retained lease or republished backing");
        assert_eq!(error.code, "B002", "{error:?}");
        assert_eq!(error.span.start, start, "{error:?}");
        assert_eq!(error.span.end, start + access.len(), "{error:?}");
    }
}

#[test]
fn optional_pairs_preserve_swapped_payloads_through_imports_and_repeated_calls() {
    let directory = resources();
    let binary = directory.build(
        r#"
import "pool.vro"
import "keeper.vro"
struct Pair[T]{left:T,right:T}
struct Wrap[T]{item:T}
impl[T] Drop for Wrap[T]{fn drop(self:&mut Wrap[T])->Unit{}}
fn exercise(swap_payloads:Bool,keep:Bool,keep_again:Bool)->Result[I64,IoError]{
    var x=7;var y=9
    {
        var a=pool.Pool.new(&mut x);var b=pool.Pool.new(&mut y)
        {
            var left=match a.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(1)}}
            var right=match b.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(2)}}
            if swap_payloads{swap(left.get_mut(),right.get_mut())}
            let result=keeper.relay(keep,Wrap{item:Pair{left:left,right:right}})
            match result{
                Ok(value)=>{
                    print_i64(**value.item.left.get())?;print_i64(**value.item.right.get())?
                    let again=keeper.reverse(keep_again,value)
                    match again{
                        Ok(_)=>{print_i64(0)?},
                        Err(value)=>{print_i64(**value.item.left.get())?;print_i64(**value.item.right.get())?}
                    }
                },
                Err(_)=>{
                    print_i64(0)?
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
fn main()->Result[I64,IoError]{let _=exercise(true,true,true)?;let _=exercise(false,true,false)?;exercise(true,false,false)}
"#,
        "optional-lease-pairs",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"9\n7\n9\n7\n9\n7\n16\n7\n9\n0\n7\n9\n16\n0\n9\n7\n9\n7\n16\n",
        b"",
    );
}

#[test]
fn borrowed_disposal_arm_reuses_pools_while_optional_whole_collection_remains_alive() {
    let directory = resources();
    let binary = directory.build(
        r#"
import "pool.vro"
import "keeper.vro"
fn exercise(keep:Bool)->Result[I64,IoError]{
    var x=7;var y=9
    {
        var a=pool.Pool.new(&mut x);var b=pool.Pool.new(&mut y)
        {
            let left=match a.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(1)}}
            let right=match b.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(2)}}
            var values:List[pool.Lease[&mut I64]]=list();values.push(left);values.push(right)
            let result=keeper.nominal(keep,values)
            match &result{
                keeper.Maybe.Kept(_)=>{print_i64(1)?},
                keeper.Maybe.Empty=>{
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
        "optional-lease-list",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n7\n9\n16\n7\n9\n7\n9\n16\n",
        b"",
    );
}

#[test]
fn optional_empty_and_copy_values_do_not_confuse_payload_absence_with_ownership() {
    let directory = resources();
    let binary = directory.build(
        r#"
import "keeper.vro"
fn main()->Result[I64,IoError]{
    let original=7
    let _=keeper.relay(false,original)
    print_i64(original)?
    let inner:Result[&'static mut I64,I64]=Err(3)
    match keeper.relay(true,inner){
        Ok(value)=>{match value{Err(code)=>{print_i64(code)?},Ok(_)=>{return Ok(1)}}},
        Err(_)=>{return Ok(2)}
    }
    let empty:List[&'static mut I64]=list()
    match keeper.relay(true,empty){
        Ok(value)=>{print_i64(if value.len()==0{0}else{9})?},
        Err(_)=>{return Ok(3)}
    }
    match keeper.nominal(true,11){
        keeper.Maybe.Kept(value)=>{print_i64(value)?},
        keeper.Maybe.Empty=>{return Ok(4)}
    }
    match keeper.nominal(false,13){
        keeper.Maybe.Kept(_)=>{return Ok(5)},
        keeper.Maybe.Empty=>{print_i64(0)?}
    }
    Ok(0)
}
"#,
        "optional-empty-values",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n3\n0\n11\n0\n",
        b"",
    );
}
