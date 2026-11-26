use crate::support;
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
        "type A[T]=List[T]\nfn main()->i64{0}",
        "type Id[T]=T\nfn main()->i64{Id[i64].from(7)}",
        "type Id[T]=T\nstruct S{}\nimpl S{fn make()->S{S{}}}\nfn main()->i64{let s=Id[S].make();0}",
        "type Id[T]=T\nfn main()->i64{let n=Id[f64].INFINITY;0}",
        "type Id[T]=T\nfn main()->i64{let v=Id[TextView['static]].validate(b\"ok\");let _=v;0}",
        "type Erase[T]=i64\nfn f['a,'b](p:ref[a] i64,n:Erase[ByteView['b]])->ref i64{p}\nfn main()->i64{0}",
        "type Id[T]=T\ntype Outer[T]=Id[Result[T,void]]\nfn main()->i64{let x:Outer[i64]=Ok(7);match x{Ok(n)=>{n},Err(u)=>{0}}}",
        "type Ref[T,'a]=ref[a] T\ntype Reverse['a,T]=Ref[T,'a]\nfn read['a](x:Reverse['a,i64])->i64{deref x}\nfn main()->i64{let n=7;read(ref n)}",
        "struct T{n:i64}\ntype Id[T]=T\nfn main()->i64{let n:Id[i64]=7;n}",
        "type Id[T]=T\nfn main()->i64{let n:Id[i64]=7;let m=n;n+m}",
        "type Maybe[T]=Result[T,void]\nfn absent(x:Maybe[never])->i64{match x{Err(u)=>{0}}}\nfn main()->i64{absent(Err(()))}",
    ] {
        vero::check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
    for (source, code) in [
        ("type A[T,T]=T\nfn main()->i64{0}", "N001"),
        ("type A[Copy]=Copy\nfn main()->i64{0}", "N001"),
        ("type A[List[i64]]=i64\nfn main()->i64{0}", "N001"),
        ("type A[T]=missing\nfn main()->i64{0}", "N002"),
        ("type A[T]=T[i64]\nfn main()->i64{0}", "T001"),
        ("type A[T]=A[List[T]]\nfn main()->i64{0}", "T001"),
        (
            "type A[T,'a]=ref[a] T\nfn main()->i64{let n:A['static,i64]=0;0}",
            "T001",
        ),
        ("type A[T]=i64\nfn main()->i64{let n:A=0;n}", "T001"),
        ("type A[T]=i64\nfn main()->i64{let n:A[_]=0;n}", "T001"),
        ("type A[T]=T\nfn main()->i64{let n:A[i64,bool]=0;n}", "T001"),
        (
            "type Erase[T]=i64\nstruct Phantom['a]{}\nfn main()->i64{let n:Erase[Phantom]=0;n}",
            "T001",
        ),
        (
            "type Erase[T]=i64\nstruct Phantom['a]{}\nfn main()->i64{Erase[Phantom].from(7)}",
            "T001",
        ),
        (
            "type A[T]=T\nfn main()->i64{let b:A[Bytes]=Bytes.new();let other=b;i64.from(b.len())}",
            "B001",
        ),
        (
            "type A[T]=T\nfn make()->A[Result[void,IoError]]{Ok(())}\nfn main()->i64{make();0}",
            "T003",
        ),
    ] {
        rejects(source, code);
    }
}

#[test]
fn local_alias_arguments_infer_without_erasing_bounds_or_authority() {
    for source in [
        "type Id[T]=T\nfn main()->i64{let n:Id=7;n}",
        "type Id[T]=T\nfn main()->i64{let n:Id[_]=7;n}",
        "type Both[T]=Result[T,T]\nfn main()->i64{let n:Both=Ok(7);let _=n;0}",
        "type Ref['a,T]=ref[a] T\nfn main()->i64{let n=7;let p:Ref=ref n;deref p}",
        "type Ref[T,'a]=mut[a] T\nfn main()->i64{var n=7;let p:Ref[_,'_]=mut n;deref p=9;n}",
        "type Id[T]=T\nfn main()->i64{var b:Id=List[_].new();b.push(7);let x=b[0];x}",
        "type Id[T]=T\nfn main()->i64{var n=7;let p=mut n;var xs:Id[_]=List[_].new();xs.push(move p);deref xs[0]}",
        "type Id[T]=T\nstruct S{n:i64}\nfn main()->i64{let s:S=Id{n:7};s.n}",
        "type Id[T]=T\nenum E{A(i64),B}\nfn main()->i64{let x:E=Id.A(7);match x{Id.A(n)=>{n},Id.B=>{0}}}",
        "type Id[T]=T\nfn main()->i64{let x:Result[i64,void]=Id.Ok(7);match x{Ok(n)=>{n},Err(u)=>{0}}}",
        "type Both[T]=Result[T,T]\nfn main()->i64{let x=Ok(7);match x{Both[_].Ok(n)=>{n},Both.Err(n)=>{n}}}",
    ] {
        vero::check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
    for (source, code) in [
        (
            "type Erase[T]=Result[i64,i64]\nfn main()->i64{let x:Result[i64,i64]=Ok(7);match x{Erase[_].Ok(n)=>{n},Erase.Err(n)=>{n}}}",
            "T001",
        ),
        (
            "type Both[T]=Result[T,T]\nfn main()->i64{var x:Both=Ok(7);x=Err(false);let _=x;0}",
            "T001",
        ),
        (
            "type Id[T]=T\nfn f(x:Id[_])->void{}\nfn main()->i64{0}",
            "T001",
        ),
        (
            "type Id[T]=T\nfn main()->i64{let b:Id=Bytes.new();let other=b;i64.from(b.len())}",
            "B001",
        ),
        (
            "type Bound['a,T]=Result[T,void] where T:'a\nfn main()->i64{let n=7;let x:Bound['static,_]=Ok(ref n);let _=x;0}",
            "B003",
        ),
        (
            "type Id[T]=T\nfn main()->i64{var n=7;let p= mut n;let xs:Id[_]=List[_].new();xs.push(move p);0}",
            "B004",
        ),
    ] {
        rejects(source, code);
    }
}

#[test]
fn alias_substitution_checks_outlives_and_erased_argument_contracts() {
    let aliases = "type Bound[T,'a]=bool where T:'a\ntype Outer['a,T]=Bound[T,'a]\n";
    vero::check_source(&format!("{aliases}fn f['a,'b](x:ByteView['b])->Outer['a,ByteView['b]] where 'b:'a {{true}}\nfn main()->i64{{0}}" )).unwrap();
    rejects(
        &format!(
            "{aliases}fn f['a,'b](x:ByteView['b])->Outer['a,ByteView['b]]{{true}}\nfn main()->i64{{0}}"
        ),
        "B003",
    );
    vero::check_source("type Elements['a]=List[mut[a] ref[a] i64]\nfn f['a](xs:Elements['a])->Elements['a]{xs}\nfn main()->i64{0}").unwrap();
    for source in [
        "type Hidden[T]=bool\ntype Bad=Hidden[List[ref[static] mut[static] i64]]\nfn main()->i64{0}",
        "type Hidden[T]=bool\nstruct Ex['a]{p:ref[a] mut[a] i64}\nstruct Bad{v:Hidden[List[Ex['static]]]}\nfn main()->i64{0}",
        "type Hidden[T]=bool\nstruct Ex['a]{p:ref[a] mut[a] i64}\nfn f(x:Hidden[List[Ex['static]]])->void{}\nfn main()->i64{0}",
        "type Elements[T]=List[T]\nfn f(x:Elements[ref[static] mut[static] i64])->void{}\nfn main()->i64{0}",
        "type Bad[T,'a]=List[mut[a] T]\nfn main()->i64{0}",
        "type Erase[T]=S\nstruct S{}\nstruct Ex['a]{p:ref[a] mut[a] i64}\nimpl Erase[List[Ex['static]]]{fn make()->S{S{}}}\nfn main()->i64{0}",
    ] {
        rejects(source, "T010");
    }
    for source in [
        "struct Private{}\ntype Hidden[T]=bool\npub type Export=Hidden[Private]\nfn main()->i64{0}",
        "struct Private{}\ntype Hidden[T]=bool\npub struct Export{pub field:Hidden[Private]}\nfn main()->i64{0}",
        "struct Private{}\ntype Hidden[T]=bool\npub fn f(x:Hidden[Private])->void{}\nfn main()->i64{0}",
        "struct Private{}\npub type Bound['a]=bool where Private:'a\nfn main()->i64{0}",
    ] {
        rejects(source, "N003");
    }
    // A private field can name a private argument without exporting it.
    vero::check_source("struct Private{}\ntype Hidden[T]=bool\npub struct Export{private:Hidden[Private],pub field:Hidden[i64]}\nfn main()->i64{0}").unwrap();
    rejects(
        "type Id[T]=T\nfn escape()->Id[ByteView['static]]{let b=Bytes.new();b.view()}\nfn main()->i64{0}",
        "B003",
    );
}

#[test]
fn copy_requirements_survive_erasure_inference_and_final_drop_classification() {
    for source in [
        "type CopyId[T:Copy]=T\nfn main()->i64{let n:CopyId=7;let m=n;n+m}",
        "type CopyId[T]=T where T:Copy\nfn main()->i64{let n:CopyId[_]=7;n}",
        "type Inner[T:Copy]=T\ntype Outer[T]=Inner[Result[T,void]]\nfn main()->i64{let r:Outer[i64]=Ok(7);let s=r;match s{Ok(n)=>{n},Err(u)=>{0}}}",
        "type Gate['a,T:Copy]=ref[a] T where T:'a\nfn main()->i64{let n=7;let p:Gate=ref n;deref p}",
        "type CopyId[T:Copy]=T\n@derive(Copy) struct S{n:i64}\nfn main()->i64{let s:S=CopyId{n:7};s.n}",
        "type CopyId[T:Copy]=T\nstruct Ex['a]{p:mut[a] i64}\nfn read['a](p:CopyId[ref[a] Ex['a]])->void{}\nfn main()->i64{0}",
    ] {
        vero::check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
        let formatted = vero::format_source(source).unwrap();
        vero::check_source(&formatted).unwrap_or_else(|error| panic!("{formatted}\n{error:?}"));
        assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    }
    for (source, code) in [
        (
            "type CopyId[T:Copy]=T\nfn main()->i64{let b:CopyId=Bytes.new();0}",
            "T001",
        ),
        (
            "type Erase[T:Copy]=i64\nfn f(x:Erase[Bytes])->void{}\nfn main()->i64{0}",
            "T001",
        ),
        (
            "type Erase[T:Copy]=i64\nstruct S{n:Erase[Bytes]}\nfn main()->i64{0}",
            "T001",
        ),
        (
            "type Erase[T:Copy]=i64\nenum E{A(Erase[Bytes])}\nfn main()->i64{0}",
            "T001",
        ),
        (
            "type Erase[T:Copy]=S\nstruct S{}\nimpl Erase[Bytes]{fn make()->S{S{}}}\nfn main()->i64{0}",
            "T001",
        ),
        (
            "type Erase[T:Copy]=i64\ntype Bad=Erase[Bytes]\nfn main()->i64{0}",
            "T001",
        ),
        (
            "type Gate[T:Copy]=T\nstruct S{}\nimpl Drop for S{fn drop(self:mut S)->void{}}\nfn f(x:Gate[S])->void{}\nfn main()->i64{0}",
            "T001",
        ),
        (
            "type Gate[T:Copy]=T\nstruct S{}\nstruct Wrap{s:S}\nimpl Drop for S{fn drop(self:mut S)->void{}}\ntype Bad=Gate[Wrap]\nfn main()->i64{0}",
            "T001",
        ),
        (
            "type Gate[T:Copy]=T\nstruct S{}\nimpl Drop for Gate[S]{fn drop(self:mut S)->void{}}\nfn main()->i64{0}",
            "T001",
        ),
        (
            "type Gate[T:Copy]=T\nfn make()->Gate[Result[void,IoError]]{Ok(())}\nfn main()->i64{make();0}",
            "T003",
        ),
        (
            "type Erase[T:Copy]=i64\nfn main()->i64{let n:Erase=7;n}",
            "T001",
        ),
        (
            "type Erase[T:Copy]=i64\nfn main()->i64{Erase[Bytes].from(7)}",
            "T001",
        ),
        (
            "type Gate[T:Copy]=Result[void,void]\nfn main()->i64{let x=Gate[Bytes].Ok(());let _=x;0}",
            "T001",
        ),
        (
            "type Gate[T:Copy]=Result[void,void]\nfn main()->i64{let x:Result[void,void]=Ok(());match x{Gate[Bytes].Ok(u)=>{0},Err(u)=>{1}}}",
            "T001",
        ),
        (
            "type Erase[T:Copy]=i64\nfn f()->Erase[Bytes]{0}\nfn main()->i64{0}",
            "T001",
        ),
        (
            "type Gate[T:Copy]=T\nfn bad['a](x:Gate[mut[a] i64])->void{}\nfn main()->i64{0}",
            "T001",
        ),
        (
            "type Erase[T:Copy]=i64\nfn bad['a]()->Erase[mut[a] i64]{0}\nfn main()->i64{0}",
            "T001",
        ),
        (
            "type Gate[T:Copy]=T\nstruct Ex['a]{p:mut[a] i64}\nfn bad['a](x:Gate[Ex['a]])->void{}\nfn main()->i64{0}",
            "T001",
        ),
        ("type Gate['a:Copy]=i64\nfn main()->i64{0}", "T001"),
        ("type Gate[T:Unknown]=T\nfn main()->i64{0}", "T010"),
    ] {
        rejects(source, code);
    }
}

#[test]
fn generic_alias_expansion_is_bounded_before_argument_duplication() {
    let nested = (0..20).fold(String::from("i64"), |ty, _| format!("Double[{ty}]"));
    rejects(
        &format!("type Double[T]=Result[T,T]\ntype Huge={nested}\nfn main()->i64{{0}}"),
        "T010",
    );
    // Inference must preflight repeated occurrences before materializing the
    // resolved template, just as explicit arguments do.
    let supplied = (0..10).fold(String::from("i64"), |ty, _| format!("Double[{ty}]"));
    let repeated = (0..6).fold(String::from("T"), |ty, _| format!("Double[{ty}]"));
    rejects(
        &format!(
            "type Double[T]=Result[T,T]\ntype Fan[T]=Result[T,{repeated}]\nfn f(x:{supplied})->void{{let v:Fan[_]=Fan[_].Ok(x);let _=v}}\nfn main()->i64{{0}}"
        ),
        "T010",
    );
    // Bounds participate in the inferred budget even when their subject
    // repeats more than the target does.
    let supplied = (0..13).fold(String::from("i64"), |ty, _| format!("Double[{ty}]"));
    rejects(
        &format!(
            "type Double[T]=Result[T,T]\ntype Gate[T]=Result[T,void] where Result[T,T]:Copy\nfn f(x:{supplied})->void{{let v:Gate[_]=Ok(x);let _=v}}\nfn main()->i64{{0}}"
        ),
        "T010",
    );
    // A small erased result cannot hide an oversized retained argument tree.
    let erased = (0..15).fold(String::from("i64"), |ty, _| format!("Double[{ty}]"));
    rejects(
        &format!(
            "type Double[T]=Result[T,T]\ntype Erase[T]=i64\nfn f(x:Erase[{erased}])->void{{}}\nfn main()->i64{{0}}"
        ),
        "T010",
    );
}

#[test]
fn imported_aliases_preserve_native_exclusive_transport_and_ordered_cleanup() {
    let directory = Directory::new();
    directory.write(
        "aliases.vro",
        "pub type Id[T]=T\npub type CopyId[T:Copy]=T\npub type Either[T,E]=Result[T,E]\npub type Ref['a,T]=mut[a] T",
    );
    let binary = directory.build(
        include_str!("../fixtures/generic_aliases/imported_aliases_preserve_native_exclusive_transport_and_ordered_cleanup.vro"),
        "generic-aliases",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"9\n3\n3\nA1\n2\n",
        b"",
    );
}
