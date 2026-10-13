mod support;

use std::process::Command;
use support::{Directory, expect};

#[test]
fn local_components_follow_insertions_assignments_and_later_contracts() {
    let declarations = r#"
#[copy]
struct Row { n: I64 }
fn integers(values: &List[U16]) -> I64 { I64.from(values.at(0)) }
fn result(value: Result[U8, IoError]) -> I64 {
    match value { Ok(n) => { I64.from(n) }, Err(_) => { 0 } }
}
fn consume(value: Result[Bytes, Bool]) -> I64 {
    match move value { Ok(data) => { I64.from(data.len()) }, Err(_) => { 0 } }
}
fn number(n: U8) -> Unit {}
fn empty(value: Result[Never, Unit]) -> I64 { 0 }
fn dead(values: &List[Never]) -> I64 { 0 }
fn pair(left: I64, right: I64) -> I64 { left + right }
"#;
    for body in [
        "var values=list();values.push(65535);integers(&values)",
        "var values=list();let n=values.at(0);number(n);values.push(7);0",
        "var values=list();let row=values.at(0);let n=row.n;values.push(Row{n:7});n",
        "var values=list();let n=values.at(0);values.push(true);if n{1}else{0}",
        "var values=list();let row=values.at(0);let p=&row;let n=p.n;values.push(Row{n:7});n",
        "let value=Ok(255);result(value)",
        "let value=Err(());pair(match value{Ok(_)=>{true},Err(_)=>{1}},empty(value))",
        "let value=Err(());pair(match value{Err(_)=>{1}},empty(value))",
        "var values=list();pair(if values.at(0){true}else{1},dead(&values))",
        "var values=list();let _=if true{values.at(0)}else{true};dead(&values)",
        "var values=list();let _=loop{if true{break values.at(0)}else{break true}};dead(&values)",
        "var values=list();pair(values.at(0)+1,dead(&values))",
        "var values=list();let n=-values.at(0);values.push(1);n",
        "var values=list();let tag:Result[I64,Bool]=Ok(1);let _=match tag{Ok(_)=>{values.at(0)},Err(_)=>{2}};integers(&values)",
        "var values=list();values.push(list());let _:List[List[Bool]]=values;0",
        "var values=list();let item=values.at(0);let count=match item{Ok(n)=>{n},Err(_)=>{0}};values.push(Err(false));let _:List[Result[I64,Bool]]=values;count",
        "let value=Err(IoError.Read);result(value)",
        "let value=if true{Ok(7)}else{Err(IoError.Read)};result(value)",
        "var value=Ok(bytes());value=Err(false);consume(value)",
        "var values=list();var inner=list();inner.push(7);values.push(inner);I64.from(values.len())",
        "var saved=list();saved.push(b\"A\");var data=bytes();saved.push(data.view());I64.from(saved.at(0).len())",
        "var data=bytes();var saved=list();saved.push(data.view());saved.push(b\"A\");I64.from(saved.at(0).len())",
        "let error=Err(false);var values=list();values.push(error);let _:List[Result[I64,Bool]]=values;0",
    ] {
        vero::check_source(&format!("{declarations}\nfn main()->I64{{{body}}}"))
            .unwrap_or_else(|error| panic!("{body}: {}: {}", error.code, error.message));
    }
}

#[test]
fn unresolved_conflicting_and_recursive_components_diagnose_without_defaults() {
    for body in [
        "let values=list();0",
        "let value=Ok(7);0",
        "let value=Err(false);0",
        "var values=list();values.push(true);values.push(1);0",
        "var value=Ok(7);value=Err(false);value=Err(1);0",
        "var values=list();values.push(values);0",
        "var a=list();var b=list();a.push(b);b.push(a);0",
    ] {
        let error = vero::check_source(&format!("fn main()->I64{{{body}}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(error.code, "T001", "{body}: {}", error.message);
    }
}

#[test]
fn inferred_types_do_not_repair_ownership_or_extend_borrowed_storage() {
    for (body, code) in [
        (
            "var values=list();values.push(bytes());let other=values;I64.from(values.len()+other.len())",
            "B001",
        ),
        (
            "var saved=list();{let data=bytes();saved.push(data.view())};I64.from(saved.at(0).len())",
            "B003",
        ),
        (
            "var saved=list();saved.push(bytes().view());I64.from(saved.len())",
            "B003",
        ),
        (
            "var data=bytes();var saved=list();saved.push(data.view());data.push(65);I64.from(saved.at(0).len())",
            "B002",
        ),
        (
            "var values=list();values.push(bytes());let stolen=values.at(0);I64.from(stolen.len())",
            "B001",
        ),
    ] {
        let error = vero::check_source(&format!("fn main()->I64{{{body}}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(error.code, code, "{body}: {}", error.message);
    }
}

#[test]
fn native_component_inference_matches_annotations_and_once_only_cleanup() {
    let source = r#"
struct Item { id: I64 }
impl Drop for Item { fn drop(self: &mut Item) -> Unit { let _=print_i64(self.id) } }
fn first(values: &List[U16]) -> I64 { I64.from(values.at(0)) }
fn consume(value: Result[Item, Bool]) -> I64 {
    match move value { Ok(item) => { item.id }, Err(flag) => { if flag { 2 } else { 3 } } }
}
fn main() -> Result[I64, IoError] {
    var values LIST_TYPE = list()
    values.push(65535)
    print_i64(first(&values))?
    var value RESULT_TYPE = Ok(Item { id: 11 })
    value = Err(true)
    print_i64(consume(value))?
    let next RESULT_TYPE = Ok(Item { id: 22 })
    print_i64(consume(next))?
    var data = bytes()
    data.push(65)
    var views VIEW_TYPE = list()
    views.push(b"B")
    views.push(data.view())
    print_view(views.at(0))?
    print_view(views.at(1))?
    Ok(0)
}
"#;
    let directory = Directory::new();
    for (name, list, result, view) in [
        ("inferred", "", "", ""),
        (
            "annotated",
            ":List[U16]",
            ":Result[Item,Bool]",
            ":List[ByteView]",
        ),
    ] {
        let source = source
            .replace("LIST_TYPE", list)
            .replace("RESULT_TYPE", result)
            .replace("VIEW_TYPE", view);
        let executable = directory.build(&source, name);
        expect(
            &Command::new(executable).output().unwrap(),
            0,
            b"65535\n11\n2\n22\n22\nBA",
            b"",
        );
    }
}
