use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

const FACTORIES: &str = r#"
enum Maybe[T] { Empty, Full(T) }
fn empty[T,E](error:E)->Result[T,E]{Err(error)}
fn identity[T](value:T)->T{value}
fn relay[T,E](error:E)->Result[T,E]{identity(empty[T,E](error))}
fn nested[T]()->Result[Maybe[T],I64]{Ok(Maybe.Empty)}
fn discard_source[T,U](value:U)->Result[T,I64]{Err(0)}
fn fill[T](slot:mut Result[T,I64],value:T)->void{deref slot=Ok(value)}
fn choose[T](value:T,flag:Bool)->Result[T,I64]{
    if flag{empty[T,I64](0)}else{Ok(value)}
}
fn reverse[T](value:T,flag:Bool)->Result[T,I64]{
    if flag{Ok(value)}else{empty[T,I64](0)}
}
"#;

#[test]
fn vacant_families_survive_wrapping_cleanup_and_error_propagation_natively() {
    let source = format!(
        r#"{FACTORIES}
struct Token {{ id:I64 }}
impl Drop for Token {{ fn drop(self:mut Token)->void{{let _=print_i64(self.id)}} }}
fn propagate[T](error:I64)->Result[T,I64]{{let _=relay[T,I64](error)?;loop{{}}}}
fn vacant_carriers[T:Sized]()->void{{
    var rows:List[Result[T,I64]]=list()
    rows.push(empty[T,I64](0))
    rows.push(empty[T,I64](1))
}}
fn carrier_cleanup[T](value:T,keep:Bool)->void{{
    var rows:List[Result[T,I64]]=list()
    rows.push(empty[T,I64](0))
    rows.push(empty[T,I64](1))
    if keep{{rows.push(Ok(value))}}
}}
fn main()->I64{{
    vacant_carriers[Token]()
    let _=relay[Token,I64](10)
    let _=relay[ref I64,I64](11)
    let _=relay[mut I64,I64](12)
    match nested[Token]() {{
        Ok(value)=>{{match value{{Maybe.Empty=>{{let _=print_i64(20)}},Maybe.Full(item)=>{{}}}}}},
        Err(error)=>{{let _=print_i64(99)}}
    }}
    match propagate[Token](30){{Ok(value)=>{{}},Err(error)=>{{let _=print_i64(error)}}}}
    let _=choose(Token{{id:1}},true)
    let _=choose(Token{{id:2}},false)
    let _=reverse(Token{{id:3}},true)
    let _=reverse(Token{{id:4}},false)
    carrier_cleanup(Token{{id:5}},true)
    carrier_cleanup(Token{{id:6}},false)
    var n=0
    let absent=discard_source[mut I64,mut I64](mut n)
    n=7
    let _=absent
    let _=print_i64(n)
    var slot=empty[mut I64,I64](0)
    fill(mut slot,mut n)
    match slot{{Ok(value)=>{{deref value=8}},Err(error)=>{{}}}}
    let _=print_i64(n)
    0
}}
"#
    );
    let directory = Directory::new();
    let binary = directory.build(&source, "vacant-families");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"20\n30\n1\n2\n3\n4\n5\n6\n7\n8\n",
        b"",
    );
}

#[test]
fn vacancy_never_erases_supplied_or_newly_published_backing_loans() {
    for operation in [
        "var slot=choose(mut n,true)",
        "var slot=choose(mut n,false)",
        "var slot=reverse(mut n,true)",
        "var slot=reverse(mut n,false)",
        "var slot=empty[mut I64,I64](0);fill(mut slot,mut n)",
        "var slot=relay[mut I64,mut I64](mut n)",
    ] {
        let source = format!("{FACTORIES}\nfn main()->I64{{var n=0;{operation};n=9;let _=slot;0}}");
        let error = check_source(&source).err().expect(operation);
        assert_eq!(error.code, "B002", "{operation}: {error:?}");
    }
}

#[test]
fn proof_only_vacancies_need_neither_reference_loans_nor_exact_borrow_free_addresses() {
    for referent in [
        "ref[a] I64",
        "mut[a] I64",
        "ref[static] I64",
        "mut[static] I64",
    ] {
        let source = format!(
            "{FACTORIES}\nfn produce['a]()->Result[{referent},I64]{{relay[{referent},I64](0)}}\nfn main()->I64{{0}}"
        );
        check_source(&source).unwrap_or_else(|error| panic!("{referent}: {error:?}"));
    }
    let source = format!(
        r#"{FACTORIES}
fn slot(value:mut Result[I64,I64])->mut Result[I64,I64]{{value}}
fn main()->I64{{
    var value:Result[I64,I64]=Ok(1)
    let pointer=slot(mut value)
    deref pointer=empty[I64,I64](0)
    let pointer=slot(mut value)
    let previous=replace(pointer,empty[I64,I64](2))
    match previous{{Ok(number)=>{{let _=print_i64(number)}},Err(number)=>{{let _=print_i64(number)}}}}
    match value{{Ok(number)=>{{let _=print_i64(number)}},Err(number)=>{{let _=print_i64(number)}}}}
    0
}}
"#
    );
    let directory = Directory::new();
    let binary = directory.build(&source, "vacant-borrow-free-stores");
    expect(&Command::new(binary).output().unwrap(), 0, b"0\n2\n", b"");
}

#[test]
fn recursive_owned_wrapping_widens_vacancy_history_and_keeps_real_cleanup() {
    let source = r#"
fn empty[T]()->Result[T,I64]{Err(0)}
struct Node{children:List[Result[Node,I64]],id:I64}
impl Drop for Node{fn drop(self:mut Node)->void{let _=print_i64(self.id)}}
fn wrap(count:I64)->void{
    var forest:List[Result[Node,I64]]=list()
    forest.push(empty[Node]())
    var remaining=count
    while remaining>0{
        let previous=move forest
        forest=list()
        forest.push(Ok(Node{children:move previous,id:remaining}))
        remaining=remaining-1
    }
}
fn main()->I64{wrap(0);wrap(3);0}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "recursive-vacancy");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n2\n3\n",
        b"",
    );
}

#[test]
fn source_less_cycles_do_not_bootstrap_family_contracts() {
    for source in [
        "fn f[T]()->Result[T,I64]{f[T]()} fn main()->I64{let _=f[I64]();0}",
        "fn f[T](stop:Bool)->Result[T,I64]{if stop{Err(0)}else{f[T](true)}} fn main()->I64{let _=f[I64](false);0}",
        "fn f[T]()->Result[T,I64]{g[T]()} fn g[T]()->Result[T,I64]{f[T]()} fn main()->I64{let _=f[I64]();0}",
        "fn f[T]()->T{f[T]()} fn main()->I64{let _=f[I64]();0}",
        "fn f[T]()->T{loop{}} fn main()->I64{let _=f[I64]();0}",
    ] {
        let error = check_source(&source.replace(" fn ", "\nfn "))
            .err()
            .expect("a signature is not a grounded proof");
        assert_eq!(error.code, "T010", "{error:?}");
        assert!(error.message.contains("family"), "{error:?}");
    }
}
