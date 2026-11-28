use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn mutable_call_permissions_do_not_depend_on_a_private_static_clear() {
    for implementation in ["deref saved=b\"fixed\"", "deref saved=parent.view()"] {
        let header = format!(
            "fn reset[origin a](saved:mut ByteView[origin a],parent:mut[a] mut Bytes)->void{{{implementation}}}\n"
        );
        let setup = "var owner=Bytes.new();var parent=mut owner;var saved=b\"start\";reset(mut saved,mut parent);";
        let bad = format!(
            "{header}fn main()->i64{{{setup}parent.push(1).unwrap();i64.from(saved.len())}}"
        );
        let error = check_source(&bad)
            .err()
            .expect("the declared interface may retain a parent view");
        assert_eq!(error.code, "B002", "{}", error.message);
        assert!(error.span.start >= bad.find("fn main").unwrap());
        // End the actual view first, not its type obligations or caller storage.
        check_source(&format!(
            "{header}fn main()->i64{{{setup}let n=i64.from(saved.len());parent.push(1).unwrap();n}}"
        ))
        .unwrap();
    }
}

#[test]
fn ordinary_boundaries_do_not_erase_guards_between_owned_components() {
    let handles = "struct Handles[origin slot,origin data]{parent:mut[slot] mut[data] i64,child:mut[slot] i64}\n";
    let local = "var n=1;var parent=mut n;let outer=mut parent;let child=mut deref deref outer;let value=Handles{parent:outer,child:child};";
    // Explicit discard is acquisition too; only implicit plain descriptor
    // cleanup can release a suspended owner without exercising its referent.
    let source = format!("{handles}fn main()->i64{{{local}let _=move value;0}}");
    let error = check_source(&source)
        .err()
        .expect("carrier construction must be ready");
    assert_eq!(error.code, "B002");
    assert_eq!(&source[error.span.start..error.span.end], "outer");
    let source = format!(
        "{handles}fn consume[origin slot,origin data](value:Handles[origin slot,origin data])->void{{}}\nfn main()->i64{{{local}consume(value);0}}"
    );
    let error = check_source(&source)
        .err()
        .expect("the input cannot exercise protected parent storage");
    assert_eq!(error.code, "B002", "{}", error.message);
    assert!(error.message.contains("borrowed descriptor storage"));
    let source = format!(
        "{handles}fn bad[origin slot,origin data](parent:mut[slot] mut[data] i64)->Handles[origin slot,origin data]{{let child=mut deref deref parent;Handles{{parent:parent,child:child}}}}\nfn main()->i64{{0}}"
    );
    let error = check_source(&source)
        .err()
        .expect("result peers cannot waive their own guards");
    assert_eq!(error.code, "B002", "{}", error.message);
    assert!(error.message.contains("borrowed descriptor storage"));
}

#[test]
fn mutually_exclusive_guarded_payloads_are_not_coexistent() {
    check_source(
        r#"
enum Choice[origin slot,origin data]{Parent(mut[slot] mut[data] i64),Child(mut[slot] i64)}
fn choose[origin slot,origin data](parent:mut[slot] mut[data] i64,first:bool)->Choice[origin slot,origin data]{
    if first{Choice.Parent(parent)}else{Choice.Child(mut deref deref parent)}
}
fn consume[origin slot,origin data](value:Choice[origin slot,origin data])->void{}
fn exercise[origin slot,origin data](parent:mut[slot] mut[data] i64,first:bool)->void{
    let chosen=if first{Choice.Parent(parent)}else{Choice.Child(mut deref deref parent)}
    consume(chosen)
}
enum Child[origin s]{Empty,Full(mut[s] i64)}
fn conditional[origin s,origin d](parent:mut[s] mut[d] i64,out:mut Child[origin s],first:bool)->Result[mut[s] mut[d] i64,IoError]{
    if first{Ok(parent)}else{deref out=Child.Full(mut deref deref parent);Err(IoError.Read)}
}
fn main()->i64{var n=1;var parent=mut n;exercise(mut parent,true);exercise(mut parent,false);0}
"#,
    )
    .unwrap();
}

#[test]
fn native_result_and_continuing_guards_preserve_opposite_branches() {
    let directory = Directory::new();
    let binary = directory.build(include_str!("../fixtures/modular_calls/native_result_and_continuing_guards_preserve_opposite_branches.vro"), "conditional");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"2\n2\n1\n9\n-1\n1\n9\n2\n",
        b"",
    );
}

#[test]
fn recursive_exclusive_results_have_the_same_data_contract_as_direct_results() {
    let directory = Directory::new();
    let source = r#"
fn relay[origin a](value:mut[a] i64,count:i64)->mut[a] i64{
    if count==0{value}else{other(value,count-1)}
}
fn other[origin a](value:mut[a] i64,count:i64)->mut[a] i64{relay(value,count)}
fn direct[origin a](value:mut[a] i64,count:i64)->mut[a] i64{value}
fn show(value:i64)->void{let _=print_i64(value);}
fn main()->i64{
    var a=1;var b=2;
    let first=direct(mut a,3);deref first=7;show(deref first);
    let second=relay(mut b,3);deref second=9;show(deref second);
    0
}
"#;
    check_source(source).unwrap();
    let binary = directory.build(source, "recursive-data");
    expect(&Command::new(binary).output().unwrap(), 0, b"7\n9\n", b"");
}

#[test]
fn recursive_shared_results_and_slots_preserve_supplied_data() {
    let source = r#"
enum Pick[origin data]{Empty,Full(mut[data] i64)}
struct Observe[origin slot,origin data]{value:ref[slot] Pick[origin data]}
impl[origin slot,origin data] Drop for Observe[origin slot,origin data]{fn drop(self:mut Observe[origin slot,origin data])->void{}}
fn direct[origin slot,origin data](value:ref[slot] Pick[origin data],count:i64)->ref[slot] Pick[origin data]{value}
fn relay[origin slot,origin data](value:ref[slot] Pick[origin data],count:i64)->ref[slot] Pick[origin data]{
    if count==0{value}else{other(value,count-1)}
}
fn other[origin slot,origin data](value:ref[slot] Pick[origin data],count:i64)->ref[slot] Pick[origin data]{relay(value,count)}
fn slot[origin slot,origin data](value:mut ref[slot] Pick[origin data],count:i64)->void{
    if count>0{slot(value,count-1)}
}
fn main()->i64{
    var a=7;var b=9;
    var left=Pick.Full(mut a);var right=Pick.Full(mut b);
    let first=Observe{value:direct(ref left,3)};let _=move first;let _=move left;
    let _=print_i64(a);
    var selected=ref right;slot(mut selected,3);
    let second=Observe{value:relay(selected,3)};let _=move second;let _=move right;
    let _=print_i64(b);
    0
}
"#;
    check_source(source).unwrap();
    let directory = Directory::new();
    let binary = directory.build(source, "recursive-shared-data");
    expect(&Command::new(binary).output().unwrap(), 0, b"7\n9\n", b"");
}

#[test]
fn required_shared_data_does_not_repair_weak_repeated_sources() {
    let declarations = r#"
fn weak[origin slot](value:ref[slot] i64)->List[ref[slot] i64]{weak(value)}
"#;
    check_source(&format!("{declarations}\nfn main()->i64{{0}}")).unwrap();
    let source = format!(
        "{declarations}\nfn bad[origin slot](value:ref[slot] i64)->ref[slot] i64{{weak(value)[0]}}\nfn main()->i64{{0}}"
    );
    let error = check_source(&source)
        .err()
        .expect("a ready input does not repair unverified repeated output DATA");
    assert_eq!(error.code, "B002", "{}", error.message);
    assert!(error.span.start >= source.find("fn bad").unwrap());
    assert!(error.span.start < source.find("fn main").unwrap());
}

#[test]
fn exclusive_normal_return_contracts_allow_recursive_definitions() {
    for result in ["mut[static] i64", "Handle[origin static]"] {
        let source = format!(
            "struct Handle[origin a]{{value:mut[a] i64}}\nfn ghost()->{result}{{ghost()}}\nfn main()->i64{{0}}"
        );
        // Definition checking validates a normal-return contract, not
        // termination. Separate authority tests assert no established facts.
        check_source(&source).unwrap();
    }
}

#[test]
fn repeated_helpers_preserve_closed_borrowed_parts() {
    let directory = Directory::new();
    directory.write(
        "parts.vro",
        include_str!(
            "../fixtures/modular_calls/repeated_helpers_preserve_closed_borrowed_parts.vro"
        ),
    );
    let path = directory.write(
        "main.vro",
        include_str!(
            "../fixtures/modular_calls/repeated_helpers_preserve_closed_borrowed_parts-2.vro"
        ),
    );
    let binary = directory.build_file(&path, "repeated-parts");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"2\n8\n2\nAB",
        b"",
    );
}

#[test]
fn suspended_detached_parents_cannot_be_reinstalled() {
    for helper in [
        r#"
struct Accounting[origin a]{statistics:mut[a] Statistics,audit:mut[a] i64}
fn update[origin a](a:mut Accounting[origin a],replacement:mut[a] Statistics)->void{
    let parent=replace(mut a.statistics,replacement);
    let child:mut[a] i64=mut parent.count;
    let _=replace(mut a.statistics,parent);a.audit=child
}
"#,
        r#"
struct Spare{statistics:Statistics}
struct Accounting[origin a]{statistics:mut[a] Statistics,audit:mut[a] i64}
fn update[origin a](a:mut Accounting[origin a],spare:mut[a] Spare)->void{
    let parent=replace(mut a.statistics,mut spare.statistics);
    let child:mut[a] i64=mut parent.count;
    let _=replace(mut a.statistics,parent);a.audit=child
}
"#,
        r#"
enum Maybe[origin a]{Empty,Full(mut[a] Statistics)}
struct Accounting[origin a]{statistics:Maybe[origin a],audit:mut[a] i64}
fn update[origin a](a:mut Accounting[origin a])->void{
    let previous=replace(mut a.statistics,Maybe.Empty);
    match previous{
        Maybe.Empty=>{()},
        Maybe.Full(parent)=>{
            let child:mut[a] i64=mut parent.count;
            a.statistics=Maybe.Full(parent);a.audit=child
        }
    }
}
"#,
        r#"
enum Maybe[origin a]{Empty,Full(mut[a] Statistics)}
struct Accounting[origin a]{statistics:mut[a] Statistics,audit:mut[a] i64}
fn update[origin a](a:mut Accounting[origin a],spare:mut Maybe[origin a])->void{
    match mut deref spare{
        Maybe.Empty=>{loop{}},
        Maybe.Full(other)=>{swap(mut a.statistics,other)}
    }
    let previous=replace(mut deref spare,Maybe.Empty);
    match previous{
        Maybe.Empty=>{loop{}},
        Maybe.Full(parent)=>{
            let child:mut[a] i64=mut parent.count;
            let _=replace(mut a.statistics,parent);a.audit=child
        }
    }
}
"#,
    ] {
        let source = format!("struct Statistics{{count:i64}}\n{helper}\nfn main()->i64{{0}}");
        let error = check_source(&source)
            .err()
            .expect("even an unused helper cannot reacquire a suspended parent");
        assert_eq!(error.code, "B002", "{error:?}");
        assert_eq!(&source[error.span.start..error.span.end], "parent");
        assert!(
            !error.related.is_empty(),
            "must identify the retained child: {error:?}"
        );
    }
}

#[test]
fn ordinary_results_are_ready_through_the_declared_interface() {
    let lend = "fn lend[origin slot,origin data](slot:mut[slot] mut[data] i64,next:mut[data] i64)->mut[slot] i64{deref slot=next;mut deref deref slot}\n";
    check_source(&format!("{lend}fn main()->i64{{var a=1;var b=2;var slot=mut a;let child=lend(mut slot,mut b);deref child=3;let n=deref child;deref slot=4;n+deref slot}}")).unwrap();

    let peers = "struct Peers[origin a]{left:mut[a] i64,right:mut[a] i64}\nfn peers[origin a](left:mut[a] i64,right:mut[a] i64)->Peers[origin a]{Peers{left:left,right:right}}\n";
    check_source(&format!("{peers}fn main()->i64{{var a=1;var b=2;let Peers{{left:left,right:right}}=peers(mut a,mut b);deref left=3;deref right=4;a+b}}")).unwrap();

    for invalid in [
        // Same signature as lend, but returns an ancestor suspended by the slot.
        "fn bad[origin slot,origin data](slot:mut[slot] mut[data] i64,next:mut[data] i64)->mut[slot] i64{deref slot=mut deref next;move next}",
        // A record's coexistent exclusive results must be usable together.
        "struct Pair[origin a]{parent:mut[a] i64,child:mut[a] i64}\nfn bad[origin a](parent:mut[a] i64)->Pair[origin a]{let child=mut deref parent;Pair{parent:parent,child:child}}",
    ] {
        let source = format!("{invalid}\nfn main()->i64{{0}}");
        let error = check_source(&source)
            .err()
            .expect("even an uncalled definition must fulfill its result contract");
        assert_eq!(error.code, "B002", "{}", error.message);
        assert!(error.message.contains("live loan"), "{}", error.message);
        assert!(error.span.start < source.find("fn main").unwrap());
    }
}
