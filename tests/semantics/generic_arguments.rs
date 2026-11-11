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
    let declarations =
        "fn pick['left,L,'right,R](left:&'left L,right:&'right R)->&'right R{right}\n";
    for arguments in ["[I64]", "['_]", "['_ ,I64,'_]"] {
        check_source(&format!(
            "{declarations}\nfn main()->I64{{let n=1;*pick{arguments}(&n,&n)}}"
        ))
        .unwrap();
    }
    for (body, message) in [
        ("let n=1;pick['_ ,I64,I64](&n,&n);0", "expected an origin"),
        ("let n=1;pick[I64,'_,I64,'_](&n,&n);0", "expected an origin"),
        ("let n=1;pick[I64,I64,I64](&n,&n);0", "wrong number"),
    ] {
        let error = check_source(&format!("{declarations}\nfn main()->I64{{{body}}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(error.code, "T001", "{body}: {error:?}");
        assert!(error.message.contains(message), "{body}: {error:?}");
    }
}

#[test]
fn inferred_suffixes_preserve_bounds_ambiguity_and_explicit_named_interfaces() {
    let declarations = "struct Affine{}\n\
        struct Pair[T,U]{first:T,second:U}\n\
        struct Tail['left,T,'right]{left:&'left T,right:&'right T}\n\
        type Erased[T,U]=void\n\
        type RequiresCopy[T:Copy]=T\n\
        type ErasedCopy[T:Copy,U]=U\n\
        type ErasedSized[T:Sized,U]=U\n\
        fn identity[T](value:T)->T{value}\n\
        fn duplicate[T:Copy](value:T)->T{value}\n\
        fn phantom[T]()->void{}\n";
    for (source, message) in [
        ("fn bad(value:Pair[I64])->void{}", "wrong number"),
        ("type Bad=Erased[I64]", "wrong number"),
        ("fn bad(value:Tail['static])->void{}", "wrong number"),
        ("struct Bad{value:Tail['static,I64]}", "explicitly"),
        ("type Bad=Tail['static,I64]", "explicitly"),
        ("struct Bad{values:List[]}", "wrong number"),
        ("fn bad()->Result[I64]{loop{}}", "wrong number"),
        ("fn bad(value:&Slice[])->void{}", "wrong number"),
        ("fn bad()->void{let values:List[]=list()}", "cannot infer"),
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
            "fn bad(value:&Slice[int])->void{let _=identity[](*value)}",
            "Sized",
        ),
        (
            "fn bad()->void{let _:List['static]=list()}",
            "expected a type",
        ),
        (
            "fn bad()->void{let _:Result[I64,void,U8]=Ok(1)}",
            "wrong number",
        ),
    ] {
        let error = check_source(&format!("{declarations}\n{source}\nfn main()->I64{{0}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, "T001", "{source}: {error:?}");
        assert!(error.message.contains(message), "{source}: {error:?}");
    }
}

#[test]
fn omitted_origins_preserve_explicit_relationships_and_alias_obligations() {
    let declarations = "struct Holder['data,T]{value:&'data T}\n\
        type Static['data,T]=T where 'data:'static\n\
        fn forward['data,T](value:&'data T)->&'data T{value}\n";
    for (source, code, message) in [
        ("struct Bad['data,T]{value:Holder[T]}", "T001", "explicitly"),
        ("type Bad['data,T]=Holder[T]", "T001", "explicitly"),
        ("impl['data,T] Holder[T]{}", "T001", "explicitly"),
        ("fn bad(input:&I64)->Static[I64]{0}", "B003", "outlives"),
        (
            "fn bad['data](value:Holder[I64])->Holder['data,I64]{value}",
            "B003",
            "",
        ),
        (
            "fn choose[T](a:Holder[T],b:Holder[T])->Holder[T]{a}",
            "B003",
            "cannot infer",
        ),
        (
            "fn bad['data](value:&'data I64)->Holder['data,I64]{\
             let local=0;Holder[I64]{value:&local}}",
            "B003",
            "",
        ),
        (
            "fn bad(value:&I64)->&I64{forward['static,I64](value)}",
            "B003",
            "",
        ),
        (
            "fn bad(value:&I64)->&I64{forward['static](value)}",
            "B003",
            "",
        ),
        (
            "fn bad(value:&I64)->I64{\
             let local={let n=7;forward[I64](&n)};*local}",
            "B003",
            "",
        ),
    ] {
        let error = check_source(&format!("{declarations}\n{source}\nfn main()->I64{{0}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}: {error:?}");
        assert!(error.message.contains(message), "{source}: {error:?}");
    }
    check_source(&format!(
        "{declarations}\nfn choose['data,T](a:Holder['data,T],b:Holder[T])->Holder['data,T]{{a}}\nfn main()->I64{{0}}"
    ))
    .unwrap();
}
