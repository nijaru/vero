use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn native_writable_pattern_leaves_change_slots_not_acquisition_or_access() {
    let directory = Directory::new();
    let source = r#"
struct Pair{left:i64,right:i64}
struct Outer{pair:Pair,other:i64}
enum Message{Data(Bytes),Empty}
enum Number{Value(i64)}
struct Trace{n:i64}
impl Drop for Trace{fn drop(self:mut Trace)->void{let _=print_i64(self.n)}}
fn replace_item[T](value:Result[T,i64],replacement:T)->T{
    match value{Ok(var item)=>{item=replacement;item},Err(_)=>{replacement}}
}
fn read(value:ref Number)->i64{match value{Number.Value(n)=>{deref n}}}
fn main()->Result[i64,IoError]{
    let Outer{pair:Pair{left:var left,right},other}=Outer{pair:Pair{left:2,right:3},other:5}
    left=left+right
    print_i64(left+other)?
    var Pair{left:x,right:y}=Pair{left:1,right:2}
    x=3
    y=4
    print_i64(x+y)?
    let var scalar:i64=11
    scalar=13
    print_i64(scalar)?
    print_i64(match 17{var n=>{n=n+2;n}})?
    var data=Bytes.new()
    data.push(65).unwrap()
    match Message.Data(data){Message.Data(var owned)=>{
        owned.push(66).unwrap()
        print_view(owned.view())?
        print_view(b"\n")?
        owned=Bytes.new()
    },Message.Empty=>{()}}
    var number=Number.Value(23)
    let other=29
    match ref number{Number.Value(var slot)=>{slot=ref other;print_i64(deref slot)?;()}}
    match mut number{Number.Value(slot)=>{deref slot=37;()}}
    var other=41
    match mut number{Number.Value(var slot)=>{slot=mut other;deref slot=43;()}}
    print_i64(other)?
    print_i64(read(ref number))?
    {
        let winner=replace_item[Trace](Ok(Trace{n:47}),Trace{n:53})
        print_i64(winner.n)?
    }
    var count=0
    while count<2{
        let item=Trace{n:59+count}
        match item{var owner=>{owner.n=owner.n+2;()}}
        count=count+1
    }
    Ok(0)
}
"#;
    let formatted = vero::format_source(source).unwrap();
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    let binary = directory.build(&formatted, "pattern-writability");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"10\n7\n13\n19\nAB\n29\n43\n37\n47\n53\n53\n61\n62\n",
        b"",
    );
}

#[test]
fn pattern_writability_does_not_upgrade_siblings_references_or_ownership() {
    for (source, code) in [
        (
            "struct Pair{left:i64,right:i64}\nfn main()->i64{let Pair{left:var left,right}=Pair{left:1,right:2};right=3;left}",
            "B004",
        ),
        (
            "enum E{Value(i64)}\nfn main()->i64{let value=E.Value(1);match value{E.Value(n)=>{n=2;n}}}",
            "B004",
        ),
        (
            "enum E{Value(i64)}\nfn main()->i64{let value=E.Value(1);match ref value{E.Value(var n)=>{deref n=2;0}}}",
            "B004",
        ),
        (
            "enum E{Value(i64)}\nfn main()->i64{var value=E.Value(1);var replacement=2;match mut value{E.Value(n)=>{n=mut replacement;0}}}",
            "B004",
        ),
        (
            "fn main()->i64{let owner=Bytes.new();match owner{var item=>{item=Bytes.new();()}};let reused=owner;0}",
            "B001",
        ),
        (
            "fn main()->i64{let owner=Bytes.new();match ref owner{var item=>{let taken:Bytes=item;0}}}",
            "T001",
        ),
        ("fn main()->i64{match 1{var _=>{0}}}", "parse"),
        (
            "fn main()->i64{match Ok(1){Ok(var _)=>{0},Err(_)=>{0}}}",
            "parse",
        ),
        (
            "struct R{n:i64}\nfn main()->i64{let R{n:var _}=R{n:1};0}",
            "parse",
        ),
        (
            "struct R{n:i64}\nfn main()->i64{let var R{n}=R{n:1};0}",
            "parse",
        ),
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
    }
}
