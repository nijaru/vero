use crate::{
    rejected_at,
    support::{Directory, expect},
};
use std::process::Command;
use vero::check_source;

const ITEMS: &str =
    "var values:List[int]=List[_].new();values.try_push(10).unwrap();values.try_push(20).unwrap();";

#[test]
fn native_lookup_bounds_source_methods_and_closed_function_values() {
    let directory = Directory::new();
    let binary = directory.build(
        "fn present[T](data:ref Slice[T],index:int)->int{match data.get(index){Some(_)=>{1},.None=>{0}}};fn main()->i64{var values:List[int]=List[_].new();values.try_push(10).unwrap();values.try_push(20).unwrap();let shared=values.view();let _=print_int(present(shared,-1));let _=print_int(present(shared,int.MAX));let _=print_int(present(shared,2));let _=print_int(present(shared,0));let _=match Slice[int].get(shared,1){Some(value)=>{print_int(deref value)},.None=>{return 91}};let exclusive=values.view_mut();let _=match exclusive.get_mut(0){Some(value)=>{deref value=11},.None=>{return 92}};let get:for[origin s]fnptr(mut[s] Slice[int],int)->Option[mut[s] int]=Slice[int].get_mut;let _=match get(mut deref exclusive,1){Some(value)=>{deref value=22},.None=>{return 93}};let _=print_int(values[0]+values[1]);var empty:List[never]=List[_].new();let _=print_int(present(empty.view(),0));var units:List[void]=List[_].new();units.try_push(()).unwrap();let _=print_int(present(units.view(),0));let _=print_int(present(units.view(),1));0}",
        "slice-lookup",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"0\n0\n0\n1\n20\n33\n0\n1\n0\n",
        b"",
    );
}

const GENERIC_WINDOW: &str = r#"
fn window[origin a, T](data: ref[a] Slice[T], start: int, end: int)
    -> Result[ref[a] Slice[T], SliceError] {
    let cut: fnptr(ref[a] Slice[T], int, int) -> Result[ref[a] Slice[T], SliceError] = Slice[T].try_slice
    cut(data, start, end)
}
fn checked_window[origin a, T](data: ref[a] Slice[T], start: int, end: int) -> ref[a] Slice[T] {
    let cut: fnptr(ref[a] Slice[T], int, int) -> ref[a] Slice[T] = Slice[T].slice
    cut(data, start, end)
}
"#;

#[test]
fn native_generic_window_and_indirect_lookup_preserve_the_backing_loan() {
    let source = format!(
        "{GENERIC_WINDOW}{}",
        r#"
struct Row { id: i64, contents: Bytes }
impl Drop for Row {
    fn drop(self: mut Row) { let _ = print_i64(self.id) }
}
fn element[origin a, T](data: ref[a] Slice[T], index: int) -> Option[ref[a] T] {
    let get: fnptr(ref[a] Slice[T], int) -> Option[ref[a] T] = Slice[T].get
    get(data, index)
}
fn main() -> Result[i64, SliceError] {
    var rows: List[Row] = List[_].new()
    rows.try_push(Row {id: 7, contents: Bytes.new()}).unwrap()
    rows.try_push(Row {id: 9, contents: Bytes.new()}).unwrap()
    let row = {
        let local = rows.view()
        let tail = window(local, 1, 2)?
        let tail = checked_window(tail, 0, 1)
        match element(tail, 0) { Some(value) => value, .None => { return Ok(1) } }
    }
    assert(row.id == 9)
    assert(rows.view().try_slice(2, 2)?.len() == 0)
    assert(rows.view().slice(start: 2, end: 2).len() == 0)
    for_bounds(rows.view())?
    var units: List[void] = List[_].new()
    units.try_push(()).unwrap()
    units.try_push(()).unwrap()
    assert(window(units.view(), 1, 2)?.len() == 1)
    let never: List[never] = List[_].new()
    assert(window(never.view(), 0, 0)?.len() == 0)
    let rejected = window(rows.view(), -1, 0)
    match rejected {
        Err(SliceError.Bounds) => { rows.try_push(Row {id: 11, contents: Bytes.new()}).unwrap() },
        _ => { return Ok(2) },
    }
    Ok(0)
}
fn for_bounds[T](data: ref Slice[T]) -> Result[void, SliceError] {
    match window(data, -1, 0) { Err(SliceError.Bounds) => {}, _ => { assert(false) } }
    match window(data, 2, 1) { Err(SliceError.Bounds) => {}, _ => { assert(false) } }
    match window(data, 0, int.MAX) { Err(SliceError.Bounds) => {}, _ => { assert(false) } }
    Ok(())
}
"#,
    );
    let directory = Directory::new();
    let binary = directory.build(&source, "generic-slice-window");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n11\n",
        b"",
    );
}

#[test]
fn native_trapping_window_uses_end_exclusive_bounds() {
    let directory = Directory::new();
    let binary = directory.build(
        &format!("{GENERIC_WINDOW}fn main()->i64{{{ITEMS} let tail=checked_window(values,0,3); i64.from(tail.len())}}"),
        "trapping-slice-window",
    );
    let output = Command::new(binary).output().unwrap();
    assert_eq!(output.status.code(), Some(70), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).starts_with("vero trap: slice bounds invalid"));
}

#[test]
fn generic_window_cannot_outlive_backing_storage() {
    let growth = "values.try_push(30)";
    rejected_at(
        &format!(
            "{GENERIC_WINDOW}fn main()->Result[i64,SliceError] {{ {ITEMS}let tail=window(values.view(),1,2)?;{growth};assert(tail[0]==20);Ok(0)}}"
        ),
        "B002",
        "live loan",
        growth,
    );
    rejected_at(
        &format!(
            "{GENERIC_WINDOW}fn main()->i64 {{{ITEMS}let tail=checked_window(values,1,2);{growth};assert(tail[0]==20);0}}"
        ),
        "B002",
        "live loan",
        growth,
    );
    let bind = "let tail=fresh().view().try_slice(0,0)?";
    rejected_at(
        &format!(
            "fn fresh()->List[int]{{List[_].new()}};fn main()->Result[i64,SliceError] {{ {bind};assert(tail.len()==0);Ok(0)}}"
        ),
        "B003",
        "temporary",
        bind,
    );
    rejected_at(
        "fn invalid[origin slot,origin data,T](data:mut[slot] mut[data] Slice[T])->Result[ref[data] Slice[T],SliceError] {data.try_slice(0,0)}",
        "B003",
        "origin",
        "data.try_slice(0,0)",
    );
}

#[test]
fn list_lookup_composes_without_an_explicit_view() {
    let source = r#"
struct Row { id: i64, contents: Bytes }
impl Drop for Row {
    fn drop(self: mut Row) { let _ = print_i64(self.id) }
}
fn main() -> i64 {
    var rows: List[Row] = List[_].new()
    match rows.get(0) { .None => {}, Some(_) => { return 1 } }
    rows.try_push(Row { id: 7, contents: Bytes.new() }).unwrap()
    match List[Row].get(ref rows, -1) { .None => {}, Some(_) => { return 2 } }
    let set = rows.get_mut(0)
    match set {
        Some(row) => { row.contents.push(b'A').unwrap() },
        .None => { return 3 },
    }
    match rows.get(0) {
        Some(row) => { assert(row.contents.at(0) == b'A') },
        .None => { return 4 },
    }
    match rows.get_mut(int.MAX) {
        .None => { rows.try_push(Row { id: 8, contents: Bytes.new() }).unwrap() },
        Some(_) => { return 5 },
    }
    0
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "list-lookup");
    expect(&Command::new(binary).output().unwrap(), 0, b"7\n8\n", b"");

    let conflict = "rows.try_push(Row { id: 9, contents: Bytes.new() }).unwrap()";
    let invalid = source.replace("match set {", &format!("{conflict}\n    match set {{"));
    rejected_at(&invalid, "B002", "live loan", conflict);
}

#[test]
fn list_lookup_method_value_keeps_element_type_and_borrows_per_call() {
    let source = r#"
fn main() -> i64 {
    var rows: List[int] = List[_].new()
    rows.try_push(4).unwrap()
    let find = List.get_mut
    match find(mut rows, 0) {
        Some(row) => { deref row = 5 },
        .None => { return 1 },
    }
    let find_explicit = List[int].get_mut
    match find_explicit(mut rows, 1) {
        .None => { rows.try_push(6).unwrap() },
        Some(_) => { return 2 },
    }
    let _ = print_int(rows[0] + rows[1])
    0
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "list-lookup-method-value");
    expect(&Command::new(binary).output().unwrap(), 0, b"11\n", b"");

    rejected_at(
        "fn main()->i64{let find=List.get_mut;0}",
        "T001",
        "cannot infer this type argument; write it explicitly",
        "List",
    );
}

#[test]
fn lookup_some_retains_backing_but_none_selection_does_not() {
    for conflict in ["values.try_push(30)", "let _=values", "let _=parent.len()"] {
        let source = format!(
            "fn main()->i64{{{ITEMS}let parent=values.view_mut();let found=parent.get_mut(0);{conflict};let _=match found{{Some(value)=>{{deref value}},.None=>{{0}}}};0}}"
        );
        rejected_at(&source, "B002", "live loan", conflict);
    }
    check_source(&format!(
        "fn main()->i64{{{ITEMS}let found=values.view_mut().get_mut(3);let _=match found{{.None=>{{values.try_push(30).unwrap();0}},Some(value)=>{{deref value}}}};0}}"
    ))
    .unwrap();
}

#[test]
fn lookup_requires_exclusive_referent_capability_and_trusted_defining_module() {
    rejected_at(
        &format!(
            "fn main()->i64{{{ITEMS}let parent=values.view_mut();let shell=ref parent;let _=shell.get_mut(0);0}}"
        ),
        "B004",
        "exclusive mut reference",
        "shell.get_mut(0)",
    );
    rejected_at(
        "fn invalid(data:ref Slice[int])->Result[ref Slice[int],SliceError]{data._slice_try_slice(0,0)}",
        "N002",
        "unknown method _slice_try_slice",
        "data._slice_try_slice(0,0)",
    );
    rejected_at(
        "fn invalid(data:ref Slice[int])->ref Slice[int]{data._slice_elements(0,0)}",
        "N002",
        "unknown method _slice_elements",
        "data._slice_elements(0,0)",
    );
    for sequence in ["Slice", "List"] {
        let implementation =
            format!("impl[T] {sequence}[T]{{fn invented(self:ref {sequence}[T])->int{{0}}}}");
        rejected_at(
            &format!("{implementation};fn main()->i64{{0}}"),
            "T001",
            "nominal",
            &implementation,
        );
    }
}

#[test]
fn lookup_preserves_real_descriptor_storage_leases() {
    rejected_at(
        "fn invalid[origin slot,origin data](slot:mut[slot] mut[data] Slice[int])->Option[mut[data] int]{slot.get_mut(0)}",
        "B003",
        "origin",
        "slot.get_mut(0)",
    );
    rejected_at(
        &format!(
            "fn main()->i64{{{ITEMS}var spare:List[int]=List[_].new();spare.try_push(9).unwrap();var slot=values.view_mut();let pointer=mut slot;let found=pointer.get_mut(0);slot=spare.view_mut();let _=match found{{Some(n)=>{{deref n}},.None=>{{0}}}};0}}"
        ),
        "B002",
        "storage",
        "slot=spare.view_mut()",
    );
}

#[test]
fn native_lookup_freezes_receiver_and_cancels_without_consuming_elements() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/lookup/preparation.vro"),
        "lookup-preparation",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n11\n50\n11\n51\n4\n71\n3\n0\n5\n81\n82\n",
        b"",
    );
}

#[test]
fn native_borrowing_referent_exchange_keeps_long_results_separate_from_current_slot() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/lookup/cell-exchange.vro"),
        "cell-exchange",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"366\n", b"");
    rejected_at(
        "struct Cell[origin key]{key:ref[key] int,value:int};fn invalid[origin slot,origin data,origin key](slot:mut[slot] mut[data] Cell[origin key])->mut[data] Cell[origin key]{mut deref deref slot}",
        "B003",
        "origin",
        "mut deref deref slot",
    );
}

#[test]
fn native_cursor_supports_affine_drop_borrowed_rows_zsts_empty_never_and_tuple_elements() {
    let directory = Directory::new();
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/lookup/cursor-elements.vro");
    let expected = b"333\n33\n163\n81\n82\n83\n50\n50\n1\n50\n50\n50\n0\n33\n";
    let binary = directory.build_file(&source, "cursor-elements");
    expect(&Command::new(binary).output().unwrap(), 0, expected, b"");

    // The standard trait cursor must agree with the independent inherent
    // cursor, including nested descriptors and zero-sized Drop owners.
    let original = std::fs::read_to_string(source).unwrap();
    let mut standard = original.replace(
        "import \"cursor.vro\" as lending",
        "import std.iter\nimport iter.Iterator",
    );
    for name in ["rows", "tokens", "empty", "pairs"] {
        let updated = standard.replace(
            &format!("lending.Cursor {{ remaining: Some({name}.view_mut()) }}"),
            &format!("iter.IntoIterator.into_iter({name}.view_mut())"),
        );
        assert_ne!(updated, standard);
        standard = updated;
    }
    let binary = directory.build(&standard, "std-cursor-elements");
    expect(&Command::new(binary).output().unwrap(), 0, expected, b"");
}

#[test]
fn native_imported_generic_cursor_retains_two_items_across_calls_and_exhausts() {
    let directory = Directory::new();
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/lookup/cursor-use.vro");
    let binary = directory.build_file(&source, "generic-cursor");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"33\n30\n103\n",
        b"",
    );
}
