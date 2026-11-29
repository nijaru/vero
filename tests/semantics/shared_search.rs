use crate::support::{Directory, expect};
use std::process::Command;

const ALGORITHM: &str = include_str!("../../examples/basics/search_algorithm.vro");
const SEARCH: &str = include_str!("../fixtures/shared_search/search.vro");

#[test]
fn native_generic_shared_search_preserves_affine_rows_across_module_and_helper_boundaries() {
    let directory = Directory::new();
    directory.write("examples/basics/search_algorithm.vro", ALGORITHM);
    directory.write("tests/fixtures/shared_search/search.vro", SEARCH);
    let main = directory.write(
        "tests/fixtures/shared_search/main.vro",
        include_str!("../fixtures/shared_search/main.vro"),
    );
    let binary = directory.build_file(&main, "shared-search");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"0\n0\n2\n3\n4\n0\n-1\n0\n0\n2\n3\n4\n2\n1\n-1\n2\n70\n71\n72\n73\n74\n",
        b"",
    );
}

#[test]
fn shared_list_projection_checks_lifetimes_access_and_joint_element_types() {
    use crate::rejected_at;

    rejected_at(
        "fn fresh(_flag:bool)->List[int]{List[_].new()};fn escaped()->ref[static] Slice[int]{fresh(true)}",
        "B003",
        "origin",
        "fresh(true)",
    );
    rejected_at(
        "fn len(v:ref Slice[int],n:int)->int{v.len()+n};fn main()->i64{var values:List[int]=List[_].new();i64.from(len(values,{values.try_push(1).unwrap();0}))}",
        "B002",
        "overlapping call arguments",
        "values.try_push(1)",
    );
    rejected_at(
        "fn id[T](value:T)->T{value};fn main()->i64{let values:List[int]=List[_].new();let owned=id(values);i64.from(values.len())}",
        "B001",
        "moved",
        "values.len()",
    );

    for pair in ["ints, wide", "wide, ints"] {
        let source = format!(
            "fn len[T](a:ref Slice[T],b:ref Slice[T])->int{{a.len()+b.len()}};fn main()->i64{{let ints:List[int]=List[_].new();let wide:List[i64]=List[_].new();i64.from(len({pair}))}}"
        );
        let error = vero::check_source(&source)
            .err()
            .expect("different element types");
        assert_eq!(error.code, "T001", "{error:?}");
        assert!(
            error.message.contains("expected int, found i64")
                || error.message.contains("expected i64, found int"),
            "{error:?}"
        );
    }
}

#[test]
fn shared_search_results_retain_sequence_and_backing_loans_until_their_last_use() {
    let prelude = r#"
import "search.vro" as search
struct Token{id:i64}
impl Drop for Token{fn drop(self:mut Token)->void{let _=print_i64(self.id)}}
struct Row[origin data]{key:ref[data] int,token:Token}
fn before(row:ref Row,key:ref int)->bool{deref row.key<deref key}
"#;
    let use_result = "match found{Ok(row)=>{let _=print_int(deref row.key)},Err(_)=>{}}";
    for mutation in [
        "rows.try_push(Row{key:ref key,token:Token{id:72}}).unwrap()",
        "key=9",
    ] {
        for live_after_mutation in [false, true] {
            let directory = Directory::new();
            directory.write("examples/basics/search_algorithm.vro", ALGORITHM);
            directory.write("tests/fixtures/shared_search/search.vro", SEARCH);
            let steps = if live_after_mutation {
                format!("    {mutation}\n    {use_result}")
            } else {
                format!("    {use_result}\n    {mutation}")
            };
            let source = format!(
                "{prelude}\nfn main()->i64{{\n    var key:int=2\n    var rows:List[Row]=List[_].new()\n    rows.try_push(Row{{key:ref key,token:Token{{id:71}}}}).unwrap()\n    let found=search.first_not_before(rows,ref 2,before)\n{steps}\n    0\n}}\n"
            );
            let main = directory.write("tests/fixtures/shared_search/main.vro", &source);
            let result = vero::compile(&main);
            if live_after_mutation {
                let error = result
                    .err()
                    .expect("a retained row protects its sequence and stored key");
                assert!(error.contains(": B002:"), "{source}\n{error}");
                assert!(
                    error.contains(&format!("|     {mutation}\n")),
                    "must reject the conflicting mutation, not the search: {source}\n{error}"
                );
            } else {
                result.unwrap_or_else(|error| {
                    panic!("last use must release the search result's loans: {source}\n{error}")
                });
            }
        }
    }
}
