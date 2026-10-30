mod support;

use std::process::Command;
use support::{Directory, expect};

const CHOOSER: &str = r#"
pub fn choose[T](keep:Bool,left:T,first:Bool,right:T,left_first:Bool)->Result[T,I64]{
    if keep{Ok(if first{left}else{right})}else{
        if left_first{let _=left;let _=right}else{let _=right;let _=left}
        Err(0)
    }
}
pub fn relay[T](keep:Bool,left:T,first:Bool,right:T,left_first:Bool)->Result[T,I64]{choose(keep,left,first,right,left_first)}
pub fn reverse[T](keep:Bool,first:Bool,left:T,right:T)->Result[I64,T]{
    match choose(keep,left,first,right,false){Ok(value)=>{Err(value)},Err(code)=>{Ok(code)}}
}
pub enum Maybe[T]{Kept(T),Empty}
impl[T] Drop for Maybe[T]{fn drop(self:&mut Maybe[T])->Unit{let _=print_i64(707)}}
pub fn nominal[T](keep:Bool,left:T,first:Bool,right:T,left_first:Bool)->Maybe[T]{
    match choose(keep,left,first,right,left_first){Ok(value)=>{Maybe.Kept(value)},Err(_)=>{Maybe.Empty}}
}
"#;

fn resources() -> Directory {
    let directory = Directory::new();
    directory.write("pool.vro", include_str!("../examples/resources/pool.vro"));
    directory.write("chooser.vro", CHOOSER);
    directory
}

#[test]
fn optional_two_input_choices_retain_receiver_loans_and_published_backings() {
    let program = |inside, after| {
        format!(
            r#"{}
{CHOOSER}
fn exercise(first:Bool)->Result[I64,IoError]{{
    var x=7;var y=9
    {{
        var a=Pool.new(&mut x);var b=Pool.new(&mut y)
        {{
            let left=match a.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(1)}}}}
            let right=match b.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(2)}}}}
            let result=relay(false,left,first,right,true)
            {inside}
        }}
        {after}
        {{let lease=match a.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(3)}}}};print_i64(**lease.get())?}}
        {{let lease=match b.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(4)}}}};print_i64(**lease.get())?}}
    }}
    Ok(0)
}}
fn main()->Result[I64,IoError]{{exercise(true)}}
"#,
            include_str!("../examples/resources/pool.vro")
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
struct Observe['a]{{p:&'a mut I64}}
impl['a] Drop for Observe['a]{{fn drop(self:&mut Observe['a])->Unit{{let _=print_i64(*self.p)}}}}
fn main()->I64{{
    var x=7;var y=9
    let left=Observe{{p:&mut x}};let right=Observe{{p:&mut y}}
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
            &format!("let child=&*{original}.p"),
            "let _=print_i64(*child)",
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
            "{CHOOSER}\nfn main()->I64{{var x=7;var y=9;let left=&x;let right=&y;let _=choose(false,left,true,right,true);{mutation};*left+*right}}"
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
        r#"
import "pool.vro"
import "chooser.vro"
struct Wrap[T]{marker:I64,item:T}
impl[T] Drop for Wrap[T]{fn drop(self:&mut Wrap[T])->Unit{let _=print_i64(self.marker)}}
fn exercise(swap_payloads:Bool,keep:Bool,first:Bool,left_first:Bool,keep_again:Bool)->Result[I64,IoError]{
    var x=7;var y=9;var z=11
    {
        var a=pool.Pool.new(&mut x);var b=pool.Pool.new(&mut y);var c=pool.Pool.new(&mut z)
        {
            var left=match a.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(1)}}
            var right=match b.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(2)}}
            if swap_payloads{swap(left.get_mut(),right.get_mut())}
            let result=chooser.relay(keep,Wrap{marker:101,item:left},first,Wrap{marker:202,item:right},left_first)
            match result{
                Ok(value)=>{
                    print_i64(**value.item.get())?
                    let spare=match c.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(3)}}
                    let again=chooser.reverse(keep_again,false,value,Wrap{marker:303,item:spare})
                    match &again{Err(selected)=>{print_i64(**selected.item.get())?},Ok(_)=>{print_i64(0)?}}
                },
                Err(_)=>{print_i64(0)?}
            }
        }
        {let lease=match a.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(4)}};print_i64(**lease.get())?}
        {let lease=match b.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(5)}};print_i64(**lease.get())?}
        {let lease=match c.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(6)}};print_i64(**lease.get())?}
    }
    print_i64(x+y+z)?;Ok(0)
}
fn main()->Result[I64,IoError]{
    let _=exercise(true,true,true,true,true)?
    let _=exercise(false,true,false,false,false)?
    let _=exercise(true,false,false,true,false)?
    exercise(false,false,true,false,false)
}
"#,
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
        r#"
import "pool.vro"
import "chooser.vro"
fn exercise(keep:Bool,first:Bool)->Result[I64,IoError]{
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
            let result=chooser.nominal(keep,left,first,right,first)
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
fn main()->Result[I64,IoError]{let _=exercise(true,true)?;let _=exercise(true,false)?;exercise(false,true)}
"#,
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
        r#"
import "chooser.vro"
fn main()->Result[I64,IoError]{
    let left=7;let right=9;let _=chooser.relay(false,left,true,right,true)
    print_i64(left)?;print_i64(right)?
    let inactive_left:Result[&'static mut I64,I64]=Err(3)
    let inactive_right:Result[&'static mut I64,I64]=Err(5)
    match chooser.relay(true,inactive_left,false,inactive_right,false){
        Ok(value)=>{match value{Err(code)=>{print_i64(code)?},Ok(_)=>{return Ok(1)}}},
        Err(_)=>{return Ok(2)}
    }
    let empty_left:List[&'static mut I64]=list();let empty_right:List[&'static mut I64]=list()
    match chooser.reverse(true,true,empty_left,empty_right){
        Err(value)=>{if value.len()!=0{return Ok(3)};print_i64(0)?},
        Ok(_)=>{return Ok(4)}
    }
    match chooser.relay(false,11,true,13,true){Ok(_)=>{return Ok(5)},Err(code)=>{print_i64(code)?}}
    {
        let result=chooser.nominal(true,11,false,13,false)
        match &result{chooser.Maybe.Kept(value)=>{print_i64(*value)?},chooser.Maybe.Empty=>{return Ok(6)}}
    }
    Ok(0)
}
"#,
        "optional-two-empty-originals",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n5\n0\n0\n13\n707\n",
        b"",
    );
}
