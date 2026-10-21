mod support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn native_elision_preserves_slot_borrows_aliases_and_independent_data() {
    let directory = Directory::new();
    directory.write(
        "views.vro",
        r#"
pub type Borrow['a]=&'a I64
pub type View['a]=ByteView['a]
pub type Ignored['a]=I64
pub struct Row['data]{bytes:ByteView['data],stored_count:I64}
pub enum Mark['data]{Data(View['data]),Empty}
impl['data] Row['data]{
    pub fn new(data:ByteView['data])->Row['data]{Row{bytes:data,stored_count:I64.from(data.len())}}
    pub fn count(self:&Row['data])->Borrow{&self.stored_count}
    pub fn data(self:&Row['data])->View['data]{self.bytes}
}
pub fn make(input:View)->Row{Row{bytes:input,stored_count:I64.from(input.len())}}
pub fn marked(input:View)->Mark{Mark.Data(input)}
pub fn count(row:&Row)->Borrow{&row.stored_count}
pub fn fallible(row:&Row)->Result[Borrow,Bool]{Ok(&row.stored_count)}
pub fn scoped(row:&Row,label:View['static])->View{row.bytes.slice(0,label.len())}
pub fn forward[T](input:&T)->&T{input}
pub fn direct(input:Borrow['_])->&'_ I64{input}
pub fn ignore(input:&I64,n:Ignored)->&I64{input}
pub fn prefix(input:View,end:U64)->View{input.slice(0,end)}
pub fn bounded['data](input:View['data],end:&U64)->View['data]{input.slice(0,*end)}
pub fn wrap(input:View)->Result[View,Bool]{Ok(input)}
pub fn reborrow(input:&mut I64)->&mut I64{input}
pub fn labeled(input:View,label:View['static])->View{input.slice(0,label.len())}
pub fn bounded_label['label](input:View,label:View['label])->View where 'label:'static{input.slice(0,label.len())}
pub fn static_input(input:View['static])->View{input}
"#,
    );
    let binary = directory.build(
        r#"
import "views.vro" as v
fn main()->Result[I64,IoError]{
    let n=7
    print_i64(*v.forward(v.direct(&n)))?
    print_i64(*v.ignore(&n,0))?
    let row=v.make(b"AB")
    print_i64(*row.count())?
    print_i64(*v.count(&row))?
    print_u64(v.scoped(&row,b".").len())?
    match v.fallible(&row){Ok(value)=>{print_i64(*value)?},Err(_)=>{return Ok(1)}}
    let escaped={let local=v.Row.new(b"XYZ");local.data()}
    print_u64(escaped.len())?
    var data=bytes();data.push(65);data.push(66)
    match v.marked(data.view()){
        v.Mark.Data(value)=>{print_u64(value.len())?}
        v.Mark.Empty=>{return Ok(3)}
    }
    let limited={let end=2;v.bounded(data.view(),&end)}
    match v.wrap(v.prefix(limited,1)){
        Ok(value)=>{print_view(value)?;print_view(b"\n")?}
        Err(_)=>{return Ok(2)}
    }
    var value=8
    let reference=v.reborrow(&mut value)
    *reference=9
    print_i64(value)?
    print_view(v.labeled(data.view(),b"."))?
    print_view(v.bounded_label(data.view(),b".."))?
    let fixed={let literal=b"!\n";v.static_input(literal)}
    print_view(fixed)?
    Ok(0)
}
"#,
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
        "struct Limits{end:U64}\nfn prefix(data:ByteView,limits:&Limits)->ByteView{data.slice(0,limits.end)}",
        "struct Index{data:Bytes}\nfn find(index:&Index,key:ByteView)->ByteView{index.data.view()}",
        "fn choose(left:ByteView,right:ByteView)->ByteView{left}",
        "fn choose(left:&I64,right:&Bool)->&I64{left}",
        "fn choose(left:ByteView,right:ByteView,label:ByteView['static])->ByteView{left}",
        "fn choose['a,'b](left:ByteView['a],right:ByteView['b])->ByteView where 'a:'b{left}",
        "type Erased['a]=I64 where 'a:'static\nfn absent['a](ignored:Erased['a])->ByteView{b\"x\"}",
        "fn absent[T](value:T)->ByteView where T:'static{b\"x\"}",
        "fn absent['a]()->ByteView where 'a:'static{b\"x\"}",
        "type Coupled['a]=&'a ByteView['a]\nfn get['data](slot:&ByteView['data],other:ByteView)->Coupled{slot}",
    ] {
        let error = check_source(&format!("{source}\nfn main()->I64{{0}}"))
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
        "type StaticView['a]=ByteView['a] where 'a:'static\nfn bad(data:ByteView)->StaticView{data}",
        "type Erased['a]=I64 where 'a:'static\nfn bad(data:ByteView)->Erased{0}",
        "type StaticView['a]=ByteView['a] where 'a:'static\nfn bad(data:ByteView,label:ByteView['static])->StaticView{data}",
        "type Erased['a]=I64 where 'a:'static\nfn bad(data:ByteView,label:ByteView['static])->Erased{0}",
    ] {
        let error = check_source(&format!("{source}\nfn main()->I64{{0}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, "B003", "{source}: {error:?}");
        assert!(error.message.contains("outlives"), "{source}: {error:?}");
    }
}

#[test]
fn elision_does_not_change_invariance_or_allow_local_borrow_escape() {
    for source in [
        "fn bad['data](slot:&mut &'data mut I64)->&mut &mut I64{slot}",
        "fn bad(data:ByteView)->&I64{let local=7;&local}",
        "fn bad[T](value:T,label:ByteView['static])->&T where T:'static{&value}",
        "fn slot['data](value:&ByteView['data],label:ByteView['static])->&ByteView['data]{value}\nfn escape()->U64{let result={let local=b\"A\";slot(&local,b\"field\")};result.len()}",
        "fn literal(data:ByteView,label:ByteView['static])->ByteView{label}\nfn escape()->U64{let result={var local=bytes();local.push(65);literal(local.view(),b\"x\")};result.len()}",
        "fn view(data:&Bytes)->ByteView{data.view()}\nfn escape()->U64{let result={let local=bytes();view(&local)};result.len()}",
    ] {
        let error = check_source(&format!("{source}\nfn main()->I64{{0}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, "B003", "{source}: {error:?}");
        assert!(
            !error.message.contains("cannot infer"),
            "{source}: {error:?}"
        );
    }
    check_source(
        "fn good['data](slot:&mut &'data mut I64)->&mut &'data mut I64{slot}\nfn main()->I64{0}",
    )
    .unwrap();
}

#[test]
fn origin_omission_does_not_infer_types_or_bind_declaration_origins() {
    for source in [
        "struct Holder['a,T]{value:&'a T}\nfn bad(value:Holder[_])->Unit{}",
        "struct Holder['a,T]{value:&'a T}\nfn bad(value:Holder)->Unit{}",
        "type Ref['a]=&'a I64\nstruct Bad{value:Ref}",
        "type Bad=&'_ I64",
        "struct Bad{value:ByteView['_]}",
        "fn elided(value:&I64)->&I64{value}\nfn main()->I64{let n=7;*elided['_](&n)}",
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, "T001", "{source}: {error:?}");
    }
}
