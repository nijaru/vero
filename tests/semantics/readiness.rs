use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

const HEADERS: &str = r#"
struct Holder['a]{parent:&'a mut I64}
enum Maybe['a]{Empty,Full(&'a mut I64)}
struct Parts['s,'d]{view:&'s &'d mut I64,child:&'d mut I64}
fn identity[T](value:T)->T{value}
fn inspect['a](value:&mut &'a mut I64,n:I64)->I64{deref deref value+n}
"#;

#[test]
fn acquiring_a_suspended_value_is_invalid_in_every_owning_context() {
    for body in [
        "let saved=parent;deref child=3;deref saved",
        "let saved=move parent;deref child=3;deref saved",
        "let _=parent;deref child=3;n",
        "let saved=Holder{parent};deref child=3;deref saved.parent",
        "let saved:Maybe= .Full(parent);deref child=3;match saved{.Empty=>{0},.Full(p)=>{deref p}}",
        "let Holder{parent:saved}=Holder{parent};deref child=3;deref saved",
        "match parent{saved=>{deref child=3;deref saved}}",
        "let saved=loop{break parent};deref child=3;deref saved",
        "let saved={parent};deref child=3;deref saved",
        "parent=parent;deref child=3;n",
        "let saved=identity(parent);deref child=3;deref saved",
        "let old=replace(&mut parent,&mut spare);deref child=3;deref old",
        "let old=replace(&mut parent,child);deref parent=3;deref old",
        "var other=&mut spare;swap(&mut parent,&mut other);deref child=3;deref other",
    ] {
        let source = format!(
            "{HEADERS}\nfn main()->I64{{var n=1;var spare=2;var parent=&mut n;let child=&mut deref parent;{body}}}"
        );
        let error = check_source(&source)
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(error.code, "B002", "{body}: {error:?}");
        if body == "let saved=parent;deref child=3;deref saved" {
            assert_eq!(&source[error.span.start..error.span.end], "parent");
            assert!(
                error
                    .related
                    .iter()
                    .any(|note| { &source[note.span.start..note.span.end] == "&mut deref parent" }),
                "must identify the child that suspended acquisition: {error:?}"
            );
        }
    }
}

#[test]
fn shared_acquisition_checks_only_its_promised_readable_exposure() {
    for setup in [
        "let child=&mut deref parent;let view=&parent;deref child=3;deref deref view",
        "let view=&parent;let child=&mut deref parent;let copied=view;deref child=3;deref deref copied",
    ] {
        let source = format!("fn main()->I64{{var n=1;let parent=&mut n;{setup}}}");
        let error = check_source(&source)
            .err()
            .expect("shared exposure is suspended by an exclusive child");
        assert_eq!(error.code, "B002", "{error:?}");
        assert!(error.message.contains("live loan"), "{error:?}");
    }
    check_source("fn main()->I64{var n=1;let parent=&mut n;let view=&parent;let child=&deref parent;let copied=view;deref deref copied+deref child}").unwrap();
}

const ALIASES: &str = r#"
struct Aliases['s,'a]{left:&'s Holder['a],right:&'s Holder['a]}
struct MixedAliases['s,'a,'b]{left:&'s Holder['a],right:&'s Holder['a],child:&'b mut I64}
fn aliases['s,'a](holder:&'s Holder['a])->Aliases['s,'a]{Aliases{left:holder,right:holder}}
fn read['s,'a](a:&'s Holder['a],b:&'s Holder['a])->I64{deref a.parent+deref b.parent}
fn choose['s,'a](a:&'s Holder['a],b:&'s Holder['a],first:Bool)->&'s Holder['a]{if first{a}else{b}}
"#;

#[test]
fn native_shared_aliases_observe_current_exclusive_descriptors_without_duplicating_them() {
    let source = format!(
        r#"
{HEADERS}
{ALIASES}
impl['a] Drop for Holder['a]{{fn drop(self:&mut Holder['a])->void{{deref self.parent=deref self.parent+1}}}}
fn main()->Result[I64,IoError]{{
    var n=7;var m=11
    {{
        let holder=Holder{{parent:&mut n}}
        let other=Holder{{parent:&mut m}}
        {{
            let direct=Aliases{{left:&holder,right:&holder}}
            print_i64(deref direct.left.parent+deref direct.right.parent)?
            let passed=identity(aliases(&holder))
            print_i64(read(passed.left,passed.right))?
            let selected=Aliases{{left:choose(&holder,&other,true),right:choose(&holder,&other,false)}}
            print_i64(read(selected.left,selected.right))?
        }}
        deref holder.parent=8
        print_i64(deref holder.parent)?
    }}
    print_i64(n)?;print_i64(m)?
    Ok(0)
}}
"#
    );
    let directory = Directory::new();
    let binary = directory.build(&source, "shared-observations");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"14\n14\n18\n8\n9\n12\n",
        b"",
    );
}

#[test]
fn shared_observation_aliasing_does_not_waive_exclusive_children_or_grant_writes() {
    for (code, body) in [
        (
            "B002",
            "let a=aliases(&holder);let child=&mut deref holder.parent;let observed=deref a.left.parent;deref child=9;observed",
        ),
        ("B004", "let a=aliases(&holder);deref a.left.parent=9;0"),
        (
            "B002",
            "let a=MixedAliases{left:&holder,right:&holder,child:&mut deref holder.parent};deref a.left.parent+deref a.child",
        ),
    ] {
        let source = format!(
            "{HEADERS}\n{ALIASES}\nfn main()->I64{{var n=7;let holder=Holder{{parent:&mut n}};{body}}}"
        );
        let error = check_source(&source)
            .err()
            .unwrap_or_else(|| panic!("accepted suspended or exclusive use: {body}"));
        assert_eq!(error.code, code, "{body}: {error:?}");
    }
}

#[test]
fn returned_shared_observations_cannot_read_a_later_suspended_parent() {
    for call in ["relay(&holder)", "identity(&holder)"] {
        let source = format!(
            r#"
{HEADERS}
fn relay['s,'a](holder:&'s Holder['a])->&'s Holder['a]{{holder}}
fn main()->I64{{
    var n=7
    let holder=Holder{{parent:&mut n}}
    let view={call}
    let child=&mut deref holder.parent
    let observed=deref view.parent
    deref child=9
    observed
}}
"#
        );
        let error = check_source(&source)
            .err()
            .expect("a returned observation must not become an independent exclusive peer");
        assert_eq!(error.code, "B002", "{call}: {error:?}");
        assert_eq!(
            &source[error.span.start..error.span.end],
            "deref view.parent"
        );
    }
}

#[test]
fn completed_aggregates_are_jointly_ready_even_before_immediate_projection() {
    for suffix in [
        ";deref deref value.view+deref value.child",
        ".view;deref deref value",
    ] {
        let source = format!(
            "{HEADERS}\nfn main()->I64{{var n=1;let parent=&mut n;let value=Parts{{view:&parent,child:&mut deref parent}}{suffix}}}"
        );
        let error = check_source(&source)
            .err()
            .expect("a later field suspended an earlier field");
        assert_eq!(error.code, "B002", "{error:?}");
        assert_eq!(
            &source[error.span.start..error.span.end],
            "Parts{view:&parent,child:&mut deref parent}"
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
    deref {{child=Maybe.Full(&mut deref parent);&mut saved}}=&parent
    match child{{Maybe.Empty=>{{()}},Maybe.Full(p)=>{{deref p=3}}}}
    deref deref saved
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
        "let parent=&mut n;let child=&mut deref parent;deref child=3;deref parent",
        "let parent=&mut n;let child=&mut deref parent;deref child=3;let saved=parent;deref saved",
        "var parent=&mut n;let child=&mut deref parent;parent=&mut spare;deref child=3;deref parent=4;n+spare",
        "var parent=&mut n;let child=&deref parent;let answer=inspect(&mut parent,deref child);answer",
        "var parent=&mut n;let child=&mut deref parent;inspect(&mut parent,{deref child=3;return 7})",
    ] {
        check_source(&format!(
            "{HEADERS}\nfn main()->I64{{var n=1;var spare=2;{body}}}"
        ))
        .unwrap_or_else(|error| panic!("{body}: {error:?}"));
    }
}

const NATIVE: &str = r#"
fn child['d](parent:&'d mut I64)->&'d mut I64{
    let result=&mut deref parent
    result
}
fn detach['d](slot:&mut &'d mut I64,spare:&'d mut I64)->&'d mut I64{
    let parent=replace(&mut deref slot,spare)
    &mut deref parent
}
struct Trace{n:I64}
impl Drop for Trace{fn drop(self:&mut Trace)->void{let _=print_i64(self.n)}}
fn abandoned()->I64{
    var n=1
    var parent=&mut n
    let result=&mut deref parent
    let trace=Trace{n:8}
    receive(&mut parent,{deref result=3;return 7})
}
fn receive['d](slot:&mut &'d mut I64,n:I64)->I64{deref deref slot+n}
fn main()->Result[I64,IoError]{
    var n=1
    var spare=2
    var parent=&mut n
    let detached=detach(&mut parent,&mut spare)
    let result=child(detached)
    deref result=3
    print_i64(deref result)?
    deref parent=4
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
