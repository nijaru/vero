mod support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn declarations_freeze_access_and_check_unused_bodies() {
    for source in [
        "fn id[T](value:T)->T{value}\nfn main()->I64{id(7)}",
        "fn ignored[T:Copy](value:T)->Unit{value;}\nfn main()->I64{0}",
        "fn inspect[T](value:&T)->Unit{}\nfn main()->I64{let data=bytes();inspect(&data);I64.from(data.len())}",
        "fn id[T](value:T)->T{value}\nfn main()->I64{let n:U8=id(7);I64.from(n)}",
        "fn id[T](value:T)->T{value}\nfn main()->I64{let n=id[_](7);I64.from(n)}",
        "struct Pair[T]{first:T,second:T}\nfn dup[T:Copy](value:T)->Pair[T]{Pair[T]{first:value,second:value}}\nfn main()->I64{let p=dup(7);p.first+p.second}",
        "fn copied[T:Copy](value:T,n:I64)->I64{n}\nfn main()->I64{var n=1;copied(n,{n=2;0})}",
        "fn reference[T,'a](value:&'a T)->&'a T{value}\nfn main()->I64{let n=7;*reference[I64,'_](&n)}",
        "fn reference[T](value:&T)->&T{value}\nfn main()->I64{var n=7;let parent=&mut n;let nested=reference(&parent);**nested}",
        "fn reference[T](value:&T)->&T{value}\nfn copied[T:Copy](value:&T)->T{*value}\nfn main()->I64{let n:I64=7;copied(reference(&n))}",
        "fn reference[T](value:&T)->&T{value}\nfn forward[T](value:&T)->&T{reference(value)}\nfn main()->I64{let n=7;*forward(&n)}",
        "fn reference[T](value:&T)->&T{value}\nfn inspected_id[T](value:T)->T{let _=reference(&value);value}\nfn main()->I64{inspected_id(7)}",
        "struct Hold[T,'a]{p:&'a T}\nfn reference[T](value:&T)->&T{value}\nfn wrap[T](v:&T)->&T{let h:Hold[T,'_]=Hold{p:v};reference(h.p)}\nfn main()->I64{let n=7;*wrap(&n)}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
        let formatted = vero::format_source(source).unwrap();
        check_source(&formatted).unwrap();
        assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    }
    for (code, source) in [
        (
            "B002",
            "fn read[T](value:&T,n:I64)->I64{n}\nfn main()->I64{var n=1;read(&n,{n=2;0})}",
        ),
        (
            "T001",
            "fn wrong[T](left:T,right:T)->T{left+right}\nfn main()->I64{0}",
        ),
        // A concrete Copy instance cannot recheck a declaration's chosen Move.
        (
            "B001",
            "fn duplicate[T](value:T)->T{let other=value;value}\nfn main()->I64{duplicate[I64](7)}",
        ),
        (
            "T001",
            "struct Pair[T]{first:T,second:T}\nfn dup[T:Copy](value:T)->Pair[T]{Pair[T]{first:value,second:value}}\nfn main()->I64{let _=dup(bytes());0}",
        ),
        ("T001", "fn erased[T]()->I64{0}\nfn main()->I64{erased()}"),
        (
            "T001",
            "fn id[T](value:T)->T{value}\nfn main()->I64{id['static](7)}",
        ),
        (
            "T010",
            "fn discarded[T](value:T)->Unit{}\nfn main()->I64{0}",
        ),
        (
            "T010",
            "fn choose[T](first:Bool,left:T,right:T)->T{if first{left}else{right}}\nfn main()->I64{0}",
        ),
        (
            "T010",
            "fn growing[T](value:T)->Unit{growing[List[T]](list())}\nfn main()->I64{0}",
        ),
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
    }
}

#[test]
fn ordinary_calls_require_usable_inputs_but_local_transport_preserves_suspension() {
    check_source("fn main()->I64{var n=1;let parent=&mut n;let child=&*parent;let relocated=move parent;let _=print_i64(*child);*relocated=9;n}").unwrap();
    for (code, source) in [
        (
            "B002",
            "fn id[T](value:T)->T{value}\nfn main()->I64{var n=1;let parent=&mut n;let child=&*parent;let relocated=id(move parent);*relocated=9;*child}",
        ),
        (
            "B002",
            "fn id[T](value:T)->T{value}\nstruct Guard['a]{view:ByteView['a]}\nimpl['a] Drop for Guard['a]{fn drop(self:&mut Guard['a])->Unit{let _=print_u64(self.view.len())}}\nfn main()->I64{var b=bytes();let guard=id(Guard{view:b.view()});b.push(65);0}",
        ),
        (
            "B004",
            "fn reference[T](value:&T)->&T{value}\nfn main()->I64{var n=1;let parent=&mut n;let readonly=reference(&parent);**readonly=9;0}",
        ),
        (
            "B003",
            "fn reference[T](value:&T)->&T{value}\nfn escaped()->&'static I64{let n=1;reference(&n)}\nfn main()->I64{0}",
        ),
        (
            "B003",
            "fn reference[T](value:&T)->&T{value}\nfn escaped[T](value:T)->&'static T where T:'static{reference(&value)}\nfn main()->I64{0}",
        ),
        (
            "T001",
            "type Erase['a,T]=I64 where T:'a\nfn bad[T](value:T)->T{let x:Erase['static,T]=0;let _=x;value}\nfn main()->I64{0}",
        ),
        (
            "T001",
            "fn requires_static[T](value:&T)->&'static T where T:'static{loop{}}\nfn bad[T](value:&T)->I64{let r=requires_static(value);let _=&*r;0}\nfn main()->I64{0}",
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
    let declarations = "struct Graph['a]{parent:&'a mut I64,child:&'a I64}\nfn id[T](value:T)->T{value}\nfn relay[T](value:T)->T{id(value)}\n";
    for call in ["id(graph)", "id[Graph['_]](graph)", "relay(graph)"] {
        let source = format!(
            "{declarations}fn main()->I64{{var n=7;let parent=&mut n;let child=&*parent;let graph=Graph{{parent:parent,child:child}};let _={call};0}}"
        );
        let error = check_source(&source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, "B002");
        assert_eq!(&source[error.span.start..error.span.end], "graph");
        assert!(error.message.contains("simultaneous call entitlement"));
    }
    for body in [
        "var n=1;let m=2;let result=relay(Graph{parent:&mut n,child:&m});*result.parent=3;*result.parent+*result.child",
        "var n=1;let parent=&mut n;let child=&*parent;let graph=Graph{parent:parent,child:child};let result=id(&graph);*result.parent+*result.child",
    ] {
        check_source(&format!("{declarations}fn main()->I64{{{body}}}")).unwrap();
    }
}

#[test]
fn current_operand_checks_pruned_shared_descendants_before_transfer() {
    let graph = "struct Graph['a]{parent:&'a mut I64,child:&'a &'a I64}\nfn id[T](value:T)->T{value}\nfn consume['a](g:Graph['a])->I64{*g.parent=9;**g.child}\n";
    for call in ["id(graph)", "consume(graph)"] {
        let source = format!(
            "{graph}fn main()->I64{{var n=1;let parent=&mut n;let child=&*parent;let graph=Graph{{parent:parent,child:&child}};let _={call};0}}"
        );
        let error = check_source(&source)
            .err()
            .expect("the nested child suspends the owning operand's parent");
        assert_eq!(error.code, "B002");
        assert_eq!(&source[error.span.start..error.span.end], "graph");
        assert!(error.message.contains("simultaneous call entitlement"));
    }
    let guarded = "struct Graph['s,'d]{slot:&'s mut &'d mut I64,child:&'s &'s I64}\nfn id[T](value:T)->T{value}\nfn main()->I64{var n=1;var slot=&mut n;let parent=&mut slot;let child=&**parent;let graph=Graph{slot:parent,child:&child};let _=id(graph);0}";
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
    check_source("enum Either['a]{Parent(&'a mut I64),Read(&'a &'a I64)}\nfn id[T](value:T)->T{value}\nfn test(first:Bool)->Unit{var n=1;let parent=&mut n;let child=&*parent;let value=if first{Either.Parent(parent)}else{Either.Read(&child)};let _=id(value)}\nfn main()->I64{test(true);test(false);0}").unwrap();
    for header in [
        "fn id[T](value:T)->T{value}",
        "fn id['a](value:Graph['a])->Unit{}",
    ] {
        let source = format!(
            "enum Parent['a]{{Empty,Full(&'a mut I64)}}\nenum Child['a]{{Empty,Full(&'a &'a I64)}}\nstruct Graph['a]{{parent:Parent['a],child:Child['a]}}\n{header}\nfn test(first:Bool)->Unit{{var n=1;let parent=&mut n;let child=&*parent;let value=if first{{Graph{{parent:Parent.Full(parent),child:Child.Empty}}}}else{{Graph{{parent:Parent.Empty,child:Child.Full(&child)}}}};let _=id(value)}}\nfn main()->I64{{test(true);test(false);0}}"
        );
        check_source(&source).expect("cross-field branches preserve frontier correlation");
        let overwritten = source
            .replace("let value=if", "var value=if")
            .replace(
                "fn test(",
                "fn fill['a](c:&mut Child['a],v:&'a &'a I64)->Unit{*c=Child.Full(v)}\nfn test(",
            )
            .replace(
                "let _=id(value)",
                "fill(&mut value.child,&child);let _=id(value)",
            );
        let error = check_source(&overwritten)
            .err()
            .expect("call writes retire old frontier exclusions");
        assert_eq!(error.code, "B002");
        assert_eq!(&overwritten[error.span.start..error.span.end], "value");
        assert!(error.message.contains("simultaneous call entitlement"));
    }
    check_source("enum Child['s]{Empty,Full(&'s &'s I64)}\nenum Parent['s,'d]{Empty,Full(&'s mut &'d mut I64)}\nstruct Graph['s,'d]{parent:Parent['s,'d],child:Child['s]}\nfn id['s,'d](value:Graph['s,'d])->Unit{}\nfn test(first:Bool)->Unit{var n=1;var slot=&mut n;let parent=&mut slot;let child=&**parent;let value=if first{Graph{parent:Parent.Full(parent),child:Child.Empty}}else{Graph{parent:Parent.Empty,child:Child.Full(&child)}};let _=id(value)}\nfn main()->I64{test(true);test(false);0}").expect("cross-field guards need coexistent frontier roles");
}

#[test]
fn shared_descendants_remain_held_through_prepared_roots() {
    let prefix = "struct View['a]{bytes:ByteView['a]}\nstruct Node['a]{next:&'a View['a]}\n";
    for header in [
        "fn keep[T](value:T,n:I64)->T{value}",
        "fn keep['a](value:&'a Node['a],n:I64)->&'a Node['a]{value}",
    ] {
        let source = format!(
            "{prefix}{header}\nfn main()->I64{{var bytes=bytes();bytes.push(64);let view=View{{bytes:bytes.view()}};let node=Node{{next:&view}};let output=keep(&node,{{bytes.push(65);0}});let _=output.next.bytes.at(0);0}}"
        );
        let error = check_source(&source)
            .err()
            .expect("prepared Shared descendants prohibit mutation");
        assert_eq!(error.code, "B002", "{error:?}");
        assert!(source[error.span.start..error.span.end].contains("bytes"));
    }
    let directory = Directory::new();
    let source = format!(
        "{prefix}fn keep[T](value:T,n:I64)->T{{value}}\nfn main()->I64{{var unrelated=bytes();var bytes=bytes();bytes.push(64);let view=View{{bytes:bytes.view()}};let node=Node{{next:&view}};let output=keep(&node,{{unrelated.push(65);0}});let _=print_i64(I64.from(output.next.bytes.at(0)));0}}"
    );
    let binary = directory.build(&source, "prepared-shared-descendants");
    expect(&Command::new(binary).output().unwrap(), 0, b"64\n", b"");
}

#[test]
fn declaration_suppliers_preserve_occurrences_and_original_slots() {
    let pack = "struct Pair[T]{left:T,right:T}\nfn relay[T](a:T,b:T)->Pair[T]{pack(a,b)}\nfn pack[T](a:T,b:T)->Pair[T]{Pair[T]{left:a,right:b}}";
    for (body, code) in [
        (
            "let _=print_i64(*child);*pair.left=7;*pair.right=9;x+y",
            None,
        ),
        ("*pair.left=7;*child", Some("B002")),
    ] {
        // Main and relay precede the callee: suppliers cannot depend on source order.
        let source = format!(
            "fn main()->I64{{var x=1;var y=2;let pair=relay(&mut x,&mut y);let child=&*pair.left;{body}}}\n{pack}"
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
    let exchange = "fn exchange[T](slot:&mut T,incoming:T)->T{replace(slot,incoming)}";
    for (body, code) in [
        ("let _=print_i64(*child);*old=7;*parent=9;x+y", None),
        ("*old=7;*child", Some("B002")),
    ] {
        let source = format!(
            "fn main()->I64{{var x=1;var y=2;var parent=&mut x;let old=exchange(&mut parent,&mut y);let child=&*old;{body}}}\n{exchange}"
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
        r#"
fn id[T](value:T)->T { value }
fn reference[T](value:&T)->&T { value }
fn forward[T](value:&T)->&T { reference(value) }
fn inspected_id[T](value:T)->T { let _=reference(&value);value }
struct Pair[T] { left:T, right:T }
fn relay[T](left:T,right:T)->Pair[T] { pack(left,right) }
fn pack[T](left:T,right:T)->Pair[T] { Pair[T]{left:left,right:right} }
fn exchange[T](slot:&mut T,incoming:T)->T { replace(slot,incoming) }
struct Guard { tag:I64 }
impl Drop for Guard {
    fn drop(self:&mut Guard)->Unit { let _=print_i64(self.tag) }
}
fn main()->I64 {
    let small=inspected_id(id[U8](7))
    let wide=id[U64](18446744073709551615)
    let _=print_u64(wide)
    let _=print_i64(I64.from(small))
    var n=1
    let parent=id(&mut n)
    *parent=9
    let _=print_i64(*forward(&n))
    { let _=inspected_id(id(Guard{tag:99})) }
    var left=3
    var right=4
    var pointer=&mut left
    let child=&*pointer
    let _=print_i64(*child)
    # The ordinary wrapper does not promise inverse Result-to-Slot authority.
    # The explicitly specified initialized primitive transports exact owners.
    let old=replace(&mut pointer,&mut right)
    let pair=relay(old,move pointer)
    let _=print_i64(*pair.left)
    *pair.right=11
    let _=print_i64(*pair.right)
    0
}
"#,
        "generic-functions",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"18446744073709551615\n7\n9\n99\n3\n3\n11\n",
        b"",
    );
}
