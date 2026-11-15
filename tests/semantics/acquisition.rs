use crate::support;

use std::process::Command;
use support::{Directory, expect};

#[test]
fn declared_contracts_acquire_owners_and_explicit_reference_arguments() {
    let declarations = r#"
struct Packet { bytes: Bytes }
impl Packet {
    fn take(self: Packet) -> Bytes { let Packet { bytes } = self; bytes }
}
fn relay(bytes: Bytes) -> Bytes { bytes }
fn shared(value: &I64) -> I64 { *value }
fn nested(value: & &I64) -> I64 { **value }
fn inside['a,'b](value: &'b &'a I64) -> &'a I64 { *value }
fn edit(value: &mut I64) -> void { *value = *value + 1 }
fn lend(value: &mut I64) -> &mut I64 { value }
fn scalar(value: &mut I64) -> void { *value = *value + 1 }
fn redirect['a](slot: &mut &'a mut I64, other: &'a mut I64) -> void { *slot = other }
struct Holder['a] { p: &'a I64 }
fn hold['a,'b](slot: &'b mut Holder['a]) -> &'b mut Holder['a] { slot }
fn inspect['a,'b](slot: &'b Holder['a]) -> I64 { *slot.p }
"#;
    for body in [
        "let a=bytes();let b=a;let c=relay(b);let packet=Packet{bytes:c};I64.from(packet.take().len())",
        "let packet=Packet{bytes:bytes()};let Packet{bytes}=packet;I64.from(bytes.len())",
        "let a=move bytes();I64.from(relay(a).len())",
        "let n=7;shared(&n)",
        "let n=7;let _=print_i64(*(&n));0",
        "let n=7;var refs:List[&I64]=list();refs.push(&n);*refs[0]",
        "var n=7;shared(&n)",
        "let n=7;var h=Holder{p:&n};let parent=hold(&mut h);inspect(&*parent)",
        "let n=7;let p=&n;nested(&p)+nested(&p)",
        "let n=7;let r=&n;let p=inside(&r);*p",
        "var n=1;let parent=&mut n;edit(&mut *parent);edit(&mut *parent);*parent",
        "var n=1;let parent=&mut n;let child=lend(&mut *parent);*child=4;*parent",
        "var n=1;edit(&mut n);scalar(&mut n);n",
        "var n=1;var m=2;var p=&mut n;let q=&mut m;redirect(&mut p,&mut *q);*p=7;*q",
    ] {
        vero::check_source(&format!("{declarations}\nfn main()->I64{{{body}}}"))
            .unwrap_or_else(|error| panic!("{body}: {}: {}", error.code, error.message));
    }
}

#[test]
fn record_shorthand_uses_ordinary_lookup_acquisition_and_loans() {
    let declarations = "struct Hold[T]{value:T}\nstruct Pair{left:I64,right:I64}\n";
    for (body, code, message) in [
        ("let _=Hold{value};0", "N002", "value"),
        (
            "let value=7;let _=Hold{value,value};0",
            "N001",
            "duplicate field",
        ),
        ("let left=7;let _=Pair{left};0", "T001", "missing fields"),
        ("let other=7;let _=Hold{other};0", "N002", "unknown field"),
        (
            "let value=bytes();let held=Hold{value};I64.from(value.len())",
            "B001",
            "moved",
        ),
        (
            "var data=bytes();let value=data.view();let held=Hold{value};data.push(1);I64.from(held.value.len())",
            "B002",
            "loan",
        ),
        (
            "var n=1;let value=&mut n;let child=&mut *value;let held=Hold{value};*held.value=3;*child=2;0",
            "B002",
            "loan",
        ),
    ] {
        let source = format!("{declarations}fn main()->I64{{{body}}}");
        let error = vero::check_source(&source)
            .err()
            .expect("invalid shorthand accepted");
        assert_eq!(error.code, code, "{body}: {}", error.message);
        assert!(error.message.contains(message), "{body}: {}", error.message);
        if message == "value" {
            assert_eq!(&source[error.span.start..error.span.end], "value");
        }
    }
    let source = format!(
        "{declarations}fn bad[T](value:T)->Hold[T]{{let held=Hold{{value}};let _=value;held}}\nfn main()->I64{{let held=bad(7);held.value}}"
    );
    let error = vero::check_source(&source)
        .err()
        .expect("generic T was implicitly copied");
    assert_eq!(error.code, "B001", "{}", error.message);
}

#[test]
fn native_record_shorthand_preserves_copy_transfer_cleanup_and_field_order() {
    let directory = Directory::new();
    let source = r#"
#[copy]
struct CopyValue { n: I64 }
struct Item { n: I64 }
impl Drop for Item {
    fn drop(self: &mut Item) -> void { let _ = print_i64(self.n) }
}
struct Hold[T] { value: T }
fn wrap[T](value: T) -> Hold[T] { Hold { value } }
struct Pair { first: I64, second: I64 }
fn main() -> Result[I64, IoError] {
    let n = 7
    let value = CopyValue { n }
    let held = wrap(value)
    print_i64(value.n + held.value.n)?
    let value = &n
    let shared = Hold { value }
    print_i64(*value + *shared.value)?
    {
        let n = 11
        let value = Item { n }
        let held = wrap(value)
        print_i64(held.value.n)?
    }
    var first = 1
    let after = Pair { second: { first = 9; 2 }, first }
    let before = Pair { first, second: { first = 11; 3 } }
    print_i64(after.first)?
    print_i64(before.first)?
    print_i64(first)?
    var data = bytes()
    data.push(65)
    let value = data.view()
    let held = Hold { value }
    print_view(value)?
    print_view(held.value)?
    print_view(b"\n")?
    Ok(0)
}
"#;
    let formatted = vero::format_source(source).unwrap();
    let executable = directory.build(&formatted, "record-shorthand");
    expect(
        &Command::new(executable).output().unwrap(),
        0,
        b"14\n14\n11\n11\n9\n9\n11\nAA\n",
        b"",
    );
}

#[test]
fn ordinary_arguments_do_not_inherit_receiver_adjustment() {
    let declarations = r#"
fn read(value:&I64)->I64{*value}
fn nested(value:& &I64)->I64{**value}
fn relay(value:&mut I64)->&mut I64{value}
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
fn implicit_reference_field_access_validates_the_descriptor_slot() {
    for access in ["original.code", "{ original.code = 2; 0 }"] {
        let source = format!(
            "struct Value{{code:I64}}\nfn main()->I64{{var data=Value{{code:1}};let original=&mut data;let moved=original;let _=moved.code;{access}}}"
        );
        let error = vero::check_source(&source)
            .err()
            .expect("field projection read a moved descriptor");
        assert_eq!(error.code, "B001", "{error:?}");
        assert!(error.message.contains("original was moved"), "{error:?}");
        assert_eq!(&source[error.span.start..error.span.end], "original.code");
    }
}

#[test]
fn inferred_acquisition_never_repairs_invalid_ownership_or_authority() {
    let declarations = r#"
struct Item { n: I64 }
impl Drop for Item { fn drop(self: &mut Item) -> void {} }
impl Item { fn take(self: Item) -> I64 { self.n } }
#[copy]
struct Counter { n: I64 }
impl Counter { fn take(self: Counter) -> I64 { self.n } }
fn number(n: I64) -> I64 { n }
fn take(bytes: Bytes) -> void {}
fn inside['a,'b](value: &'b &'a I64) -> &'a I64 { *value }
fn edit(value: &mut I64) -> void { *value = 2 }
fn lend(value: &mut I64) -> &mut I64 { value }
fn redirect['a](slot: &mut &'a mut I64, other: &'a mut I64) -> void { *slot = other }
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
            "var n=7;let p=&mut n;var refs:List[&mut I64]=list();refs.push(p);*p",
            "B001",
        ),
        (
            "var n=1;var m=2;let p=&mut n;redirect(&mut p,&mut m);0",
            "B004",
        ),
        ("var n=1;var m=2;redirect(&mut n,&mut m);0", "T001"),
    ] {
        let error = vero::check_source(&format!("{declarations}\nfn main()->I64{{{body}}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(error.code, code, "{body}: {}", error.message);
    }
    vero::check_source("fn relay(input:Bytes)->Bytes{input}\nfn main()->I64{0}").unwrap();
    let error = vero::check_source("fn steal(input:&Bytes)->Bytes{*input}\nfn main()->I64{0}")
        .err()
        .expect("shared inspector cannot transfer borrowed storage");
    assert_eq!(error.code, "B001");
}

#[test]
fn explicit_move_invalidates_copy_sources_in_value_positions() {
    for (source, operation) in [
        (
            "fn bad(value:I64)->I64{let acquired=move value;let again = value;acquired}",
            "let again = value",
        ),
        (
            "fn id[T](value:T)->T{value};fn bad(value:I64)->I64{let acquired=id(move value);let again = value;acquired}",
            "let again = value",
        ),
        (
            "struct Hold{value:I64};fn bad(value:I64)->I64{let acquired=Hold{value:move value};let again = value;acquired.value}",
            "let again = value",
        ),
        (
            "fn bad(value:I64)->I64{let acquired=match move value{n=>{n}};let again = value;acquired}",
            "let again = value",
        ),
        (
            "fn bad[T:Copy](value:T)->T{let acquired=move value;let again = value;acquired}",
            "let again = value",
        ),
        (
            "#[copy] struct Pair{left:I64,right:I64};fn bad(value:Pair)->I64{let acquired=move value.left;let again = value.left;acquired}",
            "let again = value.left",
        ),
        (
            "#[copy] struct Pair{left:I64,right:I64};fn bad(value:Pair)->Pair{let acquired=move value.left;let again = value;again}",
            "let again = value",
        ),
        (
            "fn bad(value:I64,flag:Bool)->I64{let acquired=if flag{move value}else{value};let again = value;acquired}",
            "let again = value",
        ),
        (
            "fn bad()->I64{let value=7;let pointer=&value;let acquired=move pointer;let again = pointer;*acquired}",
            "let again = pointer",
        ),
        (
            "fn id(value:I64)->I64{value};fn bad()->I64{let pointer=id;let acquired=(move pointer)(7);let again = pointer;acquired}",
            "let again = pointer",
        ),
    ] {
        crate::rejected_at(source, "B001", "moved", operation);
    }
    crate::rejected_at(
        "fn bad(value:I64,again:Bool)->void{while again{let acquired=move value}}",
        "B001",
        "moved",
        "move value",
    );
    vero::check_source(
        "fn ordinary[T:Copy](value:T)->T{let copied=value;let again=value;copied}; \
         fn main()->I64{let n=7;let copied=n;ordinary(copied)+n}",
    )
    .unwrap();
}

#[test]
fn explicit_move_rejects_copy_extraction_from_borrowed_and_indexed_storage() {
    for (source, message, operation) in [
        (
            "fn bad(value:&I64)->I64{move *value}",
            "borrowed storage",
            "move *value",
        ),
        (
            "fn bad(value:&mut I64)->I64{move *value}",
            "borrowed storage",
            "move *value",
        ),
        (
            "fn bad['a,'b](value:&'b &'a I64)->&'a I64{move *value}",
            "borrowed storage",
            "move *value",
        ),
        (
            "#[copy] struct Pair{left:I64,right:I64};fn bad(value:&Pair)->I64{move value.left}",
            "borrowed storage",
            "move value.left",
        ),
        (
            "struct Guard{n:I64};impl Drop for Guard{fn drop(self:&mut Guard)->void{}};fn bad(value:Guard)->I64{move value.n}",
            "custom Drop",
            "move value.n",
        ),
        (
            "fn bad(values:List[I64])->I64{move values[0]}",
            "indexed sequence storage",
            "move values[0]",
        ),
    ] {
        crate::rejected_at(source, "B001", message, operation);
    }
    vero::check_source(
        "struct Guard{n:I64};impl Drop for Guard{fn drop(self:&mut Guard)->void{}}; \
         fn read(value:&I64)->I64{*value};fn read_mut(value:&mut I64)->I64{*value}; \
         fn field(value:Guard)->I64{value.n};fn element(values:List[I64])->I64{values[0]}",
    )
    .unwrap();
}

#[test]
fn forced_copy_transfers_preserve_backing_loans_and_descriptor_storage_guards() {
    crate::rejected_at(
        "fn bad()->I64{var n=7;let pointer=&n;let acquired=move pointer;n=9;*acquired}",
        "B002",
        "loan",
        "n=9",
    );
    crate::rejected_at(
        "fn bad()->I64{let n=7;let pointer=&n;let metadata=&pointer;let acquired=move pointer;**metadata+*acquired}",
        "B002",
        "loan",
        "move pointer",
    );
    crate::rejected_at(
        "#[copy] struct Pair{left:I64,right:I64};fn bad()->I64{let pair=Pair{left:1,right:2};let observed=&pair.left;let acquired=move pair.left;*observed+acquired}",
        "B002",
        "loan",
        "move pair.left",
    );
}

#[test]
fn forced_copy_transfers_execute_reinitialization_generics_and_fresh_forwarding() {
    let directory = Directory::new();
    let source = r#"
#[copy]
struct Pair { left: I64, right: I64 }
struct Item { id: I64 }
impl Drop for Item {
    fn drop(self: &mut Item) -> void { let _ = print_i64(self.id) }
}
struct Envelope { left: I64, item: Item }
fn force[T:Copy](value:T)->T { move value }
fn add(left:I64,right:I64)->I64 { left+right }
fn make(calls:&mut I64)->Pair {
    *calls = *calls+1
    Pair { left:13, right:21 }
}
fn main()->Result[I64,IoError] {
    var n=7
    let old=move n
    n=9
    print_i64(old+n)?
    var pair=Pair { left:1, right:2 }
    let left=move pair.left
    let right=pair.right
    pair.left=4
    let whole=move pair
    print_i64(left+right+whole.left)?
    let target=11
    let pointer=&target
    let forwarded=force(move pointer)
    print_i64(*forwarded)?
    var calls=0
    let selected=(move move make(&mut calls)).left
    print_i64(calls)?
    print_i64(selected)?
    let function=add
    print_i64((move function)(20,22))?
    {
        let envelope=Envelope { left:5, item:Item { id:90 } }
        let selected=move envelope.left
        print_i64(selected)?
    }
    var original=3
    print_i64(add(original,{let acquired=move original;original=8;acquired}))?
    print_i64(original)?
    Ok(0)
}
"#;
    let executable = directory.build(source, "forced-copy-transfers");
    expect(
        &Command::new(executable).output().unwrap(),
        0,
        b"16\n7\n11\n1\n13\n42\n5\n90\n6\n8\n",
        b"",
    );
}

#[test]
fn native_implicit_and_explicit_transfers_preserve_cleanup_and_reborrowing() {
    let directory = Directory::new();
    let source = r#"
struct Item { id: I64 }
impl Drop for Item {
    fn drop(self: &mut Item) -> void { let _ = print_i64(self.id) }
}
impl Item {
    fn take(self: Item) -> I64 { self.id }
}
struct Packet { item: Item }
fn relay(item: Item) -> Item { item }
fn edit(value: &mut I64) -> void { *value = *value + 1 }
fn lend(value: &mut I64) -> &mut I64 { value }
fn scalar(var value: I64) -> I64 { value = value + 1; value }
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
    print_i64(scalar(*transferred))?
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
            b"11\n11\n7\n8\n9\n8\n22\n",
            b"",
        );
    }
}
