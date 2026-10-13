mod support;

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
        "fn main()->I64{let n=1;let n=n+1;var n=n+1;n=4;n}",
        "fn main()->I64{let owner=bytes();let view=owner.view();let owner=7;owner+I64.from(view.len())}",
        "struct Pair{a:I64,b:I64}\nfn main()->I64{let a=1;let Pair{a,b}=Pair{a:a+1,b:a};a+b}",
        "fn f(n:I64)->I64{let n=n+1;n}\nfn main()->I64{f(1)}",
    ] {
        check_source(source).unwrap();
    }
    rejects("fn f(n:I64,n:I64)->I64{n}\nfn main()->I64{0}", "N001");
    rejects("fn main()->I64{let n=n;0}", "N002");
    // Shadowing the holder cannot end its destructor's dependency on owner.
    rejects(
        r#"
struct Hold['a]{owner:&'a Bytes}
impl['a] Drop for Hold['a]{fn drop(self:&mut Hold['a])->Unit{let _=self.owner.len()}}
fn main()->I64{var owner=bytes();let h=Hold{owner:&owner};let h=1;let taken=move owner;h}
"#,
        "B002",
    );
}

#[test]
fn recursive_patterns_check_completeness_duplicate_groups_and_consuming_drop() {
    let types =
        "struct Inner{a:Bytes,b:I64}\nstruct Outer{inner:Inner,n:I64}\nenum Event{Full(Outer)}\n";
    for body in [
        "let Outer{inner:Inner{a,b},..}=Outer{inner:Inner{a:bytes(),b:2},n:3};I64.from(a.len())+b",
        "let e=Event.Full(Outer{inner:Inner{a:bytes(),b:2},n:3});match e{Event.Full(Outer{inner:Inner{a,b},..})=>{I64.from(a.len())+b}}",
        "var e=Event.Full(Outer{inner:Inner{a:bytes(),b:2},n:3});match mut e{Event.Full(Outer{inner:Inner{a,b},..})=>{a.push(65);*b=7;()}};match move e{Event.Full(Outer{inner:Inner{a,b},..})=>{I64.from(a.len())+b}}",
        "let Outer{..}=Outer{inner:Inner{a:bytes(),b:2},n:3};0",
        "let Outer{inner:Inner{a:_,b:_},n:_,..}=Outer{inner:Inner{a:bytes(),b:2},n:3};0",
    ] {
        let source = format!("{types}fn main()->I64{{{body}}}");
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
                "{types}fn main()->I64{{let {pattern}=Outer{{inner:Inner{{a:bytes(),b:2}},n:3}};0}}"
            ),
            code,
        );
        rejects(
            &format!(
                "{types}fn inspect(e:&Event)->I64{{match e{{Event.Full({pattern})=>{{0}}}}}}\nfn main()->I64{{0}}"
            ),
            code,
        );
    }
    let drop_types = "struct Inner{n:I64}\nimpl Drop for Inner{fn drop(self:&mut Inner)->Unit{}}\nstruct Outer{inner:Inner}\nenum Event{Full(Outer)}\n";
    check_source(&format!("{drop_types}fn f(e:&Event)->I64{{match e{{Event.Full(Outer{{inner:Inner{{n}}}})=>{{n}}}}}}\nfn main()->I64{{0}}")).unwrap();
    rejects(
        &format!(
            "{drop_types}fn main()->I64{{let Outer{{inner:Inner{{n}}}}=Outer{{inner:Inner{{n:1}}}};n}}"
        ),
        "B001",
    );
    rejects(
        &format!(
            "{drop_types}fn main()->I64{{match move Event.Full(Outer{{inner:Inner{{n:1}}}}){{Event.Full(Outer{{inner:Inner{{n}}}})=>{{n}}}}}}"
        ),
        "B001",
    );
}

#[test]
fn nested_leaves_preserve_origins_and_release_discarded_guard_dependencies() {
    check_source(
        r#"
struct Inner{bytes:Bytes,n:I64}
struct Outer{inner:Inner}
enum Event{Full(Outer)}
fn lend['a](e:&'a Event)->&'a Bytes{match e{Event.Full(Outer{inner:Inner{bytes,..}})=>{bytes}}}
fn main()->I64{0}
"#,
    )
    .unwrap();
    let guards = r#"
struct Hold['a]{owner:&'a Bytes}
impl['a] Drop for Hold['a]{fn drop(self:&mut Hold['a])->Unit{let _=self.owner.len()}}
struct Inner['a]{hold:Hold['a],n:I64}
struct Outer['a]{inner:Inner['a]}
"#;
    check_source(&format!("{guards}\nfn main()->I64{{let owner=bytes();let Outer{{inner:Inner{{n,..}}}}=Outer{{inner:Inner{{hold:Hold{{owner:&owner}},n:1}}}};let taken=move owner;n}}")).unwrap();
    rejects(
        &format!(
            "{guards}\nfn main()->I64{{let owner=bytes();let Outer{{inner:Inner{{n,hold:_guard}}}}=Outer{{inner:Inner{{hold:Hold{{owner:&owner}},n:1}}}};let taken=move owner;n}}"
        ),
        "B002",
    );
    rejects(
        r#"
struct Inner{n:I64,data:Bytes}
enum Event{Full(Inner)}
fn bad['a](e:&'a Event)->&'a I64{match e{Event.Full(Inner{n,..})=>{&n}}}
fn main()->I64{0}
"#,
        "B003",
    );
    let relocated = r#"
struct Inner['a]{parent:&'a mut I64,child:&'a mut I64}
struct Outer['a]{inner:Inner['a]}
fn main()->I64{var n=1;let p=&mut n;let c=&mut *p;let o=Outer{inner:Inner{parent:move p,child:move c}};let Outer{inner:Inner{child,parent}}=move o;
"#;
    check_source(&format!("{relocated}*child=3;*parent}}")).unwrap();
    rejects(
        &format!("{relocated}let read=*parent;*child+read}}"),
        "B002",
    );
    // A named affine field still cannot be partially extracted without a pattern.
    rejects(
        "struct Inner{data:Bytes}\nstruct Outer{inner:Inner}\nfn main()->I64{let o=Outer{inner:Inner{data:bytes()}};let data=move o.inner.data;0}",
        "B001",
    );
}

#[test]
fn immediate_discard_checks_named_results_and_remaining_destructor_uses() {
    let types = r#"
struct Edit['a]{value:&'a mut I64}
impl['a] Drop for Edit['a]{fn drop(self:&mut Edit['a])->Unit{*self.value=*self.value+1}}
struct Read['a]{value:&'a I64}
impl['a] Drop for Read['a]{fn drop(self:&mut Read['a])->Unit{let _=print_i64(*self.value)}}
"#;
    let view_types = format!(
        "{types}\nstruct Parts['a]{{edit:Edit['a],view:&'a I64}}\nenum Event['a]{{Full(Parts['a])}}"
    );
    for body in [
        "let Parts{view,..}=move parts;*view",
        "match move Event.Full(move parts){Event.Full(Parts{view,..})=>{*view}}",
    ] {
        rejects(
            &format!(
                "{view_types}\nfn main()->I64{{var n=0;let parent=&mut n;let view=&*parent;let parts=Parts{{edit:Edit{{value:move parent}},view:view}};{body}}}"
            ),
            "B002",
        );
    }
    for (fields, pattern, valid) in [
        ("edit:Edit['a],read:Read['a]", "read,..", false),
        ("edit:Edit['a],read:Read['a]", "..", false),
        ("read:Read['a],edit:Edit['a]", "edit:_,..", true),
    ] {
        let source = format!(
            "{types}\nstruct Parts['a]{{{fields}}}\nfn main()->I64{{var n=0;let edit=Edit{{value:&mut n}};let read=Read{{value:&*edit.value}};let parts=Parts{{edit:move edit,read:move read}};let Parts{{{pattern}}}=move parts;n}}"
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
    let record = "struct Parts['a]{view:ByteView['a],n:I64}";
    for body in [
        "let _=bytes().view();0",
        "let Parts{view:_,n}=Parts{view:bytes().view(),n:7};n",
        "let Parts{n,..}=Parts{view:bytes().view(),n:7};n",
    ] {
        check_source(&format!("{record}\nfn main()->I64{{{body}}}")).unwrap();
    }
    for body in [
        "let _guard=bytes().view();0",
        "let Parts{view,n}=Parts{view:bytes().view(),n:7};n",
    ] {
        rejects(&format!("{record}\nfn main()->I64{{{body}}}"), "B003");
    }
    rejects(
        "fn discard[T](value:T)->Unit{let _=value}\nfn main()->I64{discard(7);0}",
        "T010",
    );
}

#[test]
fn native_wildcards_dispose_whole_values_not_borrowed_referents() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Log{n:I64}
impl Drop for Log{fn drop(self:&mut Log)->Unit{let _=print_i64(self.n)}}
enum Event{Full(Log)}
impl Drop for Event{fn drop(self:&mut Event)->Unit{let _=print_i64(40)}}
struct Inspect['a]{view:ByteView['a]}
impl['a] Drop for Inspect['a]{fn drop(self:&mut Inspect['a])->Unit{let _=print_i64(I64.from(self.view.len()))}}
struct Parts['a]{inspect:Inspect['a],n:I64}
fn data()->Bytes{var data=bytes();data.push(65);move data}
fn main()->Result[I64,IoError]{
    let _=Log{n:1}
    print_i64(90)?
    let _guard=Log{n:2}
    print_i64(91)?
    match move Event.Full(Log{n:3}){_=>{print_i64(92)?}}
    var event=Event.Full(Log{n:5})
    match event{Event.Full(_)=>{print_i64(93)?}}
    match mut event{Event.Full(_)=>{print_i64(94)?}}
    let Parts{n,..}=Parts{inspect:Inspect{view:data().view()},n:7}
    print_i64(n)?
    Ok(0)
}
"#,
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
    directory.write("data.vro", "pub struct Inner{pub n:I64,secret:I64}\npub struct Outer{pub inner:Inner}\npub enum Event{Full(Outer)}\npub fn make()->Outer{Outer{inner:Inner{n:1,secret:2}}}\npub fn event()->Event{Event.Full(make())}");
    for body in [
        "let data.Outer{inner:data.Inner{n,..}}=data.make();n",
        "match data.event(){data.Event.Full(data.Outer{inner:data.Inner{n,..}})=>{n}}",
        "match move data.event(){data.Event.Full(data.Outer{inner:data.Inner{..}})=>{0}}",
    ] {
        let source = directory.write(
            "main.vro",
            format!("import \"data.vro\"\nfn main()->I64{{{body}}}"),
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
fn native_nested_patterns_inherit_read_copy_shared_exclusive_and_take_modes() {
    let directory = Directory::new();
    let source = r#"
struct Inner{data:Bytes,n:I64}
type Parts=Inner
struct Outer{inner:Inner,unused:I64,spare:I64}
enum Event{Full(Outer)}
fn lend['a](e:&'a Event)->&'a Bytes{match e{Event.Full(Outer{inner:Parts{data,..},..})=>{data}}}
fn main()->Result[I64,IoError]{
    var data=bytes();data.push(65)
    var e=Event.Full(Outer{inner:Inner{data:move data,n:3},unused:9,spare:10})
    print_i64(I64.from(lend(&e).len()))?
    let n=match e{Event.Full(Outer{inner:Inner{n,data},..})=>{n+I64.from(data.len())}}
    match mut e{Event.Full(Outer{inner:Inner{data,n},..})=>{data.push(66);*n=7;()}}
    print_i64(n)?
    match move e{Event.Full(Outer{inner:Inner{data,n},..})=>{print_view(data.view())?;print_i64(n)?;()}}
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
    let binary = directory.build(r#"
struct Log{n:I64}
impl Drop for Log{fn drop(self:&mut Log)->Unit{let _=print_i64(self.n)}}
struct Inner{first:Log,middle:Log,last:Log}
struct Outer{before:Log,inner:Inner,after:Log}
enum Event{Full(Outer)}
fn make()->Outer{Outer{before:Log{n:4},inner:Inner{first:Log{n:1},middle:Log{n:2},last:Log{n:3}},after:Log{n:5}}}
fn taken()->Log{match move Event.Full(make()){Event.Full(Outer{after:_,inner:Inner{last:c,..,first:a},..})=>{move a}}}
fn fail()->Result[Unit,I64]{Err(1)}
fn error()->Result[Unit,I64]{let Outer{after:_,inner:Inner{last:c,..,first:a},..}=make();fail()?;Ok(())}
fn main()->Result[I64,IoError]{
    let returned=taken()
    print_i64(88)?
    let _=error()
    let Outer{after:_,inner:Inner{last:c,..,first:a},..}=make()
    let item=Log{n:6}
    let item=Log{n:item.n+1}
    print_i64(99)?
    Ok(0)
}
"#, "pattern-cleanup");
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
