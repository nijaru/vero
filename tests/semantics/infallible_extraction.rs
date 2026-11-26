use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn extraction_uses_public_inhabitation_and_ordinary_inference() {
    for source in [
        "fn extract(input:Result[i64,never])->i64{input?}",
        "fn extract(input:Result[void,never])->void{input?}",
        "struct Dead[T]{value:T,empty:never}\nfn extract[T](input:Result[i64,Dead[T]])->i64{input?}",
        "struct Dead[T]{value:T,empty:never}\nfn stopped[T](value:List[T])->Result[Dead[T],never]{loop{}}\nfn f()->Result[Dead[u8],bool]{Ok(stopped(List[_].new())?)}",
        "fn witness(value:ref Result[u8,never])->void{}\nfn extract()->u8{let input=Ok(7);let value=input?;witness(ref input);value}",
        "fn witness(value:ref Result[u8,never])->void{}\nfn extract()->Result[u8,bool]{let input=Ok(7);let value=input?;witness(ref input);Ok(value)}",
        "fn pure[T]()->Result[List[T],never]{Ok(List[_].new())}\nfn f()->Result[List[u8],bool]{Ok(pure()?)}",
        "fn pure[T,E](value:T)->Result[T,E]{Ok(value)}\nfn f()->Result[u8,bool]{Ok(pure(7)?)}",
        "fn f()->Result[i64,u8]{Err(7)?}",
        "fn pure[T](value:T)->Result[T,bool]{Ok(value)}\nfn stop()->never{loop{}}\nfn f()->Result[List[u8],bool]{if stop(){pure(Ok(List[_].new()))?}else{Ok(List[_].new())}}",
        "fn pure[T](value:T)->Result[T,never]{Ok(value)}\nfn stop()->never{loop{}}\nfn f()->List[u8]{if stop(){pure(List[_].new())?}else{List[_].new()}}",
        "fn pure[T](value:T)->Result[T,never]{Ok(value)}\nfn stop()->never{loop{}}\nfn f()->i64{if stop(){pure(true)?}else{0}}",
    ] {
        check_source(&format!("{source}\nfn main()->i64{{0}}"))
            .unwrap_or_else(|error| panic!("{source}: {error:?}"));
    }
}

#[test]
fn extraction_does_not_invent_empty_errors_convert_or_bypass_ownership() {
    for (source, code, message) in [
        (
            "fn f(input:Result[i64,bool])->i64{input?}",
            "T001",
            "enclosing Result",
        ),
        (
            "fn f[E](input:Result[i64,E])->i64{input?}",
            "T001",
            "enclosing Result",
        ),
        (
            "fn producer()->Result[i64,bool]{Ok(7)}\nfn f()->i64{producer()?}",
            "T001",
            "enclosing Result",
        ),
        (
            "fn f()->i64{Ok(7)?}",
            "T001",
            "cannot infer Result error component",
        ),
        (
            "fn f(input:Result[i64,never])->i64{input}",
            "T001",
            "expected i64",
        ),
        (
            "fn pure[T]()->Result[List[T],never]{Ok(List[_].new())}\nfn f()->Result[List[u8],bool]{pure()}",
            "T001",
            "expected bool",
        ),
        (
            "fn witness(value:ref Result[u8,u8])->void{}\nfn f()->Result[u8,bool]{let input=Ok(7);let value=input?;witness(ref input);Ok(value)}",
            "T001",
            "expected bool",
        ),
        (
            "fn f(input:Result[i64,bool])->Result[i64,IoError]{Ok(input?)}",
            "T001",
            "expected IoError",
        ),
        (
            "fn f(input:ref Result[Bytes,never])->Bytes{(deref input)?}",
            "B001",
            "borrowed",
        ),
        (
            "fn pure[T](value:T)->Result[T,never]{Ok(value)}\nfn f()->ByteView[origin static]{let owner=Bytes.new();pure(owner.view())?}",
            "B003",
            "",
        ),
    ] {
        let error = check_source(&format!("{source}\nfn main()->i64{{0}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}: {error:?}");
        if !message.is_empty() {
            assert!(error.message.contains(message), "{source}: {error:?}");
        }
    }
}

#[test]
fn native_extraction_keeps_actual_payloads_and_surrounding_expression_cleanup() {
    let directory = Directory::new();
    directory.write(
        "producer.vro",
        include_str!("../fixtures/infallible_extraction/native_extraction_keeps_actual_payloads_and_surrounding_expression_cleanup.vro"),
    );
    let binary = directory.build(
        include_str!("../fixtures/infallible_extraction/native_extraction_keeps_actual_payloads_and_surrounding_expression_cleanup-2.vro"),
        "main",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n1\n20\n30\n2\n9\n0\n",
        b"",
    );
}
