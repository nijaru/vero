use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn suspended_ancestors_reject_before_nested_result_publication() {
    for definition in [
        "fn bad['s,'d](slot:&'s mut &'d mut I64,out:&'s mut &'d mut I64,parent:&'d mut I64)->&'s mut &'d mut I64{deref out=&mut deref parent;deref slot=parent;slot}",
        "fn identity['s,'d](slot:&'s mut &'d mut I64)->&'s mut &'d mut I64{slot}\nfn bad['s,'d](slot:&'s mut &'d mut I64,out:&'s mut &'d mut I64,parent:&'d mut I64)->&'s mut &'d mut I64{let result=identity(slot);deref out=&mut deref parent;deref result=parent;result}",
        "struct Wrapper['d]{parent:&'d mut I64}\nfn bad['s,'d](slot:&'s mut Wrapper['d],out:&'s mut &'d mut I64,parent:&'d mut I64)->&'s Wrapper['d]{deref out=&mut deref parent;slot.parent=parent;&deref slot}",
    ] {
        let source = format!("{definition}\nfn main()->I64{{0}}");
        let error = check_source(&source)
            .err()
            .expect("a returned reference exposes its typed capabilities, including shared reads");
        assert_eq!(error.code, "B002", "{}", error.message);
        assert!(error.message.contains("live loan"), "{error:?}");
        assert_eq!(&source[error.span.start..error.span.end], "parent");
        assert!(error.span.start < source.find("fn main").unwrap());
    }
}

#[test]
fn a_fresh_child_still_protects_its_borrowed_slot_after_result_qualification() {
    let source = r#"
fn identity['s,'d](slot:&'s mut &'d mut I64)->&'s mut &'d mut I64{slot}
fn main()->I64{
    var n=1;var slot=&mut n;
    let result=identity(&mut slot);
    let child=&mut deref deref result;
    deref deref result=4;
    deref child
}
"#;
    let error = check_source(source)
        .err()
        .expect("readiness is not a waiver for a later borrowed-slot guard");
    assert_eq!(error.code, "B002", "{}", error.message);
    assert_eq!(
        &source[error.span.start..error.span.end],
        "deref deref result"
    );
}

#[test]
fn shared_graphs_do_not_expand_preparation_or_result_authority_paths() {
    let mut source = String::from("struct Base{value:I64}\n");
    for depth in 1..=24 {
        let previous = if depth == 1 {
            "Base".into()
        } else {
            format!("Node{}['a]", depth - 1)
        };
        source.push_str(&format!(
            "struct Node{depth}['a]{{left:&'a {previous},right:&'a {previous}}}\n"
        ));
    }
    source.push_str(
        "fn id[T](value:T)->T{value}\nfn graph['a,'s](p:&'s Node24['a])->&'s Node24['a] where 'a:'s{id(p)}\nfn main()->I64{0}",
    );
    check_source(&source).unwrap();
    for (source, message) in [
        (
            "struct Cycle['a]{next:&'a Cycle['a]}\nfn main()->I64{0}",
            "recursive referenced data needs finite alias summaries; not supported yet",
        ),
        (
            "struct Mixed['a]{direct:&'a mut I64,values:List[&'a &'a mut I64]}\nfn main()->I64{0}",
            "exclusive borrowed components through collection elements with unknown referent contents or shared shells are not supported yet",
        ),
    ] {
        let error = check_source(source)
            .err()
            .expect("successful shared checks cannot hide cycles or collection restrictions");
        assert_eq!(error.code, "T010");
        assert_eq!(error.message, message);
    }
}

#[test]
fn native_sibling_store_preserves_unchanged_result_projections() {
    let directory = Directory::new();
    let binary=directory.build(include_str!("../fixtures/result_envelopes/native_sibling_store_preserves_unchanged_result_projections.vro"), "sibling-projections");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"9\n7\n9\n7\n9\n7\n9\n7\n",
        b"",
    );
}

#[test]
fn native_nested_result_references_survive_helper_and_join() {
    let directory = Directory::new();
    let binary = directory.build(include_str!("../fixtures/result_envelopes/native_nested_result_references_survive_helper_and_join.vro"), "nested-lending");
    expect(&Command::new(binary).output().unwrap(), 0, b"7\n7\n", b"");
}
