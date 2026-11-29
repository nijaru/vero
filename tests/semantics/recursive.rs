use crate::support;
use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn recursive_owned_graphs_separate_layout_values_and_borrowed_schemas() {
    for source in [
        "struct Node{children:List[Node],n:i64}\nfn child[origin a](node:ref[a] Node)->ref[a] Node{ref node.children[0]}\nfn main()->i64{0}",
        "struct A{next:List[B]}\nenum B{End,More(A)}\nfn main()->i64{let a=A{next:List[_].new()};let b=B.More(move a);match b{B.End=>{0},B.More(a)=>{i64.from(a.next.len())}}}",
        "struct Tree[origin a,origin b]{children:List[Tree[origin b,origin a]]}\nimpl[origin x,origin y] Drop for Tree[origin y,origin x]{fn drop(self:mut Tree[origin y,origin x])->void{}}\nfn main()->i64{let t:Tree[origin static,origin static]=Tree{children:List[_].new()};0}",
        "struct Token[origin a,origin b]{}\nimpl[origin x,origin y] Drop for Token[origin y,origin x]{fn drop(self:mut Token[origin y,origin x])->void{}}\nstruct A[origin a,origin b]{next:List[B[origin a,origin b]]}\nstruct B[origin a,origin b]{next:List[A[origin a,origin b]],token:Token[origin a,origin b]}\nfn inspect[origin a,origin b](a:A[origin a,origin b])->i64{0}\nfn main()->i64{0}",
        "struct Tree{children:List[Tree]}\nstruct Wrapper[origin a]{tree:Tree,p:ref[a] i64}\nfn main()->i64{let n=7;let w=Wrapper{tree:Tree{children:List[_].new()},p:ref n};deref w.p}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}: {}", error.message));
    }
    for (source, code) in [
        ("struct R{next:R}\nfn main()->i64{0}", "T001"),
        ("enum R{End,Next(R)}\nfn main()->i64{0}", "T001"),
        ("struct A{b:B}\nstruct B{a:A}\nfn main()->i64{0}", "T001"),
        ("struct R{next:Result[Bytes,R]}\nfn main()->i64{0}", "T001"),
        (
            "struct R[origin a]{next:List[R[origin a]],p:ref[a] i64}\nfn main()->i64{0}",
            "T010",
        ),
        (
            "enum R[origin a]{End(ByteView[origin a]),Next(List[R[origin a]])}\nfn main()->i64{0}",
            "T010",
        ),
        (
            "struct R[origin a]{next:ref[a] R[origin a]}\nfn main()->i64{0}",
            "T010",
        ),
        (
            "struct R{next:List[R]}\nfn take(r:R)->void{}\nfn main()->i64{let r=R{next:List[_].new()};take(r);i64.from(r.next.len())}",
            "B001",
        ),
        (
            "struct R{next:List[R]}\nfn main()->i64{var r=R{next:List[_].new()};r.next.try_push(move r).unwrap();0}",
            "B002",
        ),
        (
            "struct R{next:List[R],n:i64}\nfn child[origin a](r:ref[a] R)->ref[a] R{ref r.next[0]}\nfn main()->i64{var r=R{next:List[_].new(),n:0};r.next.try_push(R{next:List[_].new(),n:1}).unwrap();let p=child(ref r);r.next.try_push(R{next:List[_].new(),n:2}).unwrap();p.n}",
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
