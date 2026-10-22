mod support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

const HEADERS: &str = r#"
struct Holder['a]{parent:&'a mut I64}
enum Maybe['a]{Empty,Full(&'a mut I64)}
struct Parts['s,'d]{view:&'s &'d mut I64,child:&'d mut I64}
fn identity[T](value:T)->T{value}
fn inspect['a](value:&mut &'a mut I64,n:I64)->I64{**value+n}
"#;

#[test]
fn acquiring_a_suspended_value_is_invalid_in_every_owning_context() {
    for body in [
        "let saved=parent;*child=3;*saved",
        "let saved=move parent;*child=3;*saved",
        "let _=parent;*child=3;n",
        "let saved=Holder{parent};*child=3;*saved.parent",
        "let saved:Maybe= .Full(parent);*child=3;match saved{.Empty=>{0},.Full(p)=>{*p}}",
        "let Holder{parent:saved}=Holder{parent};*child=3;*saved",
        "match parent{saved=>{*child=3;*saved}}",
        "let saved=loop{break parent};*child=3;*saved",
        "let saved={parent};*child=3;*saved",
        "parent=parent;*child=3;n",
        "let saved=identity(parent);*child=3;*saved",
        "let old=replace(&mut parent,&mut spare);*child=3;*old",
        "let old=replace(&mut parent,child);*parent=3;*old",
        "var other=&mut spare;swap(&mut parent,&mut other);*child=3;*other",
    ] {
        let source = format!(
            "{HEADERS}\nfn main()->I64{{var n=1;var spare=2;var parent=&mut n;let child=&mut *parent;{body}}}"
        );
        let error = check_source(&source)
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(error.code, "B002", "{body}: {error:?}");
        if body == "let saved=parent;*child=3;*saved" {
            assert_eq!(&source[error.span.start..error.span.end], "parent");
            assert!(
                error
                    .related
                    .iter()
                    .any(|note| { &source[note.span.start..note.span.end] == "&mut *parent" }),
                "must identify the child that suspended acquisition: {error:?}"
            );
        }
    }
}

#[test]
fn shared_acquisition_checks_only_its_promised_readable_exposure() {
    for setup in [
        "let child=&mut *parent;let view=&parent;*child=3;**view",
        "let view=&parent;let child=&mut *parent;let copied=view;*child=3;**copied",
    ] {
        let source = format!("fn main()->I64{{var n=1;let parent=&mut n;{setup}}}");
        let error = check_source(&source)
            .err()
            .expect("shared exposure is suspended by an exclusive child");
        assert_eq!(error.code, "B002", "{error:?}");
        assert!(error.message.contains("live loan"), "{error:?}");
    }
    check_source("fn main()->I64{var n=1;let parent=&mut n;let view=&parent;let child=&*parent;let copied=view;**copied+*child}").unwrap();
}

#[test]
fn completed_aggregates_are_jointly_ready_even_before_immediate_projection() {
    for suffix in [";**value.view+*value.child", ".view;**value"] {
        let source = format!(
            "{HEADERS}\nfn main()->I64{{var n=1;let parent=&mut n;let value=Parts{{view:&parent,child:&mut *parent}}{suffix}}}"
        );
        let error = check_source(&source)
            .err()
            .expect("a later field suspended an earlier field");
        assert_eq!(error.code, "B002", "{error:?}");
        assert_eq!(
            &source[error.span.start..error.span.end],
            "Parts{view:&parent,child:&mut *parent}"
        );
        assert!(error.message.contains("jointly usable"), "{error:?}");
    }
}

#[test]
fn installation_rechecks_rhs_after_destination_preparation() {
    let source = format!(
        r#"
{HEADERS}
fn main()->I64{{
    var n=1;var spare=2
    let parent=&mut n;let other=&mut spare
    var saved=&other
    var child=Maybe.Empty
    *{{child=Maybe.Full(&mut *parent);&mut saved}}=&parent
    match child{{Maybe.Empty=>{{()}},Maybe.Full(p)=>{{*p=3}}}}
    **saved
}}
"#
    );
    let error = check_source(&source)
        .err()
        .expect("destination preparation suspended the RHS");
    assert_eq!(error.code, "B002", "{error:?}");
    assert_eq!(&source[error.span.start..error.span.end], "&parent");
    assert!(error.message.contains("live loan"), "{error:?}");
}

#[test]
fn local_readiness_checks_do_not_leave_call_holders_or_erase_real_children() {
    for body in [
        "let parent=&mut n;let child=&mut *parent;*child=3;*parent",
        "let parent=&mut n;let child=&mut *parent;*child=3;let saved=parent;*saved",
        "var parent=&mut n;let child=&mut *parent;parent=&mut spare;*child=3;*parent=4;n+spare",
        "var parent=&mut n;let child=&*parent;let answer=inspect(&mut parent,*child);answer",
        "var parent=&mut n;let child=&mut *parent;inspect(&mut parent,{*child=3;return 7})",
    ] {
        check_source(&format!(
            "{HEADERS}\nfn main()->I64{{var n=1;var spare=2;{body}}}"
        ))
        .unwrap_or_else(|error| panic!("{body}: {error:?}"));
    }
}

const NATIVE: &str = r#"
fn child['d](parent:&'d mut I64)->&'d mut I64{
    let result=&mut *parent
    result
}
fn detach['d](slot:&mut &'d mut I64,spare:&'d mut I64)->&'d mut I64{
    let parent=replace(&mut *slot,spare)
    &mut *parent
}
struct Trace{n:I64}
impl Drop for Trace{fn drop(self:&mut Trace)->Unit{let _=print_i64(self.n)}}
fn abandoned()->I64{
    var n=1
    var parent=&mut n
    let result=&mut *parent
    let trace=Trace{n:8}
    receive(&mut parent,{*result=3;return 7})
}
fn receive['d](slot:&mut &'d mut I64,n:I64)->I64{**slot+n}
fn main()->Result[I64,IoError]{
    var n=1
    var spare=2
    var parent=&mut n
    let detached=detach(&mut parent,&mut spare)
    let result=child(detached)
    *result=3
    print_i64(*result)?
    *parent=4
    print_i64(n+spare)?
    print_i64(abandoned())?
    Ok(0)
}
"#;

#[test]
fn native_detachment_preserves_long_children_and_cancellation_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(NATIVE, "readiness");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"3\n7\n8\n7\n",
        b"",
    );
}
