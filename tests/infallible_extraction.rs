mod support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn extraction_uses_public_inhabitation_and_ordinary_inference() {
    for source in [
        "fn extract(input:Result[I64,Never])->I64{input?}",
        "fn extract(input:Result[Unit,Never])->Unit{input?}",
        "struct Dead[T]{value:T,empty:Never}\nfn extract[T](input:Result[I64,Dead[T]])->I64{input?}",
        "struct Dead[T]{value:T,empty:Never}\nfn stopped[T](value:List[T])->Result[Dead[T],Never]{loop{}}\nfn f()->Result[Dead[U8],Bool]{Ok(stopped(list())?)}",
        "fn witness(value:&Result[U8,Never])->Unit{}\nfn extract()->U8{let input=Ok(7);let value=input?;witness(&input);value}",
        "fn witness(value:&Result[U8,Never])->Unit{}\nfn extract()->Result[U8,Bool]{let input=Ok(7);let value=input?;witness(&input);Ok(value)}",
        "fn pure[T]()->Result[List[T],Never]{Ok(list())}\nfn f()->Result[List[U8],Bool]{Ok(pure()?)}",
        "fn pure[T,E](value:T)->Result[T,E]{Ok(value)}\nfn f()->Result[U8,Bool]{Ok(pure(7)?)}",
        "fn f()->Result[I64,U8]{Err(7)?}",
        "fn pure[T](value:T)->Result[T,Bool]{Ok(value)}\nfn stop()->Never{loop{}}\nfn f()->Result[List[U8],Bool]{if stop(){pure(Ok(list()))?}else{Ok(list())}}",
        "fn pure[T](value:T)->Result[T,Never]{Ok(value)}\nfn stop()->Never{loop{}}\nfn f()->List[U8]{if stop(){pure(list())?}else{list()}}",
        "fn pure[T](value:T)->Result[T,Never]{Ok(value)}\nfn stop()->Never{loop{}}\nfn f()->I64{if stop(){pure(true)?}else{0}}",
    ] {
        check_source(&format!("{source}\nfn main()->I64{{0}}"))
            .unwrap_or_else(|error| panic!("{source}: {error:?}"));
    }
}

#[test]
fn extraction_does_not_invent_empty_errors_convert_or_bypass_ownership() {
    for (source, code, message) in [
        (
            "fn f(input:Result[I64,Bool])->I64{input?}",
            "T001",
            "enclosing Result",
        ),
        (
            "fn f[E](input:Result[I64,E])->I64{input?}",
            "T001",
            "enclosing Result",
        ),
        (
            "fn producer()->Result[I64,Bool]{Ok(7)}\nfn f()->I64{producer()?}",
            "T001",
            "enclosing Result",
        ),
        (
            "fn f()->I64{Ok(7)?}",
            "T001",
            "cannot infer Result error component",
        ),
        (
            "fn f(input:Result[I64,Never])->I64{input}",
            "T001",
            "expected I64",
        ),
        (
            "fn pure[T]()->Result[List[T],Never]{Ok(list())}\nfn f()->Result[List[U8],Bool]{pure()}",
            "T001",
            "expected Bool",
        ),
        (
            "fn witness(value:&Result[U8,U8])->Unit{}\nfn f()->Result[U8,Bool]{let input=Ok(7);let value=input?;witness(&input);Ok(value)}",
            "T001",
            "expected Bool",
        ),
        (
            "fn f(input:Result[I64,Bool])->Result[I64,IoError]{Ok(input?)}",
            "T001",
            "expected IoError",
        ),
        (
            "fn f(input:&Result[Bytes,Never])->Bytes{(*input)?}",
            "B001",
            "borrowed",
        ),
        (
            "fn pure[T](value:T)->Result[T,Never]{Ok(value)}\nfn f()->ByteView['static]{let owner=bytes();pure(owner.view())?}",
            "B003",
            "",
        ),
    ] {
        let error = check_source(&format!("{source}\nfn main()->I64{{0}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}: {error:?}");
        if !message.is_empty() {
            assert!(error.message.contains(message), "{source}: {error:?}");
        }
    }
}

#[test]
fn native_extraction_keeps_actual_payloads_and_surrounding_expression_cleanup() {
    let directory = Directory::new();
    directory.write(
        "producer.vro",
        r#"
struct Hidden{empty:Never}
pub struct EmptyError{hidden:Hidden}
pub struct Ticket['a]{pub id:I64,count:&'a mut I64}
impl['a] Drop for Ticket['a]{fn drop(self:&mut Ticket['a])->Unit{*self.count=*self.count+1}}
pub fn ticket(count:&mut I64)->Result[Ticket,EmptyError]{Ok(Ticket{id:7,count:count})}
pub fn pure[T](value:T)->Result[T,EmptyError]{Ok(value)}
pub fn empty[T]()->Result[List[T],Never]{Ok(list())}
"#,
    );
    let binary = directory.build(
        r#"
import "producer.vro" as p
struct Owner{data:Bytes}
impl Drop for Owner{fn drop(self:&mut Owner)->Unit{let _=print_i64(30)}}
fn make()->Owner{var data=bytes();data.push(65);data.push(66);Owner{data}}
fn view(owner:&Owner)->Result[ByteView,p.EmptyError]{Ok(owner.data.view())}
fn consume_view(value:ByteView)->I64{let _=print_i64(20);I64.from(value.len())}
fn plain()->I64{consume_view(view(&make())?)}
fn extract[T](input:Result[T,p.EmptyError])->T{input?}
fn unit(input:Result[Unit,p.EmptyError])->Unit{input?}
fn contextual()->U8{p.pure(9)?}
fn through_result()->Result[List[U8],Bool]{Ok(p.empty()?)}
fn main()->Result[I64,IoError]{
    var drops=0
    let ticket=extract(p.ticket(&mut drops))
    print_i64(ticket.id)?
    let _=ticket
    print_i64(drops)?
    unit(p.pure(()))
    print_i64(plain())?
    print_i64(I64.from(contextual()))?
    match through_result(){Ok(items)=>{print_u64(items.len())?},Err(_)=>{return Ok(1)}}
    Ok(0)
}
"#,
        "main",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n1\n20\n30\n2\n9\n0\n",
        b"",
    );
}
