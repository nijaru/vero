use crate::support::{Directory, expect};
use std::process::Command;
use vero::check_source;

#[test]
fn sized_body_requirements_need_declared_kinds_not_specialized_callers() {
    for source in [
        "fn reorder[T](a:mut T,b:mut T)->void{swap(a,b)}\nfn main()->i64{0}",
        "fn need[T:Sized](value:ref T)->void{}\nfn caller[T](value:ref T)->void{need(value)}\nfn main()->i64{0}",
        "fn caller[T](value:ref T)->void{var values:List[T]=List[_].new()}\nfn main()->i64{0}",
        "fn caller[T](value:ref T)->void{let never:T=loop{}}\nfn main()->i64{0}",
        "fn empty[T]()->List[T]{List[_].new()}\nfn caller[T]()->void{let _=empty[T]()}\nfn main()->i64{0}",
        "fn need[T:Sized]()->bool{true}\nfn caller[T]()->void{let f:for[where T:Sized] fnptr()->bool=need[T]}\nfn main()->i64{0}",
    ] {
        let error = check_source(source)
            .err()
            .expect("body needs a Sized premise");
        assert_eq!(error.code, "T001", "{error:?}");
        assert!(error.message.contains("Sized"), "{error:?}");
    }
    for bound in ["Sized", "Copy"] {
        check_source(&format!(
            "fn reorder[T:{bound}](a:mut T,b:mut T)->void{{swap(a,b)}}\nfn main()->i64{{0}}"
        ))
        .unwrap();
    }
    let error = check_source(
        "fn twice[T:Sized](value:T)->void{let first=value;let second=value}\nfn main()->i64{0}",
    )
    .err()
    .expect("Sized does not imply Copy");
    assert_eq!(error.code, "B001", "{error:?}");
}

#[test]
fn native_sized_generic_exchange_preserves_affine_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Token{id:i64}
impl Drop for Token{fn drop(self:mut Token)->void{let _=print_i64(self.id)}}
fn reorder[T:Sized](a:mut T,b:mut T)->void{swap(a,b)}
fn put[T](slot:mut T,next:T)->T{replace(slot,next)}
fn empty[T]()->List[T]{List[_].new()}
type Done[T:Sized]=void
fn erased[T]()->Done[T]{}
fn ready[T:Sized]()->bool{true}
fn indirect[T:Sized]()->bool{let f:fnptr()->bool=ready[T];f()}
fn main()->i64{
    if not indirect[Token](){return 7}
    let _=empty[Token]()
    let _=erased[Token]()
    var a=Token{id:1}
    var b=Token{id:2}
    reorder(mut a,mut b)
    let old=put(mut a,Token{id:3})
    let _=print_i64(old.id)
    let _=print_i64(a.id)
    let _=print_i64(b.id)
    let _=old
    0
}
"#,
        "sized-exchange",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"2\n3\n1\n2\n1\n3\n",
        b"",
    );
}
