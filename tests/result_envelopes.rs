mod support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn nested_suspended_results_reject_at_definition_even_after_a_ready_call() {
    for definition in [
        "fn bad['s,'d](slot:&'s mut &'d mut I64,out:&'s mut &'d mut I64,parent:&'d mut I64)->&'s mut &'d mut I64{*out=&mut *parent;*slot=parent;slot}",
        "fn identity['s,'d](slot:&'s mut &'d mut I64)->&'s mut &'d mut I64{slot}\nfn bad['s,'d](slot:&'s mut &'d mut I64,out:&'s mut &'d mut I64,parent:&'d mut I64)->&'s mut &'d mut I64{let result=identity(slot);*out=&mut *parent;*result=parent;result}",
        "struct Wrapper['d]{parent:&'d mut I64}\nfn bad['s,'d](slot:&'s mut Wrapper['d],out:&'s mut &'d mut I64,parent:&'d mut I64)->&'s Wrapper['d]{*out=&mut *parent;slot.parent=parent;&*slot}",
    ] {
        let source = format!("{definition}\nfn main()->I64{{0}}");
        let error = check_source(&source)
            .err()
            .expect("a returned reference exposes its typed capabilities, including shared reads");
        assert_eq!(error.code, "B002", "{}", error.message);
        assert_eq!(
            error.message,
            "returned capabilities must be jointly usable alongside continuing caller storage"
        );
        assert_eq!(error.span.start, source.find("fn bad").unwrap());
    }
}

#[test]
fn a_fresh_child_still_protects_its_borrowed_slot_after_result_qualification() {
    let source = r#"
fn identity['s,'d](slot:&'s mut &'d mut I64)->&'s mut &'d mut I64{slot}
fn main()->I64{
    var n=1;var slot=&mut n;
    let result=identity(&mut slot);
    let child=&mut **result;
    **result=4;
    *child
}
"#;
    let error = check_source(source)
        .err()
        .expect("readiness is not a waiver for a later borrowed-slot guard");
    assert_eq!(error.code, "B002", "{}", error.message);
    assert_eq!(&source[error.span.start..error.span.end], "**result");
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
            "struct Mixed['a]{direct:&'a mut I64,values:List[&'a mut I64]}\nfn main()->I64{0}",
            "exclusive borrowed components through collection elements are not supported yet",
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
    let binary=directory.build(r#"
struct Pair['d]{left:&'d mut I64,right:&'d mut I64}
fn prepare['s,'d](slot:&'s mut Pair['d],out:&'s mut Pair['d],a:&'d mut I64,b:&'d mut I64)->&'s mut Pair['d]{
    slot.left=&mut *a;out.left=a;slot.right=&mut *b;out.right=b;slot
}
fn identity['o,'s,'d](slot:&'o mut &'s mut Pair['d])->&'o mut &'s mut Pair['d]{slot}
fn set['s,'d](target:&'s mut &'d mut I64,value:&'d mut I64)->Unit{*target=value}
fn exercise(first:Bool,call:Bool)->Unit{
    var a=1;var b=2;var c=3;var d=4;var e=5;var f=6;var g=7;
    var slot=Pair{left:&mut a,right:&mut b};var out=Pair{left:&mut c,right:&mut d};
    let selected=prepare(&mut slot,&mut out,&mut e,&mut f);
    var outer=selected;
    let result=identity(&mut outer);
    if first{if call{set(&mut result.left,&mut g)}else{result.left=&mut g}}else{let _=0};
    *result.right=9;
    let _=move outer;let _=move slot;let _=move out;
    let _=print_i64(f);let _=print_i64(g);
}
fn main()->I64{exercise(true,false);exercise(false,false);exercise(true,true);exercise(false,true);0}
"#, "sibling-projections");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"9\n7\n9\n7\n9\n7\n9\n7\n",
        b"",
    );
}

#[test]
fn native_nested_lending_survives_helper_and_join_without_unsuspending_slots() {
    let directory = Directory::new();
    let binary = directory.build(r#"
fn choose['s,'d](left:&'s mut &'d mut I64,right:&'s mut &'d mut I64,parent:&'d mut I64,first:Bool)->&'s mut &'d mut I64{
    if first{*left=&mut *parent;*right=parent;left}
    else{*right=&mut *parent;*left=parent;right}
}
fn forward['s,'d](left:&'s mut &'d mut I64,right:&'s mut &'d mut I64,parent:&'d mut I64,first:Bool)->&'s mut &'d mut I64{
    choose(left,right,parent,first)
}
fn exercise(first:Bool)->Unit{
    var x=1;var y=2;var z=3;
    var left=&mut x;var right=&mut y;
    let selected=loop{break forward(&mut left,&mut right,&mut z,first)};
    **selected=7;
    let _=move selected;let _=move left;let _=move right;
    let _=print_i64(z);
}
fn main()->I64{exercise(true);exercise(false);0}
"#, "nested-lending");
    expect(&Command::new(binary).output().unwrap(), 0, b"7\n7\n", b"");
}
