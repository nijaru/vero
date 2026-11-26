use crate::{
    rejected_at,
    support::{Directory, expect, trap},
};
use std::process::Command;
use vero::check_source;

#[test]
fn ordinary_option_inference_applications_patterns_and_conditional_copy() {
    check_source(
        "fn pass[T](value:Option[T])->Option[T]{value};\
         fn main()->i64{\
         let a=Some(7);let b=pass(a);let c=a;\
         let absent:Option[int]=None[int];\
         let _=match b{Some(n)=>{n},.None=>{0}};\
         let _=match (absent,c){(.None,Some(n))=>{n},(Some(n),_)=>{n},(_,.None)=>{0}};\
         let .None=absent else{return 1};0}",
    )
    .unwrap();
}

#[test]
fn prelude_names_are_shadowable_without_changing_standard_identity() {
    check_source(
        "import std.option as optional;\
         enum Option[T]{Some(T),None};\
         fn Some(x:int)->int{x};fn None()->int{4};\
         fn main()->i64{\
         let standard:optional.Option[int]=optional.Option.Some(8);\
         let local:Option[int]=Option.Some(Some(None()));\
         let _=match standard{optional.Option.Some(n)=>{n},optional.Option.None=>{0}};\
         let _=match local{Option.Some(n)=>{n},Option.None=>{0}};\
         let Some:fnptr(int)->int=Some;let None=3;\
         let _=Some(None);0}",
    )
    .unwrap();
    rejected_at(
        "enum Option[T]{Some(T),None};fn main()->i64{let value:Option[int]=Some(1);0}",
        "T001",
        "expected",
        "Some(1)",
    );
}

#[test]
fn prelude_constructor_names_remain_ordinary_pattern_bindings() {
    check_source(
        "fn main()->i64{{let (None,Some)=(7,8);let _=None+Some;};\
         let _=match 9{None=>{None}};\
         let Some=Some(3);let _=match Some{Option.Some(value)=>{value},.None=>{0}};0}",
    )
    .unwrap();
}

#[test]
fn option_payload_formation_is_sized_and_none_is_not_independently_copyable() {
    rejected_at(
        "fn invalid(value:Option[Slice[int]])->void{};fn main()->i64{0}",
        "T001",
        "Sized",
        "fn invalid(value:Option[Slice[int]])->void",
    );
    check_source("fn valid[origin a](value:Option[ref[a] Slice[int]])->void{};fn main()->i64{0}")
        .unwrap();
    rejected_at(
        "fn main()->i64{let value:Option[Bytes]=None;let first=value;let second=value;0}",
        "B001",
        "moved",
        "let second=value",
    );
    rejected_at(
        "fn twice[T](value:Option[T])->void{let first=value;let second=value};fn main()->i64{twice(Some(1));0}",
        "B001",
        "moved",
        "let second=value",
    );
}

#[test]
fn native_option_borrow_adapters_keep_payloads_and_do_not_create_absent_ones() {
    let directory = Directory::new();
    let binary = directory.build(
        "struct Token{n:i64};impl Drop for Token{fn drop(self:mut Token)->void{let _=print_i64(self.n)}};fn main()->i64{var value=Some(Token{n:41});let _=match value.as_mut(){Some(token)=>{token.n=42},.None=>{return 91}};let _=match value.as_ref(){Some(token)=>{print_i64(token.n)},.None=>{return 92}};var absent:Option[Token]=None;let _=match absent.as_mut(){.None=>{print_i64(0)},Some(_)=>{return 93}};0}",
        "option-borrow-adapters",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"42\n0\n42\n",
        b"",
    );
    rejected_at(
        "fn main()->i64{var value=Some(7);let found=value.as_mut();value=None;let _=match found{Some(n)=>{deref n},.None=>{0}};0}",
        "B002",
        "live loan",
        "value=None",
    );
}

#[test]
fn native_unwrap_transfers_affine_payloads_and_reference_origins() {
    let directory = Directory::new();
    let binary = directory.build(
        "struct Token{n:int};impl Drop for Token{fn drop(self:mut Token)->void{let _=print_int(self.n)}};fn extract[T](value:Option[T])->T{value.unwrap()};fn main()->i64{let extract_token:fnptr(Option[Token])->Token=Option[Token].unwrap;{let token=extract_token(Some(Token{n:41}));let _=print_int(token.n);let _=extract(Some(token));};var backing=7;let reference=extract(Some(mut backing));deref reference=8;let _=print_int(backing);0}",
        "option-unwrap",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"41\n41\n8\n",
        b"",
    );
    check_source("type Maybe[T]=Option[T];fn main()->i64{let extract:fnptr(Option[int])->int=Maybe[int].unwrap;let value=Some(7);assert(extract(value)==7);assert(value.unwrap()==7);0}").unwrap();
}

#[test]
fn unwrap_keeps_payload_slot_leases_and_ordinary_affine_acquisition() {
    rejected_at(
        "fn main()->i64{var value=Some(7);let found=value.as_mut().unwrap();value=None;let _=deref found;0}",
        "B002",
        "live loan",
        "value=None",
    );
    rejected_at(
        "fn main()->i64{let value=Some(Bytes.new());let first=value.unwrap();let second=value.unwrap();0}",
        "B001",
        "moved",
        "let second=value.unwrap()",
    );
}

#[test]
fn native_none_unwrap_traps_without_unwinding_or_inventing_a_payload() {
    let directory = Directory::new();
    let stderr = trap::source_message(
        "<std/option.vro>",
        include_str!("../../std/option.vro"),
        "_trap()",
        "precondition failed",
    );
    for (name, source) in [
        (
            "none-affine",
            "struct Token{};impl Drop for Token{fn drop(self:mut Token)->void{let _=print_int(91)}};fn main()->i64{let token=Token{};let absent:Option[Token]=None;let _=absent.unwrap();0}",
        ),
        (
            "none-never",
            "fn main()->i64{let absent:Option[never]=None;absent.unwrap()}",
        ),
    ] {
        let binary = directory.build(source, name);
        expect(
            &Command::new(binary).output().unwrap(),
            70,
            b"",
            stderr.as_bytes(),
        );
    }
}

#[test]
fn unwrap_or_eagerly_acquires_and_drops_only_the_unused_owner() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Token { n: i64 }
impl Drop for Token {
    fn drop(self: mut Token) { let _ = print_i64(self.n) }
}
fn fallback(n: i64) -> Token {
    let _ = print_i64(1)
    Token { n }
}
fn main() -> Result[i64, IoError] {
    let present = Some(Token { n: 20 }).unwrap_or(fallback(99))
    print_i64(2)?
    print_i64(present.n)?
    let _ = present
    let absent = None[Token].unwrap_or(fallback(30))
    print_i64(3)?
    print_i64(absent.n)?
    let _ = absent
    Ok(0)
}
"#,
        "option-fallback",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n99\n2\n20\n20\n1\n3\n30\n30\n",
        b"",
    );
    for selection in ["Some(ref value)", "None[ref i64]"] {
        let source = format!(
            "fn f()->i64{{var value=7;let selected={selection}.unwrap_or(ref value);value=8;deref selected}}"
        );
        assert_eq!(check_source(&source).err().unwrap().code, "B002");
    }
}

#[test]
fn native_option_uses_ordinary_enum_payload_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        "struct Token{n:i64};impl Drop for Token{fn drop(self:mut Token)->void{let _=print_i64(self.n)}};fn pass[T](value:Option[T])->Option[T]{value};fn main()->i64{let first=pass(Some(Token{n:41}));let _=match first{Some(token)=>{let _=print_i64(1);let _=token;2},.None=>{3}};let absent:Option[Token]=None;let _=absent;let _=Some(Token{n:42});0}",
        "ordinary-option",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n41\n42\n",
        b"",
    );
}
