mod support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn cases_use_applied_types_through_references_products_and_later_constraints() {
    for source in [
        "enum E{A,B};fn f(v:&E)->I64{match v{.A=>{1},.B=>{0}}}",
        "enum E{A,B};struct R{a:E,b:Result[E,Never]};fn f(v:&R)->I64{match v{R{a:.A,b:.Ok(.A)}=>{1},R{a:.B,..}=>{2},R{b:.Ok(.B),..}=>{3}}}",
        "enum State[T]{Item(T),Empty};fn need(v:U8)->Unit{};fn f(v:State[U8])->Unit{let .Item(n)=v else{return};need(n)}",
        "enum State[T]{Item(T),Empty};fn f(v:&State[U8])->I64{match v{.Item(0..=255)=>{1},.Empty=>{0}}}",
        "type Alias[T]=Result[T,Never];fn f[T](v:Alias[T])->T{let .Ok(n)=v;n}",
        "fn f(v:Result[I64,Never])->I64{var .Ok(n)=v;n=n+1;n}",
        "enum E{A,B};fn f(v:Result[E,Never])->Unit{let .Ok((.A|.B))=v;()}",
        "#[copy] enum E{A,B};fn f()->I64{var values=list();let n=match values.at(0){.A=>{1},.B=>{0}};values.push(E.A);n}",
        "#[copy] enum E{A,B};fn f()->I64{var values=list();let .A=values.at(0) else{return 0};values.push(E.A);1}",
        "#[copy] enum E{A,B};fn f()->I64{var values=list();let n=match values.at(0){.A=>{1},E.B=>{0}};values.push(E.A);n}",
        "enum E{A,B};enum Shell[T]{Some(T),Empty};fn empty[T]()->Shell[T]{Shell.Empty};fn is_e(v:&E)->Bool{true};fn f()->I64{let s=empty();match &s{.Some(.A)=>{1},.Some(whole) if is_e(whole)=>{2},.Some(.B)=>{3},.Empty=>{0}}}",
        "enum E{A,B};enum Shell[T]{Some(T),Empty};fn empty[T]()->Shell[T]{Shell.Empty};fn need(v:&Shell[E])->Unit{};fn f()->Unit{let s=empty();let .Some((.A|.B))=&s else{need(&s);return};()}",
        "enum E{A,B};enum Shell[T]{Some(T),Empty};fn empty[T]()->Shell[T]{Shell.Empty};fn need(v:&Shell[E])->Unit{};fn f()->I64{let s=empty();match &s{.Some(.A)=>{need(&s);1},.Some(.B)=>{2},.Empty=>{0}}}",
        "#[copy] enum E{A,B};fn f()->E{let xs=list();match xs.at(0){.A=>{xs.at(0)},.B=>{xs.at(0)}}}",
        "#[copy] enum E{A,B};fn need(v:E)->Unit{};fn f()->Unit{let xs=list();need(match xs.at(0){.A=>{xs.at(0)},.B=>{xs.at(0)}})}",
        "#[copy] enum E[T]{A(T),B};fn f()->I64{var xs=list();let n=match xs.at(0){.A(_)=>{false},.B=>{1}};xs.push(E[Never].B);n}",
        "enum E{Only,Dead(Never)};fn f(v:E)->Unit{let .Only=v;()}",
        "fn f(v:Utf8Error)->Unit{match v{.InvalidSequence(_)=>{()}}}",
        "enum E{A};fn f(v:E)->E{let A=v;A}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
}

#[test]
fn case_names_do_not_discover_an_enum_or_override_its_application() {
    for (source, code, message) in [
        (
            "enum E{A};fn f()->Unit{let values=list();match values.at(0){.A=>{()}}}",
            "T001",
            "cannot infer enum",
        ),
        (
            "enum E{A};fn f[T](v:T)->Unit{match v{.A=>{()}}}",
            "T001",
            "enum type",
        ),
        (
            "enum E{A};fn f(v:Never)->Unit{match v{.A=>{()}}}",
            "T001",
            "enum type",
        ),
        (
            "struct E{};fn f(v:E)->Unit{match v{.E=>{()}}}",
            "T001",
            "enum type",
        ),
        ("fn f(v:I64)->Unit{match v{.Ok=>{()}}}", "T001", "enum type"),
        (
            "enum E{A};fn f(v:E)->Unit{match v{.Ok=>{()}}}",
            "N002",
            "variant",
        ),
        (
            "enum E{Ok};fn f(v:Result[I64,Never])->Unit{match v{.Other=>{()}}}",
            "N002",
            "Result variant",
        ),
        (
            "fn f(v:Result[I64,Never])->Unit{match v{.Ok=>{()}}}",
            "T001",
            "payload",
        ),
        (
            "enum E{A};fn f(v:E)->Unit{match v{.A(x)=>{()}}}",
            "T001",
            "payload",
        ),
        (
            "enum E{A,B};fn f(v:E)->Unit{match v{.A=>{()}}}",
            "T004",
            "every case",
        ),
        (
            "enum E{A};fn f(v:E)->Unit{match v{.A if true=>{()}}}",
            "T004",
            "every case",
        ),
        (
            "enum E{A,B};fn f(v:E)->Unit{let .A=v;()}",
            "T004",
            "refutable",
        ),
        (
            "enum E{A};fn f(v:E)->Unit{let .A=v else{};()}",
            "T005",
            "must not continue",
        ),
        (
            "enum State[T]{Item(T),Empty};fn f(v:State[U8])->Unit{let .Item(n)=v else{return};let other:I64=n;()}",
            "T001",
            "",
        ),
        (
            "enum E{A};fn f(v:E)->Unit{match v{._=>{()}}}",
            "parse",
            "case name",
        ),
        (
            "enum E{A};fn f(v:E)->Unit{match v{.A[I64]=>{()}}}",
            "parse",
            "",
        ),
        ("enum E{A};fn f()->E{.A}", "parse", "expression"),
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
            "enum E{A(I64)};impl Drop for E{fn drop(self:&mut E)->Unit{}};fn f(v:E)->I64{let .A(x)=v;x}",
            "B001",
        ),
        (
            "fn f(v:&&mut Result[I64,Never])->Unit{let .Ok(x)=v;*x=1;()}",
            "B004",
        ),
        (
            "fn f(v:&mut Result[I64,I64])->Unit{let .Ok(x)=&mut *v else{return};let _=replace(v,Err(1));*x=3;()}",
            "B002",
        ),
        (
            "struct R['a]{r:&'a I64};fn f['a,'b](v:Result[R['a],R['b]])->R['a]{match v{.Ok(x)|.Err(x)=>{x}}}",
            "B003",
        ),
        (
            "struct T{};fn f(v:Result[T,Never])->Unit{match v{.Ok(x) if {let _=x;true}=>{()},_=>{()}}}",
            "B001",
        ),
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
    }
    check_source("enum E{A(I64)};impl Drop for E{fn drop(self:&mut E)->Unit{}};fn f(v:&E)->I64{let .A(x)=v;*x}").unwrap();
}

const NATIVE: &str = r#"
struct Trace{n:I64}
impl Drop for Trace{fn drop(self:&mut Trace)->Unit{let _=print_i64(self.n)}}
enum Choice[T]{Left(T),Right(T)}
enum State[T]{Item(T),Empty}
struct Pair{a:Choice[Trace],b:Choice[Trace],bit:Bool}
fn keep(v:Choice[Trace])->I64{
 match v{
 .Left(t)|.Right(t) if {let _=print_i64(50);false}=>{t.n},
 .Left(t)|.Right(t)=>{let _=print_i64(51);t.n}
 }
}
fn ordered(v:Pair)->I64{
 let Pair{a:.Left(var x),b:.Right(y),bit:true}|Pair{a:.Right(y),b:.Left(var x),bit:false}=v else{return 0}
 x.n=x.n+1
 let _=print_i64(60)
 x.n+y.n
}
fn failed(v:Choice[Trace])->I64{
 let .Left(t)=v else{let _=print_i64(70);return 8}
 t.n
}
fn edit(v:&mut Choice[I64])->I64{
 let .Left(var x)=v else{return -1}
 *x=*x+1
 *x
}
enum E{A,B}
enum Shell[T]{Some(T),Empty}
fn empty[T]()->Shell[T]{Shell.Empty}
fn is_e(v:&E)->Bool{true}
fn inferred()->I64{
 let s=empty()
 match &s{
 .Some(.A)=>{1},
 .Some(whole) if is_e(whole)=>{2},
 .Some(.B)=>{3},
 .Empty=>{0}
 }
}
fn applied(v:State[U8])->I64{match v{.Item(0..=255)=>{1},.Empty=>{0}}}
fn looped()->I64{
 var i=0
 loop{
 i=i+1
 let .Left(n)=if i<3{Choice.Right(Trace{n:80+i})}else{Choice.Left(Trace{n:9})} else{continue}
 break n.n
 }
}
fn main()->I64{
 let _=print_i64(keep(Choice.Right(Trace{n:3})))
 let _=print_i64(ordered(Pair{a:Choice.Right(Trace{n:4}),b:Choice.Left(Trace{n:5}),bit:false}))
 let _=print_i64(failed(Choice.Right(Trace{n:7})))
 var v:Choice[I64]=Choice.Left(10)
 let _=print_i64(edit(&mut v))
 let _=print_i64(inferred())
 let _=print_i64(applied(State[U8].Item(255)))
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
