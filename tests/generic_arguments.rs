mod support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn native_type_only_arguments_preserve_declaration_scope_and_cleanup() {
    let directory = Directory::new();
    directory.write(
        "holders.vro",
        r#"
pub struct Holder['data,T]{pub value:&'data T}
pub type Alias['data,T]=Holder['data,T]
pub struct Pair['left,L,'right,R]{pub left:&'left L,pub right:&'right R}
pub type Both['data,T]=Pair['data,T,'data,T]
pub enum Choice['data,T]{Found(&'data T),Empty}
pub struct View['data]{pub data:ByteView['data]}
pub type ViewAlias['data]=View['data]
impl[T,'data] Holder['data,T]{
    pub fn new(value:&'data T)->Holder['data,T]{Holder{value:value}}
    pub fn get(self:&Holder['data,T])->&'data T{self.value}
    pub fn echo['call,U](self:&'call Holder['data,T],value:U)->U{value}
}
pub fn hold[T](value:&T)->Alias[T]{Holder{value:value}}
pub fn both[T](value:&T)->Both[T]{Pair{left:value,right:value}}
pub fn select[T](value:&T)->Choice[T]{Choice.Found(value)}
pub fn forward['data,T](value:&'data T)->&'data T{value}
pub fn second[L,'left,R,'right](left:&'left L,right:&'right R)->&'right R{right}
pub fn acquire['call,T](witness:&'call I64,value:T)->T{value}
pub fn nested['data](value:&'data I64)->&'data I64{acquire[&'data I64](value,value)}
pub fn borrow['data](value:&'data I64)->&'data I64{value}
pub struct Token{pub value:I64}
impl Drop for Token{fn drop(self:&mut Token)->Unit{let _=print_i64(self.value)}}
"#,
    );
    let binary = directory.build(
        r#"
import "holders.vro" as h
fn main()->Result[I64,IoError]{
    let value=42
    let holder:h.Alias[I64]=h.Holder[I64].new(&value)
    print_i64(*holder.get())?
    print_i64(holder.echo[I64](*h.forward[I64](h.hold(&value).value)))?
    print_i64(h.Holder[I64].echo[_](&holder,19))?
    let direct:h.Holder=h.Alias[I64]{value:&value}
    print_i64(*direct.value)?
    let pair=h.both(&value)
    print_i64(*pair.left+*pair.right)?
    match h.select(&value){
        h.Choice.Found(reference)=>{print_i64(*reference)?}
        h.Choice.Empty=>{return Ok(1)}
    }
    let byte:U8=66
    print_u64(U64.from(*h.second[I64,U8](&value,&byte)))?
    print_u64(U64.from(*h.second[I64,'_,U8,'_](&value,&byte)))?
    print_i64(*h.nested(&value))?
    print_i64(*h.borrow[](&value))?
    let view:h.ViewAlias[]=h.ViewAlias[]{data:b"AB"}
    print_u64(view.data.len())?
    {
        let token=holder.echo[_](h.Token{value:91})
        print_i64(token.value)?
    }
    Ok(0)
}
"#,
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
fn argument_mapping_is_chosen_before_inference_and_never_skips_types() {
    let declarations = "struct Holder['data,T]{value:&'data T}\n\
        fn pick['left,L,'right,R](left:&'left L,right:&'right R)->&'right R{right}\n\
        fn identity[T](value:T)->T{value}\n";
    for (body, message) in [
        ("let n=1;pick['_ ,I64,I64](&n,&n);0", "wrong number"),
        ("let n=1;pick[I64,'_,I64,'_](&n,&n);0", "expected an origin"),
        ("let n=1;pick[I64](&n,&n);0", "wrong number"),
        ("let n=1;pick[I64,I64,I64](&n,&n);0", "wrong number"),
        ("identity[](1)", "wrong number"),
        ("let n=1;Holder[]{value:&n};0", "wrong number"),
        ("let n=1;let h:Holder[]=Holder{value:&n};0", "wrong number"),
        ("let values:List[]=list();0", "wrong number"),
    ] {
        let error = check_source(&format!("{declarations}\nfn main()->I64{{{body}}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {body}"));
        assert_eq!(error.code, "T001", "{body}: {error:?}");
        assert!(error.message.contains(message), "{body}: {error:?}");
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
