mod support;
use std::process::Command;
use support::{Directory, expect};

#[test]
fn whole_value_exchange_keeps_children_on_the_selected_descriptor_slot() {
    let source = r#"
struct Slot[T]{item:T}
struct Handle['a,T]{slot:&'a mut Slot[T]}
fn exchange[T](slot:&mut T,incoming:T)->T{replace(slot,incoming)}
fn touch[T](slot:&mut T)->Unit{}
fn main()->I64{
    var a=1
    var b=2
    {
        var first=Slot{item:&mut a}
        var second=Slot{item:&mut b}
        var left=Handle{slot:&mut first}
        let right=Handle{slot:&mut second}
        let old=exchange(&mut left,right)
        let child=&mut *left.slot.item
        touch(&mut *old.slot)
        *child=9
    }
    let _=print_i64(a)
    let _=print_i64(b)
    0
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "selected-slot");
    expect(&Command::new(binary).output().unwrap(), 0, b"1\n9\n", b"");
    let error =
        vero::check_source(&source.replace("touch(&mut *old.slot)", "touch(&mut *left.slot)"))
            .err()
            .expect("the actual selected slot stays guarded");
    assert_eq!(error.code, "B002");
}

#[test]
fn whole_value_transport_replaces_each_selected_canonical_slot() {
    let source = r#"
struct Slot[T]{item:T}
struct Handle['slot,T]{slot:&'slot mut Slot[T],item:Slot[T]}
struct Three[T]{first:T,second:T,third:T}
fn three[T](first:T,second:T,third:T)->Three[T]{Three{first:first,second:second,third:third}}
fn main()->Result[I64,IoError]{
    var a=bytes()
    a.push(65)
    var b=bytes()
    b.push(66)
    var c=bytes()
    c.push(67)
    var spare_a=bytes()
    var spare_b=bytes()
    var spare_c=bytes()
    var first=Slot{item:&mut spare_a}
    var second=Slot{item:&mut spare_b}
    var third=Slot{item:&mut spare_c}
    {
        var handles=three(
            Handle{slot:&mut first,item:Slot{item:&mut a}},
            Handle{slot:&mut second,item:Slot{item:&mut b}},
            Handle{slot:&mut third,item:Slot{item:&mut c}})
        swap(&mut *handles.first.slot,&mut handles.first.item)
        swap(&mut *handles.second.slot,&mut handles.second.item)
        swap(&mut *handles.third.slot,&mut handles.third.item)
    }
    spare_a.push(88)
    spare_b.push(89)
    spare_c.push(90)
    print_view(spare_a.view())?
    print_view(spare_b.view())?
    print_view(spare_c.view())?
    print_view(first.item.view())?
    print_view(second.item.view())?
    print_view(third.item.view())?
    print_view(b"\n")?
    Ok(0)
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "selected-canonical-slots");
    expect(&Command::new(binary).output().unwrap(), 0, b"XYZABC\n", b"");
    let error = vero::check_source(
        &source.replace("swap(&mut *handles.third.slot,&mut handles.third.item)", ""),
    )
    .err()
    .expect("an unselected slot still retains its spare");
    assert_eq!(error.code, "B002");
    assert!(
        error.message.contains("conflicting storage access"),
        "{error:?}"
    );
}

#[test]
fn returned_exclusive_targets_keep_correlated_address_choices() {
    let source = r#"
struct Pair['s,'d]{left:&'s mut &'d mut I64,right:&'s mut &'d mut I64}
fn pair['s,'d](left:&'s mut &'d mut I64,right:&'s mut &'d mut I64)->Pair['s,'d]{
    Pair{left:left,right:right}
}
struct Parts['l,'r,'d]{left:&'l mut &'d mut I64,right:&'r mut &'d mut I64}
fn parts['a,'b,'r,'d](a:&'a mut &'d mut I64,b:&'b mut &'d mut I64)->Parts['r,'a,'d]
where 'a:'r,'b:'r{Parts{left:b,right:a}}
fn main()->Result[I64,IoError]{
    var x=1;var y=2
    var a=&mut x;var b=&mut y
    {
        let Pair{left:left,right:right}=pair(&mut a,&mut b)
        swap(left,right)
    }
    print_i64(*a*10+*b)?
    {
        let Parts{left:left,right:right}=parts(&mut a,&mut b)
        swap(left,right)
    }
    print_i64(*a*10+*b)?
    Ok(0)
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "correlated-exchange");
    expect(&Command::new(binary).output().unwrap(), 0, b"21\n12\n", b"");
}

#[test]
fn exchanges_require_initialized_storage_and_preserve_descriptor_lineage() {
    let declarations = r#"
struct Pair { a:Bytes, b:Bytes }
struct Holder['a] { p:&'a mut I64 }
struct Row['a] { piece:ByteView['a] }
fn choose['r,'a](x:&'r mut Row['a],y:&'r mut Row['a])->&'r mut Row['a] { move x }
fn stop()->Never { loop{} }
struct Refs['a]{a:&'a mut I64,b:&'a mut I64}
fn refs['a](var a:&'a mut I64,var b:&'a mut I64)->Refs['a]{swap(&mut a,&mut b);Refs{a:a,b:b}}
fn take_old['a](var a:&'a mut I64,b:&'a mut I64)->Refs['a]{let previous=replace(&mut a,b);Refs{a:a,b:previous}}
"#;
    for body in [
        "var x=1;var y=2;swap(&mut x,&mut y);let old=replace[U8](&mut x,255);I64.from(old)+I64.from(x)",
        "var x=1;var y=2;var p=&mut x;swap(&mut *p,&mut *{p=&mut y;move p});x+y",
        "var p=Pair{a:bytes(),b:bytes()};let old=replace(&mut p.a,bytes());swap(&mut p.a,&mut p.b);I64.from(old.len()+p.a.len())",
        "var x=1;var y=2;var r=&mut x;let old=replace(&mut r,&mut y);*old=3;*r=4;x+y",
        "var x=1;var y=2;var a=&mut x;var b=&mut y;let Refs{a:a,b:b}=refs(a,b);*a=3;*b=4;x+y",
        "var x=1;var y=2;var a=&mut x;let Refs{a:a,b:old}=take_old(a,&mut y);*old=3;*a=4;x+y",
        "var x=1;var y=2;var h=Holder{p:&mut x};let old=replace(&mut h.p,&mut y);*old=3;*h.p=4;x+y",
        "var r:Result[Bytes,IoError]=Ok(bytes());let old=replace[Result[Bytes,IoError]](&mut r,Err(IoError.Read));let _=move old;0",
        "var x=1;while x<3{let old=replace(&mut x,3);let _=old};x",
        "var a=bytes();var b=bytes();var x=Row{piece:a.view()};var y=Row{piece:b.view()};let p=choose(&mut x,&mut y);let old=replace(p,Row{piece:b\"N\"});I64.from(old.piece.len())",
        "var x=1;let old=replace(&mut x,x);old+x",
        // The reservation protects r's descriptor slot, not its disjoint pointee.
        "var x=1;var y=2;var r=&mut x;let old=replace(&mut r,{*r=3;&mut y});*old+*r",
        "var x=1;replace(&mut x,stop())",
        "replace(stop(),{var b=bytes();move b})",
    ] {
        vero::check_source(&format!("{declarations}\nfn main()->I64{{{body}}}"))
            .unwrap_or_else(|e| panic!("{body}: {e:?}"));
    }
    for (body, code) in [
        ("var x=1;let _=replace(x,2);0", "T001"),
        ("var x=1;var y=2;swap(x,y);0", "T001"),
        ("var x=1;let _=replace(&x,2);0", "T001"),
        ("let x=1;let _=replace(&mut x,2);0", "B004"),
        (
            "var b=bytes();let other=move b;let _=replace(&mut b,bytes());I64.from(other.len())",
            "B001",
        ),
        (
            "var p=Pair{a:bytes(),b:bytes()};let q=move p;let _=replace(&mut p.a,bytes());I64.from(q.a.len())",
            "B001",
        ),
        (
            "var a=bytes();var b=bytes();let _=replace(&mut a,b);I64.from(b.len())",
            "B001",
        ),
        ("var x=1;swap(&mut x,&mut x);x", "B002"),
        (
            "var x=1;var r=&mut x;let child=&mut *r;let old=replace(&mut r,move child);*old=2;*r=3;x",
            "B002",
        ),
        (
            "var a=bytes();var b=bytes();var x=Row{piece:a.view()};var y=Row{piece:b.view()};let p=choose(&mut x,&mut y);let old=replace(p,Row{piece:b\"N\"});b.push(65);I64.from(old.piece.len())",
            "B002",
        ),
        (
            "var owner=bytes();var other=bytes();var slot=&owner;let old=replace(&mut slot,{let moved=move owner;owner=bytes();&other});I64.from(old.len())",
            "B002",
        ),
        ("var x=1;let _=replace(&mut x,{x=3;2});x", "B002"),
        ("var x=1;let p=&x;let _=replace(&mut x,2);*p", "B002"),
        (
            "var x=1;var y=2;var z=3;var r=&mut x;let _=replace(&mut r,{r=&mut y;&mut z});x+y+z",
            "B002",
        ),
        (
            "var x=1;var y=2;var r=&mut x;let child=&mut *r;let old=replace(&mut r,&mut y);*old=5;*child=4;x+y",
            "B002",
        ),
        (
            "var x=1;var y=2;var h=Holder{p:&mut x};let p=&h;let _=replace(&mut p.p,&mut y);x+y",
            "B004",
        ),
        (
            "var r:Result[I64,IoError]=Ok(1);replace(&mut r,Err(IoError.Read));0",
            "T003",
        ),
        ("var x:I8=1;var y:I64=2;swap(&mut x,&mut y);0", "T001"),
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
        "fn bad['a,'b](a:&mut &'a I64,b:&mut &'b I64)->Unit{swap(a,b)}\nfn main()->I64{0}",
        "fn bad['a](a:&mut &'a I64,b:&'static I64)->&'a I64{replace(a,b)}\nfn main()->I64{0}",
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
fn native_independent_fixed_data_receivers_compose_through_ordinary_helpers() {
    let directory = Directory::new();
    directory.write("slots.vro", r#"
pub fn exchange['s,'a](left:&'s mut &'a mut I64,right:&'s mut &'a mut I64)->Unit{
 swap(&mut *left,&mut *right)
}
pub fn keep['s,'a](left:&'s mut &'a mut I64,right:&'s mut &'a mut I64)->Unit{}
pub fn equivalent['s,'t,'a](left:&'s mut &'a mut I64,right:&'t mut &'a mut I64)->Unit where 's:'t,'t:'s{
 swap(&mut *left,&mut *right)
}
pub fn exchange_populations['s,'a](left:&'s mut List[&'a mut I64],right:&'s mut List[&'a mut I64])->Unit{
 swap(&mut *left,&mut *right)
}
"#);
    let binary = directory.build(
        r#"
import "slots.vro"
fn apply['s,'a](left:&'s mut List[&'a mut I64],right:&'s mut List[&'a mut I64])->Unit{
 slots.exchange_populations(left,right)
}
fn main()->Result[I64,IoError]{
 var x=1;var y=2
 {
  var a=&mut x;var b=&mut y
  slots.exchange(&mut a,&mut b);print_i64(*a)?;print_i64(*b)?
  slots.keep(&mut a,&mut b);print_i64(*a)?;print_i64(*b)?
  slots.equivalent(&mut a,&mut b);print_i64(*a)?;print_i64(*b)?
 }
 print_i64(x+y)?
 var z=3;var w=4
 {
  var left:List[&mut I64]=list();left.push(&mut x);left.push(&mut y)
  var right:List[&mut I64]=list();right.push(&mut z);right.push(&mut w)
  apply(&mut left,&mut right)
  print_i64(*left.at(0))?;print_i64(*left.at(1))?
  print_i64(*right.at(0))?;print_i64(*right.at(1))?
  apply(&mut left,&mut right)
  print_i64(*left.at(0))?;print_i64(*left.at(1))?
  print_i64(*right.at(0))?;print_i64(*right.at(1))?
 }
 x=5;y=6;z=7;w=8;print_i64(x+y+z+w)?;Ok(0)
}
"#,
        "independent-receivers",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"2\n1\n2\n1\n1\n2\n3\n3\n4\n1\n2\n1\n2\n3\n4\n26\n",
        b"",
    );
}

#[test]
fn joint_storage_origins_preserve_outside_loans_and_rigid_limits() {
    for (source, code, conflicting_use) in [
        (
            r#"
fn launder['s,'a](left:&'s mut &'a mut I64,right:&'s mut &'a mut I64)->Unit{
 *left=&mut **right
}
fn main()->I64{0}
"#,
            "B003",
            "&mut **right",
        ),
        (
            r#"
fn touch['s,'a](left:&'s mut &'a mut I64,right:&'s mut &'a mut I64)->Unit{}
fn main()->I64{
 var x=1;var y=2;var a=&mut x;var b=&mut y
 let held=&*a
 touch(&mut a,&mut b)
 *held
}
"#,
            "B002",
            "a",
        ),
        (
            r#"
fn lend['s,'a](left:&'s mut &'a mut I64,right:&'s mut &'a mut I64)->&'s mut I64{
 swap(&mut *left,&mut *right)
 &mut **left
}
fn main()->I64{
 var x=1;var y=2;var a=&mut x;var b=&mut y
 let child=lend(&mut a,&mut b)
 *a+*child
}
"#,
            "B002",
            "*a",
        ),
        (
            r#"
fn touch['s,'a](left:&'s mut &'a mut I64,right:&'s mut &'a mut I64)->Unit where 's:'a{}
fn main()->I64{
 var x=1;var y=2;var a=&mut x;var b=&mut y
 touch(&mut a,&mut b)
 *a+*b
}
"#,
            "B003",
            "touch(&mut a,&mut b)",
        ),
        (
            r#"
fn touch['s,'t,'a](left:&'s mut &'a mut I64,right:&'t mut &'a mut I64)->Unit{}
fn main()->I64{
 var x=1;var y=2;var a=&mut x;var b=&mut y
 touch(&mut a,&mut b)
 *a+*b
}
"#,
            "B002",
            "*a",
        ),
    ] {
        let error = vero::check_source(source)
            .err()
            .expect("loan or rigid-bound restriction");
        assert_eq!(error.code, code, "{source}\n{error:?}");
        assert_eq!(
            &source[error.span.start..error.span.end],
            conflicting_use,
            "{error:?}"
        );
    }
}

#[test]
fn native_nested_pointee_populations_compose_without_promising_membership() {
    let directory = Directory::new();
    directory.write(
        "pointees.vro",
        r#"
pub type Slots['p,'data]=List[&'p mut &'data mut I64]
pub fn forward['p,'data](xs:Slots['p,'data])->Slots['p,'data]{xs}
pub fn relay['p,'data](xs:Slots['p,'data])->Slots['p,'data]{forward(xs)}
pub fn collect['p,'data](a:&'p mut &'data mut I64,b:&'p mut &'data mut I64)->Slots['p,'data]{
 var xs:Slots['p,'data]=list();xs.push(a);xs.push(b);relay(xs)
}
pub fn clear['p,'data](xs:Slots['p,'data])->Slots['p,'data]{list()}
"#,
    );
    let binary = directory.build(
        r#"
import "pointees.vro"
fn main()->Result[I64,IoError]{
 var a=1;var b=2;var ra=&mut a;var rb=&mut b
 {
  let xs=pointees.collect(&mut ra,&mut rb)
  let out=pointees.forward(xs)
  let twice=pointees.forward(out)
  let composed=pointees.relay(twice)
  print_i64(**composed.at(0))?
  let _=pointees.clear(composed)
 }
 print_i64(*ra)?;print_i64(*rb)?
 a=3;b=4;print_i64(a+b)?;Ok(0)
}
"#,
        "nested-pointees",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n1\n2\n7\n",
        b"",
    );
}

#[test]
fn nested_collection_results_keep_getters_readonly_and_carriers_borrowed() {
    let definition =
        "fn forward['p,'data](xs:List[&'p mut &'data mut I64])->List[&'p mut &'data mut I64]{xs}\n";
    for (tail, code, conflicting_use) in [
        ("**out.at(0)=9;0", "B004", "**out.at(0)"),
        ("let held=&**out.at(0);let _=out;*held", "B002", "out"),
    ] {
        let source = format!(
            "{definition}fn main()->I64{{var a=1;var b=2;var ra=&mut a;var rb=&mut b;var xs:List[&mut &mut I64]=list();xs.push(&mut ra);xs.push(&mut rb);let out=forward(xs);{tail}}}"
        );
        let error = vero::check_source(&source)
            .err()
            .expect("getter or carrier access admitted");
        assert_eq!(error.code, code, "{error:?}");
        assert_eq!(&source[error.span.start..error.span.end], conflicting_use);
    }
}

// A call may populate an empty borrowed slot. Its conditional data must stay
// separate from metadata without guessing the helper's tag or dropping its loans.
#[test]
fn native_borrowed_empty_slots_remain_writable_after_ordinary_helpers() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
enum Slot['a]{Present(&'a mut I64),Empty}
struct State['a]{slot:Slot['a],counter:I64}
fn opaque['a](slot:&mut Slot['a])->Unit{}
fn clear['a](state:&mut State['a])->Unit{
    state.slot=Slot.Empty
    opaque(&mut state.slot)
    state.slot=Slot.Empty
    state.counter=state.counter+1
}
fn relay['a](state:&mut State['a])->Unit{clear(&mut *state)}
fn main()->Result[I64,IoError]{
    var n=7;var m=9
    {
        var state=State{slot:Slot.Present(&mut n),counter:0}
        var i=0
        while i<2{relay(&mut state);i=i+1}
        state.slot=Slot.Present(&mut m)
        opaque(&mut state.slot)
        match &state.slot{Slot.Present(p)=>{print_i64(**p)?},Slot.Empty=>{print_i64(0)?}}
        print_i64(state.counter)?
    }
    n=11;m=13;print_i64(n)?;print_i64(m)?;Ok(0)
}
"#,
        "borrowed-empty",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"9\n2\n11\n13\n",
        b"",
    );
}

// Exercise the explicit reference entry point: scalar reads are allowed before
// activation, descriptor-slot protection does not freeze a separate pointee,
// and canceled addresses must not obstruct the dying owner's Drop.
#[test]
fn native_exchange_activates_after_reads_and_cancels_before_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Guard{tag:I64}
impl Drop for Guard{fn drop(self:&mut Guard)->Unit{let _=print_i64(self.tag)}}
fn escape()->I64{var g=Guard{tag:20};replace(&mut g,{return 5})}
fn main()->I64{
    var n=3;let old=replace(&mut n,n+1);
    let _=print_i64(old);let _=print_i64(n);
    var a=1;var b=2;var p=&mut a;
    let prior=replace(&mut p,{*p=7;&mut b});
    let _=print_i64(*prior);let _=print_i64(*p);
    let _=print_i64(escape());0
}
"#,
        "activation",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"3\n4\n7\n2\n20\n5\n",
        b"",
    );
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
pub fn extract(c:&mut Cell)->Bytes{match replace(&mut c.value,Optional.None){Optional.Some(b)=>{move b},Optional.None=>{bytes()}}}
pub struct Refs['a]{pub a:&'a mut I64,pub b:&'a mut I64}
pub fn references['a](var a:&'a mut I64,var b:&'a mut I64)->Refs['a]{swap(&mut a,&mut b);Refs{a:a,b:b}}
pub fn take_old['a](var a:&'a mut I64,b:&'a mut I64)->Refs['a]{let previous=replace[&'a mut I64](&mut a,b);Refs{a:a,b:previous}}
pub fn destination['a](c:&'a mut Cell)->&'a mut Cell{let _=print_view(b"L");move c}
pub fn fresh()->Bytes{let _=print_view(b"R");var b=bytes();b.push(67);move b}
pub fn fail()->Result[Bytes,IoError]{let _=print_view(b"F");Err(IoError.Read)}
pub fn attempt(b:&mut Bytes)->Result[I64,IoError]{let old=replace[Buffer](b,fail()?);Ok(I64.from(old.len()))}
"#);
    let binary=directory.build(r#"
import "cells.vro" as c
fn main()->Result[I64,IoError]{
    var cell=c.new()
    let a=c.extract(&mut cell)
    print_view(a.view())?
    var old=replace[c.Buffer](&mut (*c.destination(&mut cell)).other,c.fresh())
    print_view(old.view())?
    swap[Bytes](&mut cell.other,&mut old)
    print_view(cell.other.view())?
    print_view(old.view())?
    var left=1;var right=2;var r=&mut left;var s=&mut right
    let c.Refs{a:r,b:s}=c.references(r,s)
    *r=7;*s=8
    print_i64(*r+*s)?
    var third=3
    let c.Refs{a:r,b:previous}=c.take_old(r,&mut third)
    *previous=9;*r=10
    print_i64(right)?
    print_i64(third)?
    var x:I8=1;var y:I8=2
    swap[I8](&mut x,&mut y)
    let prior=replace(&mut x,7)
    print_i64(I64.from(prior+x))?
    var first=11;var second=12;var pointer=&mut first
    swap(&mut *pointer,&mut *{pointer=&mut second;move pointer})
    print_i64(first)?;print_i64(second)?
    var f:F32=-0.0;var g:F32=1.0
    swap(&mut f,&mut g)
    let zero=replace(&mut g,2.0)
    print_i64(if 1.0/zero== -F32.INFINITY && f==1.0{1}else{0})?
    match c.attempt(&mut cell.other){Ok(n)=>{print_i64(n)?},Err(_)=>{print_view(cell.other.view())?}}
    var d=bytes();d.push(68)
    var spare=c.Optional.Some(move d)
    swap(&mut cell.value,&mut spare)
    match spare{c.Optional.None=>{print_view(b"N")?},c.Optional.Some(b)=>{print_view(b.view())?}}
    var data_a=bytes();data_a.push(81);var data_b=bytes();data_b.push(82)
    var row=c.Row{piece:data_a.view()};var other=c.Row{piece:data_b.view()}
    let destination=c.choose(&mut row,&mut other)
    let displaced=replace(destination,c.Row{piece:b"S"})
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
    let hidden=directory.write("private.vro","import \"cells.vro\" as c\nfn main()->I64{var b=bytes();let _=replace[c.Hidden](&mut b,bytes());0}");
    let error = vero::compile(&hidden).err().unwrap();
    assert!(error.contains("N003"), "{error}");
}
