mod support;

use kero::check_source;
use std::process::Command;
use support::{Directory, expect};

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
impl['a] Drop for Hold['a]{fn drop(mut self:Hold['a])->Unit{let _=self.owner.len()}}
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
                "{types}fn inspect(e:Event)->I64{{match e{{Event.Full({pattern})=>{{0}}}}}}\nfn main()->I64{{0}}"
            ),
            code,
        );
    }
    let drop_types = "struct Inner{n:I64}\nimpl Drop for Inner{fn drop(mut self:Inner)->Unit{}}\nstruct Outer{inner:Inner}\nenum Event{Full(Outer)}\n";
    check_source(&format!("{drop_types}fn f(e:Event)->I64{{match e{{Event.Full(Outer{{inner:Inner{{n}}}})=>{{n}}}}}}\nfn main()->I64{{0}}")).unwrap();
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
fn nested_leaves_preserve_incoming_origins_and_anonymous_drop_dependencies() {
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
    rejects(
        r#"
struct Hold['a]{owner:&'a Bytes}
impl['a] Drop for Hold['a]{fn drop(mut self:Hold['a])->Unit{let _=self.owner.len()}}
struct Inner['a]{hold:Hold['a],n:I64}
struct Outer['a]{inner:Inner['a]}
fn main()->I64{let owner=bytes();let Outer{inner:Inner{n,..}}=Outer{inner:Inner{hold:Hold{owner:&owner},n:1}};let taken=move owner;n}
"#,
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
fn nested_and_remainder_patterns_cannot_bypass_private_representation() {
    let directory = Directory::new();
    directory.write("data.kero", "pub struct Inner{pub n:I64,secret:I64}\npub struct Outer{pub inner:Inner}\npub enum Event{Full(Outer)}\npub fn make()->Outer{Outer{inner:Inner{n:1,secret:2}}}\npub fn event()->Event{Event.Full(make())}");
    for body in [
        "let data.Outer{inner:data.Inner{n,..}}=data.make();n",
        "match data.event(){data.Event.Full(data.Outer{inner:data.Inner{n,..}})=>{n}}",
        "match move data.event(){data.Event.Full(data.Outer{inner:data.Inner{..}})=>{0}}",
    ] {
        let source = directory.write(
            "main.kero",
            &format!("import \"data.kero\"\nfn main()->I64{{{body}}}"),
        );
        let error = kero::compile(&source)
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
    let formatted = kero::format_source(source).unwrap();
    assert_eq!(kero::format_source(&formatted).unwrap(), formatted);
    let binary = directory.build(&formatted, "pattern-modes");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n4\nAB7\n",
        b"",
    );
}

#[test]
fn native_shadow_and_remainder_owners_keep_lexical_cleanup_order_on_normal_and_error_exits() {
    let directory = Directory::new();
    let binary = directory.build(r#"
struct Log{n:I64}
impl Drop for Log{fn drop(mut self:Log)->Unit{let _=print_i64(self.n)}}
struct Inner{first:Log,middle:Log,last:Log}
struct Outer{before:Log,inner:Inner,after:Log}
enum Event{Full(Outer)}
fn make()->Outer{Outer{before:Log{n:4},inner:Inner{first:Log{n:1},middle:Log{n:2},last:Log{n:3}},after:Log{n:5}}}
fn taken()->Log{match move Event.Full(make()){Event.Full(Outer{inner:Inner{last:c,..,first:a},..})=>{move a}}}
fn fail()->Result[Unit,I64]{Err(1)}
fn error()->Result[Unit,I64]{let Outer{inner:Inner{last:c,..,first:a},..}=make();fail()?;Ok(())}
fn main()->Result[I64,IoError]{
    let returned=taken()
    print_i64(88)?
    let _=error()
    let Outer{inner:Inner{last:c,..,first:a},..}=make()
    let item=Log{n:6}
    let item=Log{n:item.n+1}
    print_i64(99)?
    Ok(0)
}
"#, "pattern-cleanup");
    // Leaves are declared c, middle, a, before, after. Taking a excludes it
    // from arm cleanup; the error path cleans every leaf in reverse order.
    // Shadowing item neither drops 6 early nor overwrites its native slot.
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"5\n4\n2\n3\n88\n5\n4\n1\n2\n3\n99\n7\n6\n5\n4\n1\n2\n3\n1\n",
        b"",
    );
}
