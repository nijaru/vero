mod support;
use std::process::Command;
use support::{Directory, expect};

#[test]
fn exchanges_require_initialized_storage_and_preserve_descriptor_lineage() {
    let declarations = r#"
struct Pair { a:Bytes, b:Bytes }
struct Holder['a] { p:&'a mut I64 }
struct Row['a] { piece:ByteView['a] }
fn choose['r,'a](x:&'r mut Row['a],y:&'r mut Row['a])->&'r mut Row['a] { move x }
fn stop()->Never { loop{} }
fn refs['a](a:&mut &'a mut I64,b:&mut &'a mut I64)->Unit { swap[&'a mut I64](*a,*b) }
fn take_old['a](a:&mut &'a mut I64,b:&'a mut I64)->&'a mut I64 { replace(*a,move b) }
"#;
    for body in [
        "var x=1;var y=2;swap(x,y);let old=replace[U8](x,255);I64.from(old)+I64.from(x)",
        "var x=1;var y=2;var p=&mut x;swap(*p,*{p=&mut y;move p});x+y",
        "var p=Pair{a:bytes(),b:bytes()};let old=replace(p.a,bytes());swap(p.a,p.b);I64.from(old.len()+p.a.len())",
        "var x=1;var y=2;var r=&mut x;let old=replace(r,&mut y);*old=3;*r=4;x+y",
        "var x=1;var y=2;var z=3;var r=&mut x;let child=&mut *r;let old=replace(r,&mut y);*child=4;*old=5;*r=6;x+y+z",
        "var x=1;var r=&mut x;let child=&mut *r;let old=replace(r,move child);*r=2;*old=3;x",
        "var x=1;var y=2;var a=&mut x;var b=&mut y;refs(&mut a,&mut b);*a=3;*b=4;x+y",
        "var x=1;var y=2;var a=&mut x;let old=take_old(&mut a,&mut y);*old=3;*a=4;x+y",
        "var x=1;var y=2;var h=Holder{p:&mut x};let old=replace(h.p,&mut y);*old=3;*h.p=4;x+y",
        "var r:Result[Bytes,IoError]=Ok(bytes());let old=replace[Result[Bytes,IoError]](r,Err(IoError.Read));let _=move old;0",
        "var x=1;while x<3{let old=replace(x,3);let _=old};x",
        "var a=bytes();var b=bytes();var x=Row{piece:a.view()};var y=Row{piece:b.view()};let p=choose(&mut x,&mut y);let old=replace(*p,Row{piece:b\"N\"});I64.from(old.piece.len())",
        "var x=1;replace(x,stop())",
        "replace(stop(),{var b=bytes();move b})",
    ] {
        vero::check_source(&format!("{declarations}\nfn main()->I64{{{body}}}"))
            .unwrap_or_else(|e| panic!("{body}: {e:?}"));
    }
    for (body, code) in [
        ("let x=1;let _=replace(x,2);0", "B004"),
        (
            "var b=bytes();let other=move b;let _=replace(b,bytes());I64.from(other.len())",
            "B001",
        ),
        (
            "var p=Pair{a:bytes(),b:bytes()};let q=move p;let _=replace(p.a,bytes());I64.from(q.a.len())",
            "B001",
        ),
        (
            "var a=bytes();var b=bytes();let _=replace(a,b);I64.from(b.len())",
            "B001",
        ),
        ("var x=1;swap(x,x);x", "B002"),
        (
            "var x=1;var r=&mut x;let child=&mut *r;let old=replace(r,move child);*old=2;*r=3;x",
            "B002",
        ),
        ("var x=1;let _=replace(x,x);x", "B002"),
        (
            "var a=bytes();var b=bytes();var x=Row{piece:a.view()};var y=Row{piece:b.view()};let p=choose(&mut x,&mut y);let old=replace(*p,Row{piece:b\"N\"});b.push(65);I64.from(old.piece.len())",
            "B002",
        ),
        (
            "var owner=bytes();var other=bytes();var slot=&owner;let old=replace(slot,{let moved=move owner;owner=bytes();&other});I64.from(old.len())",
            "B002",
        ),
        ("var x=1;let _=replace(x,{x=3;2});x", "B002"),
        ("var x=1;let p=&x;let _=replace(x,2);*p", "B002"),
        (
            "var x=1;var y=2;var r=&mut x;let _=replace(r,{*r=3;&mut y});x+y",
            "B002",
        ),
        (
            "var x=1;var y=2;var r=&mut x;let child=&mut *r;let old=replace(r,&mut y);*old=5;*child=4;x+y",
            "B002",
        ),
        (
            "var x=1;var y=2;var h=Holder{p:&mut x};let p=&h;let _=replace(p.p,&mut y);x+y",
            "B004",
        ),
        (
            "var r:Result[I64,IoError]=Ok(1);replace(r,Err(IoError.Read));0",
            "T003",
        ),
        ("var x:I8=1;var y:I64=2;swap(x,y);0", "T001"),
        ("var x=1;let _=replace['static](x,2);x", "T001"),
        ("var x=1;let _=replace[I64,I64](x,2);x", "T001"),
        ("var x=1;let _=replace[Missing](x,2);x", "N002"),
        ("var x=1;let _=replace(x);x", "T001"),
    ] {
        let e = vero::check_source(&format!("{declarations}\nfn main()->I64{{{body}}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(e.code, code, "{body}: {e:?}");
    }
    for source in [
        "fn bad['a,'b](a:&mut &'a I64,b:&mut &'b I64)->Unit{swap(*a,*b)}\nfn main()->I64{0}",
        "fn bad['a](a:&mut &'a I64,b:&'static I64)->&'a I64{replace(*a,b)}\nfn main()->I64{0}",
    ] {
        assert_eq!(vero::check_source(source).err().unwrap().code, "B003");
    }
    for source in [
        "fn f['a](x:&'a I64)->I64{*x}\nfn main()->I64{f[I64](&1)}",
        "struct R['a]{x:&'a I64}\nfn main()->I64{let _=R[I64]{x:&1};0}",
    ] {
        assert_eq!(vero::check_source(source).err().unwrap().code, "T001");
    }
}

#[test]
fn native_exchange_relocates_owned_fields_and_leaves_slots_intact_on_early_exit() {
    let directory = Directory::new();
    directory.write("cells.vro",r#"
pub enum Optional { Some(Bytes), None }
pub struct Cell { pub value:Optional, pub other:Bytes }
pub struct Row['a] { pub piece:ByteView['a] }
pub fn choose['r,'a](x:&'r mut Row['a],y:&'r mut Row['a])->&'r mut Row['a]{move x}
pub type Buffer=Bytes
type Hidden=Bytes
pub fn new()->Cell{var a=bytes();a.push(65);var b=bytes();b.push(66);Cell{value:Optional.Some(move a),other:move b}}
pub fn extract(c:&mut Cell)->Bytes{match move replace(c.value,Optional.None){Optional.Some(b)=>{move b},Optional.None=>{bytes()}}}
pub fn references['a](a:&mut &'a mut I64,b:&mut &'a mut I64)->Unit{swap(*a,*b)}
pub fn take_old['a](a:&mut &'a mut I64,b:&'a mut I64)->&'a mut I64{replace[&'a mut I64](*a,move b)}
pub fn destination['a](c:&'a mut Cell)->&'a mut Cell{let _=print_view(b"L");move c}
pub fn fresh()->Bytes{let _=print_view(b"R");var b=bytes();b.push(67);move b}
pub fn fail()->Result[Bytes,IoError]{let _=print_view(b"F");Err(IoError.Read)}
pub fn attempt(b:&mut Bytes)->Result[I64,IoError]{let old=replace[Buffer](*b,fail()?);Ok(I64.from(old.len()))}
"#);
    let binary=directory.build(r#"
import "cells.vro" as c
fn main()->Result[I64,IoError]{
    var cell=c.new()
    let a=c.extract(&mut cell)
    print_view(a.view())?
    var old=replace[c.Buffer]((*c.destination(&mut cell)).other,c.fresh())
    print_view(old.view())?
    swap[Bytes](cell.other,old)
    print_view(cell.other.view())?
    print_view(old.view())?
    var left=1;var right=2;var r=&mut left;var s=&mut right
    c.references(&mut r,&mut s)
    *r=7;*s=8
    print_i64(*r+*s)?
    var third=3
    let previous=c.take_old(&mut r,&mut third)
    *previous=9;*r=10
    print_i64(right)?
    print_i64(third)?
    var x:I8=1;var y:I8=2
    swap[I8](x,y)
    let prior=replace(x,7)
    print_i64(I64.from(prior+x))?
    var first=11;var second=12;var pointer=&mut first
    swap(*pointer,*{pointer=&mut second;move pointer})
    print_i64(first)?;print_i64(second)?
    var f:F32=-0.0;var g:F32=1.0
    swap(f,g)
    let zero=replace(g,2.0)
    print_i64(if 1.0/zero== -F32.INFINITY && f==1.0{1}else{0})?
    match c.attempt(&mut cell.other){Ok(n)=>{print_i64(n)?},Err(_)=>{print_view(cell.other.view())?}}
    var d=bytes();d.push(68)
    var spare=c.Optional.Some(move d)
    swap(cell.value,spare)
    match move spare{c.Optional.None=>{print_view(b"N")?},c.Optional.Some(b)=>{print_view(b.view())?}}
    var data_a=bytes();data_a.push(81);var data_b=bytes();data_b.push(82)
    var row=c.Row{piece:data_a.view()};var other=c.Row{piece:data_b.view()}
    let destination=c.choose(&mut row,&mut other)
    let displaced=replace(*destination,c.Row{piece:b"S"})
    print_view(displaced.piece)?
    Ok(0)
}
"#, "main");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"ALRBBC15\n9\n10\n9\n12\n11\n1\nFBNQ",
        b"",
    );
    let hidden=directory.write("private.vro","import \"cells.vro\" as c\nfn main()->I64{var b=bytes();let _=replace[c.Hidden](b,bytes());0}");
    let error = vero::compile(&hidden).err().unwrap();
    assert!(error.contains("N003"), "{error}");
}
