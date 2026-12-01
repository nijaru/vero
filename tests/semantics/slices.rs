use crate::support::{Directory, expect};
use std::process::Command;
use vero::check_source;

const FOUNDATION: &str = r#"
fn identity[T](value:ref T)->ref T{value}
fn length(value:ref Slice[int])->int{value.len()}
struct Holder[origin a]{value:ref[a] Slice[int]}
fn main()->i64{
    var items:List[int]=List[_].new()
    items.try_push(17).unwrap()
    items.try_push(23).unwrap()
    let view=items.view()
    let copy=identity[Slice[int]](view)
    let holder=Holder{value:copy}
    let f:fnptr(ref Slice[int])->int=length
    let _=print_int(f(holder.value))
    var empty:List[never]=List[_].new()
    let _=print_int(empty.view().len())
    let never_mut=empty.view_mut()
    let _=print_int(never_mut.len())
    var units:List[void]=List[_].new()
    let _=print_int(units.view().len())
    units.try_push(()).unwrap()
    units.try_push(()).unwrap()
    let exclusive=units.view_mut()
    let _=print_int(exclusive.len())
    let moved=exclusive
    let _=print_int(moved.len())
    0
}
"#;

#[test]
fn slice_foundation_types_and_reference_only_identity() {
    check_source(FOUNDATION).unwrap();
}

#[test]
fn native_slice_foundation() {
    let directory = Directory::new();
    let binary = directory.build(FOUNDATION, "slice-foundation");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"2\n0\n0\n0\n2\n2\n",
        b"",
    );
}

#[test]
fn native_slice_reference_storage_reborrows_and_fat_value_exchange() {
    let source = include_str!("../fixtures/native/slice_references.vro");
    check_source(source).unwrap();
    let directory = Directory::new();
    let binary = directory.build(source, "slice-references");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"91\n2\n1\n1\n2\n1\n1\n1\n1\n2\n1\n2\n1\n1\n2\n2\n2\n2\n2\n3\n",
        b"",
    );
}

#[test]
fn slice_loans_follow_copies_helpers_and_actual_owner_storage() {
    for view in ["items.view()", "relay(items.view())", "(ref items).view()"] {
        for conflict in ["items.try_push(2)", "let _=items"] {
            let source = format!(
                r#"
fn relay(value:ref Slice[int])->ref Slice[int]{{value}}
fn main()->i64{{
    var items:List[int]=List[_].new()
    items.try_push(1).unwrap()
    let original={view}
    let copied=original
    let _=original
    {conflict}
    let _=copied.len()
    0
}}
"#
            );
            let error = check_source(&source)
                .err()
                .expect("view retains its owner loan");
            assert!(
                matches!(error.code, "B002" | "B003" | "B004"),
                "{source}: {error:?}"
            );
            let start = source.find(conflict).unwrap();
            assert!(
                (start..start + conflict.len()).contains(&error.span.start),
                "must reject owner mutation/destruction, not view formation: {error:?}"
            );
        }
    }
    for (source, code, message) in [
        (
            "fn make()->List[int]{List[_].new()}\nfn main()->i64{let view=make().view();let _=view.len();0}",
            "B003",
            "temporary owner",
        ),
        (
            "fn main()->i64{var n:i64=7;var values:List[ref i64]=List[_].new();values.try_push(ref n).unwrap();let view=values.view();n=9;let _=view.len();0}",
            "B002",
            "live loan",
        ),
    ] {
        let error = check_source(source)
            .err()
            .expect("view retains its actual backing");
        assert_eq!(error.code, code, "{source}: {error:?}");
        assert!(error.message.contains(message), "{source}: {error:?}");
    }
    for declaration in [
        "fn invalid[origin slot,origin data](slot:mut[slot] mut[data] Slice[int])->ref[data] Slice[int]{ref deref deref slot}",
        "struct Holder[origin data]{value:mut[data] Slice[int]}\nfn invalid[origin slot,origin data](slot:mut[slot] Holder[origin data])->ref[data] Slice[int]{ref deref slot.value}",
    ] {
        let error = check_source(&format!("{declaration}\nfn main()->i64{{0}}"))
            .err()
            .expect("child cannot escape actual continuing exclusive storage");
        assert_eq!(error.code, "B003", "{declaration}: {error:?}");
    }
}

fn reject_early_write(source: &str, before: &str, mutation: &str) {
    assert_eq!(source.matches(before).count(), 1);
    let invalid = source.replace(before, &format!("{mutation}\n    {before}"));
    let error = check_source(&invalid)
        .err()
        .expect("the result must protect every eligible backing");
    assert_eq!(error.code, "B002", "{error:?}");
    let start = invalid.find(mutation).unwrap();
    assert!((start..start + mutation.len()).contains(&error.span.start));
}

#[test]
fn shared_slice_results_observe_every_eligible_list_and_slice_population() {
    let source = include_str!("../fixtures/collections/shared_slice_window.vro");
    let directory = Directory::new();
    let binary = directory.build(source, "shared-slice-window");
    expect(&Command::new(binary).output().unwrap(), 0, b"bc", b"");

    // A public result can be a subrange from the List field or the supplied
    // slice. Neither the range nor the selected branch is exported.
    for (before, mutation) in [
        ("(tail[0].key, whole[0].key)", "table.entries.clear()"),
        ("(tail[0].key, whole[0].key)", "other.clear()"),
        ("output.write_all(from_table)?", "first.set(0, b'!')"),
        ("output.write_all(from_table)?", "second.set(0, b'!')"),
        ("output.write_all(from_table)?", "third.set(0, b'!')"),
    ] {
        reject_early_write(source, before, mutation);
    }
}

#[test]
fn a_shared_scalar_slice_keeps_both_list_and_array_suppliers() {
    let source = r#"
fn select[origin a](items: ref[a] List[int], fixed: ref[a] Array[int, 2], use_list: bool) -> ref[a] Slice[int] {
    if use_list { items.view() } else { fixed.view() }
}

fn main() -> Result[void, IoError] {
    var items = List[int].new()
    items.push(17)
    var fixed: Array[int, 2] = [23, 29]
    let from_list = select(items, fixed, true)
    let from_array = select(items, fixed, false)
    print_int(from_list[0])?
    print_int(from_array[1])?
    items.clear()
    fixed[0] = 11
    Ok(())
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "mixed-sequence-suppliers");
    expect(&Command::new(binary).output().unwrap(), 0, b"17\n29\n", b"");
    for mutation in ["items.clear()", "fixed[0] = 11"] {
        reject_early_write(source, "print_int(from_list[0])?", mutation);
    }
}

#[test]
fn a_shared_slice_can_observe_the_current_optional_sequence_field() {
    let source = include_str!("../fixtures/collections/shared_slice_optional.vro");
    let directory = Directory::new();
    let binary = directory.build(source, "optional-sequence-supplier");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"41\n11\n9\n",
        b"",
    );
    for (before, mutation) in [
        ("print_int(view[0])?", "spare[0] = 12"),
        ("print_int(view[1])?", "slot = Slot.Words([21, 25])"),
    ] {
        reject_early_write(source, before, mutation);
    }
}

#[test]
fn a_shared_slice_does_not_outlive_the_readonly_exclusive_slot_it_borrows() {
    let source = include_str!("../fixtures/collections/shared_slice_readonly_slot.vro");
    let directory = Directory::new();
    let binary = directory.build(source, "readonly-exclusive-slice-supplier");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"17\n12\n29\n31\n",
        b"",
    );
    reject_early_write(source, "print_int(answer[0])?", "right[0] = 29");
    reject_early_write(source, "print_int(short[0])?", "left[0] = 9");
    reject_early_write(source, "print_int(answer[1])?", "right[1] = 93");
    reject_early_write(source, "print_int(copied[0])?", "left[0] = 9");

    for (signature, replacement) in [
        ("where origin a: s", "(deref _stored).view()"),
        (
            "where origin a: b, origin b: s",
            "(deref deref _stored).view()",
        ),
    ] {
        let before = format!("{signature} {{\n    good\n");
        assert_eq!(source.matches(&before).count(), 1);
        let invalid = source.replace(&before, &format!("{signature} {{\n    {replacement}\n"));
        let error = check_source(&invalid)
            .err()
            .expect("the slot borrow is too short");
        assert_eq!(error.code, "B003", "{error:?}");
    }
}

#[test]
fn exclusive_slice_descriptors_are_affine_and_storage_is_not_referent_authority() {
    for source in [
        "fn main()->i64{var items:List[int]=List[_].new();let view=items.view_mut();let moved=view;let _=view.len();0}",
        "fn invalid(value:ref mut Slice[int])->void{let child=mut deref deref value}\nfn main()->i64{0}",
        "fn main()->i64{var items:List[int]=List[_].new();let view=items.view_mut();view=items.view_mut();0}",
    ] {
        let error = check_source(source)
            .err()
            .expect("exclusive transfer or shared storage must reject");
        assert!(matches!(error.code, "B001" | "B004"), "{source}: {error:?}");
    }
}

#[test]
fn native_slice_cleanup_and_last_use_do_not_own_elements_or_capture_len_loans() {
    let source = r#"
struct Token{id:i64}
impl Drop for Token{fn drop(self:mut Token)->void{let _=print_i64(self.id)}}
fn relay[T](value:ref T)->ref T{value}
fn length[T:Sized](value:ref Slice[T])->int{value.len()}
fn temporary()->List[Token]{var values:List[Token]=List[_].new();values.try_push(Token{id:81}).unwrap();values}
fn main()->i64{
    var items:List[Token]=List[_].new()
    items.try_push(Token{id:71}).unwrap()
    items.try_push(Token{id:72}).unwrap()
    let count={
        let original=items.view()
        let independent=relay[Slice[Token]](original)
        let _=original
        let _=print_int(independent.len())
        length(independent)
    }
    let _=print_i64(10)
    items.try_push(Token{id:73}).unwrap()
    let _=print_int(count)
    let mutable=items.view_mut()
    let _=print_int(mutable.len())
    let shared=ref deref mutable
    let _=print_int(shared.len())
    let _=print_int(mutable.len())
    items.try_push(Token{id:74}).unwrap()
    let _=print_i64(20)
    let _=items
    let _=print_i64(30)
    let count=temporary().view().len()
    let _=print_int(count)
    let _=print_int(temporary().view().len())
    0
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "slice-cleanup");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"2\n10\n2\n3\n3\n3\n20\n71\n72\n73\n74\n30\n81\n1\n1\n81\n",
        b"",
    );
}

#[test]
fn slices_reject_owned_layouts_for_sized_reason() {
    for declaration in [
        "fn invalid(value:Slice[int])->void{}",
        "fn invalid(value:ref Slice[int])->void{let local=deref value}",
        "fn invalid(value:ref Slice[int])->void{let _=deref value}",
        "fn invalid(value:fnptr(Slice[int])->void)->void{}",
        "fn invalid(value:fnptr()->Slice[int])->void{}",
        "fn invalid[T](value:ref T)->void{let items:ref Slice[T]=loop{}}",
        "type Erased[T:Sized]=void\nfn invalid(value:Erased[Slice[int]])->void{}",
        "struct Container[T]{value:T}\nfn invalid(value:ref Container[Slice[int]])->void{}",
        "fn invalid()->Slice[int]{loop{}}",
        "struct Invalid{value:Slice[int]}",
        "enum Invalid{Value(Slice[int])}",
        "fn invalid()->void{let value:Slice[int]=loop{}}",
        "fn invalid(value:ref List[Slice[int]])->void{}",
        "fn invalid(value:ref Slice[Slice[int]])->void{}",
        "fn owned[T](value:T)->T{value}\nfn invalid(value:ref Slice[int])->void{let _=owned[Slice[int]](loop{})}",
    ] {
        let error = check_source(&format!("{declaration}\nfn main()->i64{{0}}"))
            .err()
            .expect("bare Slice is not a value layout");
        assert_eq!(error.code, "T001", "{declaration}: {error:?}");
        assert!(error.message.contains("Sized"), "{declaration}: {error:?}");
    }
}
