use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn native_type_only_arguments_preserve_declaration_scope_and_cleanup() {
    let directory = Directory::new();
    directory.write(
        "holders.vro",
        include_str!("../fixtures/generic_arguments/native_type_only_arguments_preserve_declaration_scope_and_cleanup.vro"),
    );
    let binary = directory.build(
        include_str!("../fixtures/generic_arguments/native_type_only_arguments_preserve_declaration_scope_and_cleanup-2.vro"),
        "main",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"42\n42\n19\n42\n84\n42\n66\n66\n42\n42\n2\n91\n91\n",
        b"",
    );
}

#[test]
fn native_empty_and_partial_arguments_infer_suffixes_without_changing_mapping() {
    let directory = Directory::new();
    directory.write(
        "holders.vro",
        include_str!("../fixtures/generic_arguments/native_type_only_arguments_preserve_declaration_scope_and_cleanup.vro"),
    );
    let binary = directory.build(
        include_str!("../fixtures/generic_arguments/native_inferred_argument_suffixes.vro"),
        "main",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"66\n66\n19\n42\n42\n66\n66\n66\n42\n66\n66\n1\n1\n7\n81\n81\n",
        b"",
    );
}

#[test]
fn argument_mapping_is_chosen_before_inference_and_never_skips_types() {
    let declarations = "fn pick[origin left,L,origin right,R](left:ref[left] L,right:ref[right] R)->ref[right] R{right}\n";
    for arguments in ["[i64]", "[origin _]", "[origin _ ,i64,origin _]"] {
        check_source(&format!(
            "{declarations}\nfn main()->i64{{let n=1;deref pick{arguments}(ref n,ref n)}}"
        ))
        .unwrap();
    }
    for (body, message) in [
        (
            "let n=1;pick[origin _ ,i64,i64](ref n,ref n);0",
            "expected an origin",
        ),
        (
            "let n=1;pick[i64,origin _,i64,origin _](ref n,ref n);0",
            "expected an origin",
        ),
        ("let n=1;pick[i64,i64,i64](ref n,ref n);0", "wrong number"),
    ] {
        let error = check_source(&format!("{declarations}\nfn main()->i64{{{body}}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(error.code, "T001", "{body}: {error:?}");
        assert!(error.message.contains(message), "{body}: {error:?}");
    }
}

#[test]
fn inferred_suffixes_preserve_bounds_ambiguity_and_explicit_named_interfaces() {
    let declarations = "struct Affine{}\nstruct Pair[T,U]{first:T,second:U}\nstruct Tail[origin left,T,origin right]{left:ref[left] T,right:ref[right] T}\ntype Erased[T,U]=void\ntype RequiresCopy[T:Copy]=T\ntype ErasedCopy[T:Copy,U]=U\ntype ErasedSized[T:Sized,U]=U\nfn identity[T](value:T)->T{value}\nfn duplicate[T:Copy](value:T)->T{value}\nfn phantom[T]()->void{}\n";
    for (source, message) in [
        ("fn bad(value:Pair[i64])->void{}", "wrong number"),
        ("type Bad=Erased[i64]", "wrong number"),
        ("fn bad(value:Tail[origin static])->void{}", "wrong number"),
        ("struct Bad{value:Tail[origin static,i64]}", "explicitly"),
        ("type Bad=Tail[origin static,i64]", "explicitly"),
        ("struct Bad{values:List[]}", "wrong number"),
        ("fn bad()->Result[i64]{loop{}}", "wrong number"),
        ("fn bad(value:ref Slice[])->void{}", "wrong number"),
        (
            "fn bad()->void{let values:List[]=List[_].new()}",
            "cannot infer",
        ),
        ("fn bad()->void{phantom[]()}", "cannot infer"),
        ("fn bad()->void{let _:Erased[]=()}", "cannot infer"),
        ("fn bad()->void{let _=duplicate[](Affine{})}", "Copy"),
        (
            "fn bad()->void{let _:fnptr(Affine)->Affine=duplicate[]}",
            "Copy",
        ),
        ("fn bad()->void{let _:RequiresCopy[]=Affine{}}", "Copy"),
        ("fn bad()->void{let _:ErasedCopy[Affine]=()}", "Copy"),
        ("fn bad()->void{let _:ErasedSized[Slice[int]]=()}", "Sized"),
        (
            "fn bad(value:ref Slice[int])->void{let _=identity[](deref value)}",
            "Sized",
        ),
        (
            "fn bad()->void{let _:List[origin static]=List[_].new()}",
            "expected a type",
        ),
        (
            "fn bad()->void{let _:Result[i64,void,u8]=Ok(1)}",
            "wrong number",
        ),
    ] {
        let error = check_source(&format!("{declarations}\n{source}\nfn main()->i64{{0}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, "T001", "{source}: {error:?}");
        assert!(error.message.contains(message), "{source}: {error:?}");
    }
}

#[test]
fn omitted_origins_preserve_explicit_relationships_and_alias_obligations() {
    let declarations = "struct Holder[origin data,T]{value:ref[data] T}\ntype Static[origin data,T]=T where origin data:static\nfn forward[origin data,T](value:ref[data] T)->ref[data] T{value}\n";
    for (source, code, message) in [
        (
            "struct Bad[origin data,T]{value:Holder[T]}",
            "T001",
            "explicitly",
        ),
        ("type Bad[origin data,T]=Holder[T]", "T001", "explicitly"),
        ("impl[origin data,T] Holder[T]{}", "T001", "explicitly"),
        ("fn bad(input:ref i64)->Static[i64]{0}", "B003", "outlives"),
        (
            "fn bad[origin data](value:Holder[i64])->Holder[origin data,i64]{value}",
            "B003",
            "",
        ),
        (
            "fn choose[T](a:Holder[T],b:Holder[T])->Holder[T]{a}",
            "B003",
            "cannot infer",
        ),
        (
            "fn bad[origin data](value:ref[data] i64)->Holder[origin data,i64]{let local=0;Holder[i64]{value:ref local}}",
            "B003",
            "",
        ),
        (
            "fn bad(value:ref i64)->ref i64{forward[origin static,i64](value)}",
            "B003",
            "",
        ),
        (
            "fn bad(value:ref i64)->ref i64{forward[origin static](value)}",
            "B003",
            "",
        ),
        (
            "fn bad(value:ref i64)->i64{let local={let n=7;forward[i64](ref n)};deref local}",
            "B003",
            "",
        ),
    ] {
        let error = check_source(&format!("{declarations}\n{source}\nfn main()->i64{{0}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}: {error:?}");
        assert!(error.message.contains(message), "{source}: {error:?}");
    }
    check_source(&format!(
        "{declarations}\nfn choose[origin data,T](a:Holder[origin data,T],b:Holder[T])->Holder[origin data,T]{{a}}\nfn main()->i64{{0}}"
    ))
    .unwrap();
}
