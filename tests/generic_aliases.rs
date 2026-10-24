mod support;
use std::process::Command;
use support::{Directory, expect};

fn rejects(source: &str, code: &str) {
    let error = vero::check_source(source)
        .err()
        .expect("invalid alias program accepted");
    assert_eq!(error.code, code, "{source}\n{error:?}");
}

#[test]
fn alias_parameters_are_rigid_scoped_and_kind_checked_before_use() {
    for source in [
        "type A[T]=List[T]\nfn main()->I64{0}",
        "type Id[T]=T\nfn main()->I64{Id[I64].from(7)}",
        "type Id[T]=T\nstruct S{}\nimpl S{fn make()->S{S{}}}\nfn main()->I64{let s=Id[S].make();0}",
        "type Id[T]=T\nfn main()->I64{let n=Id[F64].INFINITY;0}",
        "type Id[T]=T\nfn main()->I64{let v=Id[TextView['static]].validate(b\"ok\");let _=v;0}",
        "type Erase[T]=I64\nfn f['a,'b](p:&'a I64,n:Erase[ByteView['b]])->&I64{p}\nfn main()->I64{0}",
        "type Id[T]=T\ntype Outer[T]=Id[Result[T,Unit]]\nfn main()->I64{let x:Outer[I64]=Ok(7);match x{Ok(n)=>{n},Err(u)=>{0}}}",
        "type Ref[T,'a]=&'a T\ntype Reverse['a,T]=Ref[T,'a]\nfn read['a](x:Reverse['a,I64])->I64{*x}\nfn main()->I64{let n=7;read(&n)}",
        "struct T{n:I64}\ntype Id[T]=T\nfn main()->I64{let n:Id[I64]=7;n}",
        "type Id[T]=T\nfn main()->I64{let n:Id[I64]=7;let m=n;n+m}",
        "type Maybe[T]=Result[T,Unit]\nfn absent(x:Maybe[Never])->I64{match x{Err(u)=>{0}}}\nfn main()->I64{absent(Err(()))}",
    ] {
        vero::check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
    for (source, code) in [
        ("type A[T,T]=T\nfn main()->I64{0}", "N001"),
        ("type A[Copy]=Copy\nfn main()->I64{0}", "N001"),
        ("type A[List[I64]]=I64\nfn main()->I64{0}", "N001"),
        ("type A[T]=missing\nfn main()->I64{0}", "N002"),
        ("type A[T]=T[I64]\nfn main()->I64{0}", "T001"),
        ("type A[T]=A[List[T]]\nfn main()->I64{0}", "T001"),
        (
            "type A[T,'a]=&'a T\nfn main()->I64{let n:A['static,I64]=0;0}",
            "T001",
        ),
        ("type A[T]=I64\nfn main()->I64{let n:A=0;n}", "T001"),
        ("type A[T]=I64\nfn main()->I64{let n:A[_]=0;n}", "T001"),
        ("type A[T]=T\nfn main()->I64{let n:A[I64,Bool]=0;n}", "T001"),
        (
            "type Erase[T]=I64\nstruct Phantom['a]{}\nfn main()->I64{let n:Erase[Phantom]=0;n}",
            "T001",
        ),
        (
            "type Erase[T]=I64\nstruct Phantom['a]{}\nfn main()->I64{Erase[Phantom].from(7)}",
            "T001",
        ),
        (
            "type A[T]=T\nfn main()->I64{let b:A[Bytes]=bytes();let other=b;I64.from(b.len())}",
            "B001",
        ),
        (
            "type A[T]=T\nfn make()->A[Result[Unit,IoError]]{Ok(())}\nfn main()->I64{make();0}",
            "T003",
        ),
    ] {
        rejects(source, code);
    }
}

#[test]
fn local_alias_arguments_infer_without_erasing_bounds_or_authority() {
    for source in [
        "type Id[T]=T\nfn main()->I64{let n:Id=7;n}",
        "type Id[T]=T\nfn main()->I64{let n:Id[_]=7;n}",
        "type Both[T]=Result[T,T]\nfn main()->I64{let n:Both=Ok(7);let _=n;0}",
        "type Ref['a,T]=&'a T\nfn main()->I64{let n=7;let p:Ref=&n;*p}",
        "type Ref[T,'a]=&'a mut T\nfn main()->I64{var n=7;let p:Ref[_,'_]=&mut n;*p=9;n}",
        "type Id[T]=T\nfn main()->I64{var b:Id=list();b.push(7);let x=b.at(0);x}",
        "type Id[T]=T\nfn main()->I64{var n=7;let p=&mut n;var xs:Id[_]=list();xs.push(move p);*xs.at(0)}",
        "type Id[T]=T\nstruct S{n:I64}\nfn main()->I64{let s:S=Id{n:7};s.n}",
        "type Id[T]=T\nenum E{A(I64),B}\nfn main()->I64{let x:E=Id.A(7);match x{Id.A(n)=>{n},Id.B=>{0}}}",
        "type Id[T]=T\nfn main()->I64{let x:Result[I64,Unit]=Id.Ok(7);match x{Ok(n)=>{n},Err(u)=>{0}}}",
        "type Both[T]=Result[T,T]\nfn main()->I64{let x=Ok(7);match x{Both[_].Ok(n)=>{n},Both.Err(n)=>{n}}}",
    ] {
        vero::check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
    for (source, code) in [
        (
            "type Erase[T]=Result[I64,I64]\nfn main()->I64{let x:Result[I64,I64]=Ok(7);match x{Erase[_].Ok(n)=>{n},Erase.Err(n)=>{n}}}",
            "T001",
        ),
        (
            "type Both[T]=Result[T,T]\nfn main()->I64{var x:Both=Ok(7);x=Err(false);let _=x;0}",
            "T001",
        ),
        (
            "type Id[T]=T\nfn f(x:Id[_])->Unit{}\nfn main()->I64{0}",
            "T001",
        ),
        (
            "type Id[T]=T\nfn main()->I64{let b:Id=bytes();let other=b;I64.from(b.len())}",
            "B001",
        ),
        (
            "type Bound['a,T]=Result[T,Unit] where T:'a\nfn main()->I64{let n=7;let x:Bound['static,_]=Ok(&n);let _=x;0}",
            "B003",
        ),
        (
            "type Id[T]=T\nfn main()->I64{var n=7;let p= &mut n;let xs:Id[_]=list();xs.push(move p);0}",
            "B004",
        ),
    ] {
        rejects(source, code);
    }
}

#[test]
fn alias_substitution_checks_outlives_and_erased_argument_contracts() {
    let aliases = "type Bound[T,'a]=Bool where T:'a\ntype Outer['a,T]=Bound[T,'a]\n";
    vero::check_source(&format!("{aliases}fn f['a,'b](x:ByteView['b])->Outer['a,ByteView['b]] where 'b:'a {{true}}\nfn main()->I64{{0}}" )).unwrap();
    rejects(
        &format!(
            "{aliases}fn f['a,'b](x:ByteView['b])->Outer['a,ByteView['b]]{{true}}\nfn main()->I64{{0}}"
        ),
        "B003",
    );
    vero::check_source("type Elements['a]=List[&'a mut &'a I64]\nfn f['a](xs:Elements['a])->Elements['a]{xs}\nfn main()->I64{0}").unwrap();
    for source in [
        "type Hidden[T]=Bool\ntype Bad=Hidden[List[&'static mut &'static mut I64]]\nfn main()->I64{0}",
        "type Hidden[T]=Bool\nstruct Ex['a]{p:&'a mut &'a mut I64}\nstruct Bad{v:Hidden[List[Ex['static]]]}\nfn main()->I64{0}",
        "type Hidden[T]=Bool\nstruct Ex['a]{p:&'a mut &'a mut I64}\nfn f(x:Hidden[List[Ex['static]]])->Unit{}\nfn main()->I64{0}",
        "type Elements[T]=List[T]\nfn f(x:Elements[&'static mut &'static mut I64])->Unit{}\nfn main()->I64{0}",
        "type Bad[T,'a]=List[&'a mut T]\nfn main()->I64{0}",
        "type Erase[T]=S\nstruct S{}\nstruct Ex['a]{p:&'a mut &'a mut I64}\nimpl Erase[List[Ex['static]]]{fn make()->S{S{}}}\nfn main()->I64{0}",
    ] {
        rejects(source, "T010");
    }
    for source in [
        "struct Private{}\ntype Hidden[T]=Bool\npub type Export=Hidden[Private]\nfn main()->I64{0}",
        "struct Private{}\ntype Hidden[T]=Bool\npub struct Export{pub field:Hidden[Private]}\nfn main()->I64{0}",
        "struct Private{}\ntype Hidden[T]=Bool\npub fn f(x:Hidden[Private])->Unit{}\nfn main()->I64{0}",
        "struct Private{}\npub type Bound['a]=Bool where Private:'a\nfn main()->I64{0}",
    ] {
        rejects(source, "N003");
    }
    // A private field can name a private argument without exporting it.
    vero::check_source("struct Private{}\ntype Hidden[T]=Bool\npub struct Export{private:Hidden[Private],pub field:Hidden[I64]}\nfn main()->I64{0}").unwrap();
    rejects(
        "type Id[T]=T\nfn escape()->Id[ByteView['static]]{let b=bytes();b.view()}\nfn main()->I64{0}",
        "B003",
    );
}

#[test]
fn copy_requirements_survive_erasure_inference_and_final_drop_classification() {
    for source in [
        "type CopyId[T:Copy]=T\nfn main()->I64{let n:CopyId=7;let m=n;n+m}",
        "type CopyId[T]=T where T:Copy\nfn main()->I64{let n:CopyId[_]=7;n}",
        "type Inner[T:Copy]=T\ntype Outer[T]=Inner[Result[T,Unit]]\nfn main()->I64{let r:Outer[I64]=Ok(7);let s=r;match s{Ok(n)=>{n},Err(u)=>{0}}}",
        "type Gate['a,T:Copy]=&'a T where T:'a\nfn main()->I64{let n=7;let p:Gate=&n;*p}",
        "type CopyId[T:Copy]=T\n#[copy] struct S{n:I64}\nfn main()->I64{let s:S=CopyId{n:7};s.n}",
        "type CopyId[T:Copy]=T\nstruct Ex['a]{p:&'a mut I64}\nfn read['a](p:CopyId[&'a Ex['a]])->Unit{}\nfn main()->I64{0}",
    ] {
        vero::check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
        let formatted = vero::format_source(source).unwrap();
        vero::check_source(&formatted).unwrap_or_else(|error| panic!("{formatted}\n{error:?}"));
        assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    }
    for (source, code) in [
        (
            "type CopyId[T:Copy]=T\nfn main()->I64{let b:CopyId=bytes();0}",
            "T001",
        ),
        (
            "type Erase[T:Copy]=I64\nfn f(x:Erase[Bytes])->Unit{}\nfn main()->I64{0}",
            "T001",
        ),
        (
            "type Erase[T:Copy]=I64\nstruct S{n:Erase[Bytes]}\nfn main()->I64{0}",
            "T001",
        ),
        (
            "type Erase[T:Copy]=I64\nenum E{A(Erase[Bytes])}\nfn main()->I64{0}",
            "T001",
        ),
        (
            "type Erase[T:Copy]=S\nstruct S{}\nimpl Erase[Bytes]{fn make()->S{S{}}}\nfn main()->I64{0}",
            "T001",
        ),
        (
            "type Erase[T:Copy]=I64\ntype Bad=Erase[Bytes]\nfn main()->I64{0}",
            "T001",
        ),
        (
            "type Gate[T:Copy]=T\nstruct S{}\nimpl Drop for S{fn drop(self:&mut S)->Unit{}}\nfn f(x:Gate[S])->Unit{}\nfn main()->I64{0}",
            "T001",
        ),
        (
            "type Gate[T:Copy]=T\nstruct S{}\nstruct Wrap{s:S}\nimpl Drop for S{fn drop(self:&mut S)->Unit{}}\ntype Bad=Gate[Wrap]\nfn main()->I64{0}",
            "T001",
        ),
        (
            "type Gate[T:Copy]=T\nstruct S{}\nimpl Drop for Gate[S]{fn drop(self:&mut S)->Unit{}}\nfn main()->I64{0}",
            "T001",
        ),
        (
            "type Gate[T:Copy]=T\nfn make()->Gate[Result[Unit,IoError]]{Ok(())}\nfn main()->I64{make();0}",
            "T003",
        ),
        (
            "type Erase[T:Copy]=I64\nfn main()->I64{let n:Erase=7;n}",
            "T001",
        ),
        (
            "type Erase[T:Copy]=I64\nfn main()->I64{Erase[Bytes].from(7)}",
            "T001",
        ),
        (
            "type Gate[T:Copy]=Result[Unit,Unit]\nfn main()->I64{let x=Gate[Bytes].Ok(());let _=x;0}",
            "T001",
        ),
        (
            "type Gate[T:Copy]=Result[Unit,Unit]\nfn main()->I64{let x:Result[Unit,Unit]=Ok(());match x{Gate[Bytes].Ok(u)=>{0},Err(u)=>{1}}}",
            "T001",
        ),
        (
            "type Erase[T:Copy]=I64\nfn f()->Erase[Bytes]{0}\nfn main()->I64{0}",
            "T001",
        ),
        (
            "type Gate[T:Copy]=T\nfn bad['a](x:Gate[&'a mut I64])->Unit{}\nfn main()->I64{0}",
            "T001",
        ),
        (
            "type Erase[T:Copy]=I64\nfn bad['a]()->Erase[&'a mut I64]{0}\nfn main()->I64{0}",
            "T001",
        ),
        (
            "type Gate[T:Copy]=T\nstruct Ex['a]{p:&'a mut I64}\nfn bad['a](x:Gate[Ex['a]])->Unit{}\nfn main()->I64{0}",
            "T001",
        ),
        ("type Gate['a:Copy]=I64\nfn main()->I64{0}", "T001"),
        ("type Gate[T:Unknown]=T\nfn main()->I64{0}", "T010"),
    ] {
        rejects(source, code);
    }
}

#[test]
fn generic_alias_expansion_is_bounded_before_argument_duplication() {
    let nested = (0..20).fold(String::from("I64"), |ty, _| format!("Double[{ty}]"));
    rejects(
        &format!("type Double[T]=Result[T,T]\ntype Huge={nested}\nfn main()->I64{{0}}"),
        "T010",
    );
    // Inference must preflight repeated occurrences before materializing the
    // resolved template, just as explicit arguments do.
    let supplied = (0..10).fold(String::from("I64"), |ty, _| format!("Double[{ty}]"));
    let repeated = (0..6).fold(String::from("T"), |ty, _| format!("Double[{ty}]"));
    rejects(
        &format!(
            "type Double[T]=Result[T,T]\ntype Fan[T]=Result[T,{repeated}]\nfn f(x:{supplied})->Unit{{let v:Fan[_]=Fan[_].Ok(x);let _=v}}\nfn main()->I64{{0}}"
        ),
        "T010",
    );
    // Bounds participate in the inferred budget even when their subject
    // repeats more than the target does.
    let supplied = (0..13).fold(String::from("I64"), |ty, _| format!("Double[{ty}]"));
    rejects(
        &format!(
            "type Double[T]=Result[T,T]\ntype Gate[T]=Result[T,Unit] where Result[T,T]:Copy\nfn f(x:{supplied})->Unit{{let v:Gate[_]=Ok(x);let _=v}}\nfn main()->I64{{0}}"
        ),
        "T010",
    );
    // A small erased result cannot hide an oversized retained argument tree.
    let erased = (0..15).fold(String::from("I64"), |ty, _| format!("Double[{ty}]"));
    rejects(
        &format!(
            "type Double[T]=Result[T,T]\ntype Erase[T]=I64\nfn f(x:Erase[{erased}])->Unit{{}}\nfn main()->I64{{0}}"
        ),
        "T010",
    );
}

#[test]
fn imported_aliases_preserve_native_exclusive_transport_and_ordered_cleanup() {
    let directory = Directory::new();
    directory.write(
        "aliases.vro",
        "pub type Id[T]=T\npub type CopyId[T:Copy]=T\npub type Either[T,E]=Result[T,E]\npub type Ref['a,T]=&'a mut T",
    );
    let binary = directory.build(
        r#"
import "aliases.vro" as types
struct Guard { value:I64 }
impl Drop for Guard {
    fn drop(self:&mut Guard)->Unit { let _=print_i64(self.value) }
}
fn forward['a](x:types.Ref['a,I64])->types.Id[&'a mut I64] { x }
fn main()->I64 {
    var n=7
    let p:types.Id[_]=forward(&mut n)
    *p=9
    let observed:types.CopyId[_]=&n
    let retained=observed
    let _=print_i64(*observed+*retained-n)
    var guards:types.Id=list()
    guards.push(Ok(Guard{value:1}))
    guards.push(Err(()))
    guards.push(Ok(Guard{value:2}))
    {
        let value:types.Either[_,Never]=Ok(Guard{value:3})
        match value { Ok(g)=>{let _=print_i64(g.value)}, }
    }
    var buffer:types.Id=bytes()
    buffer.push(65)
    let _=print_view(buffer.view())
    0
}
"#,
        "generic-aliases",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"9\n3\n3\nA1\n2\n",
        b"",
    );
}
