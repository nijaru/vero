use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

fn rejects(source: &str, code: &str) {
    let error = check_source(source)
        .err()
        .expect("invalid pattern accepted");
    assert_eq!(error.code, code, "{}\n{source}", error.message);
    assert!(error.span.start < error.span.end && error.span.end <= source.len());
}

#[test]
fn sequential_shadowing_resolves_initializers_before_fresh_local_identities() {
    for source in [
        "fn main()->i64{let n=1;let n=n+1;var n=n+1;n=4;n}",
        "fn main()->i64{let owner=Bytes.new();let view=owner.view();let owner=7;owner+i64.from(view.len())}",
        "struct Pair{a:i64,b:i64}\nfn main()->i64{let a=1;let Pair{a,b}=Pair{a:a+1,b:a};a+b}",
        "fn f(n:i64)->i64{let n=n+1;n}\nfn main()->i64{f(1)}",
    ] {
        check_source(source).unwrap();
    }
    rejects("fn f(n:i64,n:i64)->i64{n}\nfn main()->i64{0}", "N001");
    rejects("fn main()->i64{let n=n;0}", "N002");
    // Shadowing the holder cannot end its destructor's dependency on owner.
    rejects(
        r#"
struct Hold[origin a]{owner:ref[a] Bytes}
impl[origin a] Drop for Hold[origin a]{fn drop(self:mut Hold[origin a])->void{let _=self.owner.len()}}
fn main()->i64{var owner=Bytes.new();let h=Hold{owner:ref owner};let h=1;let taken=move owner;h}
"#,
        "B002",
    );
}

#[test]
fn recursive_patterns_check_completeness_duplicate_groups_and_consuming_drop() {
    let types =
        "struct Inner{a:Bytes,b:i64}\nstruct Outer{inner:Inner,n:i64}\nenum Event{Full(Outer)}\n";
    for body in [
        "let Outer{inner:Inner{a,b},..}=Outer{inner:Inner{a:Bytes.new(),b:2},n:3};i64.from(a.len())+b",
        "let e=Event.Full(Outer{inner:Inner{a:Bytes.new(),b:2},n:3});match e{Event.Full(Outer{inner:Inner{a,b},..})=>{i64.from(a.len())+b}}",
        "var e=Event.Full(Outer{inner:Inner{a:Bytes.new(),b:2},n:3});match mut e{Event.Full(Outer{inner:Inner{a,b},..})=>{a.push(65).unwrap();deref b=7;()}};match e{Event.Full(Outer{inner:Inner{a,b},..})=>{i64.from(a.len())+b}}",
        "let Outer{..}=Outer{inner:Inner{a:Bytes.new(),b:2},n:3};0",
        "let Outer{inner:Inner{a:_,b:_},n:_,..}=Outer{inner:Inner{a:Bytes.new(),b:2},n:3};0",
    ] {
        let source = format!("{types}fn main()->i64{{{body}}}");
        check_source(&source).unwrap_or_else(|error| panic!("{}\n{source}", error.message));
    }
    for (pattern, code) in [
        ("Outer{inner:Inner{a},..}", "T001"),
        ("Outer{inner:Inner{a:x,b:x},..}", "N001"),
        ("Outer{inner:Inner{a:x,b},n:x}", "N001"),
        ("Outer{inner:Inner{a,b},inner:_,..}", "N001"),
        ("Outer{inner:Inner{..,..},..}", "parse"),
        ("Outer{inner:Inner{a,b},other:_ ,..}", "N002"),
    ] {
        rejects(
            &format!(
                "{types}fn main()->i64{{let {pattern}=Outer{{inner:Inner{{a:Bytes.new(),b:2}},n:3}};0}}"
            ),
            code,
        );
        rejects(
            &format!(
                "{types}fn inspect(e:ref Event)->i64{{match e{{Event.Full({pattern})=>{{0}}}}}}\nfn main()->i64{{0}}"
            ),
            code,
        );
    }
    let drop_types = "struct Inner{n:Bytes}\nimpl Drop for Inner{fn drop(self:mut Inner)->void{}}\nstruct Outer{inner:Inner}\nenum Event{Full(Outer)}\n";
    check_source(&format!("{drop_types}fn f(e:ref Event)->i64{{match e{{Event.Full(Outer{{inner:Inner{{n}}}})=>{{i64.from(n.len())}}}}}}\nfn main()->i64{{0}}")).unwrap();
    rejects(
        &format!(
            "{drop_types}fn main()->i64{{let Outer{{inner:Inner{{n}}}}=Outer{{inner:Inner{{n:Bytes.new()}}}};i64.from(n.len())}}"
        ),
        "B001",
    );
    rejects(
        &format!(
            "{drop_types}fn main()->i64{{match Event.Full(Outer{{inner:Inner{{n:Bytes.new()}}}}){{Event.Full(Outer{{inner:Inner{{n}}}})=>{{i64.from(n.len())}}}}}}"
        ),
        "B001",
    );
}

#[test]
fn nested_leaves_preserve_origins_and_release_discarded_guard_dependencies() {
    check_source(
        r#"
struct Inner{bytes:Bytes,n:i64}
struct Outer{inner:Inner}
enum Event{Full(Outer)}
fn lend[origin a](e:ref[a] Event)->ref[a] Bytes{match e{Event.Full(Outer{inner:Inner{bytes,..}})=>{bytes}}}
fn main()->i64{0}
"#,
    )
    .unwrap();
    let guards = r#"
struct Hold[origin a]{owner:ref[a] Bytes}
impl[origin a] Drop for Hold[origin a]{fn drop(self:mut Hold[origin a])->void{let _=self.owner.len()}}
struct Inner[origin a]{hold:Hold[origin a],n:i64}
struct Outer[origin a]{inner:Inner[origin a]}
"#;
    check_source(&format!("{guards}\nfn main()->i64{{let owner=Bytes.new();let Outer{{inner:Inner{{n,..}}}}=Outer{{inner:Inner{{hold:Hold{{owner:ref owner}},n:1}}}};let taken=move owner;n}}")).unwrap();
    rejects(
        &format!(
            "{guards}\nfn main()->i64{{let owner=Bytes.new();let Outer{{inner:Inner{{n,hold:_guard}}}}=Outer{{inner:Inner{{hold:Hold{{owner:ref owner}},n:1}}}};let taken=move owner;n}}"
        ),
        "B002",
    );
    rejects(
        r#"
struct Inner{n:i64,data:Bytes}
enum Event{Full(Inner)}
fn bad[origin a](e:ref[a] Event)->ref[a] ref[a] i64{match e{Event.Full(Inner{n,..})=>{ref n}}}
fn main()->i64{0}
"#,
        "B003",
    );
    let relocated = r#"
struct Inner[origin a]{parent:mut[a] i64,child:mut[a] i64}
struct Outer[origin a]{inner:Inner[origin a]}
fn main()->i64{var n=1;var m=2;let p=mut n;let c=mut m;let o=Outer{inner:Inner{parent:move p,child:move c}};let Outer{inner:Inner{child,parent}}=move o;
"#;
    check_source(&format!("{relocated}deref child=3;deref parent}}")).unwrap();
    rejects(
        &format!("{relocated}let child=mut deref parent;let read=deref parent;deref child+read}}"),
        "B002",
    );
    // Named extraction leaves the enclosing subtree incomplete for whole use.
    rejects(
        "struct Inner{data:Bytes}\nstruct Outer{inner:Inner}\nfn main()->i64{let o=Outer{inner:Inner{data:Bytes.new()}};let data=move o.inner.data;let _=o.inner;0}",
        "B001",
    );
}

#[test]
fn immediate_discard_checks_named_results_and_remaining_destructor_uses() {
    let types = r#"
struct Read[origin a]{owner:ref[a] Bytes}
impl[origin a] Drop for Read[origin a]{fn drop(self:mut Read[origin a])->void{let _=self.owner.len()}}
struct Parts[origin a]{read:Read[origin a],view:ByteView[origin a]}
"#;
    for (body, valid) in [
        ("let Parts{..}=parts;let owned=owner;owned.len()", true),
        (
            "let Parts{view,..}=parts;let n=view.len();let owned=owner;n+owned.len()",
            true,
        ),
        (
            "let Parts{view,..}=parts;let owned=owner;view.len()+owned.len()",
            false,
        ),
        (
            "let Parts{read:_guard,..}=parts;let owned=owner;owned.len()",
            false,
        ),
    ] {
        let source = format!(
            "{types}\nfn example()->int{{let owner=Bytes.new();let parts=Parts{{read:Read{{owner:ref owner}},view:owner.view()}};{body}}}"
        );
        if valid {
            check_source(&source).unwrap();
        } else {
            rejects(&source, "B002");
        }
    }
}

#[test]
fn discarded_views_may_use_expression_local_owners_but_named_views_may_not() {
    let record = "struct Parts[origin a]{view:ByteView[origin a],n:i64}";
    for body in [
        "let _=Bytes.new().view();0",
        "let Parts{view:_,n}=Parts{view:Bytes.new().view(),n:7};n",
        "let Parts{n,..}=Parts{view:Bytes.new().view(),n:7};n",
    ] {
        check_source(&format!("{record}\nfn main()->i64{{{body}}}")).unwrap();
    }
    for body in [
        "let _guard=Bytes.new().view();0",
        "let Parts{view,n}=Parts{view:Bytes.new().view(),n:7};n",
    ] {
        rejects(&format!("{record}\nfn main()->i64{{{body}}}"), "B003");
    }
}

#[test]
fn native_wildcards_dispose_whole_values_not_borrowed_referents() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!(
            "../fixtures/patterns/native_wildcards_dispose_whole_values_not_borrowed_referents.vro"
        ),
        "wildcard-disposal",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n90\n91\n40\n3\n92\n93\n94\n1\n7\n40\n5\n2\n",
        b"",
    );
}

#[test]
fn nested_and_remainder_patterns_cannot_bypass_private_representation() {
    let directory = Directory::new();
    directory.write("data.vro", "pub struct Inner{pub n:i64,secret:i64}\npub struct Outer{pub inner:Inner}\npub enum Event{Full(Outer)}\npub fn make()->Outer{Outer{inner:Inner{n:1,secret:2}}}\npub fn event()->Event{Event.Full(make())}");
    for body in [
        "let data.Outer{inner:data.Inner{n,..}}=data.make();n",
        "match data.event(){data.Event.Full(data.Outer{inner:data.Inner{n,..}})=>{n}}",
        "match data.event(){data.Event.Full(data.Outer{inner:data.Inner{..}})=>{0}}",
        "match data.make(){data.Outer{inner:data.Inner{n,..}}=>{n}}",
        "match data.make().inner{data.Inner{..}=>{0}}",
    ] {
        let source = directory.write(
            "main.vro",
            format!("import \"data.vro\"\nfn main()->i64{{{body}}}"),
        );
        let error = vero::compile(&source)
            .err()
            .expect("private omitted field accepted");
        assert!(
            error.contains("N003") && error.contains("is private"),
            "{error}"
        );
    }
}

#[test]
fn native_nested_patterns_preserve_owning_shared_and_exclusive_access() {
    let directory = Directory::new();
    let source = r#"
struct Inner{data:Bytes,n:i64}
type Parts=Inner
struct Outer{inner:Inner,unused:i64,spare:i64}
enum Event{Full(Outer)}
fn lend[origin a](e:ref[a] Event)->ref[a] Bytes{match e{Event.Full(Outer{inner:Parts{data,..},..})=>{data}}}
fn main()->Result[i64,IoError]{
    var data=Bytes.new();data.push(65).unwrap()
    var e=Event.Full(Outer{inner:Inner{data:move data,n:3},unused:9,spare:10})
    print_i64(i64.from(lend(ref e).len()))?
    let n=match ref e{Event.Full(Outer{inner:Inner{n,data},..})=>{deref n+i64.from(data.len())}}
    match mut e{Event.Full(Outer{inner:Inner{data,n},..})=>{data.push(66).unwrap();deref n=7;()}}
    print_i64(n)?
    match e{Event.Full(Outer{inner:Inner{data,n},..})=>{print_view(data.view())?;print_i64(n)?;()}}
    Ok(0)
}
"#;
    // The formatter must preserve nested record braces, remainder sites, and
    // the same checked pattern contract through the actual build entry point.
    let formatted = vero::format_source(source).unwrap();
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    let binary = directory.build(&formatted, "pattern-modes");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n4\nAB7\n",
        b"",
    );
}

#[test]
fn native_discarded_components_precede_body_and_named_lexical_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(include_str!("../fixtures/patterns/native_discarded_components_precede_body_and_named_lexical_cleanup.vro"), "pattern-cleanup");
    // Discards before, middle, after run in declaration-path order before
    // the body. Named leaves c, a retain reverse lexical cleanup; returning a
    // transfers it first. Shadowing neither drops 6 early nor overwrites it.
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"4\n2\n5\n3\n88\n4\n2\n5\n1\n3\n4\n2\n5\n99\n7\n6\n1\n3\n1\n",
        b"",
    );
}
