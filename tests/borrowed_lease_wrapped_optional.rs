mod support;

use std::process::Command;
use support::{Directory, expect};

const WRAPPER: &str = r#"
pub struct MaybeBox[T]{pub value:Result[T,I64]}
pub struct WholeBox[T]{pub value:T}
pub struct Nested[T]{pub marker:I64,pub inner:MaybeBox[T]}
pub struct Deep[T]{pub inner:Nested[T],pub flag:Bool}
pub struct Outer[T]{pub value:T}
pub fn deep_reverse[T](keep:Bool,value:T)->Outer[Outer[Reversed[T]]]{
    Outer{value:Outer{value:reverse(keep,value)}}
}
pub fn nested[T](keep:Bool,value:T)->Deep[T]{
    Deep{inner:Nested{marker:23,inner:make(keep,value)},flag:keep}
}
pub struct Code{pub value:I64}
pub fn affine[T](keep:Bool,value:T)->Result[T,Code]{
    if keep{Ok(value)}else{let _=value;Err(Code{value:31})}
}
pub struct Reversed[T]{pub marker:I64,pub value:Result[I64,T],pub flag:Bool}
pub fn make[T](keep:Bool,value:T)->MaybeBox[T]{
    if keep{MaybeBox{value:Ok(value)}}else{let _=value;MaybeBox{value:Err(31)}}
}
pub fn whole[T](value:T)->WholeBox[T]{WholeBox{value}}
pub fn optional[T](value:T)->Result[T,I64]{Ok(value)}
pub fn reverse[T](keep:Bool,value:T)->Reversed[T]{
    let value=if keep{Err(value)}else{let _=value;Ok(31)}
    Reversed{marker:23,value,flag:keep}
}
"#;

fn program(construction: &str, inside: &str, after: &str) -> String {
    format!(
        r#"{}
{WRAPPER}
fn main()->Result[I64,IoError]{{
    var x=7;var y=9
    {{
        var a=Pool.new(&mut x);var b=Pool.new(&mut y)
        {{
            let left=match a.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(1)}}}}
            let right=match b.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(2)}}}}
            var items:List[Lease[&mut I64]]=list();items.push(left);items.push(right)
            let result={construction}
            {inside}
        }}
        {after}
        {{let lease=match a.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(3)}}}};print_i64(**lease.get())?}}
        {{let lease=match b.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(4)}}}};print_i64(**lease.get())?}}
    }}
    print_i64(x+y)?;Ok(0)
}}
"#,
        include_str!("../examples/resources/pool.vro")
    )
}

#[test]
fn helper_and_inline_optional_wrappers_preserve_whole_list_cleanup() {
    for construction in [
        "MaybeBox{value:Ok(items)}",
        "WholeBox{value:items}",
        "whole(items)",
        "MaybeBox{value:optional(items)}",
        "make(true,items)",
        "make(false,items)",
        "nested(true,items)",
        "nested(false,items)",
        "reverse(true,items)",
        "Pool.new(items)",
        "affine(true,items)",
        "affine(false,items)",
    ] {
        vero::check_source(&program(construction, "", ""))
            .unwrap_or_else(|error| panic!("{construction}: {error:?}"));
    }
    for construction in [
        "MaybeBox{value:Ok(items)}",
        "make(false,items)",
        "nested(false,items)",
        "reverse(false,items)",
        "Pool.new(items)",
        "affine(false,items)",
    ] {
        for (inside, after, access) in [
            ("let _=a.checkout()", "", "a.checkout"),
            ("let _=b.checkout()", "", "b.checkout"),
            ("", "x=21", "x"),
        ] {
            // A literal false is not a public guarantee that the result is absent.
            let source = program(construction, inside, after);
            let operation = if inside.is_empty() { after } else { inside };
            let start = source.rfind(operation).unwrap() + operation.find(access).unwrap();
            let error = vero::check_source(&source).err().expect(
                "retained wrappers and published backings still prevent conflicting access",
            );
            assert_eq!(error.code, "B002", "{error:?}");
            assert_eq!(error.span.start, start, "{error:?}");
            assert_eq!(error.span.end, start + access.len(), "{error:?}");
        }
    }
}

#[test]
fn imported_wrappers_retain_or_dispose_hooked_whole_lists_exactly_once() {
    let directory = Directory::new();
    directory.write("pool.vro", include_str!("../examples/resources/pool.vro"));
    directory.write("wrapper.vro", WRAPPER);
    let source = r#"
import "pool.vro"
import "wrapper.vro"
struct Observe[T]{item:T}
impl[T] Drop for Observe[T]{fn drop(self:&mut Observe[T])->Unit{let _=print_i64(909)}}
fn exercise(keep:Bool)->Result[I64,IoError]{
    var x=7;var y=9
    {
        var a=pool.Pool.new(&mut x);var b=pool.Pool.new(&mut y)
        {
            let left=match a.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(1)}}
            let right=match b.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(2)}}
            var items:List[pool.Lease[&mut I64]]=list();items.push(left);items.push(right)
            let result=FACTORY(keep,Observe{item:items})
            print_i64(RESULT.marker)?
            match &RESULT.value{
                Err(value)=>{print_i64(**value.item.at(0).get())?;print_i64(**value.item.at(1).get())?},
                Ok(code)=>{
                    print_i64(*code)?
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
"#;
    for (factory, result) in [
        ("wrapper.reverse", "result"),
        ("wrapper.deep_reverse", "result.value.value"),
    ] {
        let source = source.replace("FACTORY", factory).replace("RESULT", result);
        let binary = directory.build(&source, "wrapped-optional-lists");
        expect(
            &Command::new(binary).output().unwrap(),
            0,
            b"23\n7\n9\n909\n7\n9\n16\n909\n23\n31\n7\n9\n7\n9\n16\n",
            b"",
        );
    }
}

#[test]
fn wrapped_payload_presence_is_independent_of_copy_or_empty_data() {
    let directory = Directory::new();
    directory.write("wrapper.vro", WRAPPER);
    let binary = directory.build(
        r#"
import "wrapper.vro"
fn main()->Result[I64,IoError]{
    var x=7
    let shared=&x
    let _=wrapper.make(false,shared)
    print_i64(*shared)?
    let wrapper.MaybeBox{value:copied}=wrapper.make(true,9)
    match copied{Ok(value)=>{print_i64(value)?},Err(_)=>{return Ok(1)}}
    let empty:List[&mut I64]=list()
    let wrapper.MaybeBox{value:empty_result}=wrapper.make(true,empty)
    match empty_result{Ok(value)=>{if value.len()!=0{return Ok(2)};print_i64(0)?},Err(_)=>{return Ok(3)}}
    let inactive:Result[&mut I64,I64]=Err(5)
    let wrapper.MaybeBox{value:inactive_result}=wrapper.make(true,inactive)
    match inactive_result{
        Ok(value)=>{match value{Err(code)=>{print_i64(code)?},Ok(_)=>{return Ok(4)}}},Err(_)=>{return Ok(5)}
    }
    Ok(0)
}
"#,
        "wrapped-optional-presence",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n0\n5\n",
        b"",
    );
}
