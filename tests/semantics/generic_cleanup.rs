use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

const HELPERS: &str = r#"
fn discard[T](value:T)->void{}
fn choose[T](first:bool,left:T,right:T)->T{if first{left}else{right}}
fn overwrite[T](target:mut T,value:T)->void{deref target=value}
"#;

#[test]
fn native_unknown_cleanup_preserves_owners_order_and_abandoned_inputs() {
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{HELPERS}
struct Token{{id:i64}}
impl Drop for Token{{fn drop(self:mut Token)->void{{let _=print_i64(self.id)}}}}
struct Pair[T]{{first:T,second:T}}
fn discard_pair[T](pair:Pair[T])->void{{}}
fn discard_result[T](value:Result[T,i64])->void{{}}
fn discard_list[T](values:List[T])->void{{}}
fn ignore[T](value:T)->void{{let _=value}}
fn later[T](value:T,number:i64)->void{{let _=print_i64(99)}}
fn fail()->Result[i64,IoError]{{Err(IoError.Read)}}
fn interrupted[T](value:T)->Result[void,IoError]{{later(value,fail()?);Ok(())}}
fn main()->i64{{
    discard(Token{{id:1}})
    {{let selected=choose(true,Token{{id:2}},Token{{id:3}})}}
    {{let selected=choose(false,Token{{id:4}},Token{{id:5}})}}
    {{var token=Token{{id:6}};overwrite(mut token,Token{{id:7}})}}
    discard_pair(Pair{{first:Token{{id:8}},second:Token{{id:9}}}})
    discard_result(Ok(Token{{id:10}}))
    discard_result[Token](Err(0))
    var values:List[Token]=List[_].new()
    values.try_push(Token{{id:11}}).unwrap()
    values.try_push(Token{{id:12}}).unwrap()
    discard_list(values)
    let empty:List[Token]=List[_].new()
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
struct Edit[origin a]{{counter:mut[a] i64}}
impl[origin a] Drop for Edit[origin a]{{
    fn drop(self:mut Edit[origin a])->void{{deref self.counter=deref self.counter+1}}
}}
fn discard_result[T](value:Result[T,i64])->void{{}}
fn main()->i64{{
    var first=0
    var second=0
    {{let selected=choose(true,Edit{{counter:mut first}},Edit{{counter:mut second}})}}
    if first!=1 or second!=1{{return 1}}
    {{var current=Edit{{counter:mut first}};overwrite(mut current,Edit{{counter:mut second}})}}
    if first!=2 or second!=2{{return 2}}
    discard(Edit{{counter:mut first}})
    if first!=3{{return 3}}
    discard_result(Ok(Edit{{counter:mut first}}))
    discard_result[Edit[origin static]](Err(0))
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
    directory.write(
        "pool.vro",
        include_str!("../../examples/resources/pool.vro"),
    );
    directory.write(
        "ops.vro",
        include_str!("../fixtures/generic_cleanup/finite_opaque_disposal_keeps_each_publishing_lease_graph_intact.vro"),
    );
    let binary = directory.build(
        include_str!("../fixtures/generic_cleanup/finite_opaque_disposal_keeps_each_publishing_lease_graph_intact-2.vro"),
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
fn opaque_hook_publication_releases_only_the_ended_destination_backing() {
    let source = format!(
        "{}\n{}",
        include_str!("../../examples/resources/pool.vro"),
        r#"
struct Pair[T] {left:T,right:T}
fn pair[T](left:T,right:T)->Pair[T]{Pair{left:left,right:right}}
fn consume_pair[T](var values:Pair[T])->void{swap(mut values.left,mut values.right)}
fn main()->Result[i64,IoError]{
    var a=Bytes.new();a.push(65).unwrap()
    var b=Bytes.new();b.push(66).unwrap()
    var second=Pool.new(mut b)
    {
        var first=Pool.new(mut a)
        let left=match first.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(1)}}
        let right=match second.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(2)}}
        consume_pair(pair(left,right))
    }
    a.push(67).unwrap()
    print_view(a.view())?
    print_view(b"\n")?
    {
        let right=match second.checkout(){Ok(lease)=>{lease},Err(_)=>{return Ok(3)}}
        print_view(right.get().view())?
        print_view(b"\n")?
    }
    Ok(0)
}
"#,
    );
    let directory = Directory::new();
    let binary = directory.build(&source, "conditional-hook-publication");
    expect(&Command::new(binary).output().unwrap(), 0, b"AC\nB\n", b"");
    let retained = source.replace("a.push(67)", "b.push(67)");
    let error = check_source(&retained)
        .err()
        .expect("the continuing second pool still retains B");
    assert_eq!(error.code, "B002", "{error:?}");
    assert_eq!(&retained[error.span.start..error.span.end], "b.push");
}

#[test]
fn hook_free_opaque_operations_preserve_slots_and_individual_backing_loans() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/generic_cleanup/hook_free_opaque_operations_preserve_slots_and_individual_backing_loans.vro"),
        "hook-free-opaque-disposal",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"A\nA\nAC\nB\nBD\nA\nA\nAC\nB\nBD\nA\nB\nA\nAC\nB\nBD\nA\nA\nB\nA\nAC\nB\nBD\nA\nA\nAC\nB\nBD\n",
        b"",
    );
}

#[test]
fn borrowed_whole_slot_conservation_defers_owned_hooks_until_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/generic_cleanup/borrowed_whole_slot_conservation_defers_owned_hooks_until_cleanup.vro"),
        "borrowed-whole-slot",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n2\n2\n3\n",
        b"",
    );
}

#[test]
fn whole_family_pointee_transport_retains_children_and_current_storage() {
    let setup = r#"
struct Slot[T]{item:T}
struct Handle[origin a,T]{slot:mut[a] Slot[T]}
fn exchange[T](slot:mut T,incoming:T)->T{replace(slot,incoming)}
fn discard[T](value:T)->void{}
fn main()->i64{
 var a=Bytes.new()
 var b=Bytes.new()
 var fresh=Bytes.new()
 var first=Slot{item:mut a}
 var second=Slot{item:mut b}
 var left=Handle{slot:mut first}
 let old=exchange(mut left,Handle{slot:mut second})
"#;
    for (operation, rejected) in [
        (
            "let child=ref deref old.slot.item;discard(old);let _=child.len();0",
            "old",
        ),
        (
            "deref old.slot=Slot{item:mut fresh};fresh.push(70).unwrap();let _=old.slot.item.len();0",
            "fresh.push",
        ),
    ] {
        let source = format!("{setup}\n{operation}\n}}");
        let error = check_source(&source)
            .err()
            .expect("transport must retain actual dependencies");
        assert_eq!(error.code, "B002", "{error:?}");
        assert_eq!(
            &source[error.span.start..error.span.end],
            rejected,
            "{error:?}"
        );
    }
}

#[test]
fn finite_opaque_disposal_does_not_release_publication_or_acquire_suspended_inputs() {
    let setup = r#"
fn consume[T](left:T,right:T)->void{}
fn main()->i64 {
 var a=Bytes.new();var b=Bytes.new()
 var first=Pool.new(mut a);var second=Pool.new(mut b)
 let left=match first.checkout(){Ok(value)=>{value},Err(_)=>{return 1}}
 let right=match second.checkout(){Ok(value)=>{value},Err(_)=>{return 2}}
"#;
    for (operation, rejected) in [
        (
            "consume(left,right);a.push(67).unwrap();let _=first.checkout();0",
            "a.push",
        ),
        (
            "let held=left.get().view();consume(left,right);let _=print_view(held);0",
            "left",
        ),
    ] {
        let source = format!(
            "{}\n{setup}\n{operation}\n}}",
            include_str!("../../examples/resources/pool.vro")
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
struct Publish[origin slot,origin data]{slot:mut[slot] ref[data] i64,item:ref[data] i64}
impl[origin slot,origin data] Drop for Publish[origin slot,origin data]{
    fn drop(self:mut Publish[origin slot,origin data])->void{deref self.slot=self.item}
}
"#;

#[test]
fn generic_destruction_keeps_publication_and_historical_copies() {
    let directory = Directory::new();
    for (name, invocation) in [
        (
            "generic-drop-publication",
            "discard(Publish{slot:mut slot,item:ref item})",
        ),
        (
            "generic-drop-wrapped-publication",
            "consume(mut untouched,Wrap{value:Publish{slot:mut slot,item:ref item}})",
        ),
    ] {
        let binary = directory.build(
            &format!(
                r#"
{HELPERS}
{PUBLISH}
struct Wrap[T]{{value:T}}
fn consume[T,U](plain:T,wrapped:U)->void{{}}
fn main()->i64{{
    let initial=7
    var item=9
    var slot=ref initial
    var untouched=ref initial
    let before=slot
    {invocation}
    let _=print_i64(deref before)
    let _=print_i64(deref slot)
    item=10
    let _=print_i64(deref before)
    0
}}
"#
            ),
            name,
        );
        expect(
            &Command::new(binary).output().unwrap(),
            0,
            b"7\n9\n7\n",
            b"",
        );
    }

    for (code, body) in [
        (
            "B002",
            "let initial=7;var item=9;var slot=ref initial;discard(Publish{slot:mut slot,item:ref item});item=10;deref slot",
        ),
        (
            "B003",
            "let initial=7;var slot=ref initial;{let item=9;discard(Publish{slot:mut slot,item:ref item})};deref slot",
        ),
        (
            "B003",
            "let initial=7;var slot=ref initial;discard(Publish{slot:mut slot,item:ref 9});deref slot",
        ),
    ] {
        let source = format!("{HELPERS}\n{PUBLISH}\nfn main()->i64{{{body}}}");
        let error = check_source(&source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
    }
}

#[test]
fn hook_free_disposal_does_not_skip_an_independent_owned_publisher() {
    let source = format!(
        r#"
{PUBLISH}
struct Wrap[T]{{value:T}}
fn consume[T,U](plain:T,wrapped:U)->void{{}}
fn main()->i64{{
    let initial=7
    var item=9
    var slot=ref initial
    var untouched=ref initial
    consume(mut untouched,Wrap{{value:Publish{{slot:mut slot,item:ref item}}}})
    item=10
    deref slot
}}
"#
    );
    let error = check_source(&source)
        .err()
        .expect("a separate opaque family's owned hook still publishes and retains loans");
    assert_eq!(error.code, "B002", "{error:?}");
    assert_eq!(
        &source[error.span.start..error.span.end],
        "item",
        "{error:?}"
    );
}

#[test]
fn opaque_cleanup_does_not_skip_known_siblings_or_held_results() {
    let declarations = r#"
struct Mixed[T,origin a]{value:T,view:ref[a] i64}
struct Edit[origin a]{p:mut[a] i64}
impl[origin a] Drop for Edit[origin a]{fn drop(self:mut Edit[origin a])->void{deref self.p=7}}
struct Both[U,origin a]{unknown:U,guard:Edit[origin a]}
fn bad[origin a,T,U](out:T,discarded:U,p:mut[a] i64)->Mixed[T,origin a]{
    let both=Both{unknown:discarded,guard:Edit{p:p}}
    Mixed{value:out,view:ref deref both.guard.p}
}
fn main()->i64{0}
"#;
    let error = check_source(declarations)
        .err()
        .expect("held view conflicts with Edit cleanup");
    assert_eq!(error.code, "B002", "{error:?}");
    let shared = declarations
        .replace("p:mut[a] i64", "p:ref[a] i64")
        .replace("deref self.p=7", "let _=print_i64(deref self.p)");
    check_source(&shared).unwrap();
}

#[test]
fn unknown_cleanup_still_requires_storage_and_ready_call_inputs() {
    for (code, source) in [
        (
            "B002",
            "fn bad[T](var value:T,new:T)->T{let held=ref value;value=new;let _=ref deref held;value}\nfn main()->i64{0}",
        ),
        (
            "B003",
            "fn bad[T](value:T)->ref[static] T where T:origin static{ref value}\nfn main()->i64{0}",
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
struct Graph[origin a]{{parent:mut[a] i64,child:ref[a] i64}}
fn main()->i64{{
    var n=7
    let other=2
    let graph=Graph{{parent:mut n,child:ref other}}
    let child=ref deref graph.parent
    discard(graph)
    deref child
}}
"#
    );
    let error = check_source(&source)
        .err()
        .expect("discard cannot hide a suspended actual input");
    assert_eq!(error.code, "B002", "{error:?}");
    assert!(error.message.contains("live loan"), "{error:?}");
}
