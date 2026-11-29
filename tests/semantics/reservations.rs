use crate::support;

use std::process::Command;
use support::{Directory, expect};

#[test]
fn interrupted_preparation_cleans_acquired_fields_and_call_arguments() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/reservations/record_preparation.vro"),
        "record-preparation",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        concat!(
            "2\n1\n7\n80\n90\n1\n2\n3\n",     // literal
            "2\n1\n7\n70\n80\n90\n1\n2\n3\n", // direct call
            "2\n1\n7\n70\n80\n90\n1\n2\n3\n", // indirect call
        )
        .as_bytes(),
        b"",
    );

    const RECORD: &str = "struct Pair[origin r]{view:ref[r] i64,value:i64}";
    let legal = format!(
        "{RECORD}\nfn main()->i64{{var n=1;let pair=Pair{{view:ref n,value:n+1}};deref pair.view+pair.value}}"
    );
    vero::check_source(&legal).unwrap();
    let conflict = format!(
        "{RECORD}\nfn main()->i64{{var n=1;let pair=Pair{{view:ref n,value:{{n=3;2}}}};deref pair.view}}"
    );
    let error = vero::check_source(&conflict).err().expect("prepared loan");
    assert_eq!(error.code, "B002", "{error:?}");
}

#[test]
fn products_activate_direct_borrows_after_later_fields() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Pair[origin a, origin b] { a: mut[a] i64, b: mut[b] i64, value: i64 }
struct Trace { id: i64 }
impl Drop for Trace {
    fn drop(self: mut Trace) { let _ = print_i64(self.id) }
}
struct Guard[origin a] { target: mut[a] i64 }
impl[origin a] Drop for Guard[origin a] {
    fn drop(self: mut Guard[origin a]) { let _ = print_i64(deref self.target) }
}
fn abandon() -> i64 {
    var n = 11
    var guard = Guard {target: mut n}
    let _ = (Trace {id: 7}, mut guard, { return 23 })
}
fn main() -> i64 {
    var n = 1
    var m = 2
    let pair = Pair {b: mut m, a: mut n, value: n + m}
    deref pair.a = pair.value
    deref pair.b = 8
    assert(n == 3 and m == 8)
    var parent = mut n
    let pair = ((mut deref parent), { parent = mut m; deref parent + 1 })
    deref pair.0 = pair.1
    assert(n == 9 and deref parent == 8)
    assert(abandon() == 23)
    0
}
"#,
        "product-preparation",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"7\n11\n", b"");

    for (expression, reason) in [
        ("(mut n, { n=9; 0 })", "protects reserved storage"),
        ("(mut n, mut n)", "protects reserved storage"),
        ("(({mut n}), n+1)", "live loan"),
        ("((mut n,), n+1)", "live loan"),
    ] {
        let source = format!("fn main()->i64{{var n=1;let _={expression};0}}");
        let error = vero::check_source(&source).err().expect("invalid product");
        assert_eq!(error.code, "B002", "{expression}: {error:?}");
        assert!(error.message.contains(reason), "{expression}: {error:?}");
    }
}

#[test]
fn named_calls_prepare_in_written_order_deliver_in_parameter_order_and_cancel_cleanly() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Token { id: i64 }
impl Drop for Token {
    fn drop(self: mut Token) { let _ = print_i64(self.id) }
}
fn mark(id: i64) -> Token {
    let _ = print_i64(id * 10)
    Token {id: id}
}
fn inspect(left: Token, right: Token) {
    assert(left.id == 1 and right.id == 2)
}
fn abandon() -> i64 {
    inspect(right: mark(3), left: { return 7 })
}
struct State { value: int }
impl State {
    fn set(self: mut State, value: int, add: int) {
        self.value = value + add
    }
}
fn sink(slot: mut int, value: int) { deref slot = value }
fn main() -> i64 {
    inspect(right: mark(2), left: mark(1))
    let _ = print_i64(abandon())
    var state = State {value: 3}
    state.set(add: state.value + 1, value: 10)
    assert(state.value == 14)
    var n: int = 5
    sink(slot: mut n, value: n + 1)
    assert(n == 6)
    0
}
"#,
        "named-call-preparation",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"20\n10\n2\n1\n30\n3\n7\n",
        b"",
    );
}

#[test]
fn named_calls_reject_unknown_duplicate_and_missing_parameters() {
    for (expression, code, reason, operation) in [
        (
            "f(left:1,missing:2)",
            "T001",
            "unknown argument label",
            "missing",
        ),
        ("f(1,left:2)", "T001", "already supplied", "left:2"),
        ("f(right:2,right:1)", "T001", "already supplied", "right:1"),
        ("f(left:1)", "T001", "missing argument `right`", "f(left:1)"),
        ("f(left:1,2)", "parse", "positional arguments", "2"),
        (
            "callback(left:1,right:2)",
            "T001",
            "does not publish argument labels",
            "left:1",
        ),
    ] {
        let source = format!(
            "fn f(left:i64,right:i64)->i64{{left+right}};fn main()->i64{{let callback=f;{expression}}}"
        );
        let error = vero::check_source(&source)
            .err()
            .expect("invalid named call");
        assert_eq!(error.code, code, "{expression}: {error:?}");
        assert!(error.message.contains(reason), "{expression}: {error:?}");
        let pos = source.rfind(operation).unwrap();
        assert!(
            (pos..pos + operation.len()).contains(&error.span.start),
            "{expression}: {error:?}"
        );
    }
}

const HEADER: &str = "fn set_to(slot:mut i64,value:i64)->void{deref slot=value}\nfn pair(a:mut i64,b:mut i64)->void{deref a=1;deref b=2}";

#[test]
fn reserved_call_rejects_reachable_access_through_a_shared_descriptor_slot() {
    const DECLS: &str = r#"
struct Read[origin slot, origin data] { slot: ref[slot] mut[data] i64 }
fn direct(target: mut i64, reader: ref mut i64) { deref target = deref deref reader }
fn reversed(reader: ref mut i64, target: mut i64) { deref target = deref deref reader }
fn wrapped(target: mut i64, reader: Read) { deref target = deref deref reader.slot }
"#;
    for (call, operand) in [
        ("direct(mut deref p, ref p)", "ref p"),
        ("direct(p, ref p)", "ref p"),
        ("reversed(ref p, mut deref p)", "ref p"),
        (
            "wrapped(mut deref p, Read{slot: ref p})",
            "Read{slot: ref p}",
        ),
    ] {
        let source = format!("{DECLS}\nfn main()->i64{{var n=2;let p=mut n;{call};0}}");
        let error = vero::check_source(&source)
            .err()
            .expect("overlapping access");
        assert_eq!(error.code, "B002", "{error:?}");
        assert!(error.message.contains("retains access to reserved storage"));
        assert_eq!(&source[error.span.start..error.span.end], operand);
    }
}

#[test]
fn reservation_allows_temporary_reads_and_a_disjoint_live_descriptor_slot() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
fn read(slot: ref mut i64) -> i64 { deref deref slot }
fn set(target: mut i64, value: i64, separate: ref mut i64) {
    deref target = value + read(separate)
}
fn main() -> i64 {
    var n = 2
    var m = 3
    let p = mut n
    let q = mut m
    set(mut deref p, read(ref p), ref q)
    assert(deref p == 5 and deref q == 3)
    0
}
"#,
        "reservation-reachable-access",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn native_exclusive_list_projection_reserves_direct_and_implicit_reborrows() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
fn fill(data: mut Slice[int], value: int) {
    data[0] = value
}
fn abandon(var values: List[int]) -> i64 {
    fill(mut values, { return i64.from(values.len()) })
}
fn main() -> i64 {
    var rows: List[int] = List[_].new()
    rows.try_push(0).unwrap()
    let call: fnptr(mut Slice[int], int) -> void = fill
    call(mut rows, rows.len())
    assert(rows[0] == 1)

    var other: List[int] = List[_].new()
    other.try_push(3).unwrap()
    var parent = mut rows
    fill(parent, { parent = mut other; 5 })
    assert(rows[0] == 5 and parent[0] == 3)
    fill(parent, parent[0] + 4)
    assert(parent[0] == 7)
    let slice: mut Slice[int] = other.view_mut()
    fill(slice, 9)
    assert(slice[0] == 9)
    assert(abandon(rows) == 1)
    0
}
"#,
        "exclusive-list-projection",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn exclusive_list_projection_does_not_add_readonly_or_late_reservations() {
    for (body, code, reason, operation) in [
        (
            "let parent=mut rows;fill(move parent,1);let _=parent.len()",
            "B001",
            "moved",
            "parent.len()",
        ),
        (
            "fill({mut rows},rows.len())",
            "B002",
            "overlapping call arguments",
            "rows.len()",
        ),
        (
            "fill(mut rows,{rows.try_push(2).unwrap();1})",
            "B002",
            "pending call protects reserved storage",
            "rows.try_push(2)",
        ),
        (
            "let parent=mut rows;fill(mut parent,1)",
            "T001",
            "expected Slice",
            "mut parent",
        ),
        ("fill(ref rows,1)", "T001", "expected mut", "ref rows"),
    ] {
        let source = format!(
            "fn fill(data:mut Slice[int],n:int){{data[0]=n}};fn main()->i64{{var rows:List[int]=List[_].new();rows.try_push(0).unwrap();{body};0}}"
        );
        crate::rejected_at(&source, code, reason, operation);
    }
}

#[test]
fn only_immediate_addresses_defer_exclusive_activation() {
    for body in [
        "set_to(mut n,n+1);n",
        "set_to((mut n),n+1);n",
        "let view=ref n;set_to(mut n,deref view+1);n",
        "let p=mut n;set_to(mut deref p,deref p+1);deref p",
        "let p=mut n;set_to(p,deref p+1);deref p",
        "var p=mut n;set_to(mut deref p,{p=mut m;deref p});n+m",
        "var p=mut n;let outer=mut p;set_to(mut deref deref outer,deref deref outer+1);n",
        "var p=mut n;let outer=mut p;pair(mut deref deref outer,mut m);n+m",
        "set_to(mut n,loop{break n+1});n",
        "set_to(mut n,loop{var other=1;set_to(mut other,{break n+2})});n",
        "var p=mut n;set_to(mut deref p,{if true{p=mut m};3});let v=deref p;n+v",
    ] {
        let source = format!("{HEADER}\nfn main()->i64{{var n=7;var m=9;{body}}}");
        vero::check_source(&source).unwrap_or_else(|error| panic!("{body}: {error:?}"));
    }
    for body in [
        "let p=mut n;set_to(move p,n+1);n",
        "let p=mut n;set_to(mut n,deref p+1);n",
        "set_to(mut n,{n=3;4});n",
        "set_to(mut n,{set_to(mut n,3);4});n",
        "set_to(mut n,loop{n=3;break 4});n",
        "set_to({mut n},n+1);n",
        "set_to(if true{mut n}else{mut n},n+1);n",
        "pair(mut n,mut n);n",
        "let view=ref n;set_to(mut n,0);deref view",
        "let child=mut n;set_to(mut n,0);deref child",
        "var p=mut n;let outer=mut p;set_to(mut deref deref outer,{deref outer=mut m;1});n",
    ] {
        let source = format!("{HEADER}\nfn main()->i64{{var n=7;var m=9;{body}}}");
        let error = vero::check_source(&source)
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(error.code, "B002", "{body}: {error:?}");
    }
    let source = format!(
        "{HEADER}\nfn identity(p:mut i64)->mut i64{{p}}\nfn main()->i64{{var n=7;set_to(identity(mut n),n+1);n}}"
    );
    assert_eq!(
        vero::check_source(&source)
            .err()
            .expect("returned reference is actual")
            .code,
        "B002"
    );
}

#[test]
fn implicit_reborrowing_preserves_a_place_but_not_an_unfixed_generic_argument() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Holder[origin a] { data: mut[a] i64 }
fn relay[T](p: mut T) -> mut T { p }
fn identity[T](x: T) -> T { x }
fn set(slot: mut i64, value: i64) { deref slot = value }
fn fallible(fail: bool) -> Result[i64, i64] {
    if fail { Err(61) } else { Ok(9) }
}
fn checked(fail: bool) -> Result[i64, i64] {
    var n = 5
    let p = mut n
    set(p, fallible(fail)?)
    Ok(deref p)
}
fn main() -> i64 {
    var n = 1
    var m = 2
    let pair = (mut n, mut m)
    let call: fnptr(mut i64, i64) -> void = set
    call(pair.0, deref pair.0 + 6)
    set(value: 8, slot: pair.1)
    swap(pair.0, pair.1)
    assert(deref pair.0 == 8 and deref pair.1 == 7)
    let old = replace(pair.0, 12)
    assert(old == 8)
    let held = Holder {data: move pair.0}
    let child = relay(held.data)
    deref child = 33
    assert(deref held.data == 33)
    let saved = identity(move held.data)
    assert(deref saved == 33)
    assert(checked(false).unwrap() == 9)
    match checked(true) { Err(error) => assert(error == 61), Ok(_) => assert(false) }
    0
}
"#,
        "implicit-reborrow",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");

    const DECLS: &str =
        "fn identity[T](x:T)->T{x}\nfn relay(x:mut i64)->mut i64{x}\nfn set(x:mut i64){deref x=0}";
    for (body, code, reason, operation) in [
        ("let _=identity(p);deref p", "B001", "moved", "deref p"),
        ("let _=relay(move p);deref p", "B001", "moved", "deref p"),
        ("let q:mut i64=p;deref p", "B001", "moved", "deref p"),
        (
            "let child=relay(p);set(p);deref child",
            "B002",
            "live loan",
            "set(p)",
        ),
        ("set(n);0", "T001", "expected", "set(n)"),
    ] {
        let source = format!("{DECLS}\nfn main()->i64{{var n=1;let p=mut n;{body}}}");
        crate::rejected_at(&source, code, reason, operation);
    }
}

#[test]
fn builtin_receivers_share_the_reservation_lifecycle() {
    for body in [
        "var values:List[int]=List[_].new();values.try_push(values.len()).unwrap();i64.from(values[0])",
        "var bytes=Bytes.new();bytes.push(7).unwrap();bytes.set(0,bytes.at(0)+1);i64.from(bytes.at(0))",
        "var bytes=Bytes.new();let view=bytes.view();bytes.push(u8.from(view.len())).unwrap();i64.from(bytes.len())",
        "var bytes=Bytes.new();let p=mut bytes;p.push(u8.from(p.len())).unwrap();i64.from(p.len())",
        "var bytes=Bytes.new();let p=mut bytes;p.push({return 8})",
    ] {
        vero::check_source(&format!("fn main()->i64{{{body}}}"))
            .unwrap_or_else(|error| panic!("{body}: {error:?}"));
    }
    for (body, code) in [
        (
            "var bytes=Bytes.new();let view=bytes.view();let _=bytes.push(1);i64.from(view.len())",
            "B002",
        ),
        (
            "var bytes=Bytes.new();let _=bytes.push({let _=bytes.push(1);2});0",
            "B002",
        ),
        (
            "var bytes=Bytes.new();let _=(mut bytes).push(u8.from(bytes.len()));0",
            "B002",
        ),
        (
            "var bytes=Bytes.new();let p=ref bytes;let _=p.push(1);0",
            "B004",
        ),
    ] {
        let error = vero::check_source(&format!("fn main()->i64{{{body}}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(error.code, code, "{body}: {error:?}");
    }
    let directory = Directory::new();
    let binary = directory.build(
        include_str!(
            "../fixtures/reservations/builtin_receivers_share_the_reservation_lifecycle.vro"
        ),
        "builtin-reservations",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"0\n1\n8\n2\n9\n",
        b"",
    );
}

#[test]
fn native_activation_captures_addresses_and_cancels_before_crossed_cleanup() {
    let directory = Directory::new();
    let binary=directory.build(&format!(r#"{HEADER}
struct Cell{{value:i64}}
impl Cell{{fn set(self:mut Cell,value:i64)->void{{self.value=value}}}}
struct Guard[origin data]{{slot:mut[data] i64,tag:i64}}
impl[origin data] Drop for Guard[origin data]{{fn drop(self:mut Guard[origin data])->void{{deref self.slot=self.tag;let _=print_i64(self.tag)}}}}
struct Token{{tag:i64}}
impl Drop for Token{{fn drop(self:mut Token)->void{{let _=print_i64(self.tag)}}}}
fn consume[origin data](prefix:Token,guard:mut Guard[origin data],value:i64)->void{{deref guard.slot=value}}
fn abandoned()->i64{{var n=1;var guard=Guard{{slot:mut n,tag:20}};consume(Token{{tag:21}},mut guard,{{return 5}})}}
fn branch(change:bool)->i64{{var n=7;var m=9;var p=mut n;set_to(mut deref p,{{if change{{p=mut m}};3}});let v=deref p;n+v}}
fn main()->i64{{
    var n=7;set_to(mut n,n+1);let _=print_i64(n);
    let p=mut n;set_to(mut deref p,deref p+1);let _=print_i64(deref p);
    var m=4;var selected=mut n;
    set_to(mut deref selected,{{selected=mut m;deref selected+1}});
    let _=print_i64(n);let _=print_i64(deref selected);
    var cell=Cell{{value:10}};cell.set(cell.value+1);let _=print_i64(cell.value);
    let _=print_i64(abandoned());
    set_to(mut n,loop{{break n+1}});let _=print_i64(n);
    set_to(mut n,loop{{var other=1;set_to(mut other,{{break n+2}})}});let _=print_i64(n);
    let _=print_i64(branch(true));let _=print_i64(branch(false));
    0
}}
"#),"reservations");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"8\n9\n5\n4\n11\n21\n20\n5\n6\n8\n12\n6\n",
        b"",
    );
}
