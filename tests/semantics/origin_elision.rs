use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn marked_origins_and_same_named_types_compose_with_labels() {
    let source = r#"
fn keep[origin a, a: origin a](input: ref[a] a) -> ref[a] a { input }
fn main() {
    var current: i64 = 9
    let loan = 'read: loop { break 'read keep[origin _, i64](ref current) }
    assert(deref loan == 9)
    current = 10
    assert(current == 10)
}
"#;
    let formatted = vero::format_source(source).unwrap();
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    let directory = Directory::new();
    let binary = directory.build(&formatted, "marked-origins");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
    let early_write = source.replace(
        "    assert(deref loan == 9)\n    current = 10",
        "    current = 10\n    assert(deref loan == 9)",
    );
    assert_eq!(check_source(&early_write).err().unwrap().code, "B002");
    let retired = source.replace("keep[origin _, i64]", "keep['_, i64]");
    for error in [
        check_source(&retired).err().unwrap(),
        vero::format_source(&retired).err().unwrap(),
    ] {
        assert_eq!(error.code, "parse");
        assert!(error.message.contains("write origin name"));
    }
}

#[test]
fn native_elision_preserves_slot_borrows_aliases_and_independent_data() {
    let directory = Directory::new();
    directory.write(
        "views.vro",
        include_str!("../fixtures/origin_elision/native_elision_preserves_slot_borrows_aliases_and_independent_data.vro"),
    );
    let binary = directory.build(
        include_str!("../fixtures/origin_elision/native_elision_preserves_slot_borrows_aliases_and_independent_data-2.vro"),
        "main",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n7\n2\n2\n1\n2\n3\n2\nA\n9\nAAB!\n",
        b"",
    );
}

#[test]
fn ambiguous_result_relations_are_not_guessed_from_types_or_bodies() {
    for source in [
        "struct Limits{end:int}\nfn prefix(data:ByteView,limits:ref Limits)->ByteView{data.slice(0,limits.end)}",
        "struct Index{data:Bytes}\nfn find(index:ref Index,key:ByteView)->ByteView{index.data.view()}",
        "fn choose(left:ByteView,right:ByteView)->ByteView{left}",
        "fn choose(left:ref i64,right:ref bool)->ref i64{left}",
        "fn choose(left:ByteView,right:ByteView,label:ByteView[origin static])->ByteView{left}",
        "fn choose[origin a,origin b](left:ByteView[origin a],right:ByteView[origin b])->ByteView where origin a:b{left}",
        "type Erased[origin a]=i64 where origin a:static\nfn absent[origin a](ignored:Erased[origin a])->ByteView{b\"x\"}",
        "fn absent[T](value:T)->ByteView where T:origin static{b\"x\"}",
        "fn absent[origin a]()->ByteView where origin a:static{b\"x\"}",
        "type Coupled[origin a]=ref[a] ByteView[origin a]\nfn get[origin data](slot:ref ByteView[origin data],other:ByteView)->Coupled{slot}",
    ] {
        let error = check_source(&format!("{source}\nfn main()->i64{{0}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, "B003", "{source}: {error:?}");
        assert!(
            error.message.contains("cannot infer"),
            "{source}: {error:?}"
        );
    }
}

#[test]
fn output_elision_does_not_assume_output_bounds_or_erase_alias_obligations() {
    for source in [
        "type StaticView[origin a]=ByteView[origin a] where origin a:static\nfn bad(data:ByteView)->StaticView{data}",
        "type Erased[origin a]=i64 where origin a:static\nfn bad(data:ByteView)->Erased{0}",
        "type StaticView[origin a]=ByteView[origin a] where origin a:static\nfn bad(data:ByteView,label:ByteView[origin static])->StaticView{data}",
        "type Erased[origin a]=i64 where origin a:static\nfn bad(data:ByteView,label:ByteView[origin static])->Erased{0}",
    ] {
        let error = check_source(&format!("{source}\nfn main()->i64{{0}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, "B003", "{source}: {error:?}");
        assert!(error.message.contains("outlives"), "{source}: {error:?}");
    }
}

#[test]
fn elision_does_not_change_invariance_or_allow_local_borrow_escape() {
    for source in [
        "fn bad[origin data](slot:mut mut[data] i64)->mut mut i64{slot}",
        "fn bad(data:ByteView)->ref i64{let local=7;ref local}",
        "fn bad[T](value:T,label:ByteView[origin static])->ref T where T:origin static{ref value}",
        "fn slot[origin data](value:ref ByteView[origin data],label:ByteView[origin static])->ref ByteView[origin data]{value}\nfn escape()->int{let result={let local=b\"A\";slot(ref local,b\"field\")};result.len()}",
        "fn literal(data:ByteView,label:ByteView[origin static])->ByteView{label}\nfn escape()->int{let result={var local=Bytes.new();local.push(65).unwrap();literal(local.view(),b\"x\")};result.len()}",
        "fn view(data:ref Bytes)->ByteView{data.view()}\nfn escape()->int{let result={let local=Bytes.new();view(ref local)};result.len()}",
    ] {
        let error = check_source(&format!("{source}\nfn main()->i64{{0}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, "B003", "{source}: {error:?}");
        assert!(
            !error.message.contains("cannot infer"),
            "{source}: {error:?}"
        );
    }
    check_source(
        "fn good[origin data](slot:mut mut[data] i64)->mut mut[data] i64{slot}\nfn main()->i64{0}",
    )
    .unwrap();
}

#[test]
fn origin_omission_does_not_infer_types_or_bind_declaration_origins() {
    for source in [
        "struct Holder[origin a,T]{value:ref[a] T}\nfn bad(value:Holder[_])->void{}",
        "struct Holder[origin a,T]{value:ref[a] T}\nfn bad(value:Holder)->void{}",
        "type Ref[origin a]=ref[a] i64\nstruct Bad{value:Ref}",
        "type Bad=ref[_] i64",
        "struct Bad{value:ByteView[origin _]}",
        "fn elided(value:ref i64)->ref i64{value}\nfn main()->i64{let n=7;deref elided[origin _](ref n)}",
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, "T001", "{source}: {error:?}");
    }
}
