use crate::support;
use std::process::Command;
use support::{Directory, expect};

const TYPES: &str = r#"
enum Pick[origin a]{Empty,Full(mut[a] i64)}
fn identity[origin a](value:Pick[origin a])->Pick[origin a]{move value}
fn read[origin a](value:Pick[origin a])->i64{match value{Pick.Empty=>{0},Pick.Full(p)=>{deref p}}}
fn choose[origin a](left:mut[a] i64,right:mut[a] i64,first:bool)->Result[mut[a] i64,mut[a] i64]{if first{Ok(move left)}else{Err(move right)}}
fn child[origin slot,origin a](slot:mut[slot] Pick[origin a])->Pick[origin slot]{match mut deref slot{Pick.Empty=>{Pick.Empty},Pick.Full(p)=>{Pick.Full(mut deref deref p)}}}
fn install[origin slot,origin a](slot:mut[slot] Pick[origin a],value:mut[a] i64)->Pick[origin slot]{deref slot=Pick.Full(move value);child(mut deref slot)}
fn select[origin a](optional:Pick[origin a],actual:mut[a] i64)->mut[a] i64{move actual}
"#;

#[test]
fn finite_payloads_forward_empty_values_and_keep_conditional_slot_lineage() {
    for body in [
        "let empty:Pick[origin static]=Pick.Empty;read(identity(move empty))",
        "var n=7;read(identity(Pick.Full(mut n)))",
        "var n=7;var slot:Pick=Pick.Empty;let child=install(mut slot,mut n);let _=read(move child);read(move slot)",
        "var n=7;var m=8;let r=choose(mut n,mut m,true);match r{Ok(p)=>{deref p},Err(p)=>{deref p}}",
        "let empty:Pick[origin static]=Pick.Empty;match empty{Pick.Empty=>{0},Pick.Full(p)=>{deref p}}",
        "var n=7;let empty:Pick=Pick.Empty;deref select(move empty,mut n)",
        // Whole exchange gives each child its own continuing descriptor storage.
        "var n=7;var m=8;var slot=Pick.Full(mut n);var previous=replace(mut slot,Pick.Full(mut m));let old=child(mut previous);let fresh=child(mut slot);read(move old)+read(move fresh)",
    ] {
        vero::check_source(&format!("{TYPES}\nfn main()->i64{{{body}}}")).unwrap();
    }
}

#[test]
fn conditional_postconditions_do_not_waive_suspended_parents() {
    vero::check_source(&format!("{TYPES}\nfn main()->i64{{0}}")).unwrap();
    // Lending, unlike whole exchange, protects the original descriptor slot.
    let source = format!(
        "{TYPES}\nfn main()->i64{{var n=7;var m=8;var slot=Pick.Full(mut n);let old=child(mut slot);slot=Pick.Full(mut m);let fresh=child(mut slot);read(move old)+read(move fresh)}}"
    );
    let error = vero::check_source(&source)
        .err()
        .expect("live child must prevent replacement");
    assert_eq!(error.code, "B002", "{}", error.message);
    assert_eq!(&source[error.span.start..error.span.end], "slot");
    assert!(error.span.start >= source.find("fn main").unwrap());
    let ghost = "fn ghost()->Pick[origin static]{ghost()}";
    for body in [
        "let v=ghost();read(move v)",
        "let v=ghost();match v{Pick.Empty=>{0},Pick.Full(p)=>{deref p}}",
    ] {
        // Check only: ghost cannot return, so the following payload use never
        // executes. Normal-return readiness is not established publication.
        vero::check_source(&format!("{TYPES}\n{ghost}\nfn main()->i64{{{body}}}")).unwrap();
    }
    for body in [
        "var n=7;var slot:Pick=Pick.Empty;let child=install(mut slot,mut n);let value=read(move slot);let _=read(move child);value",
        "var n=7;let p=mut n;let child=ref deref p;let value=read(Pick.Full(move p));value+deref child",
        "var n=7;var slot=Pick.Full(mut n);match ref slot{Pick.Empty=>{0},Pick.Full(p)=>{slot=Pick.Empty;deref deref p}}",
    ] {
        let error = vero::check_source(&format!("{TYPES}\nfn main()->i64{{{body}}}"))
            .err()
            .expect("suspended parent must fail");
        assert_eq!(error.code, "B002", "{}", error.message);
    }
    vero::check_source(&format!("{TYPES}\n{ghost}\nfn conditional(p:mut[static] i64)->i64{{deref select(ghost(),move p)}}\nfn main()->i64{{0}}")).unwrap();
    let error=vero::check_source(&format!("{TYPES}\nfn main()->i64{{var n=7;let slot=Pick.Full(mut n);match ref slot{{Pick.Empty=>{{}},Pick.Full(p)=>{{deref deref p=8}}}};0}}")).err().expect("read matching cannot grant mutation");
    assert_eq!(error.code, "B004", "{}", error.message);
}

#[test]
fn error_edges_and_original_scalar_pointer_slots_keep_conditional_authority() {
    let headers = r#"
fn maybe[origin slot,origin a](slot:mut[slot] Pick[origin a],p:mut[a] i64,fail:bool)->Result[Pick[origin slot],IoError]{if fail{return Err(IoError.Read)};Ok(install(mut deref slot,move p))}
fn pointer[origin slot,origin data](var target:mut[slot] mut[data] i64,other:mut[slot] mut[data] i64)->Pick[origin slot]{target=move other;Pick.Full(mut deref deref target)}
struct Pointers[origin a]{original:mut[a] i64,target:mut[a] i64}
fn pointer_owned[origin a](var target:mut[a] i64,other:mut[a] i64)->Pointers[origin a]{let original=replace(mut target,move other);Pointers{original:move original,target:move target}}
fn sparse[origin a](var r:Result[mut[a] i64,IoError])->Result[i64,IoError]{let p=r?;Ok(deref p)}
"#;
    for body in [
        "var n=7;var slot:Pick=Pick.Empty;match maybe(mut slot,mut n,true){Ok(v)=>{read(move v)},Err(_)=>{read(move slot)}}",
        // A named owning result promises joint usability; borrowed post-slots do not.
        "var a=1;var b=2;let Pointers{original:p,target:q}=pointer_owned(mut a,mut b);let v=Pick.Full(mut deref q);let _=read(move v);deref p+deref q",
        "var n=7;let r:Result[mut i64,IoError]=Err(IoError.Read);match sparse(move r){Ok(n)=>{n},Err(_)=>{0}}",
    ] {
        vero::check_source(&format!("{TYPES}\n{headers}\nfn main()->i64{{{body}}}")).unwrap();
    }
    for body in [
        "var n=7;var slot:Pick=Pick.Empty;let r=maybe(mut slot,mut n,false);let parent=read(move slot);let child=match r{Ok(v)=>{read(move v)},Err(_)=>{0}};parent+child",
        "var a=1;var b=2;var p=mut a;var q=mut b;let v=pointer(mut p,mut q);let bad=deref q;bad+read(move v)",
    ] {
        let error = vero::check_source(&format!("{TYPES}\n{headers}\nfn main()->i64{{{body}}}"))
            .err()
            .expect("success-only authority cannot repair conflicting slots");
        assert_eq!(error.code, "B002", "{}", error.message);
    }
}

const CLEANUP: &str = r#"
struct Edit[origin a]{value:mut[a] i64}
impl[origin a] Drop for Edit[origin a]{fn drop(self:mut Edit[origin a])->void{deref self.value=deref self.value+1}}
enum Work[origin a]{Empty,Left(Edit[origin a]),Right(Edit[origin a])}
struct Outer[origin a]{work:Work[origin a]}
impl[origin a] Drop for Outer[origin a]{fn drop(self:mut Outer[origin a])->void{let old=replace(mut self.work,Work.Empty);let _=move old}}
enum Direct[origin a]{Empty,Full(mut[a] i64)}
impl[origin a] Drop for Direct[origin a]{fn drop(self:mut Direct[origin a])->void{match mut deref self{Direct.Empty=>{},Direct.Full(p)=>{deref deref p=deref deref p+1}}}}
fn error()->Result[void,IoError]{Err(IoError.Read)}
fn fail[origin a](work:Work[origin a])->Result[void,IoError]{error()?;Ok(())}
"#;

#[test]
fn native_conditional_cleanup_visits_selected_payloads_after_enclosing_hooks() {
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{CLEANUP}
fn main()->i64{{
    var n=0
    var m=10
    {{let empty:Work[origin static]=Work.Empty}}
    {{var work=Work.Left(Edit{{value:mut n}});work=Work.Right(Edit{{value:mut m}})}}
    let _=print_i64(n)
    let _=print_i64(m)
    {{let outer=Outer{{work:Work.Left(Edit{{value:mut n}})}}}}
    let _=print_i64(n)
    match fail(Work.Right(Edit{{value:mut m}})){{Ok(_)=>{{}},Err(_)=>{{}}}}
    let _=print_i64(m)
    {{let empty:Direct[origin static]=Direct.Empty}}
    {{let direct=Direct.Full(mut n)}}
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
        "{CLEANUP}\nfn main()->i64{{var n=0;let work=Work.Left(Edit{{value:mut n}});n}}"
    ))
    .err()
    .expect("cleanup cannot waive suspension");
    assert_eq!(error.code, "B002", "{}", error.message);
    // A cleanup postcondition is conditional on construction returning.
    vero::check_source(&format!(
        "{CLEANUP}\nfn ghost()->Work[origin static]{{ghost()}}\nfn main()->i64{{let work=ghost();0}}"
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
fn main()->i64{{
    let empty:Pick[origin static]=Pick.Empty
    let _=print_i64(read(identity(move empty)))
    var n=7
    let _=print_i64(read(identity(Pick.Full(mut n))))
    var m=8
    let r=choose(mut n,mut m,false)
    let _=print_i64(match r{{Ok(p)=>{{deref p}},Err(p)=>{{deref p}}}})
    var slot:Pick=Pick.Empty
    let installed=install(mut slot,mut n)
    let _=print_i64(read(move installed))
    let _=print_i64(read(move slot))
    var slot=Pick.Full(mut n)
    var previous=replace(mut slot,Pick.Full(mut m))
    let old=child(mut previous)
    let fresh=child(mut slot)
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
