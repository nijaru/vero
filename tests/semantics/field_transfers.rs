use crate::support::{Directory, expect};
use std::process::Command;
use vero::check_source;

#[test]
fn compact_affine_product_dags_check_without_expanding_untouched_fields() {
    for depth in [4, 8, 12] {
        let mut source = "struct D0{};".to_string();
        for level in 1..=depth {
            source.push_str(&format!(
                "struct D{level}{{left:D{},right:D{}}};",
                level - 1,
                level - 1
            ));
        }
        let intact = format!("{source}fn unused(value:D{depth})->void{{()}};fn main()->i64{{0}}");
        check_source(&intact).unwrap();
        if depth == 12 {
            let source = format!(
                "{source}fn unused(value:D{depth})->void{{let selected=value.left.left.left;let sibling=value.right}};fn main()->i64{{let pointer=unused;0}}"
            );
            let directory = Directory::new();
            let binary = directory.build(&source, "compact-affine-dag");
            expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
        }
    }
}

#[test]
fn generic_fields_transfer_and_remaining_owners_keep_lexical_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/field_transfers/generic.vro"),
        "generic-fields",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"2\n0\n5\n4\n3\n1\n",
        b"",
    );
}

#[test]
fn branches_backedges_and_strong_replacement_drop_only_present_fields() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/field_transfers/paths.vro"),
        "field-paths",
    );
    expect(&Command::new(binary).output().unwrap(), 0,
        b"1\n2\n3\n4\n2\n1\n3\n4\n5\n7\n6\n5\n7\n6\n10\n12\n13\n11\n23\n24\n22\n20\n21\n31\n32\n33\n34\n35\n30\n41\n40\n", b"");
}

#[test]
fn owning_temporary_fields_and_interrupted_repairs_use_expression_regions() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/field_transfers/regions.vro"),
        "field-regions",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"2\n0\n1\n3\n0\n4\n6\n7\n0\n5\n10\n8\n9\n0\n11\n14\n12\n13\n0\n22\n0\n20\n21\n31\n0\n30\n",
        b"",
    );
}

#[test]
fn field_presence_stays_correlated_with_actual_hook_and_descriptor_data() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/field_transfers/correlated.vro"),
        "field-correlations",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"100\n10\n10\n100\n100\n10\n10\n100\n10\n0\n100\n10\n11\n22\n33\n",
        b"",
    );
}

#[test]
fn imported_generic_fields_preserve_affine_rows_exclusive_slices_and_function_pointers() {
    let directory = Directory::new();
    directory.write(
        "product.vro",
        include_str!("../fixtures/field_transfers/product.vro"),
    );
    let source = directory.write(
        "borrowed.vro",
        include_str!("../fixtures/field_transfers/borrowed.vro"),
    );
    let binary = directory.build_file(&source, "borrowed-fields");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"11\n21\n4\n11\n5\n100\n7\n3\n23\n12\n",
        b"",
    );
}

#[test]
fn extracted_leases_allow_explicit_sibling_release_and_retain_backing_loans() {
    let directory = Directory::new();
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/field_transfers/resources.vro");
    let binary = directory.build_file(&fixture, "field-resources");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"A\nB\nA\nAC\nBD\n",
        b"",
    );

    // Releasing the sibling returns its item to the pool, still borrowing B.
    directory.write(
        "explicit_pool.vro",
        include_str!("../../examples/resources/explicit_pool.vro"),
    );
    directory.write(
        "product.vro",
        include_str!("../fixtures/field_transfers/product.vro"),
    );
    let source = include_str!("../fixtures/field_transfers/resources.vro")
        .replace(
            "../../../examples/resources/explicit_pool.vro",
            "explicit_pool.vro",
        )
        .replace(
            "        print_view(selected.get().view())?",
            "        b.push(90).unwrap()\n        print_view(selected.get().view())?",
        );
    let path = directory.write("retained-resource.vro", source);
    let output = Command::new(env!("CARGO_BIN_EXE_vero"))
        .arg("check")
        .arg(path)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("B002:"), "{stderr}");
    assert!(stderr.contains("b.push(90)"), "{stderr}");
}

const PRODUCTS: &str = "struct Empty{};struct Pair{left:Empty,right:Empty};struct Outer{inner:Pair,last:Empty};fn pair()->Pair{Pair{left:Empty{},right:Empty{}}};";

#[test]
fn partial_storage_is_not_a_ready_whole_and_missing_ancestors_cannot_be_rebuilt() {
    for (body, code, selected) in [
        ("let p=pair();let left=p.left;let _=p", "B001", "p"),
        ("let p=pair();let left=p.left;let _=ref p", "B001", "ref p"),
        (
            "let p=pair();let left=p.left;let again=p.left",
            "B001",
            "p.left",
        ),
        (
            "let p=pair();let left=p.left;p.left=Empty{}",
            "B004",
            "p.left",
        ),
        (
            "var p=Outer{inner:pair(),last:Empty{}};let inner=p.inner;p.inner.left=Empty{}",
            "B001",
            "p.inner.left",
        ),
        ("var p=pair();let whole=p;p.left=Empty{}", "B001", "p.left"),
        ("let empty=Empty{};let _=empty;let _=empty", "B001", "empty"),
        ("let p=pair();if flag{let left=p.left};let _=p", "B001", "p"),
        (
            "let p=pair();if flag{let left=p.left}else{let right=p.right};let _=p.left",
            "B001",
            "p.left",
        ),
        (
            "let p=pair();loop{let left=p.left;if flag{break}}",
            "B001",
            "p.left",
        ),
        (
            "var p=pair();while flag{let left=p.left;if repair{p.left=Empty{}}}",
            "B001",
            "p.left",
        ),
    ] {
        let source = format!("{PRODUCTS}fn f(flag:bool,repair:bool)->void{{{body};()}}");
        let error = check_source(&source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
        assert_eq!(
            &source[error.span.start..error.span.end],
            selected,
            "{source}\n{error:?}"
        );
    }
}

#[test]
fn sibling_access_copy_proofs_and_subtree_repairs_follow_source_acquisition() {
    for body in [
        "let p=pair();let left=p.left;let right=p.right",
        "let p=pair();let left=p.left;let right=ref p.right;let _=right",
        "var p=pair();let left=p.left;p.left=Empty{};let whole=p",
        "var p=Outer{inner:pair(),last:Empty{}};let inner=p.inner;p.inner=pair();let whole=p",
        "var p=pair();if flag{let left=p.left};p.left=Empty{};let whole=p",
        "var p=pair();if flag{let left=p.left;p.left=Empty{}};let whole=p",
        "var p=pair();while flag{let left=p.left;p.left=Empty{}};let whole=p",
        "var p=Outer{inner:pair(),last:Empty{}};let left=p.inner.left;p.inner=pair();let whole=p",
        "var p=pair();let left=p.left;p=pair();let whole=p",
    ] {
        let source = format!("{PRODUCTS}fn f(flag:bool)->void{{{body};()}}");
        check_source(&source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
    check_source(&format!(
        "{PRODUCTS}fn f()->void{{let p=pair();let left=p.left;p.left={{return}}}}"
    ))
    .unwrap();
    check_source("struct P{left:Empty,n:int};struct Empty{};fn f(p:P)->int{let moved=p.left;p.n}")
        .unwrap();
    check_source("struct Hold[T]{value:T};fn f[T:Copy](p:Hold[T])->Hold[T]{let copied=p.value;p};fn main()->i64{f(Hold{value:1}).value}").unwrap();
    let source = "struct Hold[T]{value:T};fn f[T](p:Hold[T])->T{let first=p.value;p.value};fn main()->i64{f(Hold{value:1})}";
    let error = check_source(source)
        .err()
        .expect("specialization changed generic acquisition");
    assert_eq!(error.code, "B001");
    assert_eq!(error.span.start, source.rfind("p.value").unwrap());
}

#[test]
fn only_owned_field_edges_may_have_holes_and_hooks_keep_intact_ancestors() {
    for (source, code) in [
        (
            "struct Owner{data:Bytes};impl Drop for Owner{fn drop(self:mut Owner)->void{let extracted=self.data}}",
            "B001",
        ),
        (
            "struct E{};struct Read[origin a]{owner:ref[a] Bytes};impl[origin a] Drop for Read[origin a]{fn drop(self:mut Read[origin a])->void{let _=self.owner.len()}};struct P[origin a]{read:Read[origin a],empty:E};fn f()->void{let owner=Bytes.new();let p=P{read:Read{owner:ref owner},empty:E{}};let moved=p.empty;let taken=owner}",
            "B002",
        ),
        ("struct E{};struct P{e:E};fn f(p:mut P)->E{p.e}", "B001"),
        ("struct E{};fn f(var items:List[E])->E{items[0]}", "B001"),
        (
            "struct E{};struct P{e:E};impl Drop for P{fn drop(self:mut P)->void{}};fn f(p:P)->E{p.e}",
            "B001",
        ),
        (
            "struct E{};struct P{e:E};impl Drop for P{fn drop(self:mut P)->void{}};struct O{p:P};fn f(o:O)->E{o.p.e}",
            "B001",
        ),
        (
            "struct H{data:Bytes};fn make()->H{H{data:Bytes.new()}};fn f()->int{let view=make().data.view();view.len()}",
            "B003",
        ),
        (
            "struct H[origin a]{p:mut[a] int};fn f()->int{var n:int=0;let h=H{p:mut n};let child=mut deref h.p;let moved=h.p;deref child}",
            "B002",
        ),
        (
            "struct P[origin a]{first:mut[a] int,second:mut[a] int};fn f()->int{var n:int=0;let p=mut n;let _=(P{first:mut deref p,second:mut deref p}).first;0}",
            "B002",
        ),
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
    }
    let captured = "struct Row{values:List[int]};struct R{rows:List[Row]};fn f(r:R)->int{r.rows[0].values[{let extracted=r.rows;0}]}";
    let error = check_source(captured)
        .err()
        .expect("containing indexed storage moved");
    assert_eq!(error.code, "B002");
    assert_eq!(error.span.start, captured.rfind("r.rows").unwrap());
    assert_eq!(&captured[error.span.start..error.span.end], "r.rows");
    check_source("struct Hook{n:int};impl Drop for Hook{fn drop(self:mut Hook)->void{}};struct P{hook:Hook};fn f(p:P)->Hook{p.hook};fn copy(p:ref Hook)->int{p.n}").unwrap();
}

#[test]
fn zero_sized_drop_fields_have_distinct_logical_flags() {
    let directory = Directory::new();
    let source = "struct A{};struct B{};impl Drop for A{fn drop(self:mut A)->void{let _=print_int(1)}};impl Drop for B{fn drop(self:mut B)->void{let _=print_int(2)}};struct P{a:A,b:B};fn main()->Result[i64,IoError]{{let p=P{a:A{},b:B{}};let extracted=p.a;print_int(0)?};Ok(0)}";
    let binary = directory.build(source, "zero-fields");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"0\n1\n2\n",
        b"",
    );
}
