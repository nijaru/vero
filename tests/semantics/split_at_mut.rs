use crate::support::{Directory, expect, trap};
use std::process::Command;
use vero::check_source;

const PREFIX: &str = "fn split['s,T](data:&'s mut Slice[T],mid:int)->(&'s mut Slice[T],&'s mut Slice[T]){data.split_at_mut(mid)};";
const ITEMS: &str =
    "var items:List[int]=list();items.push(1);items.push(2);items.push(3);items.push(4);";

fn rejected(source: &str, code: &str, message: &str) {
    // All intended-invalid programs are checker-only, even on regression.
    let error = check_source(source)
        .err()
        .unwrap_or_else(|| panic!("accepted: {source}"));
    assert_eq!(error.code, code, "{source}\n{error:?}");
    assert!(error.message.contains(message), "{source}\n{error:?}");
}

#[test]
fn native_generic_module_split_tuple_moves_nested_children_and_borrowed_rows() {
    let directory = Directory::new();
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/splits/composition.vro");
    let binary = directory.build_file(&fixture, "split-composition");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n30\n10\n20\n4\n66\n70\n81\n82\n90\n81\n82\n57\n7\n9\n",
        b"",
    );
}

#[test]
fn native_split_empty_endpoints_logical_zsts_and_mixed_alignment() {
    let directory = Directory::new();
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/splits/boundaries.vro");
    let binary = directory.build_file(&fixture, "split-boundaries");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"0\n0\n1\n0\n0\n1\n50\n50\n1\n1\n60\n70\n70\n80\n106\n7\n",
        b"",
    );
}

#[test]
fn native_split_captures_receiver_before_effects_rhs_first_writes_and_cancelled_prefix_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/splits/preparation.vro"),
        "split-preparation",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n10\n30\n50\n2\n3\n30\n50\n4\n71\n5\n",
        b"",
    );
}

#[test]
fn native_invalid_split_positions_trap_before_element_effects_without_unwind() {
    // Lowering's success-edge offset/address ordering is independently checked
    // in backend/mlir/tests.rs. These are well-typed runtime-precondition failures.
    for (name, mid) in [("negative", "-1"), ("large", "3"), ("maximum", "int.MAX")] {
        let source = format!(
            "struct Token{{n:I64}};impl Drop for Token{{fn drop(self:&mut Token)->Unit{{let _=print_i64(self.n)}}}};fn main()->I64{{var xs:List[Token]=list();xs.push(Token{{n:71}});xs.push(Token{{n:72}});let p=xs.view_mut();let _=p.split_at_mut({{let _=print_i64(1);{mid}}});let _=print_i64(2);0}}"
        );
        check_source(&source).unwrap();
        let directory = Directory::new();
        let path = directory.write(&format!("split-{name}.vro"), source);
        let binary = directory.build_file(&path, &format!("split-{name}"));
        let message = trap::message(&path, "p.split_at_mut", "slice bounds invalid");
        expect(
            &Command::new(binary).output().unwrap(),
            70,
            b"1\n",
            message.as_bytes(),
        );
    }
}

#[test]
fn native_empty_split_children_still_bounds_check_zero_sized_elements() {
    for (name, mid, selected) in [("empty-head", 0, "a"), ("empty-tail", 1, "b")] {
        let source = format!(
            "fn main()->I64{{var xs:List[Unit]=list();xs.push(());let (a,b)=xs.view_mut().split_at_mut({mid});let _=print_i64(1);let _={selected}[0];0}}"
        );
        check_source(&source).unwrap();
        let directory = Directory::new();
        let path = directory.write(&format!("{name}.vro"), source);
        let binary = directory.build_file(&path, name);
        let message = trap::message(&path, &format!("{selected}[0]"), "index out of bounds");
        expect(
            &Command::new(binary).output().unwrap(),
            70,
            b"1\n",
            message.as_bytes(),
        );
    }
}

#[test]
fn split_retains_parent_backing_and_affinity_until_last_child_use() {
    for split in ["parent.split_at_mut(2)", "split(&mut *parent,2)"] {
        for conflict in [
            "let _=parent.len()",
            "let _=parent",
            "items.push(5)",
            "let _=items",
        ] {
            let source = format!(
                "{PREFIX}fn main()->I64{{{ITEMS}let parent=items.view_mut();let (a,b)={split};{conflict};let _=a[0]+b[0];0}}"
            );
            rejected(&source, "B002", "live loan");
        }
        check_source(&format!("{PREFIX}fn main()->I64{{{ITEMS}let parent=items.view_mut();let (a,b)={split};let head=&mut a[0];b[0]=9;let _=*head;let (c,d)=a.split_at_mut(1);c[0]=10;d[0]=20;let _=b[0];let _=c[0]+d[0];let _=parent.len();items.push(5);0}}")).unwrap();
    }
    rejected(
        &format!(
            "{PREFIX}fn main()->I64{{{ITEMS}let parent=items.view_mut();let (a,b)=split(parent,2);let _=a[0]+b[0];let _=parent.len();0}}"
        ),
        "B001",
        "moved",
    );
    rejected(
        &format!(
            "fn main()->I64{{{ITEMS}let parent=items.view_mut();let first=&mut parent[0];let second=&mut parent[1];let _=*first+*second;0}}"
        ),
        "B002",
        "live loan",
    );
}

#[test]
fn split_keeps_actual_storage_leases_and_readonly_shells() {
    for body in ["slot.split_at_mut(1)", "split(&mut **slot,1)"] {
        rejected(
            &format!(
                "{PREFIX}fn invalid['slot,'data](slot:&'slot mut &'data mut Slice[int])->(&'data mut Slice[int],&'data mut Slice[int]){{{body}}}"
            ),
            "B003",
            "origin",
        );
    }
    for receiver in ["slot", "*slot", "**shell"] {
        let declaration = if receiver == "**shell" {
            "fn invalid(shell:&&&mut Slice[int])->Unit"
        } else {
            "fn invalid(slot:&&mut Slice[int])->Unit"
        };
        rejected(
            &format!("{declaration}{{let _=({receiver}).split_at_mut(0)}}"),
            "B004",
            "exclusive",
        );
    }
    for through in ["(&mut *slot).split_at_mut(2)", "slot.split_at_mut(2)"] {
        let source = format!(
            "fn main()->I64{{{ITEMS}var spare:List[int]=list();spare.push(9);var slot=items.view_mut();let pointer=&mut slot;let (a,b)={};slot=spare.view_mut();let _=a[0]+b[0];0}}",
            through.replace("slot", "pointer")
        );
        rejected(&source, "B002", "storage");
    }
    // A direct owned descriptor slot has no artificial lease: overwriting its
    // bits cannot retarget the old children.
    check_source(&format!("fn main()->I64{{{ITEMS}var spare:List[int]=list();spare.push(9);var slot=items.view_mut();let (a,b)=slot.split_at_mut(2);slot=spare.view_mut();a[0]=10;b[0]=20;let _=a[0]+b[0];let _=slot.len();0}}")).unwrap();
}

#[test]
fn borrowed_tuple_patterns_preserve_slice_descriptor_leases() {
    check_source("fn lend['slot,'data](packet:&'slot mut (&'data mut Slice[int],Unit))->(&'slot mut Slice[int],&'slot mut Slice[int]){let (slot,())=packet;slot.split_at_mut(1)}").unwrap();
    rejected(
        "fn invalid['slot,'data](packet:&'slot mut (&'data mut Slice[int],Unit))->(&'data mut Slice[int],&'data mut Slice[int]){let (slot,())=packet;slot.split_at_mut(1)}",
        "B003",
        "origin",
    );
    rejected(
        &format!(
            "fn main()->I64{{{ITEMS}var other:List[int]=list();other.push(9);var packet=(items.view_mut(),());let (slot,())=&mut packet;let (a,b)=slot.split_at_mut(2);packet.0=other.view_mut();let _=a[0]+b[0];0}}"
        ),
        "B002",
        "storage",
    );
    rejected(
        &format!(
            "fn main()->I64{{{ITEMS}let p=items.view_mut();let i=0;let j=1;let a=&mut p[i];let b=&mut p[j];let _=*a+*b;0}}"
        ),
        "B002",
        "live loan",
    );
}

#[test]
fn native_split_regions_protect_captured_nested_index_storage_across_call_routes() {
    let setup = "var items:List[List[int]]=list();var a:List[int]=list();a.push(1);var b:List[int]=list();b.push(2);var c:List[int]=list();c.push(3);var d:List[int]=list();d.push(4);items.push(a);items.push(b);items.push(c);items.push(d);";
    for (name, acquire) in [
        ("direct", "let pair=items.view_mut().split_at_mut(2);"),
        (
            "slot",
            "var parent=items.view_mut();let slot=&mut parent;let pair=slot.split_at_mut(2);",
        ),
        ("helper", "let pair=split(items.view_mut(),2);"),
        (
            "pattern",
            "var packet=(items.view_mut(),());let (slot,())=&mut packet;let pair=slot.split_at_mut(2);",
        ),
        (
            "pointer",
            "let f:for[origin a] fnptr(&'a mut Slice[List[int]],int)->(&'a mut Slice[List[int]],&'a mut Slice[List[int]])=split[List[int]];let pair=f(items.view_mut(),2);",
        ),
    ] {
        let before =
            format!("{PREFIX}fn main()->I64{{{setup}{acquire}let left=pair.0;let right=pair.1;");
        let source = format!(
            "{before}let n=left[0][{{let (a,b)=right.split_at_mut(1);a[0].push(9);let _=b.len();0}}];let _=print_int(n);let held=&mut right[0][0];let (a,b)=left.split_at_mut(1);a[0].push(5);b[0].push(6);let _=print_int(*held);let _=print_int(a[0].len()+b[0].len());0}}"
        );
        let directory = Directory::new();
        let binary = directory.build(&source, &format!("split-index-{name}"));
        expect(
            &Command::new(binary).output().unwrap(),
            0,
            b"1\n3\n4\n",
            b"",
        );
        rejected(
            &format!("{before}let _=left[0][{{let _=left.split_at_mut(1);0}}];0}}"),
            "B002",
            "captured indexed storage",
        );
        rejected(
            &format!("{before}let _=left[0][{{items.push(list());0}}];0}}"),
            "B002",
            "captured indexed storage",
        );
    }
}

#[test]
fn native_split_keeps_nested_descriptor_slot_guards_without_confusing_sibling_storage() {
    for route in [
        "items.view_mut().split_at_mut(1)",
        "split(items.view_mut(),1)",
    ] {
        let before = format!(
            "{PREFIX}struct Entry['a]{{v:&'a mut int}};fn main()->I64{{var x=1;var y=2;var z=3;var items:List[Entry]=list();items.push(Entry{{v:&mut x}});items.push(Entry{{v:&mut y}});let (left,right)={route};let h=&mut *left[0].v;"
        );
        let directory = Directory::new();
        let source = format!(
            "{before}right[0].v=&mut z;*h=7;let _=print_int(*h);let _=print_int(*right[0].v);0}}"
        );
        let binary = directory.build(&source, "split-nested-slots");
        expect(&Command::new(binary).output().unwrap(), 0, b"7\n3\n", b"");
        rejected(
            &format!("{before}left[0].v=&mut z;let _=*h;0}}"),
            "B002",
            "borrowed descriptor storage",
        );
        rejected(
            &format!("{before}let _=items;let _=*h;0}}"),
            "B002",
            "live loan",
        );
    }
}

#[test]
fn borrowed_repeated_function_pointer_ports_report_the_existing_boundary() {
    rejected(
        &format!(
            "{PREFIX}struct Row['d]{{key:&'d int}};fn adapt['d](key:&'d int)->Unit{{let f:for[origin s] fnptr(&'s mut Slice[Row['d]],int)->(&'s mut Slice[Row['d]],&'s mut Slice[Row['d]])=split[Row['d]];}}"
        ),
        "T010",
        "indirect writable opaque-family or repeated descriptor slots",
    );
}

#[test]
fn split_prepares_receiver_before_mid_effects_and_cancels_on_exit() {
    check_source(&format!("fn main()->I64{{{ITEMS}let p=items.view_mut();let (a,b)=p.split_at_mut(p.len()/2);a[0]=1;b[0]=2;0}}")).unwrap();
    rejected(
        &format!(
            "fn main()->I64{{{ITEMS}let p=items.view_mut();let _=p.split_at_mut({{items.push(5);2}});0}}"
        ),
        "B002",
        "pending call",
    );
    rejected(
        &format!(
            "fn main()->I64{{{ITEMS}let p=items.view_mut();let _=p.split_at_mut({{p[0]=5;2}});0}}"
        ),
        "B002",
        "pending call",
    );
    check_source(&format!("fn main()->I64{{{ITEMS}let p=items.view_mut();let count=loop{{let _=p.split_at_mut({{break 2}});}};items.push(count);0}}")).unwrap();
}
