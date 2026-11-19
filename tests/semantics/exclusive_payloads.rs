use crate::support;
use std::process::Command;
use support::{Directory, expect};

const TYPES: &str = r#"
enum Pick['a]{Empty,Full(&'a mut I64)}
fn identity['a](value:Pick['a])->Pick['a]{move value}
fn read['a](value:Pick['a])->I64{match value{Pick.Empty=>{0},Pick.Full(p)=>{deref p}}}
fn choose['a](left:&'a mut I64,right:&'a mut I64,first:Bool)->Result[&'a mut I64,&'a mut I64]{if first{Ok(move left)}else{Err(move right)}}
fn child['slot,'a](slot:&'slot mut Pick['a])->Pick['slot]{match &mut deref slot{Pick.Empty=>{Pick.Empty},Pick.Full(p)=>{Pick.Full(&mut deref deref p)}}}
fn install['slot,'a](slot:&'slot mut Pick['a],value:&'a mut I64)->Pick['slot]{deref slot=Pick.Full(move value);child(&mut deref slot)}
fn select['a](optional:Pick['a],actual:&'a mut I64)->&'a mut I64{move actual}
"#;

#[test]
fn finite_payloads_forward_empty_values_and_keep_conditional_slot_lineage() {
    for body in [
        "let empty:Pick['static]=Pick.Empty;read(identity(move empty))",
        "var n=7;read(identity(Pick.Full(&mut n)))",
        "var n=7;var slot:Pick=Pick.Empty;let child=install(&mut slot,&mut n);let _=read(move child);read(move slot)",
        "var n=7;var m=8;let r=choose(&mut n,&mut m,true);match r{Ok(p)=>{deref p},Err(p)=>{deref p}}",
        "let empty:Pick['static]=Pick.Empty;match empty{Pick.Empty=>{0},Pick.Full(p)=>{deref p}}",
        "var n=7;let empty:Pick=Pick.Empty;deref select(move empty,&mut n)",
        // Whole exchange gives each child its own continuing descriptor storage.
        "var n=7;var m=8;var slot=Pick.Full(&mut n);var previous=replace(&mut slot,Pick.Full(&mut m));let old=child(&mut previous);let fresh=child(&mut slot);read(move old)+read(move fresh)",
    ] {
        vero::check_source(&format!("{TYPES}\nfn main()->I64{{{body}}}")).unwrap();
    }
}

#[test]
fn conditional_postconditions_do_not_waive_suspended_parents() {
    vero::check_source(&format!("{TYPES}\nfn main()->I64{{0}}")).unwrap();
    // Lending, unlike whole exchange, protects the original descriptor slot.
    let source = format!(
        "{TYPES}\nfn main()->I64{{var n=7;var m=8;var slot=Pick.Full(&mut n);let old=child(&mut slot);slot=Pick.Full(&mut m);let fresh=child(&mut slot);read(move old)+read(move fresh)}}"
    );
    let error = vero::check_source(&source)
        .err()
        .expect("live child must prevent replacement");
    assert_eq!(error.code, "B002", "{}", error.message);
    assert_eq!(&source[error.span.start..error.span.end], "slot");
    assert!(error.span.start >= source.find("fn main").unwrap());
    let ghost = "fn ghost()->Pick['static]{ghost()}";
    for body in [
        "let v=ghost();read(move v)",
        "let v=ghost();match v{Pick.Empty=>{0},Pick.Full(p)=>{deref p}}",
    ] {
        // Check only: ghost cannot return, so the following payload use never
        // executes. Normal-return readiness is not established publication.
        vero::check_source(&format!("{TYPES}\n{ghost}\nfn main()->I64{{{body}}}")).unwrap();
    }
    for body in [
        "var n=7;var slot:Pick=Pick.Empty;let child=install(&mut slot,&mut n);let value=read(move slot);let _=read(move child);value",
        "var n=7;let p=&mut n;let child=&deref p;let value=read(Pick.Full(move p));value+deref child",
        "var n=7;var slot=Pick.Full(&mut n);match &slot{Pick.Empty=>{0},Pick.Full(p)=>{slot=Pick.Empty;deref deref p}}",
    ] {
        let error = vero::check_source(&format!("{TYPES}\nfn main()->I64{{{body}}}"))
            .err()
            .expect("suspended parent must fail");
        assert_eq!(error.code, "B002", "{}", error.message);
    }
    vero::check_source(&format!("{TYPES}\n{ghost}\nfn conditional(p:&'static mut I64)->I64{{deref select(ghost(),move p)}}\nfn main()->I64{{0}}")).unwrap();
    let error=vero::check_source(&format!("{TYPES}\nfn main()->I64{{var n=7;let slot=Pick.Full(&mut n);match &slot{{Pick.Empty=>{{}},Pick.Full(p)=>{{deref deref p=8}}}};0}}")).err().expect("read matching cannot grant mutation");
    assert_eq!(error.code, "B004", "{}", error.message);
}

#[test]
fn error_edges_and_original_scalar_pointer_slots_keep_conditional_authority() {
    let headers = r#"
fn maybe['slot,'a](slot:&'slot mut Pick['a],p:&'a mut I64,fail:Bool)->Result[Pick['slot],IoError]{if fail{return Err(IoError.Read)};Ok(install(&mut deref slot,move p))}
fn pointer['slot,'data](var target:&'slot mut &'data mut I64,other:&'slot mut &'data mut I64)->Pick['slot]{target=move other;Pick.Full(&mut deref deref target)}
struct Pointers['a]{original:&'a mut I64,target:&'a mut I64}
fn pointer_owned['a](var target:&'a mut I64,other:&'a mut I64)->Pointers['a]{let original=replace(&mut target,move other);Pointers{original:move original,target:move target}}
fn sparse['a](var r:Result[&'a mut I64,IoError])->Result[I64,IoError]{let p=r?;Ok(deref p)}
"#;
    for body in [
        "var n=7;var slot:Pick=Pick.Empty;match maybe(&mut slot,&mut n,true){Ok(v)=>{read(move v)},Err(_)=>{read(move slot)}}",
        // A named owning result promises joint usability; borrowed post-slots do not.
        "var a=1;var b=2;let Pointers{original:p,target:q}=pointer_owned(&mut a,&mut b);let v=Pick.Full(&mut deref q);let _=read(move v);deref p+deref q",
        "var n=7;let r:Result[&mut I64,IoError]=Err(IoError.Read);match sparse(move r){Ok(n)=>{n},Err(_)=>{0}}",
    ] {
        vero::check_source(&format!("{TYPES}\n{headers}\nfn main()->I64{{{body}}}")).unwrap();
    }
    for body in [
        "var n=7;var slot:Pick=Pick.Empty;let r=maybe(&mut slot,&mut n,false);let parent=read(move slot);let child=match r{Ok(v)=>{read(move v)},Err(_)=>{0}};parent+child",
        "var a=1;var b=2;var p=&mut a;var q=&mut b;let v=pointer(&mut p,&mut q);let bad=deref q;bad+read(move v)",
    ] {
        let error = vero::check_source(&format!("{TYPES}\n{headers}\nfn main()->I64{{{body}}}"))
            .err()
            .expect("success-only authority cannot repair conflicting slots");
        assert_eq!(error.code, "B002", "{}", error.message);
    }
}

const CLEANUP: &str = r#"
struct Edit['a]{value:&'a mut I64}
impl['a] Drop for Edit['a]{fn drop(self:&mut Edit['a])->void{deref self.value=deref self.value+1}}
enum Work['a]{Empty,Left(Edit['a]),Right(Edit['a])}
struct Outer['a]{work:Work['a]}
impl['a] Drop for Outer['a]{fn drop(self:&mut Outer['a])->void{let old=replace(&mut self.work,Work.Empty);let _=move old}}
enum Direct['a]{Empty,Full(&'a mut I64)}
impl['a] Drop for Direct['a]{fn drop(self:&mut Direct['a])->void{match &mut deref self{Direct.Empty=>{},Direct.Full(p)=>{deref deref p=deref deref p+1}}}}
fn error()->Result[void,IoError]{Err(IoError.Read)}
fn fail['a](work:Work['a])->Result[void,IoError]{error()?;Ok(())}
"#;

#[test]
fn native_conditional_cleanup_visits_selected_payloads_after_enclosing_hooks() {
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{CLEANUP}
fn main()->I64{{
    var n=0
    var m=10
    {{let empty:Work['static]=Work.Empty}}
    {{var work=Work.Left(Edit{{value:&mut n}});work=Work.Right(Edit{{value:&mut m}})}}
    let _=print_i64(n)
    let _=print_i64(m)
    {{let outer=Outer{{work:Work.Left(Edit{{value:&mut n}})}}}}
    let _=print_i64(n)
    match fail(Work.Right(Edit{{value:&mut m}})){{Ok(_)=>{{}},Err(_)=>{{}}}}
    let _=print_i64(m)
    {{let empty:Direct['static]=Direct.Empty}}
    {{let direct=Direct.Full(&mut n)}}
    let _=print_i64(n)
    0
}}
"#
        ),
        "finite-exclusive-cleanup",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n11\n2\n12\n3\n",
        b"",
    );
}

#[test]
fn conditional_cleanup_retains_children_without_requiring_termination() {
    let error = vero::check_source(&format!(
        "{CLEANUP}\nfn main()->I64{{var n=0;let work=Work.Left(Edit{{value:&mut n}});n}}"
    ))
    .err()
    .expect("cleanup cannot waive suspension");
    assert_eq!(error.code, "B002", "{}", error.message);
    // A cleanup postcondition is conditional on construction returning.
    vero::check_source(&format!(
        "{CLEANUP}\nfn ghost()->Work['static]{{ghost()}}\nfn main()->I64{{let work=ghost();0}}"
    ))
    .unwrap();
}

#[test]
fn native_finite_payloads_use_only_initialized_selected_roles() {
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{TYPES}
fn main()->I64{{
    let empty:Pick['static]=Pick.Empty
    let _=print_i64(read(identity(move empty)))
    var n=7
    let _=print_i64(read(identity(Pick.Full(&mut n))))
    var m=8
    let r=choose(&mut n,&mut m,false)
    let _=print_i64(match r{{Ok(p)=>{{deref p}},Err(p)=>{{deref p}}}})
    var slot:Pick=Pick.Empty
    let installed=install(&mut slot,&mut n)
    let _=print_i64(read(move installed))
    let _=print_i64(read(move slot))
    var slot=Pick.Full(&mut n)
    var previous=replace(&mut slot,Pick.Full(&mut m))
    let old=child(&mut previous)
    let fresh=child(&mut slot)
    let _=print_i64(read(move old)+read(move fresh))
    0
}}
"#
        ),
        "finite-exclusive-payloads",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"0\n7\n8\n7\n7\n15\n",
        b"",
    );
}
