use crate::{
    rejected_at,
    support::{Directory, expect},
};
use std::process::Command;
use vero::check_source;

fn rejected(source: &str, code: &str, message: &str) {
    let error = check_source(source)
        .err()
        .unwrap_or_else(|| panic!("accepted intended-negative source: {source}"));
    assert_eq!(error.code, code, "{source}\n{error:?}");
    assert!(error.message.contains(message), "{source}\n{error:?}");
}

#[test]
fn structural_types_grouping_unit_aliases_and_local_inference_compose() {
    check_source(
        "type Pair[A,B]=(A,B);type One[T]=(T,);type Nothing=();\
         fn id[T](value:T)->T{value};\
         fn pack[A,B](a:A,b:B)->Pair[A,B]{(a,b)};\
         fn explicit(value:(int))->int{value};\
         fn f()->void{\
         let one:One[int]=id[(int,)]((1,));\
         let pair=pack[]((one.0,),id[()](()));\
         let _:((int,),Nothing)=pair;\
         let pair=pack[_,bool](2,true);\
         let _:Pair[int,bool]=pair;\
         let _:((int,int),)=id[((int,int),)](((1,2),));\
         let _:void=id[()](());\
         let _:(void,)=id[((),)](((),));\
         let _=id[(int,bool)]((3,false));()}",
    )
    .unwrap();
    rejected(
        "fn f(x:(List,))->void{()}",
        "T001",
        "number of type arguments",
    );
    rejected(
        "fn f[T](value:T)->void{let _=value.0}",
        "T001",
        "record or tuple",
    );
    rejected("fn f()->void{let _=(1,2).2}", "T001", "out of bounds");
    rejected(
        "fn f()->void{let _=(1,).99999999999999999999999999999999999999999}",
        "T001",
        "out of bounds",
    );
    rejected(
        "fn f()->void{let _=(1,).name}",
        "T001",
        "decimal positional selector",
    );
}

#[test]
fn neutral_brackets_do_not_confuse_tuple_types_with_runtime_indices_or_nested_origins() {
    check_source("fn id[origin a,T](x:T,tag:ref[a] int)->T{x};fn f[origin a](x:ref[a] int)->void{let _=id[(ref[a] int,int)]((x,1),x);let _=id[(void,)](((),),x)}").unwrap();
    rejected(
        "fn id[T](x:T)->T{x};fn f()->void{let int=1;let _=id[(int,)]((1,))}",
        "T001",
        "value binding",
    );
    for index in ["(0,)", "(0,1)", "()"] {
        rejected(
            &format!("fn f(items:ref List[int])->void{{let _=items[{index}]}}"),
            "T001",
            "int",
        );
    }
    for selector in ["0x1", "1e0", "1_0"] {
        rejected(
            &format!("fn f()->void{{let _=(1,2).{selector}}}"),
            "parse",
            "decimal digits only",
        );
    }
    for source in [
        "struct Bad{0:int}",
        "import std.0;fn f()->void{()}",
        "fn 0()->void{()}",
    ] {
        rejected(source, "parse", "identifier");
    }
}

#[test]
fn tuple_formatting_preserves_singletons_selectors_and_invalid_integer_base_grouping() {
    for source in [
        "type T=((int,),(),(bool,int),);fn f(x:T)->void{let ((a,),(),(b,c),)=x;let _=(a,b,c,);()}",
        "fn f()->void{let _=((1,2),(3,4)).00.01;let _=(1).0;let _=1.0;()}",
        "fn f()->void{let _=((1,),). # after dot\n0. # after nested dot\n0;()}",
        "fn f(x:(bool,int))->int{match x{(true | false,n)=>{n}}}",
        "fn f()->void{let _=g[((int,),())](((1,),()));()}",
    ] {
        let formatted = vero::format_source(source).unwrap();
        assert_eq!(
            vero::format_source(&formatted).unwrap(),
            formatted,
            "{source}"
        );
        if source.contains("(1).0") {
            assert!(formatted.contains("(1).0"), "{formatted}");
        }
    }
}

#[test]
fn delayed_tuple_patterns_resolve_early_component_holes_after_generic_transport() {
    check_source(
        "fn id[T](value:T)->T{value};fn pair[origin a](a:mut[a] int,b:mut[a] int)->(mut[a] int,mut[a] int){(a,b)};fn again[origin a](a:mut[a] int)->(mut[a] int,void){(a,())};fn f(a:mut int,b:mut int)->void{let call:for[origin a] fnptr(mut[a] int,mut[a] int)->(mut[a] int,mut[a] int)=pair;let p=id(call(a,b));let left=p.0;let (value,())=again(left);deref value=9;()}",
    )
    .unwrap();
}

#[test]
fn tuple_formation_requires_sized_children_before_body_reachability() {
    for source in [
        "type Bad=(Slice[int],int);fn main()->i64{0}",
        "fn unused(x:(Slice[int],))->void{()}",
        "struct Bad{value:(Slice[int],)};fn main()->i64{0}",
        "fn f()->void{if false{let _:(Slice[int],)=loop{}}}",
    ] {
        rejected(source, "T001", "Sized");
    }
    check_source("type Views[origin a,T]=(ref[a] Slice[T],ref[a] T);fn f[origin a,T](x:ref[a] Slice[T],y:ref[a] T)->Views[origin a,T]{(x,y)}").unwrap();
}

const PRODUCTS: &str = "struct Empty{};fn pair()->(Empty,Empty){(Empty{},Empty{})};";

#[test]
fn sparse_tuple_holes_siblings_and_repair_follow_owned_field_rules() {
    for (body, code, operation) in [
        ("let p=pair();let left=p.0;let _=p", "B001", "let _=p"),
        (
            "let p=pair();let left=p.0;let _=ref p",
            "B001",
            "let _=ref p",
        ),
        (
            "let p=pair();let left=p.0;let again=p.0",
            "B001",
            "let again=p.0",
        ),
        (
            "let p=pair();let left=p.0;p.0=Empty{}",
            "B004",
            "p.0=Empty{}",
        ),
        (
            "var p=(pair(),Empty{});let inner=p.0;p.0.0=Empty{}",
            "B001",
            "p.0.0=Empty{}",
        ),
        (
            "var p=pair();let whole=p;p.0=Empty{}",
            "B001",
            "p.0=Empty{}",
        ),
        (
            "let p=(Empty{},);let leaf=p.0;let again=p.0",
            "B001",
            "let again=p.0",
        ),
        (
            "let p=pair();if flag{let left=p.0};let _=p",
            "B001",
            "let _=p",
        ),
        (
            "let p=pair();loop{let left=p.0;if flag{break}}",
            "B001",
            "let left=p.0",
        ),
        (
            "var p=pair();while flag{let left=p.0;if repair{p.0=Empty{}}}",
            "B001",
            "let left=p.0",
        ),
    ] {
        rejected_at(
            &format!("{PRODUCTS}fn f(flag:bool,repair:bool)->void{{{body};()}}"),
            code,
            if code == "B001" {
                "moved"
            } else {
                "var storage"
            },
            operation,
        );
    }
    for body in [
        "let p=pair();let left=p.0;let right=p.1",
        "let p=pair();let left=p.0;let right=ref p.1;let _=right",
        "var p=pair();let left=p.0;p.0=Empty{};let whole=p",
        "var p=(pair(),Empty{});let inner=p.0;p.0=pair();let whole=p",
        "var p=pair();if flag{let left=p.0};p.0=Empty{};let whole=p",
        "var p=pair();while flag{let left=p.0;p.0=Empty{}};let whole=p",
        "var p=(pair(),Empty{});let left=p.0.0;p.0=pair();let whole=p",
        "var p=pair();let left=p.0;p=pair();let whole=p",
    ] {
        check_source(&format!("{PRODUCTS}fn f(flag:bool)->void{{{body};()}}")).unwrap();
    }
}

#[test]
fn tuple_copy_is_componentwise_but_nominal_affinity_and_generic_transfers_remain() {
    check_source("fn copy[T](value:(T,))->(T,) where T:Copy{let again=value;value};fn f()->void{let p=((),(1,true));let a=p;let b=p;()}").unwrap();
    for (source, operation) in [
        (
            "struct Empty{};fn f()->void{let p=(Empty{},);let a=p;let b=p}",
            "let b=p",
        ),
        (
            "fn invalid[T](p:(T,int))->void{let a=p.0;let b=p.0}",
            "let b=p.0",
        ),
        (
            "fn invalid[T](p:(T,))->void{let a=p.0;let b=p.0};fn f()->void{invalid((1,))}",
            "let b=p.0",
        ),
    ] {
        rejected_at(source, "B001", "moved", operation);
    }
    let source = "@must_use struct Marked{};fn f()->void{(Marked{},);()}";
    let program = check_source(source).unwrap();
    assert_eq!(
        program
            .warnings()
            .iter()
            .map(|warning| (warning.code, &source[warning.span.start..warning.span.end],))
            .collect::<Vec<_>>(),
        [("W001", "(Marked{},)")],
    );
}

#[test]
fn tuple_extraction_cannot_make_borrowed_indexed_or_drop_ancestors_partial() {
    for (source, message, operation) in [
        (
            "struct Empty{};fn f(p:ref (Empty,))->Empty{p.0}",
            "borrowed storage",
            "p.0",
        ),
        (
            "struct Empty{};fn f(p:mut (Empty,))->Empty{p.0}",
            "borrowed storage",
            "p.0",
        ),
        (
            "struct Empty{};fn f(p:ref List[(Empty,)])->Empty{p[0].0}",
            "indexed sequence storage",
            "p[0].0",
        ),
        (
            "struct Empty{};struct Hook{p:(Empty,)};impl Drop for Hook{fn drop(self:mut Hook)->void{()}};fn f(p:Hook)->Empty{p.p.0}",
            "custom Drop",
            "p.p.0",
        ),
    ] {
        rejected_at(source, "B001", message, operation);
    }
    check_source("struct Token{};impl Drop for Token{fn drop(self:mut Token)->void{()}};fn first(p:(Token,))->Token{p.0}").unwrap();
}

#[test]
fn tuple_patterns_check_arity_coverage_and_borrow_descriptor_slots() {
    check_source("fn f(p:(bool,(int,)))->int{match p{(true,(n,)) if n>0=>{n},(true | false,(n,))=>{n}}};fn unit(p:())->void{match p{()=>{()}}};fn uninhabited(p:(never,int))->void{match p{}}").unwrap();
    check_source("fn f[origin a,origin b](p:ref[a] (mut[b] int,int))->ref[a] mut[b] int{let (first,_)=p;first};fn g[origin a,origin b](p:mut[a] (mut[b] int,int))->mut[a] mut[b] int{let (first,_)=p;first}").unwrap();
    for source in [
        "fn f(p:(int,int))->void{let (a,)=p}",
        "fn f(p:(int,))->void{match p{(a,b)=>{()}}}",
        "fn f(p:void)->void{let (a,)=p}",
    ] {
        rejected(source, "T001", "same arity");
    }
    rejected(
        "fn f(p:(bool,int))->void{match p{(true,n)=>{()}}}",
        "T004",
        "every case",
    );
    rejected(
        "fn f(p:(bool,int))->void{let (true,n)=p}",
        "T004",
        "refutable",
    );
    rejected("fn f[T](p:T)->void{let (a,b)=p}", "T001", "same arity");
    check_source("fn f(p:(bool,int))->int{let (true,n)=p else{return 0};n}").unwrap();
    check_source("fn f()->void{let (x,y)=loop{}}").unwrap();
    check_source("fn f()->void{var values=List[_].new();let tuple=values[0];let n=tuple.0;values.try_push((1,true)).unwrap();let _:int=n;()}").unwrap();
    rejected_at(
        "fn f[origin a,origin b](p:ref[a] (mut[b] int,))->mut[a] int{let (x,)=p; mut deref deref x}",
        "B004",
        "exclusive mut",
        "mut deref deref x",
    );
}

#[test]
fn tuple_syntax_depth_and_nested_type_binding_validation_use_the_existing_guards() {
    for source in [
        format!("type Deep={}int{};", "(".repeat(40), ",)".repeat(40)),
        format!(
            "fn f()->void{{let _={}1{};()}}",
            "(".repeat(40),
            ",)".repeat(40)
        ),
        format!(
            "fn f(x:int)->void{{let {}leaf{}=x}}",
            "(".repeat(40),
            ",)".repeat(40)
        ),
        format!(
            "fn f(x:int)->void{{match x{{{}leaf{}=>{{()}}}}}}",
            "(".repeat(40),
            ",)".repeat(40)
        ),
    ] {
        rejected(&source, "T010", "nesting");
        assert!(vero::format_source(&source).is_err());
    }
}

#[test]
fn tuple_interfaces_derive_copy_and_expose_private_components_without_body_privileges() {
    check_source("fn copy[T](value:T)->void where (T,):Copy{let a=value;let b=value;()}").unwrap();
    check_source("@derive(Copy) struct Wrap[T]{value:(T,)};fn copy[T](value:Wrap[T])->void where T:Copy{let a=value;let b=value;()}").unwrap();
    rejected("@derive(Copy) struct Wrap{value:(Bytes,)}", "T001", "Copy");
    rejected(
        "struct Secret{};pub fn leak()->(Secret,){(Secret{},)}",
        "N003",
        "private type",
    );
    rejected(
        "struct Secret{};pub type Leak=(Secret,);",
        "N003",
        "private type",
    );
    rejected("type A=(B,);type B=(A,);", "T001", "recursive");
    rejected("struct A{value:(A,)}", "T001", "infinite inline");
    rejected(
        "impl Drop for (int,int){fn drop(self:mut (int,int))->void{()}}",
        "T001",
        "nominal",
    );
}

#[test]
fn tuple_acquisition_is_jointly_ready_before_immediate_projection() {
    for suffix in [";deref deref value.0+deref value.1", ".0;deref deref value"] {
        let source = format!(
            "fn main()->i64{{var n=1;let parent=mut n;let value=(ref parent,mut deref parent){suffix}}}"
        );
        let error = check_source(&source)
            .err()
            .expect("later component suspends the prepared observation");
        assert_eq!(error.code, "B002", "{error:?}");
        assert_eq!(
            &source[error.span.start..error.span.end],
            "(ref parent,mut deref parent)"
        );
        assert!(error.message.contains("jointly usable"), "{error:?}");
    }
    let source = "enum Maybe[T]{Empty,Full(T)};fn main()->i64{var n=1;var spare=2;let parent=mut n;let other=mut spare;var saved=(ref other,());var child=Maybe.Empty;deref {child=Maybe.Full(mut deref parent);mut saved}=(ref parent,());match child{Maybe.Empty=>{()},Maybe.Full(p)=>{deref p=3}};deref deref saved.0}";
    let error = check_source(source)
        .err()
        .expect("destination preparation suspends the acquired tuple RHS");
    assert_eq!(error.code, "B002", "{error:?}");
    assert_eq!(&source[error.span.start..error.span.end], "(ref parent,())");
    for tail in [
        "let p=(parent,mut deref child);()",
        "let p=(parent,mut deref child).0;()",
    ] {
        let source =
            format!("fn f()->void{{var n=1;let parent=mut n;let child=mut deref parent;{tail}}}");
        rejected_at(&source, "B002", "live loan", tail);
    }
    rejected_at(
        "fn make()->(int,){(1,)};fn f()->void{let p=ref make().0;let _=deref p}",
        "B003",
        "temporary",
        "let p=ref make().0",
    );
    rejected_at(
        "fn f()->void{var n=1;var spare=2;var p=(mut n,);let child={let (slot,)=mut p;mut deref deref slot};p.0=mut spare;deref child=3}",
        "B002",
        "borrowed descriptor storage",
        "p.0=mut spare",
    );
    rejected_at(
        "fn f()->void{var n=1;let p=(ref n,);n=2;let _=deref p.0}",
        "B002",
        "loan",
        "n=2",
    );
}

#[test]
fn native_tuple_views_support_named_and_indirect_independent_exclusive_results() {
    let directory = Directory::new();
    let binary = directory.build(include_str!("../fixtures/tuples/views.vro"), "tuple-views");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"11\n21\n12\n22\n",
        b"",
    );
}

#[test]
fn native_imported_tuple_helpers_preserve_affine_rows_with_nonstatic_borrowing() {
    let directory = Directory::new();
    directory.write(
        "product.vro",
        include_str!("../fixtures/tuples/product.vro"),
    );
    let source = directory.write(
        "borrowed.vro",
        include_str!("../fixtures/tuples/borrowed.vro"),
    );
    let binary = directory.build_file(&source, "borrowed-tuples");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"11\n21\n11\n3\n2\n1\n",
        b"",
    );
}

#[test]
fn native_tuple_ownership_patterns_callbacks_and_logical_zst_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/tuples/ownership.vro"),
        "tuple-ownership",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"2\n0\n5\n4\n3\n6\n7\n8\n9\n11\n12\n10\n13\n13\n13\n13\n14\n15\n6\n15\n31\n7\n1\n",
        b"",
    );
}

#[test]
fn native_tuple_patterns_select_once_adjust_references_and_dispose_only_selected_residue() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/tuples/patterns.vro"),
        "tuple-patterns",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"3\n1\n1\n2\n4\n6\n7\n0\n9\n10\n8\n",
        b"",
    );
}

#[test]
fn native_tuple_conditional_presence_temporary_residue_and_interrupted_subtree_repairs() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/tuples/transfers.vro"),
        "tuple-transfers",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n2\n3\n4\n2\n1\n3\n4\n6\n0\n5\n9\n7\n8\n0\n10\n12\n14\n15\n13\n11\n16\n18\n19\n17\n",
        b"",
    );
}

#[test]
fn native_tuple_extraction_and_release_retain_actual_backing_loans() {
    let directory = Directory::new();
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/tuples/resources.vro");
    let binary = directory.build_file(&fixture, "tuple-resources");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"A\nB\nA\nAC\nBD\n",
        b"",
    );
    directory.write(
        "explicit_pool.vro",
        include_str!("../../examples/resources/explicit_pool.vro"),
    );
    directory.write(
        "product.vro",
        include_str!("../fixtures/tuples/product.vro"),
    );
    let source = include_str!("../fixtures/tuples/resources.vro")
        .replace(
            "../../../examples/resources/explicit_pool.vro",
            "explicit_pool.vro",
        )
        .replace(
            "        print_view(selected.get().view())?",
            "        b.push(90).unwrap()\n        print_view(selected.get().view())?",
        );
    let operation = "b.push(90)";
    let start = source.find(operation).unwrap();
    let before = &source[..start];
    let line = before.bytes().filter(|&byte| byte == b'\n').count() + 1;
    let column = before.rsplit('\n').next().unwrap().len() + 1;
    let path = directory.write("retained.vro", source);
    let location = format!(
        "{}:{line}:{column}: B002:",
        path.canonicalize().unwrap().display()
    );
    // Intended-negative source is checked only, never executed.
    let output = Command::new(env!("CARGO_BIN_EXE_vero"))
        .arg("check")
        .arg(path)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.starts_with(&location), "{stderr}");
}

#[test]
fn unused_record_and_tuple_temporaries_destroy_each_initialized_sibling_once() {
    let source = include_str!("../fixtures/tuples/discard.vro");
    let program = check_source(source).unwrap();
    for statement in [
        "(Token{n:1},Token{n:2})",
        "Pair{left:Token{n:3},right:Token{n:4}}",
        "((Token{n:5},Token{n:6}),Token{n:7})",
    ] {
        assert!(
            program
                .warnings()
                .iter()
                .any(|warning| warning.code == "W001"
                    && &source[warning.span.start..warning.span.end] == statement),
            "{statement}"
        );
    }
    let directory = Directory::new();
    let binary = directory.build(source, "discard-products");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n12\n13\n0\n11\n14\n15\n16\n17\n18\n19\n",
        b"",
    );
}

#[test]
fn compact_tuple_products_preserve_shared_type_dags_without_eager_presence_expansion() {
    for depth in [8, 12, 16] {
        let mut source = "struct D0{};".to_owned();
        for level in 1..=depth {
            source.push_str(&format!(
                "struct D{level}{{pair:(D{},D{})}};",
                level - 1,
                level - 1
            ));
        }
        source.push_str(&format!("fn unused(value:D{depth})->void{{let selected=value.pair.0.pair.0;let sibling=value.pair.1}};fn main()->i64{{let pointer=unused;0}}"));
        if depth == 12 {
            let directory = Directory::new();
            // Building exercises native layout/ownership formation. Its main
            // only stores a function pointer, so running it adds no DAG coverage.
            directory.build(&source, "compact-tuple-dag");
        } else {
            check_source(&source).unwrap();
        }
    }
}
