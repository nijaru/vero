mod support;

use std::process::Command;
use support::{Directory, expect};

#[test]
fn affine_alternates_preserve_constructor_and_optional_cleanup() {
    let directory = Directory::new();
    directory.write("pool.vro", include_str!("../examples/resources/pool.vro"));
    directory.write(
        "flow.vro",
        r#"
pub struct Code{pub value:I64}
pub fn root[T](keep:Bool,left:T,right:T)->Result[T,Code]{
    if keep{let _=right;Ok(left)}else{let _=left;let _=right;Err(Code{value:31})}
}
pub fn choose[T](first:Bool,left:Result[T,Code],right:Result[T,Code])->Result[T,Code]{
    if first{left}else{right}
}
pub fn retain[T](keep:Bool,slot:&mut Result[T,Code])->Unit{
    if !keep{*slot=Err(Code{value:37})}
}
"#,
    );
    let binary = directory.build(
        r#"
import "pool.vro"
import "flow.vro"
struct Observe[T]{item:T}
impl[T] Drop for Observe[T]{fn drop(self:&mut Observe[T])->Unit{let _=print_i64(909)}}
fn constructor()->Result[I64,IoError]{
    var x=7;var y=9
    {
        var a=pool.Pool.new(&mut x);var b=pool.Pool.new(&mut y)
        {
            let left=match a.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(1)}}
            let right=match b.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(2)}}
            var items:List[pool.Lease[&mut I64]]=list();items.push(left);items.push(right)
            let outer=pool.Pool.new(Observe{item:items})
        }
        {let lease=match a.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(3)}};print_i64(**lease.get())?}
        {let lease=match b.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(4)}};print_i64(**lease.get())?}
    }
    print_i64(x+y)?;Ok(0)
}
fn exercise(keep:Bool)->Result[I64,IoError]{
    var x=7;var y=9
    {
        var a=pool.Pool.new(&mut x);var b=pool.Pool.new(&mut y)
        {
            let left=match a.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(1)}}
            let right=match b.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(2)}}
            let chosen=flow.root(keep,left,right)
            var result=flow.choose(keep,chosen,Err(flow.Code{value:41}))
            flow.retain(keep,&mut result)
            match &result{
                Ok(lease)=>{print_i64(**lease.get())?},
                Err(code)=>{
                    print_i64(code.value)?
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
fn main()->Result[I64,IoError]{let _=constructor()?;let _=exercise(true)?;exercise(false)}
"#,
        "affine-alternate-cleanup",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"909\n7\n9\n16\n7\n7\n9\n16\n37\n7\n9\n7\n9\n16\n",
        b"",
    );
}

#[test]
fn maybe_empty_pool_frontiers_survive_concrete_collection_forwarding() {
    let source = format!(
        "{}\n{}",
        include_str!("../examples/resources/pool.vro"),
        r#"
fn make_pool[T](keep:Bool,item:T)->Pool[T]{
    if keep{Pool{free:Ok(item)}}else{let _=item;Pool{free:Err(Unavailable.Empty)}}
}
fn forward['p,'d](items:List[Lease['p,&'d mut I64]])->List[Lease['p,&'d mut I64]]{items}
fn exercise(first_present:Bool,second_present:Bool)->Result[I64,IoError]{
    var a=7;var b=9
    {
        var first=make_pool(first_present,&mut a)
        var second=make_pool(second_present,&mut b)
        {
            var items:List[Lease[&mut I64]]=list()
            match first.checkout(){Ok(lease)=>{items.push(lease)},Err(_)=>{}}
            match second.checkout(){Ok(lease)=>{items.push(lease)},Err(_)=>{}}
            let forwarded=forward(items)
            let _=forwarded
        }
        {match first.checkout(){Ok(lease)=>{print_i64(**lease.get())?},Err(_)=>{print_i64(0)?}}}
        {match second.checkout(){Ok(lease)=>{print_i64(**lease.get())?},Err(_)=>{print_i64(0)?}}}
    }
    print_i64(a+b)?;Ok(0)
}
fn main()->Result[I64,IoError]{
    let _=exercise(true,true)?
    let _=exercise(false,true)?
    let _=exercise(true,false)?
    exercise(false,false)
}
"#,
    );
    vero::check_source(&source).expect("possible absence is not a phantom current receiver");
    for receiver in ["first", "second"] {
        let access = format!("let _={receiver}.checkout()");
        let invalid = source.replace(
            "            let _=forwarded",
            &format!("            {access}\n            let _=forwarded"),
        );
        let error = vero::check_source(&invalid)
            .err()
            .expect("a real retained receiver loan still blocks checkout");
        assert_eq!(error.code, "B002", "{error:?}");
        let start = invalid.rfind(&access).unwrap() + "let _=".len();
        assert_eq!(error.span.start, start, "{error:?}");
        assert_eq!(
            error.span.end,
            start + receiver.len() + ".checkout".len(),
            "{error:?}"
        );
    }
    let directory = Directory::new();
    let binary = directory.build(&source, "conditional-pool-frontiers");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n16\n0\n9\n16\n7\n0\n16\n0\n0\n16\n",
        b"",
    );
}
