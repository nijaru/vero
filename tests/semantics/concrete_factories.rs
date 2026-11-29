use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

const DECLARATIONS: &str = r#"
struct Edit[origin a]{value:mut[a] i64}
impl[origin a] Drop for Edit[origin a]{fn drop(self:mut Edit[origin a])->void{deref self.value=deref self.value+1}}
fn empty[origin a]()->List[Edit[origin a]]{List[_].new()}
fn relay[origin a]()->List[Edit[origin a]]{empty()}
fn forward[origin a](values:List[Edit[origin a]])->List[Edit[origin a]]{values}
struct Mixed[origin a]{items:List[ref[a] i64],counter:mut[a] i64}
fn empty_shared[origin a]()->List[ref[a] i64]{List[_].new()}
fn mixed[origin a](counter:mut[a] i64)->Mixed[origin a]{Mixed{items:empty_shared[origin a](),counter}}
fn ref_error[origin a]()->Result[mut[a] i64,i64]{Err(0)}
fn no_edit[origin a]()->Result[Edit[origin a],i64]{Err(7)}
fn error_relay[origin a]()->Result[Edit[origin a],i64]{no_edit()}
fn accept_or_refuse[origin a](value:mut[a] i64,accept:bool)->Result[Edit[origin a],i64]{
    if accept{Ok(Edit{value})}else{error_relay()}
}
fn fill[origin a](value:mut[a] i64)->List[Edit[origin a]]{
    var values=relay()
    values.try_push(Edit{value}).unwrap()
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
fn main()->Result[i64,IoError]{{
    var a=1;var b=2
    {{
        var values=relay()
        values.try_push(Edit{{value:mut a}}).unwrap()
        var round=0
        while round<2{{values=forward(values);round=round+1}}
        print_int(values.len())?
    }}
    {{let values=fill(mut b);print_int(values.len())?}}
    let code=match accept_or_refuse(mut a,false){{Ok(edit)=>{{0}},Err(code)=>{{code}}}}
    print_i64(code)?
    {{let pair=mixed(mut b);deref pair.counter=deref pair.counter+1}}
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
fn exchange[T](slot:mut Result[T,i64])->Result[T,i64]{{replace(slot,Err(0))}}
fn main()->Result[i64,IoError]{{
    var n=1;var m=7
    {{
        var slot:Result[Edit,i64]=Err(0)
        let old=exchange(mut slot)
        slot=Ok(Edit{{value:mut n}})
    }}
    print_i64(n)?
    {{
        var slot=Ok(Edit{{value:mut n}})
        let old=exchange(mut slot)
        slot=Ok(Edit{{value:mut m}})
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
            "fn main()->i64{match error_relay(){Err(code)=>{code}}}",
            "T004",
            "the checked conditional contract does not expose a private Err tag",
        ),
        (
            "fn bad[origin a]()->List[Edit[origin a]]{var n=1;var values=relay();values.try_push(Edit{value:mut n}).unwrap();values}\nfn main()->i64{0}",
            "B003",
            "a real inserted local does not acquire the factory's external provenance",
        ),
        (
            "fn main()->i64{var n=1;var values=relay();values.try_push(Edit{value:mut n}).unwrap();n=9;i64.from(values.len())}",
            "B002",
            "the mixed external/known footprint retains the actual backing loan",
        ),
        (
            "fn choose[origin a](value:mut[a] i64,flag:bool)->List[Edit[origin a]]{if flag{relay()}else{fill(value)}}\nfn main()->i64{var n=1;let values=choose(mut n,true);n=9;i64.from(values.len())}",
            "B002",
            "real eligible suppliers remain dependencies even on an empty runtime path",
        ),
        (
            "fn main()->i64{match ref_error(){Ok(parent)=>{let child=ref deref parent;deref parent=2;deref child},Err(_)=>{0}}}",
            "B002",
            "opaque parent access still observes a retained child's suspension",
        ),
        (
            "fn consume[origin a](value:mut[a] i64)->void{}\nfn main()->i64{match ref_error(){Ok(parent)=>{let child=ref deref parent;consume(parent);deref child},Err(_)=>{0}}}",
            "B002",
            "owning acquisition cannot bypass an opaque child's suspension",
        ),
        (
            "fn use_value(value:mut i64,n:i64)->void{}\nfn main()->i64{match ref_error(){Ok(parent)=>{use_value(mut deref parent,{deref parent=2;0});0},Err(_)=>{0}}}",
            "B002",
            "a pending opaque address reservation forbids an intervening write",
        ),
        (
            "fn exchange[T](slot:mut Result[T,i64])->Result[T,i64]{replace(slot,Err(0))}\nfn main()->i64{var n=1;var slot=Ok(Edit{value:mut n});let old=exchange(mut slot);slot=Err(1);n=9;0}",
            "B002",
            "a displaced real payload keeps its loan after the continuing slot is replaced",
        ),
        (
            "fn cycle[origin a]()->List[Edit[origin a]]{cycle()}\nfn main()->i64{0}",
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
