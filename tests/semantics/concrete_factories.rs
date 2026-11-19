use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

const DECLARATIONS: &str = r#"
struct Edit['a]{value:&'a mut I64}
impl['a] Drop for Edit['a]{fn drop(self:&mut Edit['a])->void{deref self.value=deref self.value+1}}
fn empty['a]()->List[Edit['a]]{list()}
fn relay['a]()->List[Edit['a]]{empty()}
fn forward['a](values:List[Edit['a]])->List[Edit['a]]{values}
struct Mixed['a]{items:List[&'a I64],counter:&'a mut I64}
fn empty_shared['a]()->List[&'a I64]{list()}
fn mixed['a](counter:&'a mut I64)->Mixed['a]{Mixed{items:empty_shared['a](),counter}}
fn ref_error['a]()->Result[&'a mut I64,I64]{Err(0)}
fn no_edit['a]()->Result[Edit['a],I64]{Err(7)}
fn error_relay['a]()->Result[Edit['a],I64]{no_edit()}
fn accept_or_refuse['a](value:&'a mut I64,accept:Bool)->Result[Edit['a],I64]{
    if accept{Ok(Edit{value})}else{error_relay()}
}
fn fill['a](value:&'a mut I64)->List[Edit['a]]{
    var values=relay()
    values.push(Edit{value})
    forward(values)
}
"#;

#[test]
fn grounded_factories_compose_with_new_and_incoming_backings_and_real_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{DECLARATIONS}
fn main()->Result[I64,IoError]{{
    var a=1;var b=2
    {{
        var values=relay()
        values.push(Edit{{value:&mut a}})
        var round=0
        while round<2{{values=forward(values);round=round+1}}
        print_int(values.len())?
    }}
    {{let values=fill(&mut b);print_int(values.len())?}}
    let code=match accept_or_refuse(&mut a,false){{Ok(edit)=>{{0}},Err(code)=>{{code}}}}
    print_i64(code)?
    {{let pair=mixed(&mut b);deref pair.counter=deref pair.counter+1}}
    a=a+10
    print_i64(a)?
    print_i64(b)?
    Ok(0)
}}
"#
        ),
        "concrete-factories",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n1\n7\n12\n4\n",
        b"",
    );
}

#[test]
fn generic_exchange_preserves_new_vacancy_and_displaced_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"
{DECLARATIONS}
fn exchange[T](slot:&mut Result[T,I64])->Result[T,I64]{{replace(slot,Err(0))}}
fn main()->Result[I64,IoError]{{
    var n=1;var m=7
    {{
        var slot:Result[Edit,I64]=Err(0)
        let old=exchange(&mut slot)
        slot=Ok(Edit{{value:&mut n}})
    }}
    print_i64(n)?
    {{
        var slot=Ok(Edit{{value:&mut n}})
        let old=exchange(&mut slot)
        slot=Ok(Edit{{value:&mut m}})
    }}
    print_i64(n)?;print_i64(m)?
    Ok(0)
}}
"#
        ),
        "generic-exchange",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"2\n3\n8\n",
        b"",
    );
}

#[test]
fn conditional_factory_contracts_hide_tags_and_preserve_actual_sources_and_grounding() {
    for (body, code, reason) in [
        (
            "fn main()->I64{match error_relay(){Err(code)=>{code}}}",
            "T004",
            "the checked conditional contract does not expose a private Err tag",
        ),
        (
            "fn bad['a]()->List[Edit['a]]{var n=1;var values=relay();values.push(Edit{value:&mut n});values}\nfn main()->I64{0}",
            "B003",
            "a real inserted local does not acquire the factory's external provenance",
        ),
        (
            "fn main()->I64{var n=1;var values=relay();values.push(Edit{value:&mut n});n=9;I64.from(values.len())}",
            "B002",
            "the mixed external/known footprint retains the actual backing loan",
        ),
        (
            "fn choose['a](value:&'a mut I64,flag:Bool)->List[Edit['a]]{if flag{relay()}else{fill(value)}}\nfn main()->I64{var n=1;let values=choose(&mut n,true);n=9;I64.from(values.len())}",
            "B002",
            "real eligible suppliers remain dependencies even on an empty runtime path",
        ),
        (
            "fn main()->I64{match ref_error(){Ok(parent)=>{let child=&deref parent;deref parent=2;deref child},Err(_)=>{0}}}",
            "B002",
            "opaque parent access still observes a retained child's suspension",
        ),
        (
            "fn consume['a](value:&'a mut I64)->void{}\nfn main()->I64{match ref_error(){Ok(parent)=>{let child=&deref parent;consume(parent);deref child},Err(_)=>{0}}}",
            "B002",
            "owning acquisition cannot bypass an opaque child's suspension",
        ),
        (
            "fn use_value(value:&mut I64,n:I64)->void{}\nfn main()->I64{match ref_error(){Ok(parent)=>{use_value(&mut deref parent,{deref parent=2;0});0},Err(_)=>{0}}}",
            "B002",
            "a pending opaque address reservation forbids an intervening write",
        ),
        (
            "fn exchange[T](slot:&mut Result[T,I64])->Result[T,I64]{replace(slot,Err(0))}\nfn main()->I64{var n=1;var slot=Ok(Edit{value:&mut n});let old=exchange(&mut slot);slot=Err(1);n=9;0}",
            "B002",
            "a displaced real payload keeps its loan after the continuing slot is replaced",
        ),
        (
            "fn cycle['a]()->List[Edit['a]]{cycle()}\nfn main()->I64{0}",
            "B002",
            "conditional publication cannot bootstrap a source-less recursive proof",
        ),
    ] {
        let source = format!("{DECLARATIONS}\n{body}");
        let error = check_source(&source).err().expect(reason);
        assert_eq!(error.code, code, "{reason}: {error:?}");
        if code == "B002" && body.contains("n=9") {
            assert_eq!(
                &source[error.span.start..error.span.end],
                "n",
                "{reason}: {error:?}"
            );
            assert_eq!(error.span.start, source.find("n=9").unwrap());
        }
    }
}
