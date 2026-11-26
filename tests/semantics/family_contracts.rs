use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

const PAIR: &str = "struct Pair[T] { left: T, right: T }\n";

#[test]
fn changing_suppliers_return_ready_peers_through_a_generic_relay() {
    let source = r#"
struct Pair[T] { left: T, right: T }

fn relay[T](left: T, right: T, first: bool) -> Pair[T] {
    permute(left, right, first)
}

fn permute[T](left: T, right: T, first: bool) -> Pair[T] {
    if first {
        Pair[T] { left: left, right: right }
    } else {
        Pair[T] { left: right, right: left }
    }
}

fn run(first: bool) -> i64 {
    var n = 1
    var m = 2
    let pair = relay(mut n, mut m, first)
    let child = mut deref pair.left
    deref child = 7
    deref pair.right = 9
    let _ = print_i64(deref child)
    let _ = print_i64(n)
    let _ = print_i64(m)
    0
}

fn main() -> i64 { let _ = run(true); run(false) }
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "family-permutation");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n7\n9\n7\n9\n7\n",
        b"",
    );
    let bad = source.replace("deref pair.right = 9", "deref pair.left = 9");
    let error = check_source(&bad)
        .err()
        .expect("a fresh child still suspends its own parent");
    assert_eq!(error.code, "B002", "{error:?}");
    assert!(bad[error.span.start..error.span.end].contains("pair.left"));
}

#[test]
fn compatible_suppliers_not_private_layout_control_retention_and_guards() {
    for fields in ["left: left, right: right", "left: right, right: left"] {
        let header = format!(
            "{PAIR}fn pack[T](left: T, right: T) -> Pair[T] {{ Pair[T] {{ {fields} }} }}\n"
        );
        let source = format!(
            "{header}{}",
            r#"
fn main() -> i64 {
    var n = 1
    var m = 2
    let Pair { left: left, right: right } = move pack(mut n, mut m)
    let _ = move right
    m = 7
    deref left = 9
    0
}
"#
        );
        let error = check_source(&source)
            .err()
            .expect("either output may retain either supplier");
        assert_eq!(error.code, "B002", "{error:?}");
        assert_eq!(&source[error.span.start..error.span.end], "m");

        let guarded = format!(
            "{header}{}",
            r#"
fn main() -> i64 {
    var n = 1
    var m = 2
    let kept = {
        var slot = mut m
        let holder = mut slot
        let guarded = mut deref deref holder
        let Pair { left: left, right: right } = move pack(mut n, guarded)
        let _ = move right
        left
    }
    deref kept = 9
    0
}
"#
        );
        let error = check_source(&guarded)
            .err()
            .expect("all possible supplier storage guards survive");
        assert_eq!(error.code, "B003", "{error:?}");
        assert_eq!(&guarded[error.span.start..error.span.end], "left");
    }
}

#[test]
fn distinct_formal_parameters_do_not_merge_when_closed_types_match() {
    check_source(
        r#"
struct Pair[T,U] { left: T, right: U }
fn pack[T,U](left: T, right: U) -> Pair[T,U] {
    Pair[T,U] { left: left, right: right }
}

fn main() -> i64 {
    var n = 1
    var m = 2
    let Pair { left: left, right: right } = move pack(mut n, mut m)
    let _ = move right
    m = 7
    deref left = 9
    0
}
"#,
    )
    .expect("same physical reference type does not identify T and U suppliers");
}

#[test]
fn readonly_copy_suppliers_do_not_restore_embedded_exclusive_access() {
    let source = r#"
struct Cell[origin a] { ptr: mut[a] i64 }
@derive(Copy)
struct View[origin a] { cell: ref[a] Cell[origin a] }
fn copied[T: Copy](value: ref T) -> T { deref value }

fn main() -> i64 {
    var n = 1
    let cell = Cell { ptr: mut n }
    let view = View { cell: ref cell }
    let result = copied(ref view)
    let _ = print_i64(deref result.cell.ptr)
    0
}
"#;
    check_source(source).expect("Copy extraction retains readonly paths");
    let bad = source.replace(
        "let _ = print_i64(deref result.cell.ptr)",
        "deref result.cell.ptr = 9",
    );
    let error = check_source(&bad)
        .err()
        .expect("a shared path cannot regain exclusive access");
    assert_eq!(error.code, "B004", "{error:?}");
    assert!(bad[error.span.start..error.span.end].contains("result.cell.ptr"));
}

#[test]
fn reference_to_a_family_qualifies_nested_peers_but_keeps_fresh_slot_guards() {
    let source = r#"
struct Refs[origin a] { left: mut[a] i64, right: mut[a] i64 }
fn lend[T](value: mut T) -> mut T { value }

fn main() -> i64 {
    var n = 1
    var m = 2
    var refs = Refs { left: mut n, right: mut m }
    let held = lend(mut refs)
    let child = mut deref held.left
    deref held.right = 9
    deref child = 7
    let _ = print_i64(deref child)
    let _ = print_i64(n)
    let _ = print_i64(m)
    0
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "family-lending");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n7\n9\n",
        b"",
    );
    let bad = source
        .replace("var m = 2", "var m = 2\n    var spare = 0")
        .replace(
            "deref held.right = 9",
            "let _ = replace(mut held.left, mut spare)",
        );
    let error = check_source(&bad)
        .err()
        .expect("fresh child protects its borrowed descriptor slot");
    assert_eq!(error.code, "B002", "{error:?}");
    assert!(bad[error.span.start..error.span.end].contains("held.left"));
}
