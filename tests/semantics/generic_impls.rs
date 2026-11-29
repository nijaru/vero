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
struct Holder[origin a, T] { value: ref[a] T }
impl[origin a, T] Holder[origin a, T] {
    fn get(self: ref Holder[origin a, T]) -> ref[a] T { self.value }
}
fn main() -> i64 {
    let number = Box { value: 7 }
    let seven = 7
    let reference = Holder { value: ref seven }
    deref number.get() + deref reference.get()
}
"#;
    check_source(source).unwrap();
    check_source(
        "struct Box[T]{value:T}\nimpl[T] Box[T]{fn choose[U](self:ref Box[T],value:U)->U{value}}\nfn main()->i64{let b=Box{value:7};b.choose(9)}",
    )
    .unwrap();

    let directory = Directory::new();
    let binary = directory.build(source, "generic-impls");
    expect(&Command::new(binary).output().unwrap(), 14, b"", b"");
}

#[test]
fn lexical_self_preserves_permuted_binders_and_the_nominal_target() {
    let source = r#"
struct Parcel[origin a, T] { count: ref[a] int, value: T }
impl [T, origin a] Parcel[origin a, T] {
    fn new(count: ref[a] int, value: T) -> Self {
        let parcel: Self = Self { count, value }
        parcel
    }
    fn relay[U](self: Self, token: U) -> (Self, U) {
        let Self { count, value } = self
        (Self.new(count, value), token)
    }
}
enum Receipt[T] { Present(T), Empty }
impl [T] Receipt[T] {
    fn into_option(self: Self) -> Option[T] {
        match self {
            Self.Present(value) => Some(value),
            Self.Empty => None,
        }
    }
    fn issue(value: T) -> Self { Self.Present(value) }
}
struct Mark { n: i64 }
impl Drop for Mark {
    fn drop(self: mut Self) { let _ = print_i64(self.n) }
}
fn main() -> i64 {
    let count: int = 4
    let (parcel, valid) = Parcel.new(ref count, Mark { n: 7 }).relay[bool](true)
    assert(valid)
    assert(deref parcel.count == 4)
    let _ = Receipt[Mark].issue(parcel.value).into_option()
    0
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "lexical-self");
    expect(&Command::new(binary).output().unwrap(), 0, b"7\n", b"");
}

#[test]
fn lexical_self_cannot_be_reapplied_or_selected_by_the_result_context() {
    rejects(
        "struct R[T]{value:T}\nimpl[T] R[T]{fn make(value:T)->R[bool]{Self{value}}}\nfn main()->i64{0}",
        "T001",
        "expected",
    );
    rejects(
        "struct R[T]{value:T}\nimpl[T] R[T]{fn make(value:T)->Self[T]{R{value}}}\nfn main()->i64{0}",
        "T001",
        "take no arguments",
    );
    rejects(
        "struct R[T]{value:T}\nimpl[T] R[T]{fn make(value:T)->Self{Self[T]{value}}}\nfn main()->i64{0}",
        "T001",
        "takes no arguments",
    );
    rejects(
        "fn main()->i64{let _=Self{};0}",
        "N002",
        "requires an enclosing implementation",
    );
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
    fn answer() -> i64 { 7 }
}
struct Bounded[T: Copy] { value: T }
impl[T] Bounded[T] {
    fn echo(value: T) -> (T, T) { (value, value) }
}
struct Marker[T] {}
impl[T] Marker[T] where T: Sized {
    fn transfer(value: T) -> T { value }
}
struct Token { value: i64 }
impl Drop for Token {
    fn drop(self: mut Token) -> void { let _ = print_i64(self.value) }
}
fn main() -> i64 {
    let b = Box { value: 21 }
    let a = b.duplicate()
    let q = Box[i64].duplicate(ref b)
    let f: fnptr(ref Box[i64]) -> (i64, i64) = Box[i64].duplicate
    let p = f(ref b)
    let m = b.pair[bool](true)
    let echo = Box[i64].echo
    let e = echo(13)
    assert(a.0 == 21 and a.1 == 21 and q.1 == 21 and p.0 == 21)
    assert(m.0 == 21 and m.1 and m.2 and e.0 == 13 and e.1 == 13)
    let answer = Box[i64].answer
    assert(answer() == 7)
    let inherited = Bounded[i64].echo(9)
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
        "let f:fnptr()->i64=Marker[Bytes].answer;f()",
        "let f:fnptr(ref Marker[Bytes])->i64=Marker[Bytes].fixed;0",
    ] {
        let source = format!(
            "struct Marker[T]{{}}\nimpl[T:Copy] Marker[T]{{fn fixed(self:ref Marker[T])->i64{{7}};fn answer()->i64{{7}}}}\nfn main()->i64{{{use_site}}}"
        );
        rejects(&source, "T001", "Copy requirement");
    }
    rejects(
        "type RequireCopy[T:Copy]=void\nstruct Marker[T]{}\nimpl[T] Marker[T] where RequireCopy[T]:Copy {fn answer()->i64{7}}\nfn main()->i64{Marker[Bytes].answer()}",
        "T001",
        "Copy requirement",
    );
    rejects(
        "struct Marker[T]{}\nimpl[T:Sized] Marker[T]{fn answer()->i64{7}}\nfn main()->i64{Marker[Slice[u8]].answer()}",
        "T001",
        "Sized requirement",
    );
}

#[test]
fn implementation_facts_do_not_leak_to_other_members_or_nominal_copy() {
    rejects(
        "struct Box[T]{value:T}\nimpl[T:Copy] Box[T]{fn ok(self:ref Box[T])->T{self.value}}\nimpl[T] Box[T]{fn bad(self:ref Box[T])->T{self.value}}\nfn main()->i64{0}",
        "B001",
        "borrowed storage",
    );
    rejects(
        "struct Box[T]{value:T}\nimpl[T:Copy] Box[T]{fn bad(value:Box[T])->(Box[T],Box[T]){(value,value)}}\nfn main()->i64{0}",
        "B001",
        "moved",
    );
    rejects(
        "struct Marker[T]{}\nimpl[T:Copy] Marker[T]{fn answer()->i64{7}}\nfn caller[T]()->i64{Marker[T].answer()}\nfn main()->i64{caller[i64]()}",
        "T001",
        "Copy requirement",
    );
    rejects(
        "type Callback[T]=for[where T:Copy] fnptr()->bool\nstruct Marker[T]{}\nimpl[T] Marker[T] where Callback[T]:Copy {fn bad(value:T)->(T,T){(value,value)}}\nfn main()->i64{0}",
        "B001",
        "moved",
    );
    rejects(
        "struct Marker{}\nimpl Marker where Bytes:Copy {fn answer()->i64{7}}\nfn main()->i64{0}",
        "T001",
        "Copy",
    );
}

#[test]
fn implementation_outlives_bounds_reparent_independent_member_binders() {
    check_source(
        "struct Marker[T,origin a]{}\nimpl[origin a,T:origin a] Marker[T,origin a]{fn carry[origin b,U:origin b](value:T,other:U,tag:ref[b] i64)->(T,U){(value,other)};fn answer()->i64{7}}\nfn caller[origin a,T:origin a,origin b,U:origin b](value:T,other:U,tag:ref[b] i64)->(T,U){Marker[T,origin a].carry[origin b,U](value,other,tag)}\nfn main()->i64{let p=caller[origin static,i64,origin _,bool](1,true,ref 2);p.0}",
    )
    .unwrap();
    rejects(
        "struct Marker[T,origin a]{}\nimpl[origin a,T] Marker[T,origin a] where T:origin a {fn answer()->i64{7}}\nfn caller[origin a,T](tag:ref[a] i64)->i64{Marker[T,origin a].answer()}\nfn main()->i64{0}",
        "T001",
        "requirement",
    );
}

#[test]
fn implementation_domains_revisit_erased_targets_and_expand_pointer_wf_facts() {
    rejects(
        "struct Need[T]{value:T}\nstruct Marker[T]{}\ntype Erase[X,Y]=Marker[Y]\ntype Target[T]=Erase[Need[T],T]\nimpl[T] Target[T]{fn answer()->i64{7}}\nfn main()->i64{Marker[Slice[u8]].answer()}",
        "T001",
        "Sized requirement",
    );
    check_source(
        "struct Holder[T]{value:T}\nstruct Marker[T,origin a]{}\nimpl[T,origin a] Marker[T,origin a] where Holder[T]:origin a,fnptr()->ref[a] T:Copy {fn answer()->i64{7}}\nfn main()->i64{0}",
    )
    .unwrap();
    check_source(
        "struct Holder[T]{value:T}\nstruct Marker[T,origin a,origin b]{}\nimpl[T,origin a,origin b] Marker[T,origin a,origin b] where Holder[ref[b] T]:origin a,fnptr()->ref[a] ref[b] T:Copy {fn answer()->i64{7}}\nfn main()->i64{0}",
    )
    .unwrap();
    rejects(
        "struct Marker[T,origin a]{}\nimpl[T,origin a] Marker[T,origin a] where fnptr()->ref[a] T:Copy {fn answer()->i64{7}}\nfn main()->i64{0}",
        "T001",
        "T does not satisfy",
    );
}

#[test]
fn drop_bounds_may_repeat_but_not_narrow_the_nominal_domain() {
    check_source(
        "struct Guard[T]{value:i64,marker:T}\nimpl[T] Drop for Guard[T]{fn drop(self:mut Guard[T])->void{}}\nstruct Bounded[T:Copy]{value:T}\nimpl[T:Copy] Drop for Bounded[T]{fn drop(self:mut Bounded[T])->void{let x=self.value;let y=self.value}}\nfn main()->i64{let guard=Bounded{value:7};0}",
    )
    .unwrap();
    rejects(
        "struct Guard[T]{value:T}\nimpl[T:Copy] Drop for Guard[T]{fn drop(self:mut Guard[T])->void{}}\nfn main()->i64{0}",
        "T001",
        "Copy requirement",
    );
}

fn rejects(source: &str, code: &str, message: &str) {
    let error = check_source(source).err().expect("invalid bounded member");
    assert_eq!(error.code, code, "{source}\n{error:?}");
    assert!(error.message.contains(message), "{source}\n{error:?}");
}
