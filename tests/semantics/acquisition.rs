use crate::support;

use std::process::Command;
use support::{Directory, expect};

#[test]
fn shared_views_validate_exclusive_sources_before_weakening() {
    let declarations = "fn read(a:ref i64,b:i64)->i64{deref a+b};fn refs(a:ref i64,b:ref i64)->i64{deref a+deref b};fn metadata(a:ref mut i64,b:i64)->i64{deref deref a+b}";
    for body in [
        "var n=7;read(mut n,n)",
        "let n=7;var p=ref n;read(mut p,deref p)",
        "var n=7;metadata(mut n,n)",
        "var n=7;let f:fnptr(ref i64,i64)->i64=read;f(mut n,n)",
        "var n=7;refs(mut n,ref n)",
    ] {
        vero::check_source(&format!("{declarations};fn main()->i64{{{body}}}"))
            .unwrap_or_else(|error| panic!("{body}: {error:?}"));
    }
    for (body, code) in [
        ("let n=7;read(mut n,n)", "B004"),
        ("var n=7;let p=ref n;refs(mut n,p)", "B002"),
        ("var n=7;let p=ref n;metadata(mut n,deref p)", "B002"),
    ] {
        let error = vero::check_source(&format!("{declarations};fn main()->i64{{{body}}}"))
            .err()
            .expect("explicit exclusive request must be checked before weakening");
        assert_eq!(error.code, code, "{body}: {error:?}");
    }
}

#[test]
fn shared_views_preserve_component_demand_across_receiving_routes() {
    let declarations = r#"
struct H[origin a,origin b]{p:mut[a] i64,q:mut[b] i64}
struct Hold[origin a]{value:ref[a] i64}
enum Choice[origin a]{Item(ref[a] i64)}
fn read(p:ref i64)->i64{deref p}
"#;
    for tail in [
        "read(h.p)",
        "let f:fnptr(ref i64)->i64=read;f(h.p)",
        "let r:ref i64=ref deref h.p;deref r",
        "let r:ref i64={ref deref h.p};deref r",
        "let held=Hold{value:h.p};deref held.value",
        "let refs:(ref i64,i64)=(h.p,0);let(r,_)=refs;deref r",
        "let choice=Choice.Item(h.p);match choice{.Item(p)=>{deref p}}",
    ] {
        let source = format!(
            "{declarations}fn main()->i64{{var n=7;var m=8;let h=H{{p:mut n,q:mut m}};m=9;{tail}}}"
        );
        vero::check_source(&source).unwrap_or_else(|error| panic!("{tail}: {error:?}"));
    }
}

#[test]
fn declared_contracts_acquire_owners_and_explicit_reference_arguments() {
    let declarations = r#"
struct Packet { bytes: Bytes }
impl Packet {
    fn take(self: Packet) -> Bytes { let Packet { bytes } = self; bytes }
}
fn relay(bytes: Bytes) -> Bytes { bytes }
fn shared(value: ref i64) -> i64 { deref value }
fn nested(value: ref ref i64) -> i64 { deref deref value }
fn inside[origin a,origin b](value: ref[b] ref[a] i64) -> ref[a] i64 { deref value }
fn edit(value: mut i64) -> void { deref value = deref value + 1 }
fn lend(value: mut i64) -> mut i64 { value }
fn scalar(value: mut i64) -> void { deref value = deref value + 1 }
fn redirect[origin a](slot: mut mut[a] i64, other: mut[a] i64) -> void { deref slot = other }
struct Holder[origin a] { p: ref[a] i64 }
fn hold[origin a,origin b](slot: mut[b] Holder[origin a]) -> mut[b] Holder[origin a] { slot }
fn inspect[origin a,origin b](slot: ref[b] Holder[origin a]) -> i64 { deref slot.p }
"#;
    for body in [
        "let a=Bytes.new();let b=a;let c=relay(b);let packet=Packet{bytes:c};i64.from(packet.take().len())",
        "let packet=Packet{bytes:Bytes.new()};let Packet{bytes}=packet;i64.from(bytes.len())",
        "let a=move Bytes.new();i64.from(relay(a).len())",
        "let n=7;shared(ref n)",
        "let n=7;let _=print_i64(deref (ref n));0",
        "let n=7;var refs:List[ref i64]=List[_].new();refs.try_push(ref n).unwrap();deref refs[0]",
        "var n=7;shared(ref n)",
        "let n=7;var h=Holder{p:ref n};let parent=hold(mut h);inspect(ref deref parent)",
        "let n=7;let p=ref n;nested(ref p)+nested(ref p)",
        "let n=7;let r=ref n;let p=inside(ref r);deref p",
        "var n=1;let parent=mut n;edit(mut deref parent);edit(mut deref parent);deref parent",
        "var n=1;let parent=mut n;let child=lend(mut deref parent);deref child=4;deref parent",
        "var n=1;edit(mut n);scalar(mut n);n",
        "var n=1;var m=2;var p=mut n;let q=mut m;redirect(mut p,mut deref q);deref p=7;deref q",
    ] {
        vero::check_source(&format!("{declarations}\nfn main()->i64{{{body}}}"))
            .unwrap_or_else(|error| panic!("{body}: {}: {}", error.code, error.message));
    }
}

#[test]
fn record_shorthand_uses_ordinary_lookup_acquisition_and_loans() {
    let declarations = "struct Hold[T]{value:T}\nstruct Pair{left:i64,right:i64}\n";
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
            "let value=Bytes.new();let held=Hold{value};i64.from(value.len())",
            "B001",
            "moved",
        ),
        (
            "var data=Bytes.new();let value=data.view();let held=Hold{value};data.push(1).unwrap();i64.from(held.value.len())",
            "B002",
            "loan",
        ),
        (
            "var n=1;let value=mut n;let child=mut deref value;let held=Hold{value};deref held.value=3;deref child=2;0",
            "B002",
            "loan",
        ),
    ] {
        let source = format!("{declarations}fn main()->i64{{{body}}}");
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
        "{declarations}fn bad[T](value:T)->Hold[T]{{let held=Hold{{value}};let _=value;held}}\nfn main()->i64{{let held=bad(7);held.value}}"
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
@derive(Copy)
struct CopyValue { n: i64 }
struct Item { n: i64 }
impl Drop for Item {
    fn drop(self: mut Item) -> void { let _ = print_i64(self.n) }
}
struct Hold[T] { value: T }
fn wrap[T](value: T) -> Hold[T] { Hold { value } }
struct Pair { first: i64, second: i64 }
fn main() -> Result[i64, IoError] {
    let n = 7
    let value = CopyValue { n }
    let held = wrap(value)
    print_i64(value.n + held.value.n)?
    let value = ref n
    let shared = Hold { value }
    print_i64(deref value + deref shared.value)?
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
    var data = Bytes.new()
    data.push(65).unwrap()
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
fn shared_input_planning_preserves_value_inputs_and_joint_inference() {
    let declarations = r#"
fn read(value: ref i64) -> i64 { deref value }
fn inspect(value: ref Bytes) -> int { value.len() }
fn observe[T](left: ref T, right: ref T) -> void {}
fn observe_refs[T](left: ref ref T, right: ref ref T) -> void {}
fn mixed[T](left: ref T, right: T) -> void {}
fn pair[T](left: T, right: T) -> void {}
fn identity[T](value: T) -> T { value }
struct PairRef[origin a,T] { left: ref[a] T, right: ref[a] T }
struct Out[T] { value: T }
fn inspect_out(value: ref Out[ref i64]) -> i64 { deref value.value }
struct Payload[T] { values: List[T] }
fn via_payload[T](left: Payload[T], right: T) -> void {}
fn via_payload_reversed[T](left: T, right: Payload[T]) -> void {}
fn wrap[T](value: T) -> Out[T] { Out { value } }
"#;
    for body in [
        "let data=Bytes.new();let _=inspect(data);i64.from(data.len())",
        "let n:i64=7;let p=ref n;let q=ref p;read(q)",
        "var n:i64=7;let p=mut n;let _=read(p);deref p=8;deref p",
        "let n:i64=7;let p=ref n;let q=ref p;observe[i64](p,q);observe[i64](q,p);0",
        "let n:i64=7;let p=ref n;let q=ref p;observe(q,q);0",
        "let n:i64=7;let p=ref n;let q=ref p;mixed(q,n);0",
        "let n:i64=7;let p=identity(ref n);deref p",
        "let n:i64=7;read(identity(n))",
        "let n:i64=7;read(identity(ref n))",
        "let n:i64=7;let p=ref n;let q=ref p;let r=ref q;observe_refs[i64](q,r);observe_refs[i64](r,q);0",
        "let n:i64=7;let p=identity[ref i64](n);deref p",
        "let n:i64=7;let out:Out[ref i64]=wrap(n);deref out.value",
        "let n:i64=7;let out=wrap(n);let _:Out[ref i64]=out;n",
        "let n:i64=7;inspect_out(wrap(n))",
        "let n:i64=7;inspect_out(identity(wrap(n)))",
        "let n:i64=7;let p=ref n;let q=ref p;let pair:PairRef[i64]=PairRef{left:p,right:q};deref pair.left+deref pair.right",
    ] {
        vero::check_source(&format!("{declarations}\nfn main()->i64{{{body}}}"))
            .unwrap_or_else(|error| panic!("{body}: {error:?}"));
    }
    for body in [
        "let n:i64=7;let p=ref n;let q=ref p;observe(p,q);0",
        "let n:i64=7;let p=ref n;let q=ref p;observe(q,p);0",
        "let n:i64=7;let p=ref n;pair(p,n);0",
        "let n:i64=7;let p=ref n;pair(n,p);0",
        "let n:i64=7;identity[i64](ref n)",
        "let n:i64=7;let p=ref n;let q=ref p;let _=PairRef{left:p,right:q};0",
        "let n:i64=7;let p=ref n;let q=ref p;let _=PairRef{right:q,left:p};0",
        "let n:i64=7;let refs:List[ref i64]=List[_].new();via_payload(Payload{values:refs},n);0",
        "let n:i64=7;let refs:List[ref i64]=List[_].new();via_payload_reversed(n,Payload{values:refs});0",
        "let n:i64=7;let p=ref n;let q=ref p;let r=ref q;observe_refs(q,r);0",
        "let n:i64=7;let p=ref n;let q=ref p;let r=ref q;observe_refs(r,q);0",
    ] {
        let error = vero::check_source(&format!("{declarations}\nfn main()->i64{{{body}}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(error.code, "T001", "{body}: {error:?}");
    }
}

#[test]
fn shared_input_views_cover_value_boundaries_and_keep_source_authority() {
    let declarations = r#"
struct Hold[origin a] { value: ref[a] i64 }
enum Choice[origin a] { Item(ref[a] i64) }
enum Flag { Ready }
fn accept(value: ref Flag) -> void {}
fn view(value: ref i64) -> ref i64 { value }
fn read(value: ref i64) -> i64 { deref value }
fn identity[T](value: T) -> T { value }
fn inspect(value: ref Bytes) -> int { value.len() }
fn bytes_view(value: ref Bytes) -> ByteView { value.view() }
fn edit(value: mut i64) -> void { deref value = 8 }
"#;
    for body in [
        "let n:i64=7;let p:ref i64=ref n;deref p",
        "let n:i64=7;let p=ref n;let q=ref p;let f:fnptr(ref i64)->i64=read;f(q)",
        "let n:i64=7;let held=Hold{value:n};deref held.value",
        "let n:i64=7;let held:Choice=Choice.Item(n);let Choice.Item(p)=held;deref p",
        "let n:i64=7;deref view(n)",
        "let n:i64=7;let _=inspect(Bytes.new());n",
        "accept(.Ready);0",
        "accept(identity(.Ready));0",
    ] {
        vero::check_source(&format!("{declarations}\nfn main()->i64{{{body}}}"))
            .unwrap_or_else(|error| panic!("{body}: {error:?}"));
    }
    for (body, code) in [
        (
            "let data=Bytes.new();let _=inspect(move data);i64.from(data.len())",
            "B001",
        ),
        ("let n:i64=7;let p=ref n;let _=read(move deref p);0", "B001"),
        (
            "var n:i64=7;let parent=mut n;let child=mut deref parent;let _=read(parent);deref child",
            "B002",
        ),
        (
            "var n:i64=7;let parent=mut n;let shared=ref parent;edit(mut deref deref shared);0",
            "B004",
        ),
        ("let p:ref i64=ref identity(7);deref p", "B003"),
        (
            "var data=Bytes.new();let view=bytes_view(data);data.push(7).unwrap();i64.from(view.len())",
            "B002",
        ),
    ] {
        let error = vero::check_source(&format!("{declarations}\nfn main()->i64{{{body}}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(error.code, code, "{body}: {error:?}");
    }
}

#[test]
fn shared_input_context_does_not_assert_pending_producers_return() {
    for expression in [
        "read(identity(.Make(loop{})))",
        "Hold[origin static]{value:identity(.Make(loop{}))}",
        "Choice[origin static].Item(identity(.Make(loop{})))",
    ] {
        let source = format!(
            "enum A{{Make(never),Other}};enum B{{Done}};struct Hold[origin a]{{value:ref[a] A}};enum Choice[origin a]{{Item(ref[a] A)}};fn identity[T](value:T)->T{{value}};fn read(value:ref A)->i64{{0}};fn test()->B{{{expression}}}"
        );
        vero::check_source(&source).unwrap_or_else(|error| panic!("{expression}: {error:?}"));
    }
}

#[test]
fn native_shared_input_views_preserve_temporaries_snapshots_and_rigid_plans() {
    let directory = Directory::new();
    let source = r#"
struct Item { n: i64 }
impl Drop for Item {
    fn drop(self: mut Item) -> void { let _=print_i64(self.n) }
}
fn inspect(value: ref Item) -> i64 { value.n }
fn make(calls: mut i64) -> Item { deref calls=deref calls+1;Item{n:11} }
fn first(value: ref i64, ignored: i64) -> i64 { deref value }
fn nested(value: ref ref i64) -> i64 { deref deref value }
fn metadata(value: ref mut i64, ignored: i64) -> i64 { deref deref value }
fn shape[T](value: T, read: fnptr(ref T)->i64) -> i64 { read(value) }
fn main() -> Result[i64, IoError] {
    let item=Item{n:10}
    print_i64(inspect(item))?
    print_i64(inspect(move item))?
    var calls=0
    print_i64(inspect(make(mut calls)))?
    print_i64(calls)?
    let n=7
    let m=9
    var p=ref n
    print_i64(first(p,{p=ref m;0}))?
    print_i64(deref p)?
    var reserved=5
    print_i64(first(mut reserved,reserved))?
    var r=ref n
    print_i64(first(mut r,deref r))?
    print_i64(metadata(mut reserved,reserved))?
    reserved=6
    print_i64(reserved)?
    {
        var values:List[Item]=List[_].new()
        values.try_push(Item{n:12}).unwrap()
        print_i64(inspect(values[0]))?
    }
    print_i64(shape(ref n,nested))?
    Ok(0)
}
"#;
    let executable = directory.build(source, "shared-input-views");
    expect(
        &Command::new(executable).output().unwrap(),
        0,
        b"10\n10\n10\n11\n11\n1\n7\n9\n5\n7\n5\n6\n12\n12\n7\n",
        b"",
    );
}

#[test]
fn shared_inputs_borrow_without_borrowing_owned_storage_exclusively() {
    let declarations = r#"
fn read(value:ref i64)->i64{deref value}
fn nested(value:ref ref i64)->i64{deref deref value}
fn relay(value:mut i64)->mut i64{value}
fn reference[T](value:ref T)->ref T{value}
struct Counter{n:i64}
impl Counter{fn peek(self:ref Counter)->ref i64{ref self.n}}
"#;
    for body in [
        "let n=7;let p=ref n;read(reference(p))",
        "let n=7;let p=ref n;nested(ref p)",
        "var n=7;let parent=mut n;let child=relay(mut deref parent);deref child=8;read(ref deref parent)",
        "var n=7;let parent=mut n;let transferred=relay(move parent);deref transferred=8;deref transferred",
        "let c=Counter{n:7};deref c.peek()+deref Counter.peek(ref c)",
        "let n=7;read(n)",
        "let n=7;read(ref (ref n))",
        "var n=7;read(mut n)",
        "let n=7;nested(ref n)",
        "let n=7;reference(n);0",
        "let c=Counter{n:7};deref Counter.peek(c)",
    ] {
        vero::check_source(&format!("{declarations}\nfn main()->i64{{{body}}}"))
            .unwrap_or_else(|error| panic!("{body}: {error:?}"));
    }
    for (body, code) in [
        ("let n=7;i64.from(ref n)", "T001"),
        ("var n=7;let _=relay(n);0", "T001"),
        (
            "var n=7;let parent=mut n;let child=relay(move parent);deref child=8;deref parent",
            "B001",
        ),
    ] {
        let source = format!("{declarations}\nfn main()->i64{{{body}}}");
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
            "struct Value{{code:i64}}\nfn main()->i64{{var data=Value{{code:1}};let original=mut data;let moved=original;let _=moved.code;{access}}}"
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
struct Item { n: i64 }
impl Drop for Item { fn drop(self: mut Item) -> void {} }
impl Item { fn take(self: Item) -> i64 { self.n } }
@derive(Copy)
struct Counter { n: i64 }
impl Counter { fn take(self: Counter) -> i64 { self.n } }
fn number(n: i64) -> i64 { n }
fn take(bytes: Bytes) -> void {}
fn inside[origin a,origin b](value: ref[b] ref[a] i64) -> ref[a] i64 { deref value }
fn edit(value: mut i64) -> void { deref value = 2 }
fn lend(value: mut i64) -> mut i64 { value }
fn redirect[origin a](slot: mut mut[a] i64, other: mut[a] i64) -> void { deref slot = other }
"#;
    for (body, code) in [
        (
            "let a=Bytes.new();let b=a;i64.from(a.len()+b.len())",
            "B001",
        ),
        ("let a=Item{n:11};let b=a;a.take()", "B001"),
        (
            "var n=1;let parent=mut n;let child=mut deref parent;let copied=number(deref parent);deref child=2;copied",
            "B002",
        ),
        (
            "var c=Counter{n:1};let parent=mut c;let child=mut deref parent;let n=parent.take();child.n=2;n",
            "B002",
        ),
        (
            "var n=1;let parent=mut n;let child=mut deref parent;let copied=i64.from(deref parent);deref child=2;copied",
            "B002",
        ),
        (
            "var a=Bytes.new();let view=a.view();take(a);i64.from(view.len())",
            "B002",
        ),
        (
            "let a=Bytes.new();if true{take(a)};i64.from(a.len())",
            "B001",
        ),
        (
            "var n=1;let parent=mut n;edit(move parent);deref parent",
            "B001",
        ),
        (
            "var n=1;let parent=mut n;let child=lend(mut deref parent);deref parent+deref child",
            "B002",
        ),
        (
            "var n=1;let p=mut n;let child=ref deref p;edit(mut deref p);deref child",
            "B002",
        ),
        (
            "var n=1;let p=mut n;let read=ref p;edit(mut deref deref read);0",
            "B004",
        ),
        ("let n=1;edit(mut n);n", "B004"),
        ("let p={let n=7;let r=ref n;inside(ref r)};deref p", "B003"),
        ("let p=inside(ref (ref 7));deref p", "B003"),
        (
            "var n=7;let p=mut n;var refs:List[mut i64]=List[_].new();refs.try_push(p).unwrap();deref p",
            "B001",
        ),
        (
            "var n=1;var m=2;let p=mut n;redirect(mut p,mut m);0",
            "B004",
        ),
        ("var n=1;var m=2;redirect(mut n,mut m);0", "T001"),
    ] {
        let error = vero::check_source(&format!("{declarations}\nfn main()->i64{{{body}}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(error.code, code, "{body}: {}", error.message);
    }
    vero::check_source("fn relay(input:Bytes)->Bytes{input}\nfn main()->i64{0}").unwrap();
    let error =
        vero::check_source("fn steal(input:ref Bytes)->Bytes{deref input}\nfn main()->i64{0}")
            .err()
            .expect("shared inspector cannot transfer borrowed storage");
    assert_eq!(error.code, "B001");
}

#[test]
fn explicit_move_invalidates_copy_sources_in_value_positions() {
    for (source, operation) in [
        (
            "fn bad(value:i64)->i64{let acquired=move value;let again = value;acquired}",
            "let again = value",
        ),
        (
            "fn id[T](value:T)->T{value};fn bad(value:i64)->i64{let acquired=id(move value);let again = value;acquired}",
            "let again = value",
        ),
        (
            "struct Hold{value:i64};fn bad(value:i64)->i64{let acquired=Hold{value:move value};let again = value;acquired.value}",
            "let again = value",
        ),
        (
            "fn bad(value:i64)->i64{let acquired=match move value{n=>{n}};let again = value;acquired}",
            "let again = value",
        ),
        (
            "fn bad[T:Copy](value:T)->T{let acquired=move value;let again = value;acquired}",
            "let again = value",
        ),
        (
            "@derive(Copy) struct Pair{left:i64,right:i64};fn bad(value:Pair)->i64{let acquired=move value.left;let again = value.left;acquired}",
            "let again = value.left",
        ),
        (
            "@derive(Copy) struct Pair{left:i64,right:i64};fn bad(value:Pair)->Pair{let acquired=move value.left;let again = value;again}",
            "let again = value",
        ),
        (
            "fn bad(value:i64,flag:bool)->i64{let acquired=if flag{move value}else{value};let again = value;acquired}",
            "let again = value",
        ),
        (
            "fn bad()->i64{let value=7;let pointer=ref value;let acquired=move pointer;let again = pointer;deref acquired}",
            "let again = pointer",
        ),
        (
            "fn id(value:i64)->i64{value};fn bad()->i64{let pointer=id;let acquired=(move pointer)(7);let again = pointer;acquired}",
            "let again = pointer",
        ),
    ] {
        crate::rejected_at(source, "B001", "moved", operation);
    }
    crate::rejected_at(
        "fn bad(value:i64,again:bool)->void{while again{let acquired=move value}}",
        "B001",
        "moved",
        "move value",
    );
    vero::check_source(
        "fn ordinary[T:Copy](value:T)->T{let copied=value;let again=value;copied}; \
         fn main()->i64{let n=7;let copied=n;ordinary(copied)+n}",
    )
    .unwrap();
}

#[test]
fn explicit_move_rejects_copy_extraction_from_borrowed_and_indexed_storage() {
    for (source, message, operation) in [
        (
            "fn bad(value:ref i64)->i64{move deref value}",
            "borrowed storage",
            "move deref value",
        ),
        (
            "fn bad(value:mut i64)->i64{move deref value}",
            "borrowed storage",
            "move deref value",
        ),
        (
            "fn bad[origin a,origin b](value:ref[b] ref[a] i64)->ref[a] i64{move deref value}",
            "borrowed storage",
            "move deref value",
        ),
        (
            "@derive(Copy) struct Pair{left:i64,right:i64};fn bad(value:ref Pair)->i64{move value.left}",
            "borrowed storage",
            "move value.left",
        ),
        (
            "struct Guard{n:i64};impl Drop for Guard{fn drop(self:mut Guard)->void{}};fn bad(value:Guard)->i64{move value.n}",
            "custom Drop",
            "move value.n",
        ),
        (
            "fn bad(values:List[i64])->i64{move values[0]}",
            "indexed sequence storage",
            "move values[0]",
        ),
    ] {
        crate::rejected_at(source, "B001", message, operation);
    }
    vero::check_source(
        "struct Guard{n:i64};impl Drop for Guard{fn drop(self:mut Guard)->void{}}; fn read(value:ref i64)->i64{deref value};fn read_mut(value:mut i64)->i64{deref value}; fn field(value:Guard)->i64{value.n};fn element(values:List[i64])->i64{values[0]}",
    )
    .unwrap();
}

#[test]
fn forced_copy_transfers_preserve_backing_loans_and_descriptor_storage_guards() {
    crate::rejected_at(
        "fn bad()->i64{var n=7;let pointer=ref n;let acquired=move pointer;n=9;deref acquired}",
        "B002",
        "loan",
        "n=9",
    );
    crate::rejected_at(
        "fn bad()->i64{let n=7;let pointer=ref n;let metadata=ref pointer;let acquired=move pointer;deref deref metadata+deref acquired}",
        "B002",
        "loan",
        "move pointer",
    );
    crate::rejected_at(
        "@derive(Copy) struct Pair{left:i64,right:i64};fn bad()->i64{let pair=Pair{left:1,right:2};let observed=ref pair.left;let acquired=move pair.left;deref observed+acquired}",
        "B002",
        "loan",
        "move pair.left",
    );
}

#[test]
fn forced_copy_transfers_execute_reinitialization_generics_and_fresh_forwarding() {
    let directory = Directory::new();
    let source = r#"
@derive(Copy)
struct Pair { left: i64, right: i64 }
struct Item { id: i64 }
impl Drop for Item {
    fn drop(self: mut Item) -> void { let _ = print_i64(self.id) }
}
struct Envelope { left: i64, item: Item }
fn force[T:Copy](value:T)->T { move value }
fn add(left:i64,right:i64)->i64 { left+right }
fn make(calls:mut i64)->Pair {
    deref calls = deref calls+1
    Pair { left:13, right:21 }
}
fn main()->Result[i64,IoError] {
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
    let pointer=ref target
    let forwarded=force(move pointer)
    print_i64(deref forwarded)?
    var calls=0
    let selected=(move move make(mut calls)).left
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
struct Item { id: i64 }
impl Drop for Item {
    fn drop(self: mut Item) -> void { let _ = print_i64(self.id) }
}
impl Item {
    fn take(self: Item) -> i64 { self.id }
}
struct Packet { item: Item }
fn relay(item: Item) -> Item { item }
fn edit(value: mut i64) -> void { deref value = deref value + 1 }
fn lend(value: mut i64) -> mut i64 { value }
fn scalar(var value: i64) -> i64 { value = value + 1; value }
fn shared(value: ref i64) -> i64 { deref value }
fn inside[origin a,origin b](value: ref[b] ref[a] i64) -> ref[a] i64 { deref value }
fn main() -> Result[i64, IoError] {
    let first = Item { id: 11 }
    let second = relay(TRANSFER first)
    let packet = Packet { item: TRANSFER second }
    let Packet { item } = TRANSFER packet
    print_i64((TRANSFER item).take())?
    var n = 1
    let parent = mut n
    edit(mut deref parent)
    edit(mut deref parent)
    let child = lend(mut deref parent)
    deref child = 7
    let result = shared(ref deref parent)
    let shared_result =ref result
    print_i64(deref inside(ref shared_result))?
    let transferred = lend(parent)
    deref transferred = 8
    print_i64(deref transferred)?
    print_i64(scalar(deref transferred))?
    print_i64(deref transferred)?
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
