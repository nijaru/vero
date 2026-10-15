mod support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn mutable_call_permissions_do_not_depend_on_a_private_static_clear() {
    for implementation in ["*saved=b\"fixed\"", "*saved=parent.view()"] {
        let header = format!(
            "fn reset['a](saved:&mut ByteView['a],parent:&'a mut &mut Bytes)->Unit{{{implementation}}}\n"
        );
        let setup = "var owner=bytes();var parent=&mut owner;var saved=b\"start\";reset(&mut saved,&mut parent);";
        let bad = format!("{header}fn main()->I64{{{setup}parent.push(1);I64.from(saved.len())}}");
        let error = check_source(&bad)
            .err()
            .expect("the declared interface may retain a parent view");
        assert_eq!(error.code, "B002", "{}", error.message);
        assert!(error.span.start >= bad.find("fn main").unwrap());
        // End the actual view first, not its type obligations or caller storage.
        check_source(&format!(
            "{header}fn main()->I64{{{setup}let n=I64.from(saved.len());parent.push(1);n}}"
        ))
        .unwrap();
    }
}

#[test]
fn ordinary_boundaries_do_not_erase_guards_between_owned_components() {
    let handles =
        "struct Handles['slot,'data]{parent:&'slot mut &'data mut I64,child:&'slot mut I64}\n";
    let local = "var n=1;var parent=&mut n;let outer=&mut parent;let child=&mut **outer;let value=Handles{parent:outer,child:child};";
    // Relocation and plain descriptor release do not exercise either referent.
    check_source(&format!(
        "{handles}fn main()->I64{{{local}let _=move value;0}}"
    ))
    .unwrap();
    let source = format!(
        "{handles}fn consume['slot,'data](value:Handles['slot,'data])->Unit{{}}\nfn main()->I64{{{local}consume(value);0}}"
    );
    let error = check_source(&source)
        .err()
        .expect("the input cannot exercise protected parent storage");
    assert_eq!(error.code, "B002", "{}", error.message);
    assert!(error.message.contains("borrowed descriptor storage"));
    let source = format!(
        "{handles}fn bad['slot,'data](parent:&'slot mut &'data mut I64)->Handles['slot,'data]{{let child=&mut **parent;Handles{{parent:parent,child:child}}}}\nfn main()->I64{{0}}"
    );
    let error = check_source(&source)
        .err()
        .expect("result peers cannot waive their own guards");
    assert_eq!(error.code, "B002", "{}", error.message);
    assert!(error.message.contains("returned capabilities"));
}

#[test]
fn mutually_exclusive_guarded_payloads_are_not_coexistent() {
    check_source(
        r#"
enum Choice['slot,'data]{Parent(&'slot mut &'data mut I64),Child(&'slot mut I64)}
fn choose['slot,'data](parent:&'slot mut &'data mut I64,first:Bool)->Choice['slot,'data]{
    if first{Choice.Parent(parent)}else{Choice.Child(&mut **parent)}
}
fn consume['slot,'data](value:Choice['slot,'data])->Unit{}
fn exercise['slot,'data](parent:&'slot mut &'data mut I64,first:Bool)->Unit{
    let chosen=if first{Choice.Parent(parent)}else{Choice.Child(&mut **parent)}
    consume(chosen)
}
enum Child['s]{Empty,Full(&'s mut I64)}
fn conditional['s,'d](parent:&'s mut &'d mut I64,out:&mut Child['s],first:Bool)->Result[&'s mut &'d mut I64,IoError]{
    if first{Ok(parent)}else{*out=Child.Full(&mut **parent);Err(IoError.Read)}
}
fn main()->I64{var n=1;var parent=&mut n;exercise(&mut parent,true);exercise(&mut parent,false);0}
"#,
    )
    .unwrap();
}

#[test]
fn native_result_and_continuing_guards_preserve_opposite_branches() {
    let directory = Directory::new();
    let binary = directory.build(r#"enum Child['s]{Empty,Full(&'s mut I64)}
fn conditional['s,'d](parent:&'s mut &'d mut I64,out:&mut Child['s],first:Bool)->Result[&'s mut &'d mut I64,IoError]{
 if first{Ok(parent)}else{*out=Child.Full(&mut **parent);Err(IoError.Read)}
}
fn show(n:I64)->Unit{let _=print_i64(n);}
fn exercise(first:Bool)->Unit{
 var n=1;var m=2;var parent=&mut n;var child=Child.Empty;
 let result=conditional(&mut parent,&mut child,first);
 match move result{
  Ok(returned)=>{*returned=&mut m;show(2);},
  Err(_)=>{show(-1);}
 }
 let _=move child;
 show(*parent);*parent=9;show(n);show(m)
}
fn main()->I64{exercise(true);exercise(false);0}
"#, "conditional");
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
fn relay['a](value:&'a mut I64,count:I64)->&'a mut I64{
    if count==0{value}else{other(value,count-1)}
}
fn other['a](value:&'a mut I64,count:I64)->&'a mut I64{relay(value,count)}
fn direct['a](value:&'a mut I64,count:I64)->&'a mut I64{value}
fn show(value:I64)->Unit{let _=print_i64(value);}
fn main()->I64{
    var a=1;var b=2;
    let first=direct(&mut a,3);*first=7;show(*first);
    let second=relay(&mut b,3);*second=9;show(*second);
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
enum Pick['data]{Empty,Full(&'data mut I64)}
struct Observe['slot,'data]{value:&'slot Pick['data]}
impl['slot,'data] Drop for Observe['slot,'data]{fn drop(self:&mut Observe['slot,'data])->Unit{}}
fn direct['slot,'data](value:&'slot Pick['data],count:I64)->&'slot Pick['data]{value}
fn relay['slot,'data](value:&'slot Pick['data],count:I64)->&'slot Pick['data]{
    if count==0{value}else{other(value,count-1)}
}
fn other['slot,'data](value:&'slot Pick['data],count:I64)->&'slot Pick['data]{relay(value,count)}
fn slot['slot,'data](value:&mut &'slot Pick['data],count:I64)->Unit{
    if count>0{slot(value,count-1)}
}
fn main()->I64{
    var a=7;var b=9;
    var left=Pick.Full(&mut a);var right=Pick.Full(&mut b);
    let first=Observe{value:direct(&left,3)};let _=move first;let _=move left;
    let _=print_i64(a);
    var selected=&right;slot(&mut selected,3);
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
fn weak['slot](value:&'slot I64)->List[&'slot I64]{weak(value)}
"#;
    check_source(&format!("{declarations}\nfn main()->I64{{0}}")).unwrap();
    let source = format!(
        "{declarations}\nfn bad['slot](value:&'slot I64)->&'slot I64{{weak(value).at(0)}}\nfn main()->I64{{0}}"
    );
    let error = check_source(&source)
        .err()
        .expect("a ready input does not repair unverified repeated output DATA");
    assert_eq!(error.code, "B002", "{}", error.message);
    assert!(error.span.start >= source.find("fn bad").unwrap());
    assert!(error.span.start < source.find("fn main").unwrap());
}

#[test]
fn required_exclusive_data_never_comes_from_a_rootless_cycle() {
    for result in ["&'static mut I64", "Handle['static]"] {
        let source = format!(
            "struct Handle['a]{{value:&'a mut I64}}\n\
             fn ghost()->{result}{{ghost()}}\nfn main()->I64{{0}}"
        );
        let error = check_source(&source)
            .err()
            .expect("an uncalled definition must establish its present result DATA");
        assert_eq!(error.code, "B002", "{}", error.message);
        assert!(error.span.start < source.find("fn main").unwrap());
    }
}

#[test]
fn repeated_helpers_preserve_closed_borrowed_parts() {
    let directory = Directory::new();
    directory.write("parts.vro", r#"
pub struct Statistics{messages:I64,bytes:I64}
pub struct Config{multiplier:I64}
pub struct Processor{pending:Bytes,statistics:Statistics,audit:I64,config:Config}
pub struct Accounting['a]{statistics:&'a mut Statistics,audit:&'a mut I64}
pub struct Work['a]{pub pending:&'a Bytes,pub accounting:Accounting['a],pub config:&'a Config}
pub fn make()->Processor{
    var data=bytes();data.push(65);data.push(66);
    Processor{pending:data,statistics:Statistics{messages:0,bytes:0},audit:0,config:Config{multiplier:2}}
}
pub fn work['a](p:&'a mut Processor)->Work['a]{
    Work{pending:&p.pending,accounting:Accounting{statistics:&mut p.statistics,audit:&mut p.audit},config:&p.config}
}
pub fn update['a](a:&mut Accounting['a],config:&Config,message:ByteView)->Unit{
    a.statistics.messages=a.statistics.messages+1;
    a.statistics.bytes=a.statistics.bytes+I64.from(message.len())*config.multiplier;
    *a.audit=*a.audit+1
}
pub fn report['a](a:&Accounting['a])->Unit{
    let _=print_i64(a.statistics.messages);let _=print_i64(a.statistics.bytes);let _=print_i64(*a.audit)
}
"#);
    let path = directory.write(
        "main.vro",
        r#"
import "parts.vro" as parts
fn main()->I64{
    var processor=parts.make();var work=parts.work(&mut processor);
    let message=work.pending.view();
    parts.update(&mut work.accounting,work.config,message);
    parts.update(&mut work.accounting,work.config,message);
    parts.report(&work.accounting);let _=print_view(message);0
}
"#,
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
fn displacement_keeps_long_lending_and_weak_poststates_possible() {
    let declarations = "struct Statistics{count:I64}\n";
    let sources = [
        (
            r#"
struct Accounting['a]{statistics:&'a mut Statistics,audit:&'a mut I64}
fn update['a](a:&mut Accounting['a],replacement:&'a mut Statistics)->Unit{
    let parent=replace(&mut a.statistics,replacement);
    let child:&'a mut I64=&mut parent.count;
    let _=replace(&mut a.statistics,parent);a.audit=child
}
"#,
            "&mut statistics",
            "var replacement=Statistics{count:2};",
            ",&mut replacement",
        ),
        (
            r#"
struct Spare{statistics:Statistics}
struct Accounting['a]{statistics:&'a mut Statistics,audit:&'a mut I64}
fn update['a](a:&mut Accounting['a],spare:&'a mut Spare)->Unit{
    let parent=replace(&mut a.statistics,&mut spare.statistics);
    let child:&'a mut I64=&mut parent.count;
    let _=replace(&mut a.statistics,parent);a.audit=child
}
"#,
            "&mut statistics",
            "var spare=Spare{statistics:Statistics{count:2}};",
            ",&mut spare",
        ),
        (
            r#"
enum Maybe['a]{Empty,Full(&'a mut Statistics)}
struct Accounting['a]{statistics:Maybe['a],audit:&'a mut I64}
fn update['a](a:&mut Accounting['a])->Unit{
    let previous=replace(&mut a.statistics,Maybe.Empty);
    match move previous{
        Maybe.Empty=>{()},
        Maybe.Full(parent)=>{
            let child:&'a mut I64=&mut parent.count;
            a.statistics=Maybe.Full(parent);a.audit=child
        }
    }
}
"#,
            "Maybe.Full(&mut statistics)",
            "",
            "",
        ),
        (
            r#"
enum Maybe['a]{Empty,Full(&'a mut Statistics)}
struct Accounting['a]{statistics:&'a mut Statistics,audit:&'a mut I64}
fn update['a](a:&mut Accounting['a],spare:&mut Maybe['a])->Unit{
    match mut *spare{
        Maybe.Empty=>{loop{}},
        Maybe.Full(other)=>{swap(&mut a.statistics,other)}
    }
    let previous=replace(&mut *spare,Maybe.Empty);
    match move previous{
        Maybe.Empty=>{loop{}},
        Maybe.Full(parent)=>{
            let child:&'a mut I64=&mut parent.count;
            let _=replace(&mut a.statistics,parent);a.audit=child
        }
    }
}
"#,
            "&mut statistics",
            "var other=Statistics{count:2};var spare=Maybe.Full(&mut other);",
            ",&mut spare",
        ),
    ];
    for (helper, initial, setup, argument) in sources {
        check_source(&format!("{declarations}{helper}\nfn main()->I64{{0}}")).unwrap();
        let source = format!(
            "{declarations}{helper}\nfn main()->I64{{var statistics=Statistics{{count:1}};var audit=0;{setup}var accounting=Accounting{{statistics:{initial},audit:&mut audit}};update(&mut accounting{argument});update(&mut accounting{argument});0}}"
        );
        let error = check_source(&source)
            .err()
            .expect("displacement can retain a suspended parent beside its child");
        assert_eq!(error.code, "B002", "{}", error.message);
        assert!(error.span.start >= source.rfind("update(&mut accounting").unwrap());
    }
}

#[test]
fn ordinary_results_are_ready_through_the_declared_interface() {
    let lend = "fn lend['slot,'data](slot:&'slot mut &'data mut I64,next:&'data mut I64)->&'slot mut I64{*slot=next;&mut **slot}\n";
    check_source(&format!("{lend}fn main()->I64{{var a=1;var b=2;var slot=&mut a;let child=lend(&mut slot,&mut b);*child=3;let n=*child;*slot=4;n+*slot}}")).unwrap();

    let peers = "struct Peers['a]{left:&'a mut I64,right:&'a mut I64}\nfn peers['a](left:&'a mut I64,right:&'a mut I64)->Peers['a]{Peers{left:left,right:right}}\n";
    check_source(&format!("{peers}fn main()->I64{{var a=1;var b=2;let Peers{{left:left,right:right}}=peers(&mut a,&mut b);*left=3;*right=4;a+b}}")).unwrap();

    for invalid in [
        // Same signature as lend, but returns an ancestor suspended by the slot.
        "fn bad['slot,'data](slot:&'slot mut &'data mut I64,next:&'data mut I64)->&'slot mut I64{*slot=&mut *next;move next}",
        // A record's coexistent exclusive results must be usable together.
        "struct Pair['a]{parent:&'a mut I64,child:&'a mut I64}\nfn bad['a](parent:&'a mut I64)->Pair['a]{let child=&mut *parent;Pair{parent:parent,child:child}}",
    ] {
        let source = format!("{invalid}\nfn main()->I64{{0}}");
        let error = check_source(&source)
            .err()
            .expect("even an uncalled definition must fulfill its result contract");
        assert_eq!(error.code, "B002", "{}", error.message);
        assert!(
            error.message.contains("returned capabilities"),
            "{}",
            error.message
        );
        assert!(error.span.start < source.find("fn main").unwrap());
    }
}
