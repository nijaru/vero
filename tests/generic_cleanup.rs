mod support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

const HELPERS: &str = r#"
fn discard[T](value:T)->Unit{}
fn choose[T](first:Bool,left:T,right:T)->T{if first{left}else{right}}
fn overwrite[T](target:&mut T,value:T)->Unit{*target=value}
"#;

#[test]
fn native_unknown_cleanup_preserves_owners_order_and_abandoned_inputs() {
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{HELPERS}
struct Token{{id:I64}}
impl Drop for Token{{fn drop(self:&mut Token)->Unit{{let _=print_i64(self.id)}}}}
struct Pair[T]{{first:T,second:T}}
fn discard_pair[T](pair:Pair[T])->Unit{{}}
fn discard_result[T](value:Result[T,I64])->Unit{{}}
fn discard_list[T](values:List[T])->Unit{{}}
fn ignore[T](value:T)->Unit{{let _=value}}
fn later[T](value:T,number:I64)->Unit{{let _=print_i64(99)}}
fn fail()->Result[I64,IoError]{{Err(IoError.Read)}}
fn interrupted[T](value:T)->Result[Unit,IoError]{{later(value,fail()?);Ok(())}}
fn main()->I64{{
    discard(Token{{id:1}})
    {{let selected=choose(true,Token{{id:2}},Token{{id:3}})}}
    {{let selected=choose(false,Token{{id:4}},Token{{id:5}})}}
    {{var token=Token{{id:6}};overwrite(&mut token,Token{{id:7}})}}
    discard_pair(Pair{{first:Token{{id:8}},second:Token{{id:9}}}})
    discard_result(Ok(Token{{id:10}}))
    discard_result[Token](Err(0))
    var values:List[Token]=list()
    values.push(Token{{id:11}})
    values.push(Token{{id:12}})
    discard_list(values)
    let empty:List[Token]=list()
    discard_list(empty)
    match interrupted(Token{{id:13}}){{Ok(_)=>{{}},Err(_)=>{{}}}}
    ignore(Token{{id:14}})
    0
}}
"#
        ),
        "unknown-cleanup",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n3\n2\n4\n5\n6\n7\n8\n9\n10\n11\n12\n13\n14\n",
        b"",
    );
}

#[test]
fn native_cleanup_of_borrowed_owners_releases_only_ended_occurrences() {
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{HELPERS}
struct Edit['a]{{counter:&'a mut I64}}
impl['a] Drop for Edit['a]{{
    fn drop(self:&mut Edit['a])->Unit{{*self.counter=*self.counter+1}}
}}
fn discard_result[T](value:Result[T,I64])->Unit{{}}
fn main()->I64{{
    var first=0
    var second=0
    {{let selected=choose(true,Edit{{counter:&mut first}},Edit{{counter:&mut second}})}}
    if first!=1 || second!=1{{return 1}}
    {{var current=Edit{{counter:&mut first}};overwrite(&mut current,Edit{{counter:&mut second}})}}
    if first!=2 || second!=2{{return 2}}
    discard(Edit{{counter:&mut first}})
    if first!=3{{return 3}}
    discard_result(Ok(Edit{{counter:&mut first}}))
    discard_result[Edit['static]](Err(0))
    if first==4{{0}}else{{4}}
}}
"#
        ),
        "generic-borrowed-cleanup",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn finite_opaque_disposal_keeps_each_publishing_lease_graph_intact() {
    let directory = Directory::new();
    directory.write("pool.vro", include_str!("../examples/resources/pool.vro"));
    directory.write(
        "ops.vro",
        r#"pub struct Pair[T] {
    pub left: T,
    pub right: T
}
pub fn consume_pair[T](var values: Pair[T]) -> Unit {
    swap(&mut values.left, &mut values.right)
}
pub fn consume[T](left: T, right: T) -> Unit {
}
pub fn reordered[T](var left: T, var right: T) -> Unit {
    swap(&mut left, &mut right)
}
"#,
    );
    let binary = directory.build(
        r#"import "ops.vro"
import "pool.vro"

pub fn run(mode: I64) -> Result[I64, IoError] {
    var a = bytes()
    a.push(65)
    var b = bytes()
    b.push(66)
    {
        var first = pool.Pool.new(&mut a)
        var second = pool.Pool.new(&mut b)
        {
            let left = match first.checkout() {
                Ok(lease) => {
                    lease
                },
                Err(_) => {
                    return Ok(1)
                }
            }
            let right = match second.checkout() {
                Ok(lease) => {
                    lease
                },
                Err(_) => {
                    return Ok(2)
                }
            }
            print_view(left.get().view())?
            print_view(b"\n")?
            if mode == 0 {
                ops.consume(left, right)
            } else if mode == 1 {
                ops.reordered(left, right)
            } else {
                ops.consume_pair(ops.Pair {left: left, right: right})
            }
        }
        # Both current pools remain usable; their runtime hooks publish the buffers.
        {
            let left = match first.checkout() {
                Ok(lease) => {
                    lease
                },
                Err(_) => {
                    return Ok(3)
                }
            }
            print_view(left.get().view())?
            print_view(b"\n")?
        }
        {
            let right = match second.checkout() {
                Ok(lease) => {
                    lease
                },
                Err(_) => {
                    return Ok(4)
                }
            }
            print_view(right.get().view())?
            print_view(b"\n")?
        }
    }
    a.push(67)
    b.push(68)
    print_view(a.view())?
    print_view(b"\n")?
    print_view(b.view())?
    print_view(b"\n")?
    Ok(0)
}

fn main() -> Result[I64, IoError] {
    let first = run(0)?
    if first != 0 {
        return Ok(first)
    }
    let second = run(1)?
    if second != 0 {
        return Ok(second)
    }
    run(2)
}
"#,
        "finite-opaque-disposal",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        &b"A\nA\nB\nAC\nBD\n".repeat(3),
        b"",
    );
}

#[test]
fn finite_opaque_disposal_does_not_release_publication_or_acquire_suspended_inputs() {
    let setup = r#"
fn consume[T](left:T,right:T)->Unit{}
fn main()->I64 {
 var a=bytes();var b=bytes()
 var first=Pool.new(&mut a);var second=Pool.new(&mut b)
 let left=match first.checkout(){Ok(value)=>{value},Err(_)=>{return 1}}
 let right=match second.checkout(){Ok(value)=>{value},Err(_)=>{return 2}}
"#;
    for (operation, rejected) in [
        (
            "consume(left,right);a.push(67);let _=first.checkout();0",
            "a.push(67)",
        ),
        (
            "let held=left.get().view();consume(left,right);let _=print_view(held);0",
            "left",
        ),
    ] {
        let source = format!(
            "{}\n{setup}\n{operation}\n}}",
            include_str!("../examples/resources/pool.vro")
        );
        let error = check_source(&source)
            .err()
            .expect("whole disposal must retain actual loans");
        assert_eq!(error.code, "B002", "{error:?}");
        assert_eq!(
            &source[error.span.start..error.span.end],
            rejected,
            "{error:?}"
        );
    }
}

const PUBLISH: &str = r#"
struct Publish['slot,'data]{slot:&'slot mut &'data I64,item:&'data I64}
impl['slot,'data] Drop for Publish['slot,'data]{
    fn drop(self:&mut Publish['slot,'data])->Unit{*self.slot=self.item}
}
"#;

#[test]
fn generic_destruction_keeps_publication_and_historical_copies() {
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{HELPERS}
{PUBLISH}
fn main()->I64{{
    let initial=7
    var item=9
    var slot=&initial
    let before=slot
    discard(Publish{{slot:&mut slot,item:&item}})
    let _=print_i64(*before)
    let _=print_i64(*slot)
    item=10
    let _=print_i64(*before)
    0
}}
"#
        ),
        "generic-drop-publication",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n7\n",
        b"",
    );

    for (code, body) in [
        (
            "B002",
            "let initial=7;var item=9;var slot=&initial;discard(Publish{slot:&mut slot,item:&item});item=10;*slot",
        ),
        (
            "B003",
            "let initial=7;var slot=&initial;{let item=9;discard(Publish{slot:&mut slot,item:&item})};*slot",
        ),
        (
            "B003",
            "let initial=7;var slot=&initial;discard(Publish{slot:&mut slot,item:&9});*slot",
        ),
    ] {
        let source = format!("{HELPERS}\n{PUBLISH}\nfn main()->I64{{{body}}}");
        let error = check_source(&source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
    }
}

#[test]
fn opaque_cleanup_does_not_skip_known_siblings_or_held_results() {
    let declarations = r#"
struct Mixed[T,'a]{value:T,view:&'a I64}
struct Edit['a]{p:&'a mut I64}
impl['a] Drop for Edit['a]{fn drop(self:&mut Edit['a])->Unit{*self.p=7}}
struct Both[U,'a]{unknown:U,guard:Edit['a]}
fn bad['a,T,U](out:T,discarded:U,p:&'a mut I64)->Mixed[T,'a]{
    let both=Both{unknown:discarded,guard:Edit{p:p}}
    Mixed{value:out,view:&*both.guard.p}
}
fn main()->I64{0}
"#;
    let error = check_source(declarations)
        .err()
        .expect("held view conflicts with Edit cleanup");
    assert_eq!(error.code, "B002", "{error:?}");
    let shared = declarations
        .replace("p:&'a mut I64", "p:&'a I64")
        .replace("*self.p=7", "let _=print_i64(*self.p)");
    check_source(&shared).unwrap();
}

#[test]
fn unknown_cleanup_still_requires_storage_and_ready_call_inputs() {
    for (code, source) in [
        (
            "B002",
            "fn bad[T](var value:T,new:T)->T{let held=&value;value=new;let _=&*held;value}\nfn main()->I64{0}",
        ),
        (
            "B003",
            "fn bad[T](value:T)->&'static T where T:'static{&value}\nfn main()->I64{0}",
        ),
    ] {
        let error = check_source(source)
            .err()
            .expect("a whole family cannot erase a storage loan");
        assert_eq!(error.code, code, "{source}\n{error:?}");
    }
    let source = format!(
        r#"
{HELPERS}
struct Graph['a]{{parent:&'a mut I64,child:&'a I64}}
fn main()->I64{{
    var n=7
    let other=2
    let graph=Graph{{parent:&mut n,child:&other}}
    let child=&*graph.parent
    discard(graph)
    *child
}}
"#
    );
    let error = check_source(&source)
        .err()
        .expect("discard cannot hide a suspended actual input");
    assert_eq!(error.code, "B002", "{error:?}");
    assert!(error.message.contains("live loan"), "{error:?}");
}
