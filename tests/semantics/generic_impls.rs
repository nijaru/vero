use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn generic_inherent_implementations_bind_type_and_origin_parameters() {
    let source = r#"
struct Box[T] { value: T }
impl[T] Box[T] {
    fn get(self: ref Box[T]) -> ref T { ref self.value }
}
struct Holder['a, T] { value: ref[a] T }
impl['a, T] Holder['a, T] {
    fn get(self: ref Holder['a, T]) -> ref[a] T { self.value }
}
fn main() -> I64 {
    let number = Box { value: 7 }
    let seven = 7
    let reference = Holder { value: ref seven }
    deref number.get() + deref reference.get()
}
"#;
    check_source(source).unwrap();
    check_source(
        "struct Box[T]{value:T}\nimpl[T] Box[T]{fn choose[U](self:ref Box[T],value:U)->U{value}}\nfn main()->I64{let b=Box{value:7};b.choose(9)}",
    )
    .unwrap();

    let directory = Directory::new();
    let binary = directory.build(source, "generic-impls");
    expect(&Command::new(binary).output().unwrap(), 14, b"", b"");
}

#[test]
fn bounded_members_copy_scalars_without_restricting_affine_container_uses() {
    let source = r#"
struct Box[T] { value: T }
impl[T] Box[T] {
    fn into(self: Box[T]) -> T { self.value }
}
impl[T: Copy] Box[T] {
    fn duplicate(self: ref Box[T]) -> (T, T) { (self.value, self.value) }
    fn pair[U: Copy](self: ref Box[T], other: U) -> (T, U, U) {
        (self.value, other, other)
    }
    fn echo(value: T) -> (T, T) { (value, value) }
    fn answer() -> I64 { 7 }
}
struct Bounded[T: Copy] { value: T }
impl[T] Bounded[T] {
    fn echo(value: T) -> (T, T) { (value, value) }
}
struct Marker[T] {}
impl[T] Marker[T] where T: Sized {
    fn transfer(value: T) -> T { value }
}
struct Token { value: I64 }
impl Drop for Token {
    fn drop(self: mut Token) -> void { let _ = print_i64(self.value) }
}
fn main() -> I64 {
    let b = Box { value: 21 }
    let a = b.duplicate()
    let q = Box[I64].duplicate(ref b)
    let f: fnptr(ref Box[I64]) -> (I64, I64) = Box[I64].duplicate
    let p = f(ref b)
    let m = b.pair[Bool](true)
    let echo = Box[I64].echo
    let e = echo(13)
    assert(a.0 == 21 and a.1 == 21 and q.1 == 21 and p.0 == 21)
    assert(m.0 == 21 and m.1 and m.2 and e.0 == 13 and e.1 == 13)
    let answer = Box[I64].answer
    assert(answer() == 7)
    let inherited = Bounded[I64].echo(9)
    assert(inherited.0 == 9 and inherited.1 == 9)
    let owned = Box { value: Token { value: 42 } }
    let token = Marker[Token].transfer(owned.into())
    0
}
"#;
    check_source(source).unwrap();
    let formatted = vero::format_source(source).unwrap();
    check_source(&formatted).unwrap();
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    let directory = Directory::new();
    let binary = directory.build(source, "bounded-impls");
    expect(&Command::new(binary).output().unwrap(), 0, b"42\n", b"");
}

#[test]
fn every_member_use_proves_bounds_even_for_phantom_signature_parameters() {
    for use_site in [
        "let b=Marker[Bytes]{};b.fixed()",
        "Marker[Bytes].fixed(ref Marker[Bytes]{})",
        "Marker[Bytes].answer()",
        "let f:fnptr()->I64=Marker[Bytes].answer;f()",
        "let f:fnptr(ref Marker[Bytes])->I64=Marker[Bytes].fixed;0",
    ] {
        let source = format!(
            "struct Marker[T]{{}}\nimpl[T:Copy] Marker[T]{{fn fixed(self:ref Marker[T])->I64{{7}};fn answer()->I64{{7}}}}\nfn main()->I64{{{use_site}}}"
        );
        rejects(&source, "T001", "Copy requirement");
    }
    rejects(
        "type RequireCopy[T:Copy]=void\nstruct Marker[T]{}\nimpl[T] Marker[T] where RequireCopy[T]:Copy {fn answer()->I64{7}}\nfn main()->I64{Marker[Bytes].answer()}",
        "T001",
        "Copy requirement",
    );
    rejects(
        "struct Marker[T]{}\nimpl[T:Sized] Marker[T]{fn answer()->I64{7}}\nfn main()->I64{Marker[Slice[U8]].answer()}",
        "T001",
        "Sized requirement",
    );
}

#[test]
fn implementation_facts_do_not_leak_to_other_members_or_nominal_copy() {
    rejects(
        "struct Box[T]{value:T}\nimpl[T:Copy] Box[T]{fn ok(self:ref Box[T])->T{self.value}}\nimpl[T] Box[T]{fn bad(self:ref Box[T])->T{self.value}}\nfn main()->I64{0}",
        "B001",
        "borrowed storage",
    );
    rejects(
        "struct Box[T]{value:T}\nimpl[T:Copy] Box[T]{fn bad(value:Box[T])->(Box[T],Box[T]){(value,value)}}\nfn main()->I64{0}",
        "B001",
        "moved",
    );
    rejects(
        "struct Marker[T]{}\nimpl[T:Copy] Marker[T]{fn answer()->I64{7}}\nfn caller[T]()->I64{Marker[T].answer()}\nfn main()->I64{caller[I64]()}",
        "T001",
        "Copy requirement",
    );
    rejects(
        "type Callback[T]=for[where T:Copy] fnptr()->Bool\nstruct Marker[T]{}\nimpl[T] Marker[T] where Callback[T]:Copy {fn bad(value:T)->(T,T){(value,value)}}\nfn main()->I64{0}",
        "B001",
        "moved",
    );
    rejects(
        "struct Marker{}\nimpl Marker where Bytes:Copy {fn answer()->I64{7}}\nfn main()->I64{0}",
        "T001",
        "Copy",
    );
}

#[test]
fn implementation_outlives_bounds_reparent_independent_member_binders() {
    check_source(
        "struct Marker[T,'a]{}\nimpl['a,T:'a] Marker[T,'a]{fn carry['b,U:'b](value:T,other:U,tag:ref[b] I64)->(T,U){(value,other)};fn answer()->I64{7}}\nfn caller['a,T:'a,'b,U:'b](value:T,other:U,tag:ref[b] I64)->(T,U){Marker[T,'a].carry['b,U](value,other,tag)}\nfn main()->I64{let p=caller['static,I64,'_,Bool](1,true,ref 2);p.0}",
    )
    .unwrap();
    rejects(
        "struct Marker[T,'a]{}\nimpl['a,T] Marker[T,'a] where T:'a {fn answer()->I64{7}}\nfn caller['a,T](tag:ref[a] I64)->I64{Marker[T,'a].answer()}\nfn main()->I64{0}",
        "T001",
        "requirement",
    );
}

#[test]
fn implementation_domains_revisit_erased_targets_and_expand_pointer_wf_facts() {
    rejects(
        "struct Need[T]{value:T}\nstruct Marker[T]{}\ntype Erase[X,Y]=Marker[Y]\ntype Target[T]=Erase[Need[T],T]\nimpl[T] Target[T]{fn answer()->I64{7}}\nfn main()->I64{Marker[Slice[U8]].answer()}",
        "T001",
        "Sized requirement",
    );
    check_source(
        "struct Holder[T]{value:T}\nstruct Marker[T,'a]{}\nimpl[T,'a] Marker[T,'a] where Holder[T]:'a,fnptr()->ref[a] T:Copy {fn answer()->I64{7}}\nfn main()->I64{0}",
    )
    .unwrap();
    check_source(
        "struct Holder[T]{value:T}\nstruct Marker[T,'a,'b]{}\nimpl[T,'a,'b] Marker[T,'a,'b] where Holder[ref[b] T]:'a,fnptr()->ref[a] ref[b] T:Copy {fn answer()->I64{7}}\nfn main()->I64{0}",
    )
    .unwrap();
    rejects(
        "struct Marker[T,'a]{}\nimpl[T,'a] Marker[T,'a] where fnptr()->ref[a] T:Copy {fn answer()->I64{7}}\nfn main()->I64{0}",
        "T001",
        "T does not satisfy",
    );
}

#[test]
fn drop_bounds_may_repeat_but_not_narrow_the_nominal_domain() {
    check_source(
        "struct Guard[T]{value:I64,marker:T}\nimpl[T] Drop for Guard[T]{fn drop(self:mut Guard[T])->void{}}\nstruct Bounded[T:Copy]{value:T}\nimpl[T:Copy] Drop for Bounded[T]{fn drop(self:mut Bounded[T])->void{let x=self.value;let y=self.value}}\nfn main()->I64{let guard=Bounded{value:7};0}",
    )
    .unwrap();
    rejects(
        "struct Guard[T]{value:T}\nimpl[T:Copy] Drop for Guard[T]{fn drop(self:mut Guard[T])->void{}}\nfn main()->I64{0}",
        "T001",
        "Copy requirement",
    );
}

fn rejects(source: &str, code: &str, message: &str) {
    let error = check_source(source).err().expect("invalid bounded member");
    assert_eq!(error.code, code, "{source}\n{error:?}");
    assert!(error.message.contains(message), "{source}\n{error:?}");
}
