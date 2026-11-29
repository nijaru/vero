use crate::support;
use std::process::Command;
use support::{Directory, expect};

#[test]
fn slice_swap_checks_bounds_and_keeps_affine_rows_intact() {
    let source = r#"
struct Row[origin a] { id: i64, label: ByteView[origin a] }
impl[origin a] Drop for Row[origin a] {
    fn drop(self: mut Row[origin a]) { let _ = print_i64(self.id) }
}
fn main() -> i64 {
    var a = Bytes.new()
    a.push(b'A').unwrap()
    var b = Bytes.new()
    b.push(b'B').unwrap()
    {
        var rows: List[Row] = List[_].new()
        rows.try_push(Row { id: 10, label: a.view() }).unwrap()
        rows.try_push(Row { id: 20, label: b.view() }).unwrap()
        let view = rows.view_mut()
        view.swap(0, 0)
        assert(view[0].id == 10)
        view.swap(0, 1)
        assert(view[0].id == 20 and view[0].label.at(0) == b'B')
        view.swap(1, 0)
        assert(view[0].id == 10 and view[0].label.at(0) == b'A')
        assert(view[1].id == 20 and view[1].label.at(0) == b'B')
    }
    a.push(b'!').unwrap()
    b.push(b'!').unwrap()
    0
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "slice-swap");
    expect(&Command::new(binary).output().unwrap(), 0, b"10\n20\n", b"");

    let readonly = source.replace("rows.view_mut()", "rows.view()");
    let error = vero::check_source(&readonly)
        .err()
        .expect("a shared view cannot exchange elements");
    assert_eq!(error.code, "B004", "{error:?}");

    let empty = directory.build(
        "fn main() { var values: List[int] = List[_].new(); values.view_mut().swap(0, 0) }",
        "slice-swap-empty",
    );
    let output = Command::new(empty).output().unwrap();
    assert_eq!(output.status.code(), Some(70), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("precondition failed"));

    for (index, call) in ["view.swap(2, 2)", "view.swap(0, -1)"]
        .into_iter()
        .enumerate()
    {
        let source = source.replace("view.swap(0, 0)", call);
        let binary = directory.build(&source, &format!("slice-swap-invalid-{index}"));
        let output = Command::new(binary).output().unwrap();
        assert_eq!(output.status.code(), Some(70), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("precondition failed"));
    }
}

#[test]
fn indexed_swap_uses_disjoint_sibling_slice_authority() {
    let source = r#"
struct Row { id: i64, payload: Bytes }
impl Drop for Row {
    fn drop(self: mut Row) { let _ = print_i64(self.id) }
}
fn row(id: i64, byte: u8) -> Row {
    var payload = Bytes.new()
    payload.push(byte).unwrap()
    Row { id, payload }
}
fn exchange(data: mut Slice[Row], index: int) {
    let (low, high) = data.split_at_mut(1)
    swap(mut low[index], mut high[index])
}
fn main() -> Result[void, IoError] {
    var rows: List[Row] = List[_].new()
    rows.try_push(row(1, b'A')).unwrap()
    rows.try_push(row(2, b'B')).unwrap()
    exchange(rows.view_mut(), 0)
    print_view(rows[0].payload.view())?
    print_view(rows[1].payload.view())?
    print_view(b"\n")?
    Ok(())
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "sibling-slice-exchange");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"BA\n2\n1\n",
        b"",
    );

    for right in ["mut low[index]", "mut low[0]"] {
        let conflicting = source.replace("mut high[index]", right);
        let error = vero::check_source(&conflicting)
            .err()
            .expect("one slice does not prove distinct dynamic indexes");
        assert_eq!(error.code, "B002", "{error:?}");
    }
}

#[test]
fn whole_value_exchange_keeps_children_on_the_selected_descriptor_slot() {
    let source = r#"
struct Slot[T]{item:T}
struct Handle[origin a,T]{slot:mut[a] Slot[T]}
fn exchange[T](slot:mut T,incoming:T)->T{replace(slot,incoming)}
fn touch[T](slot:mut T)->void{}
fn main()->i64{
    var a=1
    var b=2
    {
        var first=Slot{item:mut a}
        var second=Slot{item:mut b}
        var left=Handle{slot:mut first}
        let right=Handle{slot:mut second}
        let old=exchange(mut left,right)
        let child=mut deref left.slot.item
        touch(mut deref old.slot)
        deref child=9
    }
    let _=print_i64(a)
    let _=print_i64(b)
    0
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "selected-slot");
    expect(&Command::new(binary).output().unwrap(), 0, b"1\n9\n", b"");
    let error = vero::check_source(
        &source.replace("touch(mut deref old.slot)", "touch(mut deref left.slot)"),
    )
    .err()
    .expect("the actual selected slot stays guarded");
    assert_eq!(error.code, "B002");
}

#[test]
fn whole_value_transport_replaces_each_selected_canonical_slot() {
    let source = r#"
struct Slot[T]{item:T}
struct Handle[origin slot,T]{slot:mut[slot] Slot[T],item:Slot[T]}
struct Three[T]{first:T,second:T,third:T}
fn three[T](first:T,second:T,third:T)->Three[T]{Three{first:first,second:second,third:third}}
fn main()->Result[i64,IoError]{
    var a=Bytes.new()
    a.push(65).unwrap()
    var b=Bytes.new()
    b.push(66).unwrap()
    var c=Bytes.new()
    c.push(67).unwrap()
    var spare_a=Bytes.new()
    var spare_b=Bytes.new()
    var spare_c=Bytes.new()
    var first=Slot{item:mut spare_a}
    var second=Slot{item:mut spare_b}
    var third=Slot{item:mut spare_c}
    {
        var handles=three(
            Handle{slot:mut first,item:Slot{item:mut a}},
            Handle{slot:mut second,item:Slot{item:mut b}},
            Handle{slot:mut third,item:Slot{item:mut c}})
        swap(mut deref handles.first.slot,mut handles.first.item)
        swap(mut deref handles.second.slot,mut handles.second.item)
        swap(mut deref handles.third.slot,mut handles.third.item)
    }
    spare_a.push(88).unwrap()
    spare_b.push(89).unwrap()
    spare_c.push(90).unwrap()
    print_view(spare_a.view())?
    print_view(spare_b.view())?
    print_view(spare_c.view())?
    print_view(first.item.view())?
    print_view(second.item.view())?
    print_view(third.item.view())?
    print_view(b"\n")?
    Ok(0)
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "selected-canonical-slots");
    expect(&Command::new(binary).output().unwrap(), 0, b"XYZABC\n", b"");
    let error = vero::check_source(&source.replace(
        "swap(mut deref handles.third.slot,mut handles.third.item)",
        "",
    ))
    .err()
    .expect("an unselected slot still retains its spare");
    assert_eq!(error.code, "B002");
    assert!(
        error.message.contains("conflicting storage access"),
        "{error:?}"
    );
}

#[test]
fn returned_exclusive_targets_keep_correlated_address_choices() {
    let source = r#"
struct Pair[origin s,origin d]{left:mut[s] mut[d] i64,right:mut[s] mut[d] i64}
fn pair[origin s,origin d](left:mut[s] mut[d] i64,right:mut[s] mut[d] i64)->Pair[origin s,origin d]{
    Pair{left:left,right:right}
}
struct Parts[origin l,origin r,origin d]{left:mut[l] mut[d] i64,right:mut[r] mut[d] i64}
fn parts[origin a,origin b,origin r,origin d](a:mut[a] mut[d] i64,b:mut[b] mut[d] i64)->Parts[origin r,origin a,origin d]
where origin a:r,origin b:r{Parts{left:b,right:a}}
fn main()->Result[i64,IoError]{
    var x=1;var y=2
    var a=mut x;var b=mut y
    {
        let Pair{left:left,right:right}=pair(mut a,mut b)
        swap(move left,move right)
    }
    print_i64(deref a*10+deref b)?
    {
        let Parts{left:left,right:right}=parts(mut a,mut b)
        swap(move left,move right)
    }
    print_i64(deref a*10+deref b)?
    Ok(0)
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "correlated-exchange");
    expect(&Command::new(binary).output().unwrap(), 0, b"21\n12\n", b"");
}

#[test]
fn exchanges_require_initialized_storage_and_preserve_descriptor_lineage() {
    let declarations = r#"
struct Pair { a:Bytes, b:Bytes }
struct Holder[origin a] { p:mut[a] i64 }
struct Row[origin a] { piece:ByteView[origin a] }
fn choose[origin r,origin a](x:mut[r] Row[origin a],y:mut[r] Row[origin a])->mut[r] Row[origin a] { move x }
fn stop()->never { loop{} }
struct Refs[origin a]{a:mut[a] i64,b:mut[a] i64}
fn refs[origin a](var a:mut[a] i64,var b:mut[a] i64)->Refs[origin a]{swap(mut a,mut b);Refs{a:a,b:b}}
fn take_old[origin a](var a:mut[a] i64,b:mut[a] i64)->Refs[origin a]{let previous=replace(mut a,b);Refs{a:a,b:previous}}
"#;
    for body in [
        "var x=1;var y=2;swap(mut x,mut y);let old=replace[u8](mut x,255);i64.from(old)+i64.from(x)",
        "var x=1;var y=2;var p=mut x;swap(mut deref p,mut deref {p=mut y;move p});x+y",
        "var p=Pair{a:Bytes.new(),b:Bytes.new()};let old=replace(mut p.a,Bytes.new());swap(mut p.a,mut p.b);i64.from(old.len()+p.a.len())",
        "var x=1;var y=2;var r=mut x;let old=replace(mut r,mut y);deref old=3;deref r=4;x+y",
        "var x=1;var y=2;var a=mut x;var b=mut y;let Refs{a:a,b:b}=refs(a,b);deref a=3;deref b=4;x+y",
        "var x=1;var y=2;var a=mut x;let Refs{a:a,b:old}=take_old(a,mut y);deref old=3;deref a=4;x+y",
        "var x=1;var y=2;var h=Holder{p:mut x};let old=replace(mut h.p,mut y);deref old=3;deref h.p=4;x+y",
        "var r:Result[Bytes,IoError]=Ok(Bytes.new());let old=replace[Result[Bytes,IoError]](mut r,Err(IoError.Read));let _=move old;0",
        "var x=1;while x<3{let old=replace(mut x,3);let _=old};x",
        "var a=Bytes.new();var b=Bytes.new();var x=Row{piece:a.view()};var y=Row{piece:b.view()};let p=choose(mut x,mut y);let old=replace(p,Row{piece:b\"N\"});i64.from(old.piece.len())",
        "var x=1;let old=replace(mut x,x);old+x",
        // The reservation protects r's descriptor slot, not its disjoint pointee.
        "var x=1;var y=2;var r=mut x;let old=replace(mut r,{deref r=3;mut y});deref old+deref r",
        "var x=1;replace(mut x,stop())",
        "replace(stop(),{var b=Bytes.new();move b})",
    ] {
        vero::check_source(&format!("{declarations}\nfn main()->i64{{{body}}}"))
            .unwrap_or_else(|e| panic!("{body}: {e:?}"));
    }
    for (body, code) in [
        ("var x=1;let _=replace(x,2);0", "T001"),
        ("var x=1;var y=2;swap(x,y);0", "T001"),
        ("var x=1;let _=replace(ref x,2);0", "T001"),
        ("let x=1;let _=replace(mut x,2);0", "B004"),
        (
            "var b=Bytes.new();let other=move b;let _=replace(mut b,Bytes.new());i64.from(other.len())",
            "B001",
        ),
        (
            "var p=Pair{a:Bytes.new(),b:Bytes.new()};let q=move p;let _=replace(mut p.a,Bytes.new());i64.from(q.a.len())",
            "B001",
        ),
        (
            "var a=Bytes.new();var b=Bytes.new();let _=replace(mut a,b);i64.from(b.len())",
            "B001",
        ),
        ("var x=1;swap(mut x,mut x);x", "B002"),
        (
            "var x=1;var r=mut x;let child=mut deref r;let old=replace(mut r,move child);deref old=2;deref r=3;x",
            "B002",
        ),
        (
            "var a=Bytes.new();var b=Bytes.new();var x=Row{piece:a.view()};var y=Row{piece:b.view()};let p=choose(mut x,mut y);let old=replace(p,Row{piece:b\"N\"});b.push(65).unwrap();i64.from(old.piece.len())",
            "B002",
        ),
        (
            "var owner=Bytes.new();var other=Bytes.new();var slot=ref owner;let old=replace(mut slot,{let moved=move owner;owner=Bytes.new();ref other});i64.from(old.len())",
            "B002",
        ),
        ("var x=1;let _=replace(mut x,{x=3;2});x", "B002"),
        ("var x=1;let p=ref x;let _=replace(mut x,2);deref p", "B002"),
        (
            "var x=1;var y=2;var z=3;var r=mut x;let _=replace(mut r,{r=mut y;mut z});x+y+z",
            "B002",
        ),
        (
            "var x=1;var y=2;var r=mut x;let child=mut deref r;let old=replace(mut r,mut y);deref old=5;deref child=4;x+y",
            "B002",
        ),
        (
            "var x=1;var y=2;var h=Holder{p:mut x};let p=ref h;let _=replace(mut p.p,mut y);x+y",
            "B004",
        ),
        (
            "var r:Result[i64,IoError]=Ok(1);replace(mut r,Err(IoError.Read));0",
            "T003",
        ),
        ("var x:i8=1;var y:i64=2;swap(mut x,mut y);0", "T001"),
        ("var x=1;let _=replace[origin static](x,2);x", "T001"),
        ("var x=1;let _=replace[i64,i64](x,2);x", "T001"),
        ("var x=1;let _=replace[Missing](x,2);x", "N002"),
        ("var x=1;let _=replace(x);x", "T001"),
    ] {
        let e = vero::check_source(&format!("{declarations}\nfn main()->i64{{{body}}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(e.code, code, "{body}: {e:?}");
    }
    for source in [
        "fn bad[origin a,origin b](a:mut ref[a] i64,b:mut ref[b] i64)->void{swap(a,b)}\nfn main()->i64{0}",
        "fn bad[origin a](a:mut ref[a] i64,b:ref[static] i64)->ref[a] i64{replace(a,b)}\nfn main()->i64{0}",
    ] {
        assert_eq!(vero::check_source(source).err().unwrap().code, "B003");
    }
    for source in [
        "fn f[origin a](x:ref[a] i64)->i64{deref x}\nfn main()->i64{f[i64](ref 1)}",
        "struct R[origin a]{x:ref[a] i64}\nfn main()->i64{let _=R[i64]{x:ref 1};0}",
    ] {
        assert_eq!(vero::check_source(source).err().unwrap().code, "T001");
    }
}

#[test]
fn native_independent_fixed_data_receivers_compose_through_ordinary_helpers() {
    let directory = Directory::new();
    directory.write("slots.vro", include_str!("../fixtures/exchange/native_independent_fixed_data_receivers_compose_through_ordinary_helpers.vro"));
    let binary = directory.build(
        include_str!("../fixtures/exchange/native_independent_fixed_data_receivers_compose_through_ordinary_helpers-2.vro"),
        "independent-receivers",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"2\n1\n2\n1\n1\n2\n3\n3\n4\n1\n2\n1\n2\n3\n4\n26\n",
        b"",
    );
}

#[test]
fn joint_storage_origins_preserve_outside_loans_and_rigid_limits() {
    for (source, code, conflicting_use) in [
        (
            r#"
fn launder[origin s,origin a](left:mut[s] mut[a] i64,right:mut[s] mut[a] i64)->void{
 deref left=mut deref deref right
}
fn main()->i64{0}
"#,
            "B003",
            "mut deref deref right",
        ),
        (
            r#"
fn touch[origin s,origin a](left:mut[s] mut[a] i64,right:mut[s] mut[a] i64)->void{}
fn main()->i64{
 var x=1;var y=2;var a=mut x;var b=mut y
 let held=ref deref a
 touch(mut a,mut b)
 deref held
}
"#,
            "B002",
            "a",
        ),
        (
            r#"
fn lend[origin s,origin a](left:mut[s] mut[a] i64,right:mut[s] mut[a] i64)->mut[s] i64{
 swap(mut deref left,mut deref right)
 mut deref deref left
}
fn main()->i64{
 var x=1;var y=2;var a=mut x;var b=mut y
 let child=lend(mut a,mut b)
 deref a+deref child
}
"#,
            "B002",
            "deref a",
        ),
        (
            r#"
fn touch[origin s,origin a](left:mut[s] mut[a] i64,right:mut[s] mut[a] i64)->void where origin s:a{}
fn main()->i64{
 var x=1;var y=2;var a=mut x;var b=mut y
 touch(mut a,mut b)
 deref a+deref b
}
"#,
            "B003",
            "touch(mut a,mut b)",
        ),
        (
            r#"
fn touch[origin s,origin t,origin a](left:mut[s] mut[a] i64,right:mut[t] mut[a] i64)->void{}
fn main()->i64{
 var x=1;var y=2;var a=mut x;var b=mut y
 touch(mut a,mut b)
 deref a+deref b
}
"#,
            "B002",
            "deref a",
        ),
    ] {
        let error = vero::check_source(source)
            .err()
            .expect("loan or rigid-bound restriction");
        assert_eq!(error.code, code, "{source}\n{error:?}");
        assert_eq!(
            &source[error.span.start..error.span.end],
            conflicting_use,
            "{error:?}"
        );
    }
}

#[test]
fn native_nested_pointee_populations_compose_without_promising_membership() {
    let directory = Directory::new();
    directory.write(
        "pointees.vro",
        include_str!("../fixtures/exchange/native_nested_pointee_populations_compose_without_promising_membership.vro"),
    );
    let binary = directory.build(
        include_str!("../fixtures/exchange/native_nested_pointee_populations_compose_without_promising_membership-2.vro"),
        "nested-pointees",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n1\n2\n7\n",
        b"",
    );
}

#[test]
fn nested_collection_results_keep_shared_paths_readonly_and_carriers_borrowed() {
    let definition = "fn forward[origin p,origin data](xs:List[mut[p] mut[data] i64])->List[mut[p] mut[data] i64]{xs}\n";
    for (tail, code, conflicting_use) in [
        (
            "let shared=ref out;deref deref shared[0]=9;0",
            "B004",
            "deref deref shared[0]",
        ),
        (
            "let held=ref deref deref out[0];let _=out;deref held",
            "B002",
            "out",
        ),
    ] {
        let source = format!(
            "{definition}fn main()->i64{{var a=1;var b=2;var ra=mut a;var rb=mut b;var xs:List[mut mut i64]=List[_].new();xs.try_push(mut ra).unwrap();xs.try_push(mut rb).unwrap();let out=forward(xs);{tail}}}"
        );
        let error = vero::check_source(&source)
            .err()
            .expect("getter or carrier access admitted");
        assert_eq!(error.code, code, "{error:?}");
        assert_eq!(&source[error.span.start..error.span.end], conflicting_use);
    }
}

// A call may populate an empty borrowed slot. Its conditional data must stay
// separate from metadata without guessing the helper's tag or dropping its loans.
#[test]
fn native_borrowed_empty_slots_remain_writable_after_ordinary_helpers() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/exchange/native_borrowed_empty_slots_remain_writable_after_ordinary_helpers.vro"),
        "borrowed-empty",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"9\n2\n11\n13\n",
        b"",
    );
}

// Exercise the explicit reference entry point: scalar reads are allowed before
// activation, descriptor-slot protection does not freeze a separate pointee,
// and canceled addresses must not obstruct the dying owner's Drop.
#[test]
fn native_exchange_activates_after_reads_and_cancels_before_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/exchange/native_exchange_activates_after_reads_and_cancels_before_cleanup.vro"),
        "activation",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"3\n4\n7\n2\n20\n5\n",
        b"",
    );
}

#[test]
fn native_exchange_relocates_owned_fields_and_leaves_slots_intact_on_early_exit() {
    let directory = Directory::new();
    directory.write("cells.vro",include_str!("../fixtures/exchange/native_exchange_relocates_owned_fields_and_leaves_slots_intact_on_early_exit.vro"));
    let binary=directory.build(include_str!("../fixtures/exchange/native_exchange_relocates_owned_fields_and_leaves_slots_intact_on_early_exit-2.vro"), "main");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"ALRBBC15\n9\n10\n9\n12\n11\n1\nFBNQ",
        b"",
    );
    let hidden=directory.write("private.vro","import \"cells.vro\" as c\nfn main()->i64{var b=Bytes.new();let _=replace[c.Hidden](mut b,Bytes.new());0}");
    let error = vero::compile(&hidden).err().unwrap();
    assert!(error.contains("N003"), "{error}");
}
