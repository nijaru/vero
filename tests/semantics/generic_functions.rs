use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn declarations_freeze_access_and_check_unused_bodies() {
    for source in [
        "fn id[T](value:T)->T{value}\nfn main()->i64{id(7)}",
        "fn ignored[T:Copy](value:T)->void{value;}\nfn main()->i64{0}",
        "fn inspect[T](value:ref T)->void{}\nfn main()->i64{let data=Bytes.new();inspect(ref data);i64.from(data.len())}",
        "fn id[T](value:T)->T{value}\nfn main()->i64{let n:u8=id(7);i64.from(n)}",
        "fn id[T](value:T)->T{value}\nfn main()->i64{let n=id[_](7);i64.from(n)}",
        "struct Pair[T]{first:T,second:T}\nfn dup[T:Copy](value:T)->Pair[T]{Pair[T]{first:value,second:value}}\nfn main()->i64{let p=dup(7);p.first+p.second}",
        "fn copied[T:Copy](value:T,n:i64)->i64{n}\nfn main()->i64{var n=1;copied(n,{n=2;0})}",
        "fn reference[T,origin a](value:ref[a] T)->ref[a] T{value}\nfn main()->i64{let n=7;deref reference[i64,origin _](ref n)}",
        "fn reference[T](value:ref T)->ref T{value}\nfn main()->i64{var n=7;let parent=mut n;let nested=reference(ref parent);deref deref nested}",
        "fn reference[T](value:ref T)->ref T{value}\nfn copied[T:Copy](value:ref T)->T{deref value}\nfn main()->i64{let n:i64=7;copied(reference(ref n))}",
        "fn reference[T](value:ref T)->ref T{value}\nfn forward[T](value:ref T)->ref T{reference(value)}\nfn main()->i64{let n=7;deref forward(ref n)}",
        "fn reference[T](value:ref T)->ref T{value}\nfn inspected_id[T](value:T)->T{let _=reference(ref value);value}\nfn main()->i64{inspected_id(7)}",
        "struct Hold[T,origin a]{p:ref[a] T}\nfn reference[T](value:ref T)->ref T{value}\nfn wrap[T](v:ref T)->ref T{let h:Hold[T,origin _]=Hold{p:v};reference(h.p)}\nfn main()->i64{let n=7;deref wrap(ref n)}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
        let formatted = vero::format_source(source).unwrap();
        check_source(&formatted).unwrap();
        assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    }
    for (code, source) in [
        (
            "B002",
            "fn read[T](value:ref T,n:i64)->i64{n}\nfn main()->i64{var n=1;read(ref n,{n=2;0})}",
        ),
        (
            "T001",
            "fn wrong[T](left:T,right:T)->T{left+right}\nfn main()->i64{0}",
        ),
        // A concrete Copy instance cannot recheck a declaration's chosen Move.
        (
            "B001",
            "fn duplicate[T](value:T)->T{let other=value;value}\nfn main()->i64{duplicate[i64](7)}",
        ),
        (
            "T001",
            "struct Pair[T]{first:T,second:T}\nfn dup[T:Copy](value:T)->Pair[T]{Pair[T]{first:value,second:value}}\nfn main()->i64{let _=dup(Bytes.new());0}",
        ),
        ("T001", "fn erased[T]()->i64{0}\nfn main()->i64{erased()}"),
        (
            "T001",
            "fn id[T](value:T)->T{value}\nfn main()->i64{id[origin static](7)}",
        ),
        (
            "T010",
            "fn growing[T](value:T)->void{growing[List[T]](List[_].new())}\nfn main()->i64{0}",
        ),
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
        if code == "T010" {
            assert!(error.message.contains("recursive call"), "{error:?}");
        }
    }
}

#[test]
fn ordinary_calls_and_local_acquisition_require_usable_inputs() {
    check_source("fn main()->i64{var n=1;let parent=mut n;let child=ref deref parent;let _=print_i64(deref child);let relocated=move parent;deref relocated=9;n}").unwrap();
    for (code, source) in [
        (
            "B002",
            "fn id[T](value:T)->T{value}\nfn main()->i64{var n=1;let parent=mut n;let child=ref deref parent;let relocated=id(move parent);deref relocated=9;deref child}",
        ),
        (
            "B002",
            "fn id[T](value:T)->T{value}\nstruct Guard[origin a]{view:ByteView[origin a]}\nimpl[origin a] Drop for Guard[origin a]{fn drop(self:mut Guard[origin a])->void{let _=print_int(self.view.len())}}\nfn main()->i64{var b=Bytes.new();let guard=id(Guard{view:b.view()});b.push(65).unwrap();0}",
        ),
        (
            "B004",
            "fn reference[T](value:ref T)->ref T{value}\nfn main()->i64{var n=1;let parent=mut n;let readonly=reference(ref parent);deref deref readonly=9;0}",
        ),
        (
            "B003",
            "fn reference[T](value:ref T)->ref T{value}\nfn escaped()->ref[static] i64{let n=1;reference(ref n)}\nfn main()->i64{0}",
        ),
        (
            "B003",
            "fn reference[T](value:ref T)->ref T{value}\nfn escaped[T](value:T)->ref[static] T where T:origin static{reference(ref value)}\nfn main()->i64{0}",
        ),
        (
            "T001",
            "type Erase[origin a,T]=i64 where T:origin a\nfn bad[T](value:T)->T{let x:Erase[origin static,T]=0;let _=x;value}\nfn main()->i64{0}",
        ),
        (
            "T001",
            "fn requires_static[T](value:ref T)->ref[static] T where T:origin static{loop{}}\nfn bad[T](value:ref T)->i64{let r=requires_static(value);let _=ref deref r;0}\nfn main()->i64{0}",
        ),
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
    }
}

#[test]
fn generic_owning_inputs_cannot_hide_suspended_aggregate_components() {
    let declarations = "struct Graph[origin a]{parent:mut[a] i64,child:ref[a] i64}\nfn id[T](value:T)->T{value}\nfn relay[T](value:T)->T{id(value)}\n";
    for call in ["id(graph)", "id[Graph[origin _]](graph)", "relay(graph)"] {
        let source = format!(
            "{declarations}fn main()->i64{{var n=7;let other=2;let graph=Graph{{parent:mut n,child:ref other}};let child=ref deref graph.parent;let _={call};deref child}}"
        );
        let error = check_source(&source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, "B002");
        assert_eq!(&source[error.span.start..error.span.end], "graph");
        assert!(error.message.contains("live loan"), "{error:?}");
    }
    for body in [
        "var n=1;let m=2;let result=relay(Graph{parent:mut n,child:ref m});deref result.parent=3;deref result.parent+deref result.child",
        "var n=1;let other=2;let graph=Graph{parent:mut n,child:ref other};let child=ref deref graph.parent;let result=id(ref graph);deref result.parent+deref result.child+deref child",
    ] {
        check_source(&format!("{declarations}fn main()->i64{{{body}}}")).unwrap();
    }
}

#[test]
fn current_operand_checks_pruned_shared_descendants_before_transfer() {
    let graph = "struct Graph[origin s,origin a]{parent:mut[a] i64,child:mut[s] ref[a] i64}\nfn id[T](value:T)->T{value}\nfn consume[origin s,origin a](g:Graph[origin s,origin a])->i64{deref g.parent=9;deref deref g.child}\n";
    for call in ["id(graph)", "consume(graph)"] {
        let source = format!(
            "{graph}fn main()->i64{{var n=1;let other=2;var saved=ref other;let graph=Graph{{parent:mut n,child:mut saved}};deref graph.child=ref deref graph.parent;let _={call};0}}"
        );
        let error = check_source(&source)
            .err()
            .expect("the nested child suspends the owning operand's parent");
        assert_eq!(error.code, "B002");
        assert_eq!(&source[error.span.start..error.span.end], "graph");
        assert!(error.message.contains("jointly usable"), "{error:?}");
    }
    let guarded = "struct Graph[origin s,origin d]{slot:mut[s] mut[d] i64,child:ref[s] ref[s] i64}\nfn id[T](value:T)->T{value}\nfn main()->i64{var n=1;let other=2;let empty=ref other;var slot=mut n;var graph=Graph{slot:mut slot,child:ref empty};let child=ref deref deref graph.slot;graph.child=ref child;let _=id(graph);0}";
    let error = check_source(guarded)
        .err()
        .expect("nested child retains borrowed descriptor storage");
    assert_eq!(error.code, "B002");
    assert_eq!(&guarded[error.span.start..error.span.end], "graph");
    assert!(
        error
            .message
            .contains("protects borrowed descriptor storage")
    );
    check_source("enum Either[origin a]{Parent(mut[a] i64),Read(ref[a] ref[a] i64)}\nfn id[T](value:T)->T{value}\nfn test(first:bool)->void{var n=1;let parent=mut n;let child=ref deref parent;let value=if first{Either.Parent(parent)}else{Either.Read(ref child)};let _=id(value)}\nfn main()->i64{test(true);test(false);0}").unwrap();
    for header in [
        "fn id[T](value:T)->T{value}",
        "fn id[origin a](value:Graph[origin a])->void{}",
    ] {
        let source = format!(
            "enum Parent[origin a]{{Empty,Full(mut[a] i64)}}\nenum Child[origin a]{{Empty,Full(ref[a] ref[a] i64)}}\nstruct Graph[origin a]{{parent:Parent[origin a],child:Child[origin a]}}\n{header}\nfn test(first:bool)->void{{var n=1;let parent=mut n;let child=ref deref parent;let value=if first{{Graph{{parent:Parent.Full(parent),child:Child.Empty}}}}else{{Graph{{parent:Parent.Empty,child:Child.Full(ref child)}}}};let _=id(value)}}\nfn main()->i64{{test(true);test(false);0}}"
        );
        check_source(&source).expect("cross-field branches preserve frontier correlation");
    }
    check_source("enum Child[origin s]{Empty,Full(ref[s] ref[s] i64)}\nenum Parent[origin s,origin d]{Empty,Full(mut[s] mut[d] i64)}\nstruct Graph[origin s,origin d]{parent:Parent[origin s,origin d],child:Child[origin s]}\nfn id[origin s,origin d](value:Graph[origin s,origin d])->void{}\nfn test(first:bool)->void{var n=1;var slot=mut n;let parent=mut slot;let child=ref deref deref parent;let value=if first{Graph{parent:Parent.Full(parent),child:Child.Empty}}else{Graph{parent:Parent.Empty,child:Child.Full(ref child)}};let _=id(value)}\nfn main()->i64{test(true);test(false);0}").expect("cross-field guards need coexistent frontier roles");
}

#[test]
fn shared_descendants_remain_held_through_prepared_roots() {
    let prefix = "struct View[origin a]{bytes:ByteView[origin a]}\nstruct Node[origin a]{next:ref[a] View[origin a]}\n";
    for header in [
        "fn keep[T](value:T,n:i64)->T{value}",
        "fn keep[origin a](value:ref[a] Node[origin a],n:i64)->ref[a] Node[origin a]{value}",
    ] {
        let source = format!(
            "{prefix}{header}\nfn main()->i64{{var bytes=Bytes.new();bytes.push(64).unwrap();let view=View{{bytes:bytes.view()}};let node=Node{{next:ref view}};let output=keep(ref node,{{bytes.push(65).unwrap();0}});let _=output.next.bytes.at(0);0}}"
        );
        let error = check_source(&source)
            .err()
            .expect("prepared Shared descendants prohibit mutation");
        assert_eq!(error.code, "B002", "{error:?}");
        assert!(source[error.span.start..error.span.end].contains("bytes"));
    }
    let directory = Directory::new();
    let source = format!(
        "{prefix}fn keep[T](value:T,n:i64)->T{{value}}\nfn main()->i64{{var unrelated=Bytes.new();var bytes=Bytes.new();bytes.push(64).unwrap();let view=View{{bytes:bytes.view()}};let node=Node{{next:ref view}};let output=keep(ref node,{{unrelated.push(65).unwrap();0}});let _=print_i64(i64.from(output.next.bytes.at(0)));0}}"
    );
    let binary = directory.build(&source, "prepared-shared-descendants");
    expect(&Command::new(binary).output().unwrap(), 0, b"64\n", b"");
}

#[test]
fn declaration_suppliers_preserve_occurrences_and_original_slots() {
    let pack = "struct Pair[T]{left:T,right:T}\nfn relay[T](a:T,b:T)->Pair[T]{pack(a,b)}\nfn pack[T](a:T,b:T)->Pair[T]{Pair[T]{left:a,right:b}}";
    for (body, code) in [
        (
            "let _=print_i64(deref child);deref pair.left=7;deref pair.right=9;x+y",
            None,
        ),
        ("deref pair.left=7;deref child", Some("B002")),
    ] {
        // Main and relay precede the callee: suppliers cannot depend on source order.
        let source = format!(
            "fn main()->i64{{var x=1;var y=2;let pair=relay(mut x,mut y);let child=ref deref pair.left;{body}}}\n{pack}"
        );
        let result = check_source(&source);
        if let Some(code) = code {
            assert_eq!(
                result
                    .err()
                    .unwrap_or_else(|| panic!("accepted {source}"))
                    .code,
                code,
                "{source}"
            );
        } else {
            result.unwrap_or_else(|error| panic!("{source}\n{error:?}"));
        }
    }
    let exchange = "fn exchange[T](slot:mut T,incoming:T)->T{replace(slot,incoming)}";
    for (body, code) in [
        (
            "let _=print_i64(deref child);deref old=7;deref parent=9;x+y",
            None,
        ),
        ("deref old=7;deref child", Some("B002")),
    ] {
        let source = format!(
            "fn main()->i64{{var x=1;var y=2;var parent=mut x;let old=exchange(mut parent,mut y);let child=ref deref old;{body}}}\n{exchange}"
        );
        let result = check_source(&source);
        if let Some(code) = code {
            assert_eq!(
                result
                    .err()
                    .unwrap_or_else(|| panic!("accepted {source}"))
                    .code,
                code,
                "{source}"
            );
        } else {
            result.unwrap_or_else(|error| panic!("{source}\n{error:?}"));
        }
    }
}

#[test]
fn native_instances_preserve_physical_types_and_transferred_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/generic_functions/native_instances_preserve_physical_types_and_transferred_cleanup.vro"),
        "generic-functions",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"18446744073709551615\n7\n9\n99\n3\n3\n11\n1\n",
        b"",
    );
}
