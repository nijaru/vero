use crate::{
    rejected_at,
    support::{Directory, expect, trap},
};
use std::process::Command;
use vero::check_source;

const PREFIX: &str = "fn split[origin s,T](data:mut[s] Slice[T],mid:int)->(mut[s] Slice[T],mut[s] Slice[T]){data.split_at_mut(mid)};";
const ITEMS: &str = "var items:List[int]=List[_].new();items.try_push(1).unwrap();items.try_push(2).unwrap();items.try_push(3).unwrap();items.try_push(4).unwrap();";

#[test]
fn checked_element_pair_preserves_argument_order_and_reuses_the_slice() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
fn main() {
    var data = [10, 20, 30]
    let slice = data.view_mut()
    let .None = slice.get_pair_mut(1, 1) else { assert(false); return }
    let .None = slice.get_pair_mut(int.MIN, 2) else { assert(false); return }
    let .None = slice.get_pair_mut(2, int.MAX) else { assert(false); return }
    let .None = slice.get_pair_mut(0, -1) else { assert(false); return }
    let .None = slice.get_pair_mut(3, 0) else { assert(false); return }
    let .None = slice.get_pair_mut(0, 3) else { assert(false); return }
    let (first, second) = slice.get_pair_mut(2, 0).unwrap()
    assert(deref first == 30 and deref second == 10)
    deref first = 31
    deref second = 11
    let (first, second) = slice.get_pair_mut(0, 2).unwrap()
    assert(deref first == 11 and deref second == 31)
    deref first = 12
    deref second = 32
    assert(slice[0] == 12 and slice[1] == 20 and slice[2] == 32)

    var empty: Array[int, 0] = []
    let .None = empty.view_mut().get_pair_mut(0, 1) else { assert(false); return }
    var zst = List[void].new()
    zst.push(())
    zst.push(())
    let (first, second) = zst.view_mut().get_pair_mut(0, 1).unwrap()
    deref first = ()
    deref second = ()
    assert(zst.len() == 2)
}
"#,
        "checked-element-pair",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn either_surviving_pair_loan_protects_the_slice() {
    for (child, slot) in [("first", "items[2]"), ("second", "items[0]")] {
        let source = format!(
            "fn main() {{{ITEMS}let (first,second)=items.view_mut().get_pair_mut(2,0).unwrap();{slot}=9;deref {child}=8;}}"
        );
        let error = check_source(&source).err().expect("a child is still live");
        assert_eq!(error.code, "B002", "{error:?}");
        assert_eq!(&source[error.span.start..error.span.end], slot);
    }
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
            "struct Token{{n:i64}};impl Drop for Token{{fn drop(self:mut Token)->void{{let _=print_i64(self.n)}}}};fn main()->i64{{var xs:List[Token]=List[_].new();xs.try_push(Token{{n:71}}).unwrap();xs.try_push(Token{{n:72}}).unwrap();let p=xs.view_mut();let _=p.split_at_mut({{let _=print_i64(1);{mid}}});let _=print_i64(2);0}}"
        );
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
            "fn main()->i64{{var xs:List[void]=List[_].new();xs.try_push(()).unwrap();let (a,b)=xs.view_mut().split_at_mut({mid});let _=print_i64(1);let _={selected}[0];0}}"
        );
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
    for split in ["parent.split_at_mut(2)", "split(mut deref parent,2)"] {
        for conflict in [
            "let _=parent.len()",
            "let _=parent",
            "items.try_push(5)",
            "let _=items",
        ] {
            let source = format!(
                "{PREFIX}fn main()->i64{{{ITEMS}let parent=items.view_mut();let (a,b)={split};{conflict};let _=a[0]+b[0];0}}"
            );
            rejected_at(&source, "B002", "live loan", conflict);
        }
        check_source(&format!("{PREFIX}fn main()->i64{{{ITEMS}let parent=items.view_mut();let (a,b)={split};let head=mut a[0];b[0]=9;let _=deref head;let (c,d)=a.split_at_mut(1);c[0]=10;d[0]=20;let _=b[0];let _=c[0]+d[0];let _=parent.len();items.try_push(5).unwrap();0}}")).unwrap();
    }
    rejected_at(
        &format!(
            "{PREFIX}fn main()->i64{{{ITEMS}let parent=items.view_mut();let (a,b)=split(move parent,2);let _=a[0]+b[0];let _=parent.len();0}}"
        ),
        "B001",
        "moved",
        "let _=parent.len()",
    );
    // Unlike split children, two ordinary indexed borrows have no joint-access
    // proof: the caller can supply equal indices, regardless of their names.
    rejected_at(
        "fn pair(s:mut Slice[int],i:int,j:int)->void{let first=mut s[i];let second=mut s[j];let _=deref first+deref second;()}",
        "B002",
        "live loan",
        "let second=mut s[j]",
    );
}

#[test]
fn split_keeps_actual_storage_leases_and_readonly_shells() {
    for body in ["slot.split_at_mut(1)", "split(mut deref deref slot,1)"] {
        rejected_at(
            &format!(
                "{PREFIX}fn invalid[origin slot,origin data](slot:mut[slot] mut[data] Slice[int])->(mut[data] Slice[int],mut[data] Slice[int]){{{body}}}"
            ),
            "B003",
            "origin",
            body,
        );
    }
    for receiver in ["slot", "deref slot", "deref deref shell"] {
        let declaration = if receiver == "deref deref shell" {
            "fn invalid(shell:ref ref mut Slice[int])->void"
        } else {
            "fn invalid(slot:ref mut Slice[int])->void"
        };
        rejected_at(
            &format!("{declaration}{{let _=({receiver}).split_at_mut(0)}}"),
            "B004",
            "exclusive",
            &format!("({receiver}).split_at_mut(0)"),
        );
    }
    for through in ["(mut deref slot).split_at_mut(2)", "slot.split_at_mut(2)"] {
        let source = format!(
            "fn main()->i64{{{ITEMS}var spare:List[int]=List[_].new();spare.try_push(9).unwrap();var slot=items.view_mut();let pointer=mut slot;let (a,b)={};slot=spare.view_mut();let _=a[0]+b[0];0}}",
            through.replace("slot", "pointer")
        );
        rejected_at(&source, "B002", "storage", "slot=spare.view_mut()");
    }
    // A direct owned descriptor slot has no artificial lease: overwriting its
    // bits cannot retarget the old children.
    check_source(&format!("fn main()->i64{{{ITEMS}var spare:List[int]=List[_].new();spare.try_push(9).unwrap();var slot=items.view_mut();let (a,b)=slot.split_at_mut(2);slot=spare.view_mut();a[0]=10;b[0]=20;let _=a[0]+b[0];let _=slot.len();0}}")).unwrap();
}

#[test]
fn borrowed_tuple_patterns_preserve_slice_descriptor_leases() {
    check_source("fn lend[origin slot,origin data](packet:mut[slot] (mut[data] Slice[int],void))->(mut[slot] Slice[int],mut[slot] Slice[int]){let (slot,())=packet;slot.split_at_mut(1)}").unwrap();
    rejected_at(
        "fn invalid[origin slot,origin data](packet:mut[slot] (mut[data] Slice[int],void))->(mut[data] Slice[int],mut[data] Slice[int]){let (slot,())=packet;slot.split_at_mut(1)}",
        "B003",
        "origin",
        "slot.split_at_mut(1)",
    );
    rejected_at(
        &format!(
            "fn main()->i64{{{ITEMS}var other:List[int]=List[_].new();other.try_push(9).unwrap();var packet=(items.view_mut(),());let (slot,())=mut packet;let (a,b)=slot.split_at_mut(2);packet.0=other.view_mut();let _=a[0]+b[0];0}}"
        ),
        "B002",
        "storage",
        "packet.0=other.view_mut()",
    );
}

#[test]
fn native_split_regions_protect_captured_nested_index_storage_across_call_routes() {
    let setup = "var items:List[List[int]]=List[_].new();var a:List[int]=List[_].new();a.try_push(1).unwrap();var b:List[int]=List[_].new();b.try_push(2).unwrap();var c:List[int]=List[_].new();c.try_push(3).unwrap();var d:List[int]=List[_].new();d.try_push(4).unwrap();items.try_push(a).unwrap();items.try_push(b).unwrap();items.try_push(c).unwrap();items.try_push(d).unwrap();";
    for (name, acquire) in [
        ("direct", "let pair=items.view_mut().split_at_mut(2);"),
        (
            "slot",
            "var parent=items.view_mut();let slot=mut parent;let pair=slot.split_at_mut(2);",
        ),
        ("helper", "let pair=split(items.view_mut(),2);"),
        (
            "pattern",
            "var packet=(items.view_mut(),());let (slot,())=mut packet;let pair=slot.split_at_mut(2);",
        ),
        (
            "pointer",
            "let f:for[origin a] fnptr(mut[a] Slice[List[int]],int)->(mut[a] Slice[List[int]],mut[a] Slice[List[int]])=split[List[int]];let pair=f(items.view_mut(),2);",
        ),
    ] {
        let before =
            format!("{PREFIX}fn main()->i64{{{setup}{acquire}let left=pair.0;let right=pair.1;");
        let source = format!(
            "{before}let n=left[0][{{let (a,b)=right.split_at_mut(1);a[0].try_push(9).unwrap();let _=b.len();0}}];let _=print_int(n);let held=mut right[0][0];let (a,b)=left.split_at_mut(1);a[0].try_push(5).unwrap();b[0].try_push(6).unwrap();let _=print_int(deref held);let _=print_int(a[0].len()+b[0].len());0}}"
        );
        let directory = Directory::new();
        let binary = directory.build(&source, &format!("split-index-{name}"));
        expect(
            &Command::new(binary).output().unwrap(),
            0,
            b"1\n3\n4\n",
            b"",
        );
        rejected_at(
            &format!("{before}let _=left[0][{{let _=left.split_at_mut(1);0}}];0}}"),
            "B002",
            "captured indexed storage",
            "left.split_at_mut(1)",
        );
        let conflict =
            format!("{before}let _=left[0][{{items.try_push(List[_].new()).unwrap();0}}];0}}");
        let error = check_source(&conflict)
            .err()
            .expect("captured list storage");
        let start = conflict.rfind("items.try_push").unwrap();
        assert_eq!(error.code, "B002", "{error:?}");
        assert!(
            error.message.contains("captured indexed storage"),
            "{error:?}"
        );
        assert_eq!(
            error.span.start..error.span.end,
            start..start + "items.try_push".len()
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
            "{PREFIX}struct Entry[origin a]{{v:mut[a] int}};fn main()->i64{{var x=1;var y=2;var z=3;var items:List[Entry]=List[_].new();items.try_push(Entry{{v:mut x}}).unwrap();items.try_push(Entry{{v:mut y}}).unwrap();let (left,right)={route};let h=mut deref left[0].v;"
        );
        let directory = Directory::new();
        let source = format!(
            "{before}right[0].v=mut z;deref h=7;let _=print_int(deref h);let _=print_int(deref right[0].v);0}}"
        );
        let binary = directory.build(&source, "split-nested-slots");
        expect(&Command::new(binary).output().unwrap(), 0, b"7\n3\n", b"");
        rejected_at(
            &format!("{before}left[0].v=mut z;let _=deref h;0}}"),
            "B002",
            "borrowed descriptor storage",
            "left[0].v=mut z",
        );
        rejected_at(
            &format!("{before}let _=items;let _=deref h;0}}"),
            "B002",
            "live loan",
            "let _=items",
        );
    }
}

#[test]
fn split_prepares_receiver_before_mid_effects_and_cancels_on_exit() {
    check_source(&format!("fn main()->i64{{{ITEMS}let p=items.view_mut();let (a,b)=p.split_at_mut(p.len()/2);a[0]=1;b[0]=2;0}}")).unwrap();
    rejected_at(
        &format!(
            "fn main()->i64{{{ITEMS}let p=items.view_mut();let _=p.split_at_mut({{items.try_push(5).unwrap();2}});0}}"
        ),
        "B002",
        "pending call",
        "items.try_push(5)",
    );
    rejected_at(
        &format!(
            "fn main()->i64{{{ITEMS}let p=items.view_mut();let _=p.split_at_mut({{p[0]=5;2}});0}}"
        ),
        "B002",
        "pending call",
        "p[0]=5",
    );
    check_source(&format!("fn main()->i64{{{ITEMS}let p=items.view_mut();let count=loop{{let _=p.split_at_mut({{break 2}});}};items.try_push(count).unwrap();0}}")).unwrap();
}
