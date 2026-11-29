use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn constructor_pointers_use_applied_types_and_move_the_actual_payload_once() {
    let source = r#"
struct Ticket { id: i64 }
impl Drop for Ticket { fn drop(self: mut Ticket) { let _ = print_i64(self.id) } }
enum Event[V] { Read(V), Write(V), Closed }
enum Impossible { Missing(never), Here }
fn wrap(value: Ticket, write: bool) -> Event[Ticket] {
    var convert: fnptr(Ticket) -> Event[Ticket] = .Read
    if write { convert = Event.Write }
    convert(value)
}
fn take(convert: fnptr(Ticket) -> Event[Ticket], ticket: Ticket) -> Event[Ticket] { convert(ticket) }
fn late(ticket: Ticket) -> Event[Ticket] {
    let ctor = .Read
    take(ctor, ticket)
}
fn main() {
    match wrap(Ticket {id: 31}, false) { .Read(ticket) => { let _ = print_i64(ticket.id + 1) }, _ => assert(false), }
    match wrap(Ticket {id: 41}, true) { .Write(ticket) => { let _ = print_i64(ticket.id + 1) }, _ => assert(false), }
    match late(Ticket {id: 51}) { .Read(ticket) => { let _ = print_i64(ticket.id + 1) }, _ => assert(false), }
    let ctor: fnptr(i64) -> Option[i64] = Some
    assert(ctor(19).unwrap() == 19)
    let convert: fnptr(i64) -> Result[void, i64] = Err
    let Err(value) = convert(22) else { assert(false); return }
    assert(value == 22)
    let fixed: fnptr(u8) -> Event[u8] = Event.Read
    let .Read(narrow) = fixed(33u8) else { assert(false); return }
    assert(narrow == 33u8)
    let inferred = Event.Read
    let .Read(narrow) = inferred(34u8) else { assert(false); return }
    assert(narrow == 34u8)
    let empty: Event[i64] = .Closed
    let .Closed = empty else { assert(false); return }
    let _ = Impossible.Missing
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "constructor-pointers");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"32\n31\n42\n41\n52\n51\n",
        b"",
    );
}

#[test]
fn constructor_pointer_output_retains_the_payload_loan() {
    let source = r#"
struct Ticket[origin a] { slot: mut[a] i64 }
enum Failure[origin a] { Read(Ticket[origin a]), Other }
fn wrap[origin a](ticket: Ticket[origin a]) -> Failure[origin a] {
    let constructor: fnptr(Ticket[origin a]) -> Failure[origin a] = .Read
    constructor(ticket)
}
fn main() {
    var count: i64 = 20
    let failed = wrap(Ticket {slot: mut count})
    match failed {
        .Read(item) => { var item = item; deref item.slot += 2 },
        .Other => assert(false),
    }
    let _ = print_i64(count)
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "constructor-pointer-loan");
    expect(&Command::new(binary).output().unwrap(), 0, b"22\n", b"");
    crate::rejected_at(
        &source.replace("match failed", "count = 99; match failed"),
        "B002",
        "live loan",
        "count = 99",
    );
}

#[test]
fn case_pointer_context_does_not_search_names_or_bypass_application_checks() {
    for (source, code, message) in [
        (
            "enum E{Item(i64)};fn main(){let unused=.Item}",
            "T001",
            "cannot infer enum",
        ),
        (
            "enum E{Item(i64)};fn main(){let _:fnptr(u8)->E=.Item}",
            "T001",
            "expected",
        ),
        (
            "enum E{Item(never),Empty};fn main(){let _:fnptr(i64)->E=.Item}",
            "T001",
            "expected",
        ),
        (
            "enum E{Item(i64),Empty};fn main(){let _:fnptr(i64)->E=.Empty}",
            "T001",
            "expected",
        ),
        (
            "enum E[T]{Item(T)};type Gate[T:Copy]=E[T];fn main(){let _:fnptr(Bytes)->E[Bytes]=Gate[_].Item}",
            "T001",
            "Copy requirement",
        ),
        (
            "enum E[origin a]{Item(ref[a] i64)};fn f()->for[origin a] fnptr(ref[a] i64)->E[origin a]{.Item}",
            "T010",
            "fresh invocation origin",
        ),
    ] {
        let error = check_source(source)
            .err()
            .expect("invalid constructor pointer");
        assert_eq!(error.code, code, "{source}: {error:?}");
        assert!(error.message.contains(message), "{source}: {error:?}");
    }
}

#[test]
fn cases_receive_public_applied_types_across_the_lexical_region() {
    for source in [
        "enum E{A,B};fn f()->E{.A}",
        "enum E{A};fn f()->E{.A()}",
        "enum State[T]{Item(T),Empty};fn f()->void{let v:State[u8]=.Item(255);()}",
        "enum State[T]{Item(T),Empty};fn need(v:State[u8])->void{};fn f()->void{let v=.Item(255);need(v)}",
        "enum State[T]{Item(T),Empty};fn need(v:State[u8])->void{};fn f()->void{let v=.Empty;need(v)}",
        "enum State[T]{Item(T),Empty};fn f[T](v:T)->State[T]{.Item(v)}",
        "enum State[T]{Item(T),Empty};fn id[T](v:T)->T{v};fn f()->State[u8]{id(.Item(255))}",
        "enum State[T]{Item(T),Empty};fn id[T](v:T)->T{v};fn f()->void{let v=id(.Item(255));let _:State[u8]=v;()}",
        "enum E{A};enum Shell[T]{Some(T),Empty};fn f()->Shell[E]{.Some(.A)}",
        "enum E{A};enum Shell[T]{Some(T),Empty};fn f()->void{let v=.Some(.A);let _:Shell[E]=v;()}",
        "enum E{A};enum Shell[T]{Some(T),Empty};fn f()->void{let v:Shell[_]=.Some(.A);let _:Shell[E]=v;()}",
        "enum E{A};fn f()->Result[E,never]{.Ok(.A)}",
        "enum E{A};fn f()->Result[i64,E]{let v=.Err(.A);v}",
        "enum E{A};fn f()->Result[i64,E]{let v=.Ok(1);let n=v?;.Ok(n)}",
        "enum E{A};fn f()->Result[i64,E]{let n=.Ok(1)?;.Ok(n)}",
        "enum E{A};fn f()->E{if true{.A}else{E.A}}",
        "enum E{A};fn f()->E{match true{true=>{.A},false=>{E.A}}}",
        "enum E{A};fn f()->E{loop{break .A}}",
        "enum E{A};fn need(v:ref E)->void{};fn f()->void{let v=.A;let .A=ref v;need(ref v)}",
        "enum E{A(never)};fn f()->E{.A(loop{})}",
        "enum State[T]{Item(T),Empty};fn f()->State[u8]{.Item(loop{})}",
        "type Alias[T]=Result[T,never];fn f[T](v:T)->Alias[T]{.Ok(v)}",
        "enum E[T]{Item(T)};type Gate[T:Copy]=E[T];fn f()->void{let v:Gate[_]=.Item(1);()}",
        "enum E{A};fn id[T](v:T)->T{v};fn f()->void{let owner=id(.A);let v=ref owner;let _:ref E=v;()}",
        "enum E[origin a,T]{Item(ref[a] T)};fn f[origin a,T](v:ref[a] T)->E[origin a,T]{.Item(v)}",
        "enum E[origin a]{Item(mut[a] i64)};fn f[origin a](v:mut[a] i64)->E[origin a]{let x=.Item(v);x}",
        "fn f()->Utf8Error{.InvalidSequence(2)}",
        "enum E{A};fn f()->E{let A=1;.A}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
}

#[test]
fn pending_payloads_cannot_establish_enclosing_returnability() {
    // Each wrapper would have a fixed result incompatible with B if it ran.
    // The first argument instead diverges; the second supplies enum identity.
    for expression in [
        "id[A](.Make(loop{}))",
        "same(.Make(loop{}),A.Other)",
        "Choice.Item(same(.Make(loop{}),A.Other))",
        "Record{value:same(.Make(loop{}),A.Other)}",
        "-same(.Make(loop{}),A.Other)",
        "same(.Make(loop{}),A.Other)==1",
        "print_i64(same(.Make(loop{}),A.Other))",
        "ref same(.Make(loop{}),A.Other)",
        "replace(mut n,same(.Make(loop{}),A.Other))",
    ] {
        let source = format!(
            "enum A{{Make(i64),Other}};enum B{{Done}};enum Choice{{Item(i64)}};\
             struct Record{{value:i64}};fn id[T](v:T)->T{{v}};\
             fn same[T](a:T,b:T)->i64{{0}};fn f()->B{{var n=0;{expression}}}"
        );
        check_source(&source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
}

#[test]
fn names_never_discover_identity_or_change_applied_arguments_and_shape() {
    for (source, code, message) in [
        (
            "enum E{A};fn f()->void{let v=.A;()}",
            "T001",
            "cannot infer enum",
        ),
        (
            "enum E{A(i64)};fn f()->void{let v=.A(1);()}",
            "T001",
            "cannot infer enum",
        ),
        ("fn f()->void{let v=.Ok(1);()}", "T001", "cannot infer enum"),
        (
            "enum E{A};fn f()->void{let v=.Ok(1)?;()}",
            "T001",
            "cannot infer",
        ),
        (
            "enum State[T]{Item(T),Empty};fn f()->void{let v:State[_]=.Empty;()}",
            "T001",
            "cannot infer",
        ),
        ("enum E{A};fn f()->i64{.A}", "T001", "enum type"),
        ("struct R{};fn f()->R{.R}", "T001", "enum type"),
        ("fn f[T]()->T{.A}", "T001", "enum type"),
        ("enum E{A};fn f()->never{.A}", "T001", "enum type"),
        (
            "enum E{A};fn f()->Result[E,never]{.A}",
            "N002",
            "Result variant",
        ),
        ("enum E{A};fn f()->E{.Ok(1)}", "N002", "variant"),
        ("enum E{A};fn f()->E{.A(1)}", "T001", "arguments"),
        ("enum E{A(i64)};fn f()->E{.A}", "T001", "payload"),
        ("enum E{A(i64)};fn f()->E{.A()}", "T001", "arguments"),
        ("enum E{A(i64)};fn f()->E{.A(1,2)}", "T001", "arguments"),
        (
            "enum State[T]{Item(T)};fn f(v:i64)->State[u8]{.Item(v)}",
            "T001",
            "",
        ),
        ("enum E{A};fn f()->E{._}", "parse", "case name"),
        ("enum E{A};fn f()->E{.A[u8]()}", "T010", ""),
        (
            "enum E[T]{Item(T)};type Gate[T:Copy]=E[T];fn f(v:Bytes)->void{let x:Gate[_]=.Item(v);()}",
            "T001",
            "Copy",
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
fn contextual_elaboration_preserves_actual_ownership_and_origins() {
    crate::rejected_at(
        "enum E{A};fn f(v:ref E)->ref E{.A}",
        "B003",
        "outlive",
        ".A",
    );
    for (source, code) in [
        (
            "enum E{A};fn id[T](v:T)->T{v};fn f()->void{let v=ref id(.A);let _:ref E=v;()}",
            "B003",
        ),
        (
            "struct R{};enum E{A(R)};fn f(v:R)->E{let x:E=.A(v);let y=v;x}",
            "B001",
        ),
        (
            "enum E[origin a]{A(mut[a] i64)};fn f[origin a](v:ref[a] i64)->E[origin a]{.A(v)}",
            "T001",
        ),
        (
            "enum E[origin a]{A(mut[a] i64)};fn f[origin a,origin b](v:mut[a] i64)->E[origin b]{.A(v)}",
            "B003",
        ),
        (
            "enum E[T]{A(T)};fn f(v:mut E[i64])->void{let x=mut deref v;let y:E[i64]=.A(1);deref v=y;let _=x;()}",
            "B002",
        ),
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
    }
}

const NATIVE: &str = r#"
struct Trace{n:i64}
impl Drop for Trace{fn drop(self:mut Trace)->void{let _=print_i64(self.n)}}
enum Slot[T]{Some(T),None}
enum Error{Bad(Trace)}
enum View[origin a,T]{Item(ref[a] T)}
fn id[T](v:T)->T{v}
fn later()->Slot[Trace]{
 let v=.Some(Trace{n:1})
 v
}
fn generic()->Slot[Trace]{id(.Some(Trace{n:2}))}
fn early()->Slot[Trace]{id[Error](.Bad({return .Some(Trace{n:6})}))}
fn fail()->Result[i64,Error]{let n=.Err(.Bad(Trace{n:3}))?;.Ok(n)}
fn view[origin a,T](v:ref[a] T)->View[origin a,T]{.Item(v)}
fn main()->i64{
 let .Some(a)=later() else{return 9}
 let .Some(b)=generic() else{return 9}
 let _=print_i64(a.n+b.n)
 let r=fail()
 match r{.Err(.Bad(t))=>{let _=print_i64(t.n)},.Ok(_)=>{()}}
 var values=List[_].new()
 values.try_push(.Some(Trace{n:4})).unwrap()
 let .Some(t)=ref values[0] else{return 9}
 let _: ref List[Slot[Trace]]=ref values
 let _=print_i64(t.n)
 let .Some(c)=early() else{return 9}
 let source=5
 let .Item(n)=view(ref source)
 let _=print_i64(deref n)
 let _:Slot[u8]=if true{.None}else{.Some(255)}
 0
}
"#;

#[test]
fn native_cases_share_checked_generic_borrowing_propagation_and_cleanup() {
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
    let executable = directory.build(&std::fs::read_to_string(source).unwrap(), "cases");
    let output = Command::new(executable).output().unwrap();
    expect(&output, 0, b"3\n3\n3\n4\n5\n6\n4\n2\n1\n", b"");
}
