mod support;

use std::process::Command;
use support::{Directory, expect};

const CHOOSER: &str = r#"
pub fn choose[T](keep:Bool,left:Result[T,I64],first:Bool,right:Result[T,I64],left_first:Bool)->Result[T,I64]{
    if keep{if first{left}else{right}}else{
        if left_first{let _=left;let _=right}else{let _=right;let _=left}
        Err(0)
    }
}
pub fn relay[T](keep:Bool,left:Result[T,I64],first:Bool,right:Result[T,I64],left_first:Bool)->Result[T,I64]{choose(keep,left,first,right,left_first)}
pub fn reverse[T](keep:Bool,left:Result[I64,T],first:Bool,right:Result[I64,T])->Result[I64,T]{
    if keep{if first{left}else{right}}else{Ok(0)}
}
pub enum Maybe[T]{Kept(T),Empty}
impl[T] Drop for Maybe[T]{fn drop(self:&mut Maybe[T])->Unit{let _=print_i64(707)}}
pub fn nominal[T](swap_payloads:Bool,keep:Bool,var left:Maybe[T],first:Bool,var right:Maybe[T],left_first:Bool)->Maybe[T]{
    if swap_payloads{
        match &mut left{Maybe.Kept(l)=>{match &mut right{Maybe.Kept(r)=>{swap(l,r)},Maybe.Empty=>{}}},Maybe.Empty=>{}}
    }
    if keep{if first{left}else{right}}else{
        if left_first{let _=left;let _=right}else{let _=right;let _=left}
        Maybe.Empty
    }
}
"#;

fn resources() -> Directory {
    let directory = Directory::new();
    directory.write("pool.vro", include_str!("../examples/resources/pool.vro"));
    directory.write("chooser.vro", CHOOSER);
    directory
}

#[test]
fn optional_inputs_retain_possible_receivers_and_published_backings() {
    let program = |inside, after| {
        format!(
            r#"{}
{CHOOSER}
fn main()->Result[I64,IoError]{{
    var x=7;var y=9
    {{
        var a=Pool.new(&mut x);var b=Pool.new(&mut y)
        {{
            let left=match a.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(1)}}}}
            let right=match b.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(2)}}}}
            let result=relay(false,Ok(left),true,Ok(right),true)
            {inside}
        }}
        {after}
        {{let lease=match a.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(3)}}}};print_i64(**lease.get())?}}
        {{let lease=match b.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(4)}}}};print_i64(**lease.get())?}}
    }}
    Ok(0)
}}
"#,
            include_str!("../examples/resources/pool.vro")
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
struct Observe['a]{{p:&'a mut I64}}
impl['a] Drop for Observe['a]{{fn drop(self:&mut Observe['a])->Unit{{let _=print_i64(*self.p)}}}}
fn main()->I64{{
    var x=7;var y=9
    let left:Result[Observe,I64]=Ok(Observe{{p:&mut x}})
    let right:Result[Observe,I64]=Ok(Observe{{p:&mut y}})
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
                "let child=match &{original}{{Ok(value)=>{{&*value.p}},Err(_)=>{{return 1}}}}"
            ),
            "let _=print_i64(*child)",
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
            "{CHOOSER}\nfn main()->I64{{var x=7;var y=9;let left:Result[&I64,I64]=Ok(&x);let right:Result[&I64,I64]=Ok(&y);let _=choose(false,left,true,right,true);{mutation};match left{{Ok(l)=>{{match right{{Ok(r)=>{{*l+*r}},Err(_)=>{{1}}}}}},Err(_)=>{{2}}}}}}"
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
        r#"
import "pool.vro"
import "chooser.vro"
struct Wrap[T]{marker:I64,item:T}
impl[T] Drop for Wrap[T]{fn drop(self:&mut Wrap[T])->Unit{let _=print_i64(self.marker)}}
fn exercise(left_present:Bool,right_present:Bool,keep:Bool,first:Bool,left_first:Bool)->Result[I64,IoError]{
    var x=7;var y=9
    {
        var a=pool.Pool.new(&mut x);var b=pool.Pool.new(&mut y)
        {
            let left=if left_present{Ok(Wrap{marker:101,item:match a.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(1)}}})}else{Err(31)}
            let right=if right_present{Ok(Wrap{marker:202,item:match b.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(2)}}})}else{Err(37)}
            let chosen=chooser.choose(keep,left,first,right,left_first)
            let result=chooser.relay(true,Err(17),false,chosen,false)
            match &result{
                Ok(value)=>{print_i64(**value.item.get())?},
                Err(code)=>{
                    print_i64(*code)?
                    {let lease=match a.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(3)}};print_i64(**lease.get())?}
                    {let lease=match b.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(4)}};print_i64(**lease.get())?}
                }
            }
        }
        {let lease=match a.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(5)}};print_i64(**lease.get())?}
        {let lease=match b.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(6)}};print_i64(**lease.get())?}
    }
    x=11;y=13;print_i64(x+y)?;Ok(0)
}
fn main()->Result[I64,IoError]{
    let _=exercise(true,true,true,true,true)?
    let _=exercise(true,true,true,false,false)?
    let _=exercise(true,true,false,false,true)?
    let _=exercise(true,true,false,true,false)?
    let _=exercise(false,true,true,true,true)?
    let _=exercise(true,false,true,false,false)?
    let _=exercise(false,false,true,true,true)?
    exercise(false,false,false,false,false)
}
"#,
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
        r#"
import "pool.vro"
import "chooser.vro"
fn exercise(keep:Bool,first:Bool,swap_payloads:Bool)->Result[I64,IoError]{
    var x=7;var y=9;var z=11;var w=13
    {
        var a=pool.Pool.new(&mut x);var b=pool.Pool.new(&mut y)
        var c=pool.Pool.new(&mut z);var d=pool.Pool.new(&mut w)
        {
            let one=match a.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(1)}}
            let two=match b.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(2)}}
            let three=match c.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(3)}}
            let four=match d.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(4)}}
            var left:List[pool.Lease[&mut I64]]=list();left.push(one);left.push(two)
            var right:List[pool.Lease[&mut I64]]=list();right.push(three);right.push(four)
            let result=chooser.nominal(swap_payloads,keep,chooser.Maybe.Kept(left),first,chooser.Maybe.Kept(right),first)
            match &result{
                chooser.Maybe.Kept(values)=>{print_i64(**values.at(0).get())?;print_i64(**values.at(1).get())?},
                chooser.Maybe.Empty=>{
                    {let lease=match a.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(5)}};print_i64(**lease.get())?}
                    {let lease=match b.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(6)}};print_i64(**lease.get())?}
                    {let lease=match c.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(7)}};print_i64(**lease.get())?}
                    {let lease=match d.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(8)}};print_i64(**lease.get())?}
                }
            }
        }
        {let lease=match a.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(9)}};print_i64(**lease.get())?}
        {let lease=match b.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(10)}};print_i64(**lease.get())?}
        {let lease=match c.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(11)}};print_i64(**lease.get())?}
        {let lease=match d.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(12)}};print_i64(**lease.get())?}
    }
    print_i64(x+y+z+w)?;Ok(0)
}
fn main()->Result[I64,IoError]{let _=exercise(true,true,true)?;let _=exercise(true,false,false)?;exercise(false,true,false)}
"#,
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
        r#"
import "chooser.vro"
fn main()->Result[I64,IoError]{
    let left:Result[I64,I64]=Ok(7);let right:Result[I64,I64]=Ok(9)
    let _=chooser.choose(false,left,true,right,true)
    match left{Ok(value)=>{print_i64(value)?},Err(_)=>{return Ok(1)}}
    match right{Ok(value)=>{print_i64(value)?},Err(_)=>{return Ok(2)}}
    let absent_left:Result[&'static mut I64,I64]=Err(31)
    let absent_right:Result[&'static mut I64,I64]=Err(37)
    match chooser.relay(true,absent_left,false,absent_right,false){Err(code)=>{print_i64(code)?},Ok(_)=>{return Ok(3)}}
    let empty_left:Result[I64,List[&'static mut I64]]=Err(list())
    let empty_right:Result[I64,List[&'static mut I64]]=Err(list())
    match chooser.reverse(true,empty_left,true,empty_right){Err(value)=>{if value.len()!=0{return Ok(4)};print_i64(0)?},Ok(_)=>{return Ok(5)}}
    let inactive_left:Result[Result[&'static mut I64,I64],I64]=Ok(Err(3))
    let inactive_right:Result[Result[&'static mut I64,I64],I64]=Ok(Err(5))
    match chooser.choose(true,inactive_left,false,inactive_right,true){
        Ok(value)=>{match value{Err(code)=>{print_i64(code)?},Ok(_)=>{return Ok(6)}}},Err(_)=>{return Ok(7)}
    }
    {
        let absent:chooser.Maybe[&'static mut I64]=chooser.Maybe.Empty
        let result=chooser.nominal(false,true,absent,true,chooser.Maybe.Empty,false)
        match &result{chooser.Maybe.Empty=>{print_i64(0)?},chooser.Maybe.Kept(_)=>{return Ok(8)}}
    }
    Ok(0)
}
"#,
        "optional-input-empty-tags",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n37\n0\n5\n707\n0\n707\n",
        b"",
    );
}
