use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

const FACTORIES: &str = r#"
enum Maybe[T] { Empty, Full(T) }
fn empty[T,E](error:E)->Result[T,E]{Err(error)}
fn identity[T](value:T)->T{value}
fn relay[T,E](error:E)->Result[T,E]{identity(empty[T,E](error))}
fn nested[T]()->Result[Maybe[T],i64]{Ok(Maybe.Empty)}
fn discard_source[T,U](value:U)->Result[T,i64]{Err(0)}
fn fill[T](slot:mut Result[T,i64],value:T)->void{deref slot=Ok(value)}
fn choose[T](value:T,flag:bool)->Result[T,i64]{
    if flag{empty[T,i64](0)}else{Ok(value)}
}
fn reverse[T](value:T,flag:bool)->Result[T,i64]{
    if flag{Ok(value)}else{empty[T,i64](0)}
}
"#;

#[test]
fn vacant_families_survive_wrapping_cleanup_and_error_propagation_natively() {
    let source = format!(
        r#"{FACTORIES}
struct Token {{ id:i64 }}
impl Drop for Token {{ fn drop(self:mut Token)->void{{let _=print_i64(self.id)}} }}
fn propagate[T](error:i64)->Result[T,i64]{{let _=relay[T,i64](error)?;loop{{}}}}
fn vacant_carriers[T:Sized]()->void{{
    var rows:List[Result[T,i64]]=List[_].new()
    rows.try_push(empty[T,i64](0)).unwrap()
    rows.try_push(empty[T,i64](1)).unwrap()
}}
fn carrier_cleanup[T](value:T,keep:bool)->void{{
    var rows:List[Result[T,i64]]=List[_].new()
    rows.try_push(empty[T,i64](0)).unwrap()
    rows.try_push(empty[T,i64](1)).unwrap()
    if keep{{rows.try_push(Ok(value)).unwrap()}}
}}
fn main()->i64{{
    vacant_carriers[Token]()
    let _=relay[Token,i64](10)
    let _=relay[ref i64,i64](11)
    let _=relay[mut i64,i64](12)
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
    let absent=discard_source[mut i64,mut i64](mut n)
    n=7
    let _=absent
    let _=print_i64(n)
    var slot=empty[mut i64,i64](0)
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
        "var slot=empty[mut i64,i64](0);fill(mut slot,mut n)",
        "var slot=relay[mut i64,mut i64](mut n)",
    ] {
        let source = format!("{FACTORIES}\nfn main()->i64{{var n=0;{operation};n=9;let _=slot;0}}");
        let error = check_source(&source).err().expect(operation);
        assert_eq!(error.code, "B002", "{operation}: {error:?}");
    }
}

#[test]
fn proof_only_vacancies_need_neither_reference_loans_nor_exact_borrow_free_addresses() {
    for referent in [
        "ref[a] i64",
        "mut[a] i64",
        "ref[static] i64",
        "mut[static] i64",
    ] {
        let source = format!(
            "{FACTORIES}\nfn produce[origin a]()->Result[{referent},i64]{{relay[{referent},i64](0)}}\nfn main()->i64{{0}}"
        );
        check_source(&source).unwrap_or_else(|error| panic!("{referent}: {error:?}"));
    }
    let source = format!(
        r#"{FACTORIES}
fn slot(value:mut Result[i64,i64])->mut Result[i64,i64]{{value}}
fn main()->i64{{
    var value:Result[i64,i64]=Ok(1)
    let pointer=slot(mut value)
    deref pointer=empty[i64,i64](0)
    let pointer=slot(mut value)
    let previous=replace(pointer,empty[i64,i64](2))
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
fn empty[T]()->Result[T,i64]{Err(0)}
struct Node{children:List[Result[Node,i64]],id:i64}
impl Drop for Node{fn drop(self:mut Node)->void{let _=print_i64(self.id)}}
fn wrap(count:i64)->void{
    var forest:List[Result[Node,i64]]=List[_].new()
    forest.try_push(empty[Node]()).unwrap()
    var remaining=count
    while remaining>0{
        let previous=move forest
        forest=List[_].new()
        forest.try_push(Ok(Node{children:move previous,id:remaining})).unwrap()
        remaining=remaining-1
    }
}
fn main()->i64{wrap(0);wrap(3);0}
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
        "fn f[T]()->Result[T,i64]{f[T]()} fn main()->i64{let _=f[i64]();0}",
        "fn f[T](stop:bool)->Result[T,i64]{if stop{Err(0)}else{f[T](true)}} fn main()->i64{let _=f[i64](false);0}",
        "fn f[T]()->Result[T,i64]{g[T]()} fn g[T]()->Result[T,i64]{f[T]()} fn main()->i64{let _=f[i64]();0}",
        "fn f[T]()->T{f[T]()} fn main()->i64{let _=f[i64]();0}",
        "fn f[T]()->T{loop{}} fn main()->i64{let _=f[i64]();0}",
    ] {
        let error = check_source(&source.replace(" fn ", "\nfn "))
            .err()
            .expect("a signature is not a grounded proof");
        assert_eq!(error.code, "T010", "{error:?}");
        assert!(error.message.contains("family"), "{error:?}");
    }
}
