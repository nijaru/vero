mod support;

use std::process::Command;
use support::{Directory, expect};

const SOURCE: &str = r#"
import "pool.vro"
pub struct Frame['call,T]{pub lease:pool.Lease['call,T],pub selected:Bool}
pub struct Source[T]{pub pool:pool.Pool[T],pub cursor:I64}
impl[T] Source[T]{
    pub fn new(value:T)->Source[T]{Source{pool:pool.Pool.new(value),cursor:0}}
    pub fn next['call](self:&'call mut Source[T])->Result[Frame['call,T],I64]{
        if self.cursor>=3{return Err(0)}
        self.cursor=self.cursor+1
        let lease=match self.pool.checkout(){Ok(lease)=>{lease},Err(_)=>{return Err(1)}}
        Ok(Frame{lease,selected:self.cursor==2})
    }
}
pub fn nonempty['s,T](source:&'s mut Source[T])->Result[Frame['s,T],I64]{
    loop{
        let frame=source.next()?
        let keep=frame.selected
        match accept(keep,frame){Ok(frame)=>{return Ok(frame)},Err(_)=>{}}
    }
}
pub fn nonempty_inline['s,T](source:&'s mut Source[T])->Result[Frame['s,T],I64]{
    loop{
        let frame=source.next()?
        if frame.selected{return Ok(frame)}
    }
}
fn accept[T](keep:Bool,frame:T)->Result[T,I64]{
    if keep{Ok(frame)}else{Err(0)}
}
"#;

const LENDING: &str = r#"
import "source.vro"
import "pool.vro"
struct Observe[T]{item:T}
impl[T] Drop for Observe[T]{fn drop(self:&mut Observe[T])->Unit{let _=print_i64(909)}}
fn main()->Result[I64,IoError]{
    var x=7;var y=9
    {
        var a=pool.Pool.new(&mut x);var b=pool.Pool.new(&mut y)
        {
            let left=match a.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(1)}}
            let right=match b.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(2)}}
            var items:List[pool.Lease[&mut I64]]=list();items.push(left);items.push(right)
            var input=source.Source.new(Observe{item:items})
            {
                let chosen=match source.nonempty(&mut input){Ok(frame)=>{frame},Err(_)=>{return Ok(3)}}
                print_i64(**chosen.lease.get().item.at(0).get())?
                print_i64(**chosen.lease.get().item.at(1).get())?
            }
            print_i64(input.cursor)?
            {
                let last=match input.next(){Ok(frame)=>{frame},Err(_)=>{return Ok(4)}}
                print_i64(**last.lease.get().item.at(0).get())?
                print_i64(**last.lease.get().item.at(1).get())?
            }
            print_i64(input.cursor)?
            match input.next(){Err(code)=>{print_i64(code)?},Ok(_)=>{return Ok(5)}}
        }
        {let lease=match a.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(6)}};print_i64(**lease.get())?}
        {let lease=match b.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(7)}};print_i64(**lease.get())?}
    }
    print_i64(x+y)?;Ok(0)
}
"#;

fn lending_directory() -> Directory {
    let directory = Directory::new();
    directory.write("pool.vro", include_str!("../examples/resources/pool.vro"));
    directory.write("source.vro", SOURCE);
    directory
}

#[test]
fn generic_filter_retry_returns_hooked_lists_before_final_payload_cleanup() {
    let directory = lending_directory();
    let binary = directory.build(LENDING, "filtered-lending");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n2\n7\n9\n3\n0\n909\n7\n9\n16\n",
        b"",
    );
}

#[test]
fn returning_frames_keep_receivers_and_possible_republished_backings_suspended() {
    let directory = lending_directory();
    let program = |inside: &str, after: &str| {
        format!(
            r#"
import "source.vro"
import "pool.vro"
fn main()->Result[I64,IoError]{{
    var x=7;var y=9
    {{
        var a=pool.Pool.new(&mut x);var b=pool.Pool.new(&mut y)
        {{
            let left=match a.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(1)}}}}
            let right=match b.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(2)}}}}
            var items:List[pool.Lease[&mut I64]]=list();items.push(left);items.push(right)
            var input=source.Source.new(items)
            let frame=match input.next(){{Ok(frame)=>{{frame}},Err(_)=>{{return Ok(3)}}}}
            {inside}
            let _=frame
        }}
        {after}
        {{let lease=match a.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(4)}}}};print_i64(**lease.get())?}}
        {{let lease=match b.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(5)}}}};print_i64(**lease.get())?}}
    }}
    print_i64(x+y)?;Ok(0)
}}
"#
        )
    };
    let path = directory
        .write("retained.vro", program("", ""))
        .canonicalize()
        .unwrap();
    vero::compile(&path).expect("the complete frame and cleanup prefix is valid");
    for (inside, after, access) in [
        ("let _=input.next()", "", "input.next"),
        ("let _=a.checkout()", "", "a.checkout"),
        ("let _=b.checkout()", "", "b.checkout"),
        ("", "x=21", "x"),
        ("", "y=23", "y"),
    ] {
        let source = program(inside, after);
        let operation = if inside.is_empty() { after } else { inside };
        let start = source.rfind(operation).unwrap() + operation.find(access).unwrap();
        let line = source[..start]
            .bytes()
            .filter(|byte| *byte == b'\n')
            .count()
            + 1;
        let column = start - source[..start].rfind('\n').map_or(0, |index| index + 1) + 1;
        directory.write("retained.vro", source);
        let error = vero::compile(&path).err().unwrap_or_else(|| {
            panic!("a retained frame or possibly republished backing must block {operation}")
        });
        let location = format!("{}:{line}:{column}: B002:", path.display());
        assert!(error.starts_with(&location), "{error}");
    }
}

#[test]
fn empty_whole_payloads_survive_recheckout_and_run_their_hook_once() {
    let directory = lending_directory();
    let binary = directory.build(
        r#"
import "pool.vro"
struct Observe[T]{item:T}
impl[T] Drop for Observe[T]{fn drop(self:&mut Observe[T])->Unit{let _=print_i64(909)}}
fn main()->Result[I64,IoError]{
    {
        let items:List[I64]=list()
        var input=pool.Pool.new(Observe{item:items})
        {let lease=match input.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(1)}};print_i64(I64.from(lease.get().item.len()))?}
        {let lease=match input.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(2)}};print_i64(I64.from(lease.get().item.len()))?}
    }
    Ok(0)
}
"#,
        "empty-lending",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"0\n0\n909\n",
        b"",
    );
}

const REENTRANT: &str = r#"
struct Observe['a]{p:&'a mut I64}
impl['a] Drop for Observe['a]{fn drop(self:&mut Observe['a])->Unit{let _=print_i64(*self.p)}}
struct Carrier[T]{item:Result[T,I64]}
impl[T] Drop for Carrier[T]{fn drop(self:&mut Carrier[T])->Unit{self.item=Err(0)}}
fn choose[T](left:&mut Result[T,I64],right:&mut Result[T,I64])->Result[T,I64]{
    match replace(right,Err(0)){
        Ok(value)=>{*left=Err(0);Ok(value)},
        Err(_)=>{replace(left,Err(0))}
    }
}
fn main()->Result[I64,IoError]{
    var x=7;var y=9
    {
        var left:Result[Carrier[Observe],I64]=Ok(Carrier{item:Ok(Observe{p:&mut x})})
        var right:Result[Carrier[Observe],I64]=Ok(Carrier{item:Ok(Observe{p:&mut y})})
        let result=choose(&mut left,&mut right)
        match &result{
            Ok(value)=>{match &value.item{Ok(observed)=>{print_i64(*observed.p)?},Err(_)=>{return Ok(1)}}},
            Err(_)=>{return Ok(2)}
        }
    }
    print_i64(x+y)?;Ok(0)
}
"#;

#[test]
fn nested_generic_hooks_keep_outer_captures_and_survivor_images() {
    let directory = Directory::new();
    let binary = directory.build(REENTRANT, "reentrant-disposition");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n9\n16\n",
        b"",
    );
}

#[test]
fn nested_checkout_and_result_cleanup_preserve_inner_pool_publication() {
    let directory = Directory::new();
    directory.write("pool.vro", include_str!("../examples/resources/pool.vro"));
    let binary = directory.build(
        r#"
import "pool.vro"
fn main()->Result[I64,IoError]{
    var x=7;var y=9
    {
        var a=pool.Pool.new(&mut x);var b=pool.Pool.new(&mut y)
        {
            let left=match a.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(1)}}
            let right=match b.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(2)}}
            var items:List[pool.Lease[&mut I64]]=list();items.push(left);items.push(right)
            var input=pool.Pool.new(items)
            let result=input.checkout();let _=result
        }
        {let lease=match a.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(3)}};print_i64(**lease.get())?}
        {let lease=match b.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(4)}};print_i64(**lease.get())?}
    }
    print_i64(x+y)?;Ok(0)
}
"#,
        "nested-checkout",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n16\n",
        b"",
    );
}
