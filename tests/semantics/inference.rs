use crate::support;

use std::process::Command;
use support::{Directory, expect};

#[test]
fn local_components_follow_insertions_assignments_and_later_contracts() {
    let declarations = r#"
@derive(Copy)
struct Row { n: i64 }
fn integers(values: ref List[u16]) -> i64 { i64.from(values[0]) }
fn result(value: Result[u8, IoError]) -> i64 {
    match value { Ok(n) => { i64.from(n) }, Err(_) => { 0 } }
}
fn consume(value: Result[Bytes, bool]) -> i64 {
    match value { Ok(data) => { i64.from(data.len()) }, Err(_) => { 0 } }
}
fn number(n: u8) -> void {}
fn empty(value: Result[never, void]) -> i64 { 0 }
fn dead(values: ref List[never]) -> i64 { 0 }
fn pair(left: i64, right: i64) -> i64 { left + right }
"#;
    for body in [
        "var values=List[_].new();values.try_push(65535).unwrap();integers(ref values)",
        "var values=List[_].new();let n=values[0];number(n);values.try_push(7).unwrap();0",
        "var values=List[_].new();let row=values[0];let n=row.n;values.try_push(Row{n:7}).unwrap();n",
        "var values=List[_].new();let n=values[0];values.try_push(true).unwrap();if n{1}else{0}",
        "var values=List[_].new();let row=values[0];let p=ref row;let n=p.n;values.try_push(Row{n:7}).unwrap();n",
        "let value=Ok(255);result(value)",
        "let value=Err(());pair(match value{Ok(_)=>{true},Err(_)=>{1}},empty(value))",
        "let value=Err(());pair(match value{Err(_)=>{1}},empty(value))",
        "var values=List[_].new();pair(if values[0]{true}else{1},dead(ref values))",
        "var values=List[_].new();let _=if true{values[0]}else{true};dead(ref values)",
        "var values=List[_].new();let _=loop{if true{break values[0]}else{break true}};dead(ref values)",
        "var values=List[_].new();pair(values[0]+1,dead(ref values))",
        "var values=List[_].new();let n=-values[0];values.try_push(1).unwrap();n",
        "var values=List[_].new();let tag:Result[i64,bool]=Ok(1);let _=match tag{Ok(_)=>{values[0]},Err(_)=>{2}};integers(ref values)",
        "var values=List[_].new();values.try_push(List[_].new()).unwrap();let _:List[List[bool]]=values;0",
        "var values=List[_].new();let item=values[0];let count=match item{Ok(n)=>{n},Err(_)=>{0}};values.try_push(Err(false)).unwrap();let _:List[Result[i64,bool]]=values;count",
        "let value=Err(IoError.Read);result(value)",
        "let value=if true{Ok(7)}else{Err(IoError.Read)};result(value)",
        "var value=Ok(Bytes.new());value=Err(false);consume(value)",
        "var values=List[_].new();var inner=List[_].new();inner.try_push(7).unwrap();values.try_push(inner).unwrap();i64.from(values.len())",
        "var saved=List[_].new();saved.try_push(b\"A\").unwrap();var data=Bytes.new();saved.try_push(data.view()).unwrap();i64.from(saved[0].len())",
        "var data=Bytes.new();var saved=List[_].new();saved.try_push(data.view()).unwrap();saved.try_push(b\"A\").unwrap();i64.from(saved[0].len())",
        "let error=Err(false);var values=List[_].new();values.try_push(error).unwrap();let _:List[Result[i64,bool]]=values;0",
    ] {
        vero::check_source(&format!("{declarations}\nfn main()->i64{{{body}}}"))
            .unwrap_or_else(|error| panic!("{body}: {}: {}", error.code, error.message));
    }
}

#[test]
fn unresolved_conflicting_and_recursive_components_diagnose_without_defaults() {
    for body in [
        "let values=List[_].new();0",
        "let value=Ok(7);0",
        "let value=Err(false);0",
        "var values=List[_].new();values.try_push(true).unwrap();values.try_push(1).unwrap();0",
        "var value=Ok(7);value=Err(false);value=Err(1);0",
        "var values=List[_].new();values.try_push(values).unwrap();0",
        "var a=List[_].new();var b=List[_].new();a.try_push(b).unwrap();b.try_push(a).unwrap();0",
    ] {
        let error = vero::check_source(&format!("fn main()->i64{{{body}}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(error.code, "T001", "{body}: {}", error.message);
    }
}

#[test]
fn inferred_types_do_not_repair_ownership_or_extend_borrowed_storage() {
    for (body, code) in [
        (
            "var values=List[_].new();values.try_push(Bytes.new()).unwrap();let other=values;i64.from(values.len()+other.len())",
            "B001",
        ),
        (
            "var saved=List[_].new();{let data=Bytes.new();saved.try_push(data.view()).unwrap()};i64.from(saved[0].len())",
            "B003",
        ),
        (
            "var saved=List[_].new();saved.try_push(Bytes.new().view()).unwrap();i64.from(saved.len())",
            "B003",
        ),
        (
            "var data=Bytes.new();var saved=List[_].new();saved.try_push(data.view()).unwrap();data.push(65).unwrap();i64.from(saved[0].len())",
            "B002",
        ),
        (
            "var values=List[_].new();values.try_push(Bytes.new()).unwrap();let stolen=values[0];i64.from(stolen.len())",
            "B001",
        ),
    ] {
        let error = vero::check_source(&format!("fn main()->i64{{{body}}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(error.code, code, "{body}: {}", error.message);
    }
}

#[test]
fn native_component_inference_matches_annotations_and_once_only_cleanup() {
    let source = r#"
struct Item { id: i64 }
impl Drop for Item { fn drop(self: mut Item) -> void { let _=print_i64(self.id) } }
fn first(values: ref List[u16]) -> i64 { i64.from(values[0]) }
fn consume(value: Result[Item, bool]) -> i64 {
    match value { Ok(item) => { item.id }, Err(flag) => { if flag { 2 } else { 3 } } }
}
fn main() -> Result[i64, IoError] {
    var values LIST_TYPE = List[_].new()
    values.try_push(65535).unwrap()
    print_i64(first(ref values))?
    var value RESULT_TYPE = Ok(Item { id: 11 })
    value = Err(true)
    print_i64(consume(value))?
    let next RESULT_TYPE = Ok(Item { id: 22 })
    print_i64(consume(next))?
    var data = Bytes.new()
    data.push(65).unwrap()
    var views VIEW_TYPE = List[_].new()
    views.try_push(b"B").unwrap()
    views.try_push(data.view()).unwrap()
    print_view(views[0])?
    print_view(views[1])?
    Ok(0)
}
"#;
    let directory = Directory::new();
    for (name, list, result, view) in [
        ("inferred", "", "", ""),
        (
            "annotated",
            ":List[u16]",
            ":Result[Item,bool]",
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
