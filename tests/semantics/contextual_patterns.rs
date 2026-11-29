use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn cases_use_applied_types_through_references_products_and_later_constraints() {
    for source in [
        "enum E{A,B};fn f(v:ref E)->i64{match v{.A=>{1},.B=>{0}}}",
        "enum E{A,B};struct R{a:E,b:Result[E,never]};fn f(v:ref R)->i64{match v{R{a:.A,b:.Ok(.A)}=>{1},R{a:.B,..}=>{2},R{b:.Ok(.B),..}=>{3}}}",
        "enum State[T]{Item(T),Empty};fn need(v:u8)->void{};fn f(v:State[u8])->void{let .Item(n)=v else{return};need(n)}",
        "enum State[T]{Item(T),Empty};fn f(v:ref State[u8])->i64{match v{.Item(0..=255)=>{1},.Empty=>{0}}}",
        "type Alias[T]=Result[T,never];fn f[T](v:Alias[T])->T{let .Ok(n)=v;n}",
        "fn f(v:Result[i64,never])->i64{var .Ok(n)=v;n=n+1;n}",
        "enum E{A,B};fn f(v:Result[E,never])->void{let .Ok((.A|.B))=v;()}",
        "@derive(Copy) enum E{A,B};fn f()->i64{var values=List[_].new();let n=match values[0]{.A=>{1},.B=>{0}};values.try_push(E.A).unwrap();n}",
        "@derive(Copy) enum E{A,B};fn f()->i64{var values=List[_].new();let .A=values[0] else{return 0};values.try_push(E.A).unwrap();1}",
        "@derive(Copy) enum E{A,B};fn f()->i64{var values=List[_].new();let n=match values[0]{.A=>{1},E.B=>{0}};values.try_push(E.A).unwrap();n}",
        "enum E{A,B};enum Shell[T]{Some(T),Empty};fn empty[T]()->Shell[T]{Shell.Empty};fn is_e(v:ref E)->bool{true};fn f()->i64{let s=empty();match ref s{.Some(.A)=>{1},.Some(whole) if is_e(whole)=>{2},.Some(.B)=>{3},.Empty=>{0}}}",
        "enum E{A,B};enum Shell[T]{Some(T),Empty};fn empty[T]()->Shell[T]{Shell.Empty};fn need(v:ref Shell[E])->void{};fn f()->void{let s=empty();let .Some((.A|.B))=ref s else{need(ref s);return};()}",
        "enum E{A,B};enum Shell[T]{Some(T),Empty};fn empty[T]()->Shell[T]{Shell.Empty};fn need(v:ref Shell[E])->void{};fn f()->i64{let s=empty();match ref s{.Some(.A)=>{need(ref s);1},.Some(.B)=>{2},.Empty=>{0}}}",
        "@derive(Copy) enum E{A,B};fn f()->E{let xs=List[_].new();match xs[0]{.A=>{xs[0]},.B=>{xs[0]}}}",
        "@derive(Copy) enum E{A,B};fn need(v:E)->void{};fn f()->void{let xs=List[_].new();need(match xs[0]{.A=>{xs[0]},.B=>{xs[0]}})}",
        "@derive(Copy) enum E[T]{A(T),B};fn f()->i64{var xs=List[_].new();let n=match xs[0]{.A(_)=>{false},.B=>{1}};xs.try_push(E[never].B).unwrap();n}",
        "enum E{Only,Dead(never)};fn f(v:E)->void{let .Only=v;()}",
        "fn f(v:Utf8Error)->void{match v{.InvalidSequence(_)=>{()}}}",
        "enum E{A};fn f(v:E)->E{let A=v;A}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
}

#[test]
fn case_names_do_not_discover_an_enum_or_override_its_application() {
    for (source, code, message) in [
        (
            "enum E{A};fn f()->void{let values=List[_].new();match values[0]{.A=>{()}}}",
            "T001",
            "cannot infer enum",
        ),
        (
            "enum E{A};fn f[T](v:T)->void{match v{.A=>{()}}}",
            "T001",
            "enum type",
        ),
        (
            "enum E{A};fn f(v:never)->void{match v{.A=>{()}}}",
            "T001",
            "enum type",
        ),
        (
            "struct E{};fn f(v:E)->void{match v{.E=>{()}}}",
            "T001",
            "enum type",
        ),
        ("fn f(v:i64)->void{match v{.Ok=>{()}}}", "T001", "enum type"),
        (
            "enum E{A};fn f(v:E)->void{match v{.Ok=>{()}}}",
            "N002",
            "variant",
        ),
        (
            "enum E{Ok};fn f(v:Result[i64,never])->void{match v{.Other=>{()}}}",
            "N002",
            "Result variant",
        ),
        (
            "fn f(v:Result[i64,never])->void{match v{.Ok=>{()}}}",
            "T001",
            "payload",
        ),
        (
            "enum E{A};fn f(v:E)->void{match v{.A(x)=>{()}}}",
            "T001",
            "payload",
        ),
        (
            "enum E{A,B};fn f(v:E)->void{match v{.A=>{()}}}",
            "T004",
            "every case",
        ),
        (
            "enum E{A};fn f(v:E)->void{match v{.A if true=>{()}}}",
            "T004",
            "every case",
        ),
        (
            "enum E{A,B};fn f(v:E)->void{let .A=v;()}",
            "T004",
            "refutable",
        ),
        (
            "enum E{A};fn f(v:E)->void{let .A=v else{};()}",
            "T005",
            "must not continue",
        ),
        (
            "enum State[T]{Item(T),Empty};fn f(v:State[u8])->void{let .Item(n)=v else{return};let other:i64=n;()}",
            "T001",
            "",
        ),
        (
            "enum E{A};fn f(v:E)->void{match v{._=>{()}}}",
            "parse",
            "case name",
        ),
        (
            "enum E{A};fn f(v:E)->void{match v{.A[i64]=>{()}}}",
            "parse",
            "",
        ),
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
        assert!(error.message.contains(message), "{source}\n{error:?}");
    }
}

#[test]
fn contextual_elaboration_keeps_actual_ownership_origins_and_access() {
    for (source, code) in [
        (
            "enum E{A(Bytes)};impl Drop for E{fn drop(self:mut E)->void{}};fn f(v:E)->Bytes{let .A(x)=v;x}",
            "B001",
        ),
        (
            "fn f(v:ref mut Result[i64,never])->void{let .Ok(x)=v;deref x=1;()}",
            "B004",
        ),
        (
            "fn f(v:mut Result[i64,i64])->void{let .Ok(x)=mut deref v else{return};let _=replace(v,Err(1));deref x=3;()}",
            "B002",
        ),
        (
            "struct R[origin a]{r:ref[a] i64};fn f[origin a,origin b](v:Result[R[origin a],R[origin b]])->R[origin a]{match v{.Ok(x)|.Err(x)=>{x}}}",
            "B003",
        ),
        (
            "struct T{};fn f(v:Result[T,never])->void{match v{.Ok(x) if {let _=x;true}=>{()},_=>{()}}}",
            "B001",
        ),
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
    }
    check_source("enum E{A(i64)};impl Drop for E{fn drop(self:mut E)->void{}};fn f(v:ref E)->i64{let .A(x)=v;deref x}").unwrap();
}

const NATIVE: &str = r#"
struct Trace{n:i64}
impl Drop for Trace{fn drop(self:mut Trace)->void{let _=print_i64(self.n)}}
enum Choice[T]{Left(T),Right(T)}
enum State[T]{Item(T),Empty}
struct Pair{a:Choice[Trace],b:Choice[Trace],bit:bool}
fn keep(v:Choice[Trace])->i64{
 match v{
 .Left(t)|.Right(t) if {let _=print_i64(50);false}=>{t.n},
 .Left(t)|.Right(t)=>{let _=print_i64(51);t.n}
 }
}
fn ordered(v:Pair)->i64{
 let Pair{a:.Left(var x),b:.Right(y),bit:true}|Pair{a:.Right(y),b:.Left(var x),bit:false}=v else{return 0}
 x.n=x.n+1
 let _=print_i64(60)
 x.n+y.n
}
fn failed(v:Choice[Trace])->i64{
 let .Left(t)=v else{let _=print_i64(70);return 8}
 t.n
}
fn edit(v:mut Choice[i64])->i64{
 let .Left(var x)=v else{return -1}
 deref x=deref x+1
 deref x
}
enum E{A,B}
enum Shell[T]{Some(T),Empty}
fn empty[T]()->Shell[T]{Shell.Empty}
fn is_e(v:ref E)->bool{true}
fn inferred()->i64{
 let s=empty()
 match ref s{
 .Some(.A)=>{1},
 .Some(whole) if is_e(whole)=>{2},
 .Some(.B)=>{3},
 .Empty=>{0}
 }
}
fn applied(v:State[u8])->i64{match v{.Item(0..=255)=>{1},.Empty=>{0}}}
fn looped()->i64{
 var i=0
 loop{
 i=i+1
 let .Left(n)=if i<3{Choice.Right(Trace{n:80+i})}else{Choice.Left(Trace{n:9})} else{continue}
 break n.n
 }
}
fn main()->i64{
 let _=print_i64(keep(Choice.Right(Trace{n:3})))
 let _=print_i64(ordered(Pair{a:Choice.Right(Trace{n:4}),b:Choice.Left(Trace{n:5}),bit:false}))
 let _=print_i64(failed(Choice.Right(Trace{n:7})))
 var v:Choice[i64]=Choice.Left(10)
 let _=print_i64(edit(mut v))
 let _=print_i64(inferred())
 let _=print_i64(applied(State[u8].Item(255)))
 let _=print_i64(looped())
 0
}
"#;

#[test]
fn native_contextual_patterns_keep_retry_failure_and_selected_cleanup_order() {
    let directory = Directory::new();
    let source = directory.write("main.vro", NATIVE);
    for option in ["--write", "--check"] {
        let output = Command::new(env!("CARGO_BIN_EXE_vero"))
            .arg("fmt")
            .arg(option)
            .arg(&source)
            .output()
            .unwrap();
        expect(&output, 0, b"", b"");
    }
    let executable = directory.build(&std::fs::read_to_string(source).unwrap(), "contextual");
    let output = Command::new(executable).output().unwrap();
    expect(
        &output,
        0,
        b"50\n51\n3\n3\n60\n6\n4\n10\n7\n70\n8\n11\n0\n1\n81\n82\n9\n9\n",
        b"",
    );
}
