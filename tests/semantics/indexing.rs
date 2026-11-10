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
    let setup = "var first:List[int]=list();first.push(10);var second:List[int]=list();second.push(20);var v=first.view();";
    for (tail, operation) in [
        (
            "let held=&v[{v=second.view();0}];second.push(30);*held",
            "second.push(30)",
        ),
        (
            "let held=&(*v)[{v=second.view();0}];second.push(30);*held",
            "second.push(30)",
        ),
        (
            "let old=&v[0];v=second.view();first.push(30);*old",
            "first.push(30)",
        ),
        (
            "var i=0;while i<2{let held=&v[{v=second.view();0}];second.push(30);let _=print_int(*held);i=i+1};0",
            "second.push(30)",
        ),
    ] {
        reject(
            &format!("fn probe()->int{{{setup}{tail}}}"),
            "B002",
            operation,
        );
    }
    reject(
        "fn probe()->int{var xs:List[int]=list();xs.push(1);xs.view()[{xs.push(2);0}]}",
        "B002",
        "xs.push(2)",
    );
    reject(
        "fn probe()->int{var xs:List[int]=list();xs.push(1);xs[{let _=xs;0}]}",
        "B001",
        "xs[{let _=xs;0}]",
    );
    reject(
        "fn element['a,T](s:&'a Slice[T])->&'a T{&s[0]};fn probe()->int{var n=7;var xs:List[&int]=list();xs.push(&n);let held=element(xs.view());n=9;**held}",
        "B002",
        "n",
    );
}

#[test]
fn index_metadata_reads_keep_current_slot_loans_live_during_effects() {
    let setup = "var first:List[int]=list();first.push(10);var second:List[int]=list();second.push(20);var v=first.view();";
    for (tail, operation) in [
        ("let held=&v[{first.push(30);0}];*held", "first.push(30)"),
        ("v[{first.push(30);0}]", "first.push(30)"),
        ("let held=&v[{first=list();0}];*held", "first"),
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
        "fn probe()->int{{{setup}let held=&v[{{first=list();v=second.view();0}}];*held}}"
    ))
    .unwrap();
    for (source, operation) in [
        (
            "struct Holder['a]{view:&'a Slice[int]};fn probe()->int{var first:List[int]=list();first.push(10);let holder=Holder{view:first.view()};holder.view[{first.push(30);0}]}",
            "first.push(30)",
        ),
        (
            "fn probe()->int{var first:List[int]=list();first.push(10);let v=first.view_mut();v[{first.push(30);0}]}",
            "first.push(30)",
        ),
        (
            "fn probe()->int{var n:int=7;var xs:List[&int]=list();xs.push(&n);let r=xs[{n=9;0}];*r}",
            "n",
        ),
        (
            "struct Holder['a]{xs:List[&'a int]};fn make['a](n:&'a int)->Holder['a]{var xs:List[&int]=list();xs.push(n);Holder{xs}};fn probe()->int{var n:int=7;let r=make(&n).xs[{n=9;0}];*r}",
            "n",
        ),
    ] {
        reject(source, "B002", operation);
    }
    check_source("fn probe()->int{var first:List[int]=list();first.push(10);var second:List[int]=list();second.push(20);var p=&first;let held=&p[{p=&second;second.push(30);0}];*held}").unwrap();
}

#[test]
fn nested_index_addresses_retain_containing_storage_not_inner_contents() {
    reject(
        "struct Nest{inner:List[int]};fn probe()->int{var inner:List[int]=list();inner.push(1);var outer:List[Nest]=list();outer.push(Nest{inner});outer[0].inner[{outer.push(Nest{inner:list()});0}]}",
        "B002",
        "outer.push(Nest{inner:list()})",
    );
    reject(
        "fn slot['s,'d](s:&'s mut &'d mut Slice[int])->&'d int{&s[0]};fn probe()->int{0}",
        "B003",
        "&s[0]",
    );
}

#[test]
fn indexed_elements_require_copy_for_reads_and_real_exclusive_access_for_writes() {
    for (source, code, operation) in [
        (
            "fn read[T](s:&Slice[T])->T{s[0]};fn probe()->int{0}",
            "B001",
            "s[0]",
        ),
        (
            "fn read[T](s:&mut Slice[T])->T{s[0]};fn probe()->int{0}",
            "B001",
            "s[0]",
        ),
        (
            "fn change(s:&Slice[int])->Unit{s[0]=1};fn probe()->int{0}",
            "B004",
            "s[0]",
        ),
        (
            "struct Handle['a]{p:&'a mut I64};fn ghost()->&'static Slice[Handle['static]]{loop{}};fn probe()->I64{*ghost()[0].p}",
            "B002",
            "ghost()",
        ),
        (
            "fn pair(s:&mut Slice[int],i:int,j:int)->Unit{swap(&mut s[i],&mut s[j])};fn probe()->int{0}",
            "B002",
            "&mut s[j]",
        ),
        (
            "fn probe()->int{var xs:List[int]=list();xs.push(1);xs.at(0)}",
            "T001",
            "xs.at(0)",
        ),
        ("fn probe()->int{b\"A\"[0];0}", "T001", "b\"A\""),
    ] {
        reject(source, code, operation);
    }
    for source in [
        "fn temporary()->List[int]{var xs:List[int]=list();xs.push(1);xs};fn probe()->int{let r=&temporary()[0];*r}",
        "fn get['a,T](s:&'a Slice[T],i:int)->&'a T{&s[i]};fn temporary()->List[int]{var xs:List[int]=list();xs.push(1);xs};fn probe()->int{let r=get(temporary().view(),0);*r}",
    ] {
        let error = check_source(source).err().expect("temporary owner escaped");
        assert_eq!(error.code, "B003", "{error:?}");
    }
}

#[test]
fn generic_brackets_and_runtime_indices_choose_one_head_category() {
    for source in [
        "fn id[T](x:T)->T{x};fn probe()->int{id[int](7)}",
        "fn id[T](x:T)->T{x};fn f(x:&int)->int{*x};fn probe()->int{let _=id[fnptr(&int)->int](f);0}",
        "fn id[T](x:T)->T{x};fn f['a](x:&'a int)->&'a int{x};fn probe()->int{let _=id[for[origin a]fnptr(&'a int)->&'a int](f);0}",
        "fn id['a,T](x:T)->T{x};fn f['a](x:&'a int)->&'a int{id['a,&'a int](x)};fn probe()->int{0}",
        "fn probe()->int{var inner:List[int]=list();inner.push(7);var xs:List[List[int]]=list();xs.push(inner);xs[0][0]}",
        "fn probe()->int{var xs:List[int]=list();xs.push(7);xs['again:loop{break 'again 0}]}",
        "fn probe()->int{let fnptr=number;var xs:List[int]=list();xs.push(7);xs[fnptr(0)]};fn number(n:int)->int{n}",
    ] {
        check_source(source).unwrap_or_else(|e| panic!("{source}\n{e:?}"));
    }
    for (source, code, message) in [
        (
            "fn f[T]()->int{0};fn probe()->int{f[{missing_effect();I64}]()}",
            "T001",
            "type or origin",
        ),
        (
            "struct T{};fn f[U]()->int{0};fn probe()->int{let T=1;f[T]()}",
            "T001",
            "value binding",
        ),
        (
            "struct T{};fn f[U]()->int{0};fn probe()->int{let T=1;f[&'static T]()}",
            "T001",
            "value binding",
        ),
        (
            "struct T{};fn probe()->int{let T=1;T[0]}",
            "T001",
            "List or Slice",
        ),
        (
            "struct T{};fn f[U]()->int{0};fn probe()->int{let T=1;f[for[where T:Copy]fnptr()->Bool]()}",
            "T001",
            "value binding",
        ),
        (
            "struct Holder{f:fnptr(int)->int};fn f[T]()->int{0};fn number(n:int)->int{n};fn probe()->int{let holder=Holder{f:number};holder.f[0]}",
            "T001",
            "List or Slice",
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
    let source = "fn id[T](x:T)->T{x}\nfn probe()->int{var xs:List[int]=list();xs.push(7);xs[ {\n# index effect\nlet i=id[int](0)\ni\n} ]}";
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
            "Never"
        } else {
            "Token"
        };
        let tail = if name == "empty-never" { "" } else { ";0" };
        let push = if name.starts_with("empty") {
            ""
        } else {
            "xs.push(Token{})"
        };
        let base = if view { "xs.view()" } else { "xs" };
        let source = format!(
            "struct Token{{}};impl Drop for Token{{fn drop(self:&mut Token)->Unit{{let _=print_int(99)}}}};fn main()->I64{{var xs:List[{element}]=list();{push};let _=&{base}[{{let _=print_int(1);{index}}}]{tail}}}"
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
