use crate::support;
use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn recursive_owned_graphs_separate_layout_values_and_borrowed_schemas() {
    for source in [
        "struct Node{children:List[Node],n:i64}\nfn child['a](node:ref[a] Node)->ref[a] Node{ref node.children[0]}\nfn main()->i64{0}",
        "struct A{next:List[B]}\nenum B{End,More(A)}\nfn main()->i64{let a=A{next:List[_].new()};let b=B.More(move a);match b{B.End=>{0},B.More(a)=>{i64.from(a.next.len())}}}",
        "struct Tree['a,'b]{children:List[Tree['b,'a]]}\nimpl['x,'y] Drop for Tree['y,'x]{fn drop(self:mut Tree['y,'x])->void{}}\nfn main()->i64{let t:Tree['static,'static]=Tree{children:List[_].new()};0}",
        "struct Token['a,'b]{}\nimpl['x,'y] Drop for Token['y,'x]{fn drop(self:mut Token['y,'x])->void{}}\nstruct A['a,'b]{next:List[B['a,'b]]}\nstruct B['a,'b]{next:List[A['a,'b]],token:Token['a,'b]}\nfn inspect['a,'b](a:A['a,'b])->i64{0}\nfn main()->i64{0}",
        "struct Tree{children:List[Tree]}\nstruct Wrapper['a]{tree:Tree,p:ref[a] i64}\nfn main()->i64{let n=7;let w=Wrapper{tree:Tree{children:List[_].new()},p:ref n};deref w.p}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}: {}", error.message));
    }
    for (source, code) in [
        ("struct R{next:R}\nfn main()->i64{0}", "T001"),
        ("enum R{End,Next(R)}\nfn main()->i64{0}", "T001"),
        ("struct A{b:B}\nstruct B{a:A}\nfn main()->i64{0}", "T001"),
        ("struct R{next:Result[Bytes,R]}\nfn main()->i64{0}", "T001"),
        (
            "struct R['a]{next:List[R['a]],p:ref[a] i64}\nfn main()->i64{0}",
            "T010",
        ),
        (
            "enum R['a]{End(ByteView['a]),Next(List[R['a]])}\nfn main()->i64{0}",
            "T010",
        ),
        ("struct R['a]{next:ref[a] R['a]}\nfn main()->i64{0}", "T010"),
        (
            "struct R{next:List[R]}\nfn take(r:R)->void{}\nfn main()->i64{let r=R{next:List[_].new()};take(r);i64.from(r.next.len())}",
            "B001",
        ),
        (
            "struct R{next:List[R]}\nfn main()->i64{var r=R{next:List[_].new()};r.next.push(move r);0}",
            "B002",
        ),
        (
            "struct R{next:List[R],n:i64}\nfn child['a](r:ref[a] R)->ref[a] R{ref r.next[0]}\nfn main()->i64{var r=R{next:List[_].new(),n:0};r.next.push(R{next:List[_].new(),n:1});let p=child(ref r);r.next.push(R{next:List[_].new(),n:2});p.n}",
            "B002",
        ),
        (
            "struct R{next:List[R],n:i64}\nfn main()->i64{let p={let r=R{next:List[_].new(),n:0};ref r};p.n}",
            "B003",
        ),
    ] {
        let error = match check_source(source) {
            Ok(_) => panic!("invalid program was accepted: {source}"),
            Err(error) => error,
        };
        assert_eq!(error.code, code, "{source}: {}", error.message);
    }
}

#[test]
fn native_recursive_lists_keep_layout_lending_transfer_and_cleanup_order() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/recursive/native_recursive_lists_keep_layout_lending_transfer_and_cleanup_order.vro"),
        "recursive-owned",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"4\n1\n2\n12\n1\n11\n0\n10\n0\n10\n1\n11\n0\n10\n0\n10\n1\n11\n0\n10\n0\n10\n0\n7\n17\n18\n0\n10\n",
        b"",
    );
}
