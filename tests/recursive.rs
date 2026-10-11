mod support;
use kero::check_source;
use std::process::Command;
use support::{Directory, expect};

#[test]
fn recursive_owned_graphs_separate_layout_values_and_borrowed_schemas() {
    for source in [
        "struct Node{children:List[Node],n:I64}\nfn child['a](node:&'a Node)->&'a Node{&node.children.at(0)}\nfn main()->I64{0}",
        "struct A{next:List[B]}\nenum B{End,More(A)}\nfn main()->I64{let a=A{next:list()};let b=B.More(move a);match move b{B.End=>{0},B.More(a)=>{I64.from(a.next.len())}}}",
        "struct Tree['a,'b]{children:List[Tree['b,'a]]}\nimpl['x,'y] Drop for Tree['y,'x]{fn drop(mut self:Tree['y,'x])->Unit{}}\nfn main()->I64{let t:Tree['static,'static]=Tree{children:list()};0}",
        "struct Token['a,'b]{}\nimpl['x,'y] Drop for Token['y,'x]{fn drop(mut self:Token['y,'x])->Unit{}}\nstruct A['a,'b]{next:List[B['a,'b]]}\nstruct B['a,'b]{next:List[A['a,'b]],token:Token['a,'b]}\nfn inspect['a,'b](move a:A['a,'b])->I64{0}\nfn main()->I64{0}",
        "struct Tree{children:List[Tree]}\nstruct Wrapper['a]{tree:Tree,p:&'a I64}\nfn main()->I64{let n=7;let w=Wrapper{tree:Tree{children:list()},p:&n};*w.p}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}: {}", error.message));
    }
    for (source, code) in [
        ("struct R{next:R}\nfn main()->I64{0}", "T001"),
        ("enum R{End,Next(R)}\nfn main()->I64{0}", "T001"),
        ("struct A{b:B}\nstruct B{a:A}\nfn main()->I64{0}", "T001"),
        ("struct R{next:Result[Bytes,R]}\nfn main()->I64{0}", "T001"),
        (
            "struct R['a]{next:List[R['a]],p:&'a I64}\nfn main()->I64{0}",
            "T010",
        ),
        (
            "enum R['a]{End(ByteView['a]),Next(List[R['a]])}\nfn main()->I64{0}",
            "T010",
        ),
        ("struct R['a]{next:&'a R['a]}\nfn main()->I64{0}", "T010"),
        (
            "struct R{next:List[R]}\nfn take(move r:R)->Unit{}\nfn main()->I64{let r=R{next:list()};take(r);I64.from(r.next.len())}",
            "B001",
        ),
        (
            "struct R{next:List[R]}\nfn main()->I64{var r=R{next:list()};r.next.push(move r);0}",
            "B002",
        ),
        (
            "struct R{next:List[R],n:I64}\nfn child['a](r:&'a R)->&'a R{&r.next.at(0)}\nfn main()->I64{var r=R{next:list(),n:0};r.next.push(R{next:list(),n:1});let p=child(&r);r.next.push(R{next:list(),n:2});p.n}",
            "B002",
        ),
        (
            "struct R{next:List[R],n:I64}\nfn main()->I64{let p={let r=R{next:list(),n:0};&r};p.n}",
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
        r#"
struct Log{n:I64}
impl Drop for Log{fn drop(mut self:Log)->Unit{let _=print_i64(self.n)}}
struct Node{n:I64,guard:Log,children:List[Node]}
impl Drop for Node{fn drop(mut self:Node)->Unit{let _=print_i64(self.n)}}
fn make(n:I64)->Node{
    var children:List[Node]=list()
    if n>0{children.push(make(n-1));children.push(make(n-1))}
    Node{n:n,guard:Log{n:n+10},children:move children}
}
fn total(root:&Node)->I64{
    var sum=root.n
    var i=0
    while i<root.children.len(){sum=sum+total(&root.children.at(i));i=i+1}
    sum
}
fn first['a](root:&'a Node)->&'a Node{&root.children.at(0)}
fn fail(move node:Node)->Result[I64,IoError]{Err(IoError.Read)}
struct Fork{branches:List[Choice],tag:U8,guard:Log}
enum Choice{End,More(Fork)}
fn main()->Result[I64,IoError]{
    {
        let tree=make(2)
        print_i64(total(&tree))?
        print_i64(first(&tree).n)?
    }
    let _=fail(make(1))
    let tree=make(0)
    let relocated={move tree}
    print_i64(relocated.n)?
    var choices:List[Choice]=list()
    choices.push(Choice.More(Fork{branches:list(),tag:7,guard:Log{n:17}}))
    let fork=Fork{branches:move choices,tag:8,guard:Log{n:18}}
    match fork.branches.at(0){
        Choice.End=>{},
        Choice.More(f)=>{print_i64(I64.from(f.tag))?}
    }
    Ok(0)
}
"#,
        "recursive-owned",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"4\n1\n2\n12\n1\n11\n0\n10\n0\n10\n1\n11\n0\n10\n0\n10\n1\n11\n0\n10\n0\n10\n0\n7\n17\n18\n0\n10\n",
        b"",
    );
}
