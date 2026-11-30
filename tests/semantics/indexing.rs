use crate::support::{Directory, expect, trap};
use std::process::Command;
use vero::check_source;

#[test]
fn native_checked_indexing_preserves_current_metadata_effects_and_cleanup() {
    let source = include_str!("../fixtures/collections/checked_indexing.vro");
    let directory = Directory::new();
    let binary = directory.build(source, "checked-indexing");
    expect(&Command::new(binary).output().unwrap(), 0,
        b"20\n20\n20\n20\n20\n20\n20\n20\n40\n6\n9\n12\n8\n16\n17\n23\n71\n23\n72\n1\n2\n3\n1\n81\n82\n91\n91\n14\n63\n15\n91\n91\n2\n2\n42\n6\n15\n", b"");
}

fn reject(source: &str, code: &str, operation: &str) {
    let error = check_source(source)
        .err()
        .unwrap_or_else(|| panic!("accepted {source}"));
    assert_eq!(error.code, code, "{source}\n{error:?}");
    assert_eq!(
        &source[error.span.start..error.span.end],
        operation,
        "{source}\n{error:?}"
    );
}

#[test]
fn metadata_refresh_protects_new_owners_without_retargeting_old_children() {
    let setup = "var first:List[int]=List[_].new();first.try_push(10).unwrap();var second:List[int]=List[_].new();second.try_push(20).unwrap();var v=first.view();";
    for (tail, operation) in [
        (
            "let held=ref v[{v=second.view();0}];second.try_push(30).unwrap();deref held",
            "second.try_push",
        ),
        (
            "let held=ref (deref v)[{v=second.view();0}];second.try_push(30).unwrap();deref held",
            "second.try_push",
        ),
        (
            "let old=ref v[0];v=second.view();first.try_push(30).unwrap();deref old",
            "first.try_push",
        ),
        (
            "var i=0;while i<2{let held=ref v[{v=second.view();0}];second.try_push(30).unwrap();let _=print_int(deref held);i=i+1};0",
            "second.try_push",
        ),
    ] {
        reject(
            &format!("fn probe()->int{{{setup}{tail}}}"),
            "B002",
            operation,
        );
    }
    reject(
        "fn probe()->int{var xs:List[int]=List[_].new();xs.try_push(1).unwrap();xs.view()[{xs.try_push(2).unwrap();0}]}",
        "B002",
        "xs.try_push",
    );
    reject(
        "fn probe()->int{var xs:List[int]=List[_].new();xs.try_push(1).unwrap();xs[{let _=xs;0}]}",
        "B001",
        "xs[{let _=xs;0}]",
    );
    reject(
        "fn element[origin a,T](s:ref[a] Slice[T])->ref[a] T{ref s[0]};fn probe()->int{var n=7;var xs:List[ref int]=List[_].new();xs.try_push(ref n).unwrap();let held=element(xs.view());n=9;deref deref held}",
        "B002",
        "n",
    );
}

#[test]
fn index_metadata_reads_keep_current_slot_loans_live_during_effects() {
    let setup = "var first:List[int]=List[_].new();first.try_push(10).unwrap();var second:List[int]=List[_].new();second.try_push(20).unwrap();var v=first.view();";
    for (tail, operation) in [
        (
            "let held=ref v[{first.try_push(30).unwrap();0}];deref held",
            "first.try_push",
        ),
        ("v[{first.try_push(30).unwrap();0}]", "first.try_push"),
        (
            "let held=ref v[{first=List[_].new();0}];deref held",
            "first",
        ),
    ] {
        reject(
            &format!("fn probe()->int{{{setup}{tail}}}"),
            "B002",
            operation,
        );
    }
    // Capturing a slot is not capturing its old value. A guaranteed replacement
    // may end the old view before any delayed metadata read.
    check_source(&format!(
        "fn probe()->int{{{setup}let held=ref v[{{first=List[_].new();v=second.view();0}}];deref held}}"
    ))
    .unwrap();
    for (source, operation) in [
        (
            "struct Holder[origin a]{view:ref[a] Slice[int]};fn probe()->int{var first:List[int]=List[_].new();first.try_push(10).unwrap();let holder=Holder{view:first.view()};holder.view[{first.try_push(30).unwrap();0}]}",
            "first.try_push",
        ),
        (
            "fn probe()->int{var first:List[int]=List[_].new();first.try_push(10).unwrap();let v=first.view_mut();v[{first.try_push(30).unwrap();0}]}",
            "first.try_push",
        ),
        (
            "fn probe()->int{var n:int=7;var xs:List[ref int]=List[_].new();xs.try_push(ref n).unwrap();let r=xs[{n=9;0}];deref r}",
            "n",
        ),
        (
            "struct Holder[origin a]{xs:List[ref[a] int]};fn make[origin a](n:ref[a] int)->Holder[origin a]{var xs:List[ref int]=List[_].new();xs.try_push(n).unwrap();Holder{xs}};fn probe()->int{var n:int=7;let r=make(ref n).xs[{n=9;0}];deref r}",
            "n",
        ),
    ] {
        reject(source, "B002", operation);
    }
    check_source("fn probe()->int{var first:List[int]=List[_].new();first.try_push(10).unwrap();var second:List[int]=List[_].new();second.try_push(20).unwrap();var p=ref first;let held=ref p[{p=ref second;second.try_push(30).unwrap();0}];deref held}").unwrap();
}

const FIELD_VIEWS: &str = "struct Holder[origin a]{left:ref[a] Slice[int],right:ref[a] Slice[int]};fn read(h:Holder)->int{h.right[0]};fn make(n:int)->List[int]{var xs:List[int]=List[_].new();xs.try_push(n).unwrap();xs};";
const FIELD_OWNERS: &str = "var first=make(10);var second=make(20);var third=make(30);var holder=Holder{left:first.view(),right:second.view()};";

#[test]
fn field_metadata_retarget_ends_only_overwritten_component_demand() {
    for tail in [
        "holder.left[{first=List[_].new();holder.left=third.view();0}]",
        "let n=holder.left[{first=List[_].new();holder.left=third.view();0}];n+read(holder)",
        "holder.left={first=List[_].new();third.view()};read(holder)",
        "holder.left={let n=holder.left[0];let _=print_int(n);third.view()};read(holder)",
        "holder.left[{first=List[_].new();if choose{holder.left=second.view()}else{holder.left=third.view()};0}]",
        "holder.left[{first=List[_].new();loop{holder.left=third.view();break};0}]",
        "holder.left={loop{first=List[_].new();break third.view()}};read(holder)",
        "holder.left[{'again:loop{if choose{holder.left=third.view();break 'again}else{first=List[_].new();continue 'again}};0}]",
        "holder.left={match choose{true if {first=List[_].new();false}=>{third.view()},_=>{third.view()}}};read(holder)",
    ] {
        let source = format!("{FIELD_VIEWS}fn probe(choose:bool)->int{{{FIELD_OWNERS}{tail}}}");
        check_source(&source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
    let source = "struct Holder[origin a]{view:ref[a] Slice[int]};fn probe()->int{var first:List[int]=List[_].new();first.try_push(10).unwrap();var second:List[int]=List[_].new();second.try_push(20).unwrap();var holder=Holder{view:first.view()};holder.view[{first=List[_].new();holder.view=second.view();0}]}";
    check_source(source).unwrap();
}

#[test]
fn field_demand_preserves_siblings_aliases_and_nonoverwriting_paths() {
    for (tail, operation) in [
        ("holder.left[{first=List[_].new();0}]", "first"),
        (
            "holder.left[{first.try_push(40).unwrap();0}]",
            "first.try_push",
        ),
        (
            "let n=holder.left[{first=List[_].new();holder.left=third.view();second.try_push(40).unwrap();0}];n+read(holder)",
            "second.try_push",
        ),
        (
            "holder.left[{first=List[_].new();if choose{holder.left=third.view()};0}]",
            "first",
        ),
        (
            "holder.left[{first=List[_].new();if choose{holder.left=third.view()}else{let _=print_int(1)};0}]",
            "first",
        ),
        (
            "holder.left[{first=List[_].new();while choose{holder.left=third.view()};0}]",
            "first",
        ),
        (
            "let old=holder.left;holder.left[{first=List[_].new();holder.left=third.view();0}]+old[0]",
            "first",
        ),
        (
            "let old=ref holder.left[0];holder.left[{first=List[_].new();holder.left=third.view();0}]+deref old",
            "first",
        ),
        (
            "let old=ref holder.left;holder.left[{first=List[_].new();holder.left=third.view();0}]+(deref old)[0]",
            "first",
        ),
        (
            "holder.left={match choose{true if {second.try_push(40).unwrap();false}=>{third.view()},_=>{third.view()}}};read(holder)",
            "second.try_push",
        ),
        (
            "holder.left[{first=List[_].new();loop{if choose{break}else{holder.left=third.view();break}};0}]",
            "first",
        ),
        (
            "holder.left={first=List[_].new();let n=holder.left[0];third.view()};read(holder)",
            "first",
        ),
    ] {
        reject(
            &format!("{FIELD_VIEWS}fn probe(choose:bool)->int{{{FIELD_OWNERS}{tail}}}"),
            "B002",
            operation,
        );
    }
}

#[test]
fn nested_field_demand_kills_static_prefixes_not_dynamic_elements() {
    let prefix = format!(
        "{FIELD_VIEWS}struct Outer[origin a]{{inner:Holder[origin a]}};fn read_outer(h:Outer)->int{{h.inner.right[0]}};fn probe()->int{{{FIELD_OWNERS}var outer=Outer{{inner:holder}};"
    );
    check_source(&format!("{prefix}let n=outer.inner.left[{{first=List[_].new();outer.inner.left=third.view();0}}];n+read_outer(outer)}}")).unwrap();
    reject(
        &format!(
            "{prefix}let n=outer.inner.left[{{first=List[_].new();outer.inner.left=third.view();second.try_push(40).unwrap();0}}];n+read_outer(outer)}}"
        ),
        "B002",
        "second.try_push",
    );
    let source = "struct Holder[origin a]{view:ref[a] Slice[int]};fn probe(i:int,j:int)->int{var first:List[int]=List[_].new();first.try_push(10).unwrap();var second:List[int]=List[_].new();second.try_push(20).unwrap();var outer:List[Holder]=List[_].new();outer.try_push(Holder{view:first.view()}).unwrap();outer.try_push(Holder{view:first.view()}).unwrap();outer[i].view[{first=List[_].new();outer[j].view=second.view();0}]}";
    reject(source, "B002", "first");
    check_source(&format!("{prefix}let n=outer.inner.left[{{first=List[_].new();second=List[_].new();outer.inner=Holder{{left:third.view(),right:third.view()}};0}}];n+read_outer(outer)}}")).unwrap();
    // A field can own a whole collection of borrowed values; its strong store
    // ends that subtree without treating Element itself as a strong address.
    check_source("struct Holder[origin a]{items:List[ref[a] int]};fn probe()->int{var n:int=7;let m:int=9;var xs:List[ref int]=List[_].new();xs.try_push(ref n).unwrap();var holder=Holder{items:xs};let p=holder.items[{n=8;holder.items=List[_].new();holder.items.try_push(ref m).unwrap();0}];deref p}").unwrap();
    check_source("struct Holder[origin a]{view:mut[a] Slice[int]};fn probe()->int{var first:List[int]=List[_].new();first.try_push(10).unwrap();var second:List[int]=List[_].new();second.try_push(20).unwrap();var holder=Holder{view:first.view_mut()};holder.view[{first=List[_].new();holder.view=second.view_mut();0}]}").unwrap();
}

#[test]
fn field_demand_keeps_observing_cleanup_and_rhs_reads() {
    let setup = "struct Guard[origin a]{view:ref[a] Slice[int]};impl[origin a] Drop for Guard[origin a]{fn drop(self:mut Guard[origin a])->void{let _=print_int(self.view[0])}};struct Holder[origin a]{left:ref[a] Slice[int],guard:Guard[origin a]};fn probe()->int{var first:List[int]=List[_].new();first.try_push(10).unwrap();var second:List[int]=List[_].new();second.try_push(20).unwrap();var holder=Holder{left:first.view(),guard:Guard{view:first.view()}};";
    reject(
        &format!("{setup}holder.left[{{first=List[_].new();holder.left=second.view();0}}]}}"),
        "B002",
        "first",
    );
    reject(
        &format!("{setup}holder.guard={{first=List[_].new();Guard{{view:second.view()}}}};0}}"),
        "B002",
        "first",
    );
    // An exit before installation still runs the ancestor's hook on the old
    // field. Static destination addressing does not erase that cleanup use.
    reject(
        "struct Holder[origin a]{view:ref[a] Slice[int]};impl[origin a] Drop for Holder[origin a]{fn drop(self:mut Holder[origin a])->void{let _=print_int(self.view[0])}};fn probe(leave:bool)->int{var first:List[int]=List[_].new();first.try_push(10).unwrap();var second:List[int]=List[_].new();second.try_push(20).unwrap();var holder=Holder{view:first.view()};holder.view[{first=List[_].new();if leave{return 0};holder.view=second.view();0}]}",
        "B002",
        "first",
    );
}

#[test]
fn native_field_metadata_retarget_reads_current_slot() {
    let source = "struct Holder[origin a]{view:ref[a] Slice[int]};fn main()->i64{var first:List[int]=List[_].new();first.try_push(10).unwrap();var second:List[int]=List[_].new();second.try_push(20).unwrap();var holder=Holder{view:first.view()};let _=print_int(holder.view[{first=List[_].new();holder.view=second.view();0}]);0}";
    let directory = Directory::new();
    let binary = directory.build(source, "field-metadata-retarget");
    expect(&Command::new(binary).output().unwrap(), 0, b"20\n", b"");
}

#[test]
fn nested_index_addresses_retain_containing_storage_not_inner_contents() {
    reject(
        "struct Nest{inner:List[int]};fn probe()->int{var inner:List[int]=List[_].new();inner.try_push(1).unwrap();var outer:List[Nest]=List[_].new();outer.try_push(Nest{inner}).unwrap();outer[0].inner[{outer.try_push(Nest{inner:List[_].new()}).unwrap();0}]}",
        "B002",
        "outer.try_push",
    );
    reject(
        "fn slot[origin s,origin d](s:mut[s] mut[d] Slice[int])->ref[d] int{ref s[0]};fn probe()->int{0}",
        "B003",
        "ref s[0]",
    );
}

#[test]
fn indexed_elements_require_copy_for_reads_and_real_exclusive_access_for_writes() {
    for (source, code, operation) in [
        (
            "fn read[T](s:ref Slice[T])->T{s[0]};fn probe()->int{0}",
            "B001",
            "s[0]",
        ),
        (
            "fn read[T](s:mut Slice[T])->T{s[0]};fn probe()->int{0}",
            "B001",
            "s[0]",
        ),
        (
            "fn change(s:ref Slice[int])->void{s[0]=1};fn probe()->int{0}",
            "B004",
            "s[0]",
        ),
        (
            "struct Handle[origin a]{p:mut[a] i64};fn ghost()->ref[static] Slice[Handle[origin static]]{loop{}};fn probe()->i64{deref ghost()[0].p}",
            "B002",
            "ghost()",
        ),
        (
            "fn pair(s:mut Slice[int],i:int,j:int)->void{swap(mut s[i],mut s[j])};fn probe()->int{0}",
            "B002",
            "mut s[j]",
        ),
        (
            "fn probe()->int{var xs:List[int]=List[_].new();xs.try_push(1).unwrap();xs.at(0)}",
            "T001",
            "xs.at(0)",
        ),
        ("fn probe()->int{b\"A\"[0];0}", "T001", "b\"A\""),
    ] {
        reject(source, code, operation);
    }
    for source in [
        "fn temporary()->List[int]{var xs:List[int]=List[_].new();xs.try_push(1).unwrap();xs};fn probe()->int{let r=ref temporary()[0];deref r}",
        "fn get[origin a,T](s:ref[a] Slice[T],i:int)->ref[a] T{ref s[i]};fn temporary()->List[int]{var xs:List[int]=List[_].new();xs.try_push(1).unwrap();xs};fn probe()->int{let r=get(temporary().view(),0);deref r}",
    ] {
        let error = check_source(source).err().expect("temporary owner escaped");
        assert_eq!(error.code, "B003", "{error:?}");
    }
}

#[test]
fn generic_brackets_and_runtime_indices_choose_one_head_category() {
    for source in [
        "fn id[T](x:T)->T{x};fn probe()->int{id[int](7)}",
        "fn id[T](x:T)->T{x};fn f(x:ref int)->int{deref x};fn probe()->int{let _=id[fnptr(ref int)->int](f);0}",
        "fn id[T](x:T)->T{x};fn f[origin a](x:ref[a] int)->ref[a] int{x};fn probe()->int{let _=id[for[origin a]fnptr(ref[a] int)->ref[a] int](f);0}",
        "fn id[origin a,T](x:T)->T{x};fn f[origin a](x:ref[a] int)->ref[a] int{id[origin a,ref[a] int](x)};fn probe()->int{0}",
        "fn probe()->int{var inner:List[int]=List[_].new();inner.try_push(7).unwrap();var xs:List[List[int]]=List[_].new();xs.try_push(inner).unwrap();xs[0][0]}",
        "fn probe()->int{var xs:List[int]=List[_].new();xs.try_push(7).unwrap();xs['again:loop{break 'again 0}]}",
        "fn probe()->int{let fnptr=number;var xs:List[int]=List[_].new();xs.try_push(7).unwrap();xs[fnptr(0)]};fn number(n:int)->int{n}",
    ] {
        check_source(source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    }
    for (source, code, message) in [
        (
            "fn f[T]()->int{0};fn probe()->int{f[{missing_effect();i64}]()}",
            "T001",
            "type or origin",
        ),
        (
            "struct T{};fn f[U]()->int{0};fn probe()->int{let T=1;f[T]()}",
            "T001",
            "value binding",
        ),
        (
            "struct T{};fn f[U]()->int{0};fn probe()->int{let T=1;f[ref[static] T]()}",
            "T001",
            "value binding",
        ),
        (
            "struct T{};fn probe()->int{let T=1;T[0]}",
            "T001",
            "indexing requires an Array, List, or Slice place",
        ),
        (
            "struct T{};fn f[U]()->int{0};fn probe()->int{let T=1;f[for[where T:Copy]fnptr()->bool]()}",
            "T001",
            "value binding",
        ),
        (
            "struct Holder{f:fnptr(int)->int};fn f[T]()->int{0};fn number(n:int)->int{n};fn probe()->int{let holder=Holder{f:number};holder.f[0]}",
            "T001",
            "indexing requires an Array, List, or Slice place",
        ),
        (
            "fn f[T]()->int{0};fn probe()->int{f[int][int]()}",
            "T001",
            "one application",
        ),
        (
            "struct R[T]{x:T};fn probe()->int{let r=R[{missing();int}]{x:1};0}",
            "T001",
            "type or origin",
        ),
        (
            "struct R[T]{x:T};fn probe(r:R[int])->int{let R[{missing();int}]{x}=r;0}",
            "T001",
            "type or origin",
        ),
        (
            "enum E[T]{A(T)};fn probe(r:E[int])->int{match r{E[{missing();int}].A(x)=>{0}}}",
            "T001",
            "type or origin",
        ),
    ] {
        let e = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(e.code, code, "{e:?}");
        assert!(e.message.contains(message), "{e:?}");
    }
}

#[test]
fn bracket_formatting_roundtrips_effectful_blocks_and_type_forms() {
    let source = "fn id[T](x:T)->T{x}\nfn probe()->int{var xs:List[int]=List[_].new();xs.try_push(7).unwrap();xs[ {\n# index effect\nlet i=id[int](0)\ni\n} ]}";
    let formatted = vero::format_source(source).unwrap();
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    check_source(&formatted).unwrap();
}

#[test]
fn native_index_bounds_trap_after_effects_before_addresses_without_unwind() {
    for (name, index, view) in [
        ("negative", "-1", false),
        ("high", "int.MAX", false),
        ("slice-negative", "-1", true),
        ("slice-high", "int.MAX", true),
        ("empty", "0", false),
        ("empty-never", "0", true),
    ] {
        let element = if name == "empty-never" {
            "never"
        } else {
            "Token"
        };
        let tail = if name == "empty-never" { "" } else { ";0" };
        let push = if name.starts_with("empty") {
            ""
        } else {
            "xs.try_push(Token{}).unwrap()"
        };
        let base = if view { "xs.view()" } else { "xs" };
        let source = format!(
            "struct Token{{}};impl Drop for Token{{fn drop(self:mut Token)->void{{let _=print_int(99)}}}};fn main()->i64{{var xs:List[{element}]=List[_].new();{push};let _=ref {base}[{{let _=print_int(1);{index}}}]{tail}}}"
        );
        let directory = Directory::new();
        let file = directory.write("bounds.vro", &source);
        let binary = directory.build_file(&file, name);
        let operation = format!("{base}[{{let _=print_int(1);{index}}}]");
        expect(
            &Command::new(binary).output().unwrap(),
            70,
            b"1\n",
            trap::message(&file, &operation, "index out of bounds").as_bytes(),
        );
    }
}
