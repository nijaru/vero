mod support;

use std::process::Command;
use support::{Directory, expect};

#[test]
fn declared_contracts_acquire_owners_and_explicit_reference_arguments() {
    let declarations = r#"
struct Packet { bytes: Bytes }
impl Packet {
    fn take(move self: Packet) -> Bytes { let Packet { bytes } = self; bytes }
}
fn relay(move bytes: Bytes) -> Bytes { bytes }
fn shared(value: &I64) -> I64 { *value }
fn nested(value: & &I64) -> I64 { **value }
fn inside['a,'b](value: &'b &'a I64) -> &'a I64 { *value }
fn edit(move value: &mut I64) -> Unit { *value = *value + 1 }
fn lend(move value: &mut I64) -> &mut I64 { value }
fn scalar(mut value: I64) -> Unit { value = value + 1 }
fn redirect['a](mut slot: &'a mut I64, move other: &'a mut I64) -> Unit { slot = other }
struct Holder['a] { p: &'a I64 }
fn hold['a,'b](move slot: &'b mut Holder['a]) -> &'b mut Holder['a] { slot }
fn inspect['a,'b](slot: &'b Holder['a]) -> I64 { *slot.p }
"#;
    for body in [
        "let a=bytes();let b=a;let c=relay(b);let packet=Packet{bytes:c};I64.from(packet.take().len())",
        "let packet=Packet{bytes:bytes()};let Packet{bytes}=packet;I64.from(bytes.len())",
        "let a=move bytes();I64.from(relay(a).len())",
        "let n=7;shared(&n)",
        "let n=7;let _=print_i64(*(&n));0",
        "let n=7;var refs:List[&I64]=list();refs.push(&n);*refs.at(0)",
        "var n=7;shared(&n)",
        "let n=7;var h=Holder{p:&n};let parent=hold(&mut h);inspect(&*parent)",
        "let n=7;let p=&n;nested(&p)+nested(&p)",
        "let n=7;let r=&n;let p=inside(&r);*p",
        "var n=1;let parent=&mut n;edit(&mut *parent);edit(&mut *parent);*parent",
        "var n=1;let parent=&mut n;let child=lend(&mut *parent);*child=4;*parent",
        "var n=1;edit(&mut n);scalar(n);n",
        "var n=1;var m=2;var p=&mut n;let q=&mut m;redirect(p,&mut *q);*p=7;*q",
    ] {
        vero::check_source(&format!("{declarations}\nfn main()->I64{{{body}}}"))
            .unwrap_or_else(|error| panic!("{body}: {}: {}", error.code, error.message));
    }
}

#[test]
fn ordinary_arguments_do_not_inherit_receiver_adjustment() {
    let declarations = r#"
fn read(value:&I64)->I64{*value}
fn nested(value:& &I64)->I64{**value}
fn relay(move value:&mut I64)->&mut I64{value}
fn reference[T](value:&T)->&T{value}
struct Counter{n:I64}
impl Counter{fn peek(self:&Counter)->&I64{&self.n}}
"#;
    for body in [
        "let n=7;let p=&n;read(reference(p))",
        "let n=7;let p=&n;nested(&p)",
        "var n=7;let parent=&mut n;let child=relay(&mut *parent);*child=8;read(&*parent)",
        "var n=7;let parent=&mut n;let transferred=relay(parent);*transferred=8;*transferred",
        "let c=Counter{n:7};*c.peek()+*Counter.peek(&c)",
    ] {
        vero::check_source(&format!("{declarations}\nfn main()->I64{{{body}}}"))
            .unwrap_or_else(|error| panic!("{body}: {error:?}"));
    }
    for (body, code) in [
        ("let n=7;read(n)", "T001"),
        ("let n=7;read(&(&n))", "T001"),
        ("var n=7;read(&mut n)", "T001"),
        ("let n=7;nested(&n)", "T001"),
        ("let n=7;reference(n);0", "T001"),
        ("let n=7;I64.from(&n)", "T001"),
        ("let c=Counter{n:7};*Counter.peek(c)", "T001"),
        (
            "var n=7;let parent=&mut n;let child=relay(parent);*child=8;*parent",
            "B001",
        ),
    ] {
        let source = format!("{declarations}\nfn main()->I64{{{body}}}");
        let error = vero::check_source(&source)
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(error.code, code, "{body}: {}", error.message);
    }
}

#[test]
fn inferred_acquisition_never_repairs_invalid_ownership_or_authority() {
    let declarations = r#"
struct Item { n: I64 }
impl Drop for Item { fn drop(mut self: Item) -> Unit {} }
impl Item { fn take(move self: Item) -> I64 { self.n } }
#[copy]
struct Counter { n: I64 }
impl Counter { fn take(move self: Counter) -> I64 { self.n } }
fn number(move n: I64) -> I64 { n }
fn take(move bytes: Bytes) -> Unit {}
fn inside['a,'b](value: &'b &'a I64) -> &'a I64 { *value }
fn edit(move value: &mut I64) -> Unit { *value = 2 }
fn lend(move value: &mut I64) -> &mut I64 { value }
fn redirect['a](mut slot: &'a mut I64, move other: &'a mut I64) -> Unit { slot = other }
"#;
    for (body, code) in [
        ("let a=bytes();let b=a;I64.from(a.len()+b.len())", "B001"),
        ("let a=Item{n:11};let b=a;a.take()", "B001"),
        (
            "var n=1;let parent=&mut n;let child=&mut *parent;let copied=number(*parent);*child=2;copied",
            "B002",
        ),
        (
            "var c=Counter{n:1};let parent=&mut c;let child=&mut *parent;let n=parent.take();child.n=2;n",
            "B002",
        ),
        (
            "var n=1;let parent=&mut n;let child=&mut *parent;let copied=I64.from(*parent);*child=2;copied",
            "B002",
        ),
        (
            "var a=bytes();let view=a.view();take(a);I64.from(view.len())",
            "B002",
        ),
        ("let a=bytes();if true{take(a)};I64.from(a.len())", "B001"),
        (
            "var n=1;let parent=&mut n;edit(move parent);*parent",
            "B001",
        ),
        (
            "var n=1;let parent=&mut n;let child=lend(&mut *parent);*parent+*child",
            "B002",
        ),
        (
            "var n=1;let p=&mut n;let child=&*p;edit(&mut *p);*child",
            "B002",
        ),
        (
            "var n=1;let p=&mut n;let read=&p;edit(&mut **read);0",
            "B004",
        ),
        ("let n=1;edit(&mut n);n", "B004"),
        ("let p={let n=7;let r=&n;inside(&r)};*p", "B003"),
        ("let p=inside(&(&7));*p", "B003"),
        (
            "var n=7;let p=&mut n;var refs:List[&mut I64]=list();refs.push(p);0",
            "T010",
        ),
        ("var n=1;var m=2;let p=&mut n;redirect(p,&mut m);0", "B004"),
        ("var n=1;var m=2;redirect(n,&mut m);0", "T001"),
    ] {
        let error = vero::check_source(&format!("{declarations}\nfn main()->I64{{{body}}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(error.code, code, "{body}: {}", error.message);
    }
    let error = vero::check_source("fn steal(input:Bytes)->Bytes{input}\nfn main()->I64{0}")
        .err()
        .expect("read parameter is borrowed storage");
    assert_eq!(error.code, "B001");
}

#[test]
fn native_implicit_and_explicit_transfers_preserve_cleanup_and_reborrowing() {
    let directory = Directory::new();
    let source = r#"
struct Item { id: I64 }
impl Drop for Item {
    fn drop(mut self: Item) -> Unit { let _ = print_i64(self.id) }
}
impl Item {
    fn take(move self: Item) -> I64 { self.id }
}
struct Packet { item: Item }
fn relay(move item: Item) -> Item { item }
fn edit(move value: &mut I64) -> Unit { *value = *value + 1 }
fn lend(move value: &mut I64) -> &mut I64 { value }
fn shared(value: &I64) -> I64 { *value }
fn inside['a,'b](value: &'b &'a I64) -> &'a I64 { *value }
fn main() -> Result[I64, IoError] {
    let first = Item { id: 11 }
    let second = relay(TRANSFER first)
    let packet = Packet { item: TRANSFER second }
    let Packet { item } = TRANSFER packet
    print_i64((TRANSFER item).take())?
    var n = 1
    let parent = &mut n
    edit(&mut *parent)
    edit(&mut *parent)
    let child = lend(&mut *parent)
    *child = 7
    let result = shared(&*parent)
    let shared_result = &result
    print_i64(*inside(&shared_result))?
    let transferred = lend(parent)
    *transferred = 8
    print_i64(*transferred)?
    let last = Item { id: 22 }
    Ok(0)
}
"#;
    for (name, transfer) in [("implicit", ""), ("explicit", "move")] {
        let executable = directory.build(&source.replace("TRANSFER", transfer), name);
        expect(
            &Command::new(executable).output().unwrap(),
            0,
            b"11\n11\n7\n8\n22\n",
            b"",
        );
    }
}
