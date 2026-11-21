use crate::support::{Directory, expect, trap};
use std::process::Command;
use vero::check_source;

#[test]
fn pointer_admission_waits_for_nominal_component_inference() {
    check_source("struct Box[T]{value:T}\nfn same(x:Box[I64])->Box[I64]{x}\nfn main()->I64{let f:fnptr(Box[_])->Box[I64]=same;0}").unwrap();
}

#[test]
fn generic_forwarding_preserves_fixed_pointer_contract_origins() {
    for source in [
        "struct Marker['a]{}\nfn make()->Marker['static]{Marker['static]{}}\nfn id[T](x:T)->T{x}\nfn main()->I64{let f=make;let g=id(f);let result=g();0}",
        "struct Marker['a]{}\nstruct Pair['a]{view:ByteView['a],make:fnptr()->Marker['static]}\nfn make()->Marker['static]{Marker['static]{}}\nfn id[T](x:T)->T{x}\nfn main()->I64{let pair=id(Pair{view:b\"A\",make:make});let result=pair.make();0}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
}

#[test]
fn fixed_pointer_context_infers_an_item_type_without_generalizing_its_origin() {
    let declarations = "struct Row['a]{field:mut[a] I64}\nfn id[T](x:T)->T{x}\n";
    check_source(&format!(
        "{declarations}fn ok['a](row:Row['a])->Row['a]{{let f:fnptr(Row['a])->Row['a]=id;f(row)}}"
    ))
    .unwrap();
    for body in [
        "fn conflict['a,'b](row:Row['a])->Row['b]{let f:fnptr(Row['a])->Row['b]=id;f(row)}",
        "fn promoted['a](row:Row['a])->Row['a]{let fixed:fnptr(Row['a])->Row['a]=id;let f:for[origin b]fnptr(Row['b])->Row['b]=fixed;f(row)}",
    ] {
        let error = check_source(&format!("{declarations}{body}"))
            .err()
            .expect("a fixed origin must not change or become universal");
        assert_eq!(error.code, "T001", "{error:?}");
    }
}

#[test]
fn generic_dispatch_infers_a_borrowing_owned_input_from_the_callback() {
    let source = r#"
struct Row['a] { target: mut[a] I64 }
impl['a] Drop for Row['a] {
    fn drop(self: mut Row['a]) { deref self.target = deref self.target + 1 }
}
fn consume[T](item: T) {}
fn dispatch[T](callback: fnptr(T) -> void, item: T) { callback(item) }
fn exercise['a](row: Row['a]) {
    let callback = consume[Row['a]]
    dispatch(callback, row)
}
fn main() -> I64 {
    var count = 0
    exercise(Row { target: mut count })
    assert(count == 1)
    0
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "generic-dispatch-fixed-origin");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn function_values_are_structural_copy_values_and_generic_bindings_instantiate_once() {
    for source in [
        "fn plus(x:I64)->I64{x+1}\nfn minus(x:I64)->I64{x-1}\nfn main()->I64{var f:fnptr(I64)->I64=plus;let copy=f;f=minus;copy(f(7))}",
        "fn id[T](x:T)->T{x}\nfn main()->I64{let f:fnptr(I64)->I64=id;f(7)}",
        "fn id[T](x:T)->T{x}\nfn main()->I64{let f=id[I64];f(7)}",
        "fn id[T](x:T)->T{x}\nfn main()->I64{let f=id;f(7)}",
        "fn make['a]()->I64{42}\nfn main()->I64{let f=make['static];f()}",
        "struct Factory{next:fnptr()->Factory}\nfn accept(f:fnptr()->Factory)->void{}\nfn main()->I64{0}",
        "fn plus(x:I64)->I64{x+1}\nfn apply(f:fnptr(I64)->I64)->I64{let plus=f;plus(7)}\nfn main()->I64{let f=plus;apply(f)}",
        "struct Maker{}\nimpl Maker{fn answer()->I64{42}}\nfn main()->I64{let f=Maker.answer;f()}",
        "struct Maker[T]{}\nimpl[T] Maker[T]{fn id(value:T)->T{value}}\nfn main()->I64{let f=Maker[I64].id;f(8)}",
        "type Factory=fnptr()->Bytes\nfn make()->Bytes{bytes()}\nstruct Job{run:Factory}\nfn select()->Factory{make}\nfn main()->I64{let job=Job{run:select()};I64.from(job.run().len())}",
        "fn id[T](x:T)->T{x}\nfn main()->I64{let f:fnptr(Bytes)->Bytes=id;let b=f(bytes());I64.from(b.len())}",
        "fn id[T](x:T)->T{x}\nfn main()->I64{let f=id[ref[static] I64];0}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
        let formatted = vero::format_source(source).unwrap();
        check_source(&formatted).unwrap();
        assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    }
    for (code, source) in [
        (
            "T001",
            "fn id[T](x:T)->T{x}\nfn main()->I64{let f=id[I64];let _=f(bytes());0}",
        ),
        (
            "T001",
            "fn id[T](x:T)->T{x}\nfn main()->I64{let f=id;let _=f(1);let _=f(bytes());0}",
        ),
        (
            "T001",
            "fn id[T:Copy](x:T)->T{x}\nfn main()->I64{let f:fnptr(Bytes)->Bytes=id;0}",
        ),
        (
            "B001",
            "fn take(x:Bytes)->Bytes{x}\nfn main()->I64{let f=take;let b=bytes();let _=f(b);I64.from(b.len())}",
        ),
        (
            "T001",
            "fn same(x:I64)->I64{x}\nfn main()->I64{let f:fnptr(U64)->I64=same;0}",
        ),
        (
            "T001",
            "fn same(x:I64)->I64{x}\nfn main()->I64{let f=same;f()}",
        ),
    ] {
        let error = check_source(source)
            .err()
            .expect("invalid pointer invocation accepted");
        assert_eq!(error.code, code, "{source}\n{error:?}");
    }
}

#[test]
fn uninhabited_function_results_adapt_without_equating_return_types() {
    for source in [
        "fn stop[T](value:ref T)->Never{loop{}}\nfn main()->I64{let f:fnptr(ref I64)->I64=stop;0}",
        "fn stop[T](value:ref T)->Never{loop{}}\nfn main()->I64{let f:fnptr(ref I64)->I64=stop[I64];0}",
        "fn stop[T](value:ref T)->Never{loop{}}\nfn main()->I64{let original=stop[I64];let adapted:fnptr(ref I64)->I64=original;0}",
        "enum Empty{Dead(Never)}\nfn stop[T](value:ref T)->Empty{loop{}}\nfn main()->I64{let f:fnptr(ref I64)->I64=stop;0}",
        "fn stop[T](value:ref T)->Never{loop{}}\nfn direct(value:ref I64)->I64{stop(value)}",
        "fn empty[T]()->(T,Never){loop{}}\nfn main()->I64{let f:fnptr()->(I64,Never)=empty;0}",
        "fn empty[T]()->(T,Never){loop{}}\nfn relay[F](value:F)->F{value}\nfn main()->I64{let original=empty;let f:fnptr()->(I64,Never)=relay(original);0}",
        "fn accept[T](callback:fnptr(ref T)->I64)->I64{0}\nfn main()->I64{let f:fnptr(fnptr(ref U8)->Never)->I64=accept;0}",
        "fn stop()->Never{loop{}}\nfn factory[T](value:ref T)->fnptr()->Never{stop}\nfn main()->I64{let f:fnptr(ref I64)->fnptr()->I64=factory;0}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
}

#[test]
fn uninhabited_pointer_adaptation_preserves_direction_and_storage_invariance() {
    for (source, operation) in [
        (
            "fn integer(value:ref I64)->I64{0}\nfn main()->I64{let f:fnptr(ref I64)->Never=integer;0}",
            "=integer",
        ),
        (
            "fn hidden(value:ref I64)->I64{loop{}}\nfn main()->I64{let f:fnptr(ref I64)->Never=hidden;0}",
            "=hidden",
        ),
        (
            "fn require[T](callback:fnptr(ref T)->Never)->I64{0}\nfn main()->I64{let f:fnptr(fnptr(ref U8)->I64)->I64=require;0}",
            "=require",
        ),
        (
            "fn stop()->Never{loop{}}\nfn integer()->I64{0}\nfn set_pointer(slot:mut fnptr()->I64)->void{deref slot=integer}\nfn main()->I64{var f:fnptr()->Never=stop;set_pointer(mut f);0}",
            "set_pointer(mut f)",
        ),
    ] {
        crate::rejected_at(source, "T001", "expected", operation);
    }
}

#[test]
fn native_adapted_never_function_pointers_keep_the_target_and_trap() {
    let directory = Directory::new();
    for (name, text, stdout) in [
        (
            "never-function-pointer",
            r#"fn stop[T](value:ref T)->Never{assert(false);loop{}}
struct Token{id:I64}
impl Drop for Token{fn drop(self:mut Token)->void{let _=print_i64(self.id)}}
fn invoke(callback:fnptr(ref I64)->I64)->I64{callback(ref 7)}
fn main()->I64{
    {
        let original=(stop[I64],Token{id:11})
        let adapted:(fnptr(ref I64)->I64,Token)=original
        let callback=adapted.0
    }
    let callback:fnptr(ref I64)->I64=stop
    let _=print_i64(17)
    invoke(callback)
}
"#,
            "11\n17\n",
        ),
        (
            "uninhabited-generic-pointer-result",
            r#"fn stop[T:Sized](value:ref T)->(T,Never){assert(false);loop{}}
fn invoke[T:Sized](value:ref T, callback:fnptr(ref T)->(T,Never))->I64{callback(value)}
fn main()->I64{
    let value=bytes()
    let _=print_i64(37)
    invoke(ref value,stop[Bytes])
}
"#,
            "37\n",
        ),
        (
            "nested-never-function-pointer",
            r#"fn stop()->Never{assert(false);loop{}}
fn factory[T](value:ref T)->fnptr()->Never{stop}
fn main()->I64{
    let make:fnptr(ref I64)->fnptr()->I64=factory
    let callback=make(ref 7)
    callback()
}
"#,
            "",
        ),
        (
            "wide-never-function-pointer",
            r#"fn stop(value:ref I64)->Never{let _=print_i64(deref value);assert(false);loop{}}
fn main()->I64{
    let callback:fnptr(ref I64)->(I64,I64,I64,I64,I64,I64,I64,I64)=stop
    let _=callback(ref 73)
    0
}
"#,
            "73\n",
        ),
        (
            "affine-returning-function-pointer",
            r#"fn stop()->Never{assert(false);loop{}}
struct Token{id:I64}
impl Drop for Token{fn drop(self:mut Token)->void{let _=print_i64(self.id)}}
fn factory()->(fnptr()->Never,Token){(stop,Token{id:29})}
fn main()->I64{
    var callback:fnptr()->I64=stop
    {
        let make:fnptr()->(fnptr()->I64,Token)=factory
        let pair=make()
        let _=print_i64(pair.1.id)
        callback=pair.0
    }
    callback()
}
"#,
            "29\n29\n",
        ),
        (
            "contravariant-tuple-function-pointer",
            r#"fn stop()->Never{assert(false);loop{}}
struct Token{id:I64}
impl Drop for Token{fn drop(self:mut Token)->void{let _=print_i64(self.id)}}
fn consume(pair:(fnptr()->I64,Token))->I64{
    let _=print_i64(pair.1.id)
    pair.0()
}
fn main()->I64{
    let callback:fnptr((fnptr()->Never,Token))->I64=consume
    callback((stop,Token{id:42}))
}
"#,
            "42\n",
        ),
    ] {
        let binary = directory.build(text, name);
        let message = trap::source_message(
            "<std/core.vro>",
            include_str!("../../std/core.vro"),
            "_trap()",
            "precondition failed",
        );
        expect(
            &Command::new(binary).output().unwrap(),
            70,
            stdout.as_bytes(),
            message.as_bytes(),
        );
    }
}

#[test]
fn native_indirect_callees_are_frozen_before_arguments_and_factories_return_owned_values() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
fn plus(x:I64)->I64{x+1}
fn minus(x:I64)->I64{x-1}
fn id[T](x:T)->T{x}
fn make()->List[I64]{var xs:List[I64]=list();xs.push(17);xs}
struct Factory{produce:fnptr()->List[I64]}
struct Maker[T]{}
impl[T] Maker[T]{fn keep(value:T)->T{value}}
struct Chain{next:fnptr()->Chain,id:I64}
fn chain()->Chain{Chain{next:chain,id:29}}
fn select()->fnptr()->List[I64]{make}
fn main()->I64{
    var f:fnptr(I64)->I64=plus
    let _=print_i64(f({f=minus;10}))
    let _=print_i64(f(10))
    let _=print_i64(({let _=print_i64(1);f})({let _=print_i64(2);10}))
    let byte:fnptr(U8)->U8=id
    let signed:fnptr(I8)->I8=id
    let flag:fnptr(Bool)->Bool=id
    let real32:fnptr(F32)->F32=id
    let real64:fnptr(F64)->F64=id
    assert(byte(255)==255)
    assert(signed(-127)==-127)
    assert(flag(true))
    assert(real32(1.25)==1.25)
    assert(real64(-1.25)==-1.25)
    let factory=Factory{produce:select()}
    let xs=factory.produce()
    let _=print_i64(xs[0])
    let identity:fnptr(List[I64])->List[I64]=id
    let from_type=Maker[List[I64]].keep
    let ys=from_type(identity(xs))
    let _=print_i64(ys[0])
    let node=chain()
    let next=node.next()
    let _=print_i64(next.id)
    0
}
"#,
        "function-values",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"11\n9\n1\n2\n9\n17\n17\n29\n",
        b"",
    );
}

#[test]
fn indirect_calls_preserve_acquisition_and_interrupted_preparation_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Token{id:I64}
impl Drop for Token{fn drop(self:mut Token)->void{let _=print_i64(self.id)}}
fn consume(value:Token,n:I64)->void{let _=print_i64(n)}
fn attempt()->Result[I64,I64]{
    let f:fnptr(Token,I64)->void=consume
    ({let _=print_i64(6);f})(Token{id:7},Err(1)?)
    Ok(0)
}
fn callee_exits()->I64{({return 23})(Token{id:99})}
fn main()->I64{
    let f=consume
    f(Token{id:8},42)
    let _=attempt()
    let _=print_i64(callee_exits())
    0
}
"#,
        "indirect-cleanup",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"42\n8\n6\n7\n23\n",
        b"",
    );
}

#[test]
fn indirect_results_skip_impossible_payloads_and_keep_live_owners() {
    let source = r#"
struct Token { id: I64 }
impl Drop for Token { fn drop(self: mut Token) { let _ = print_i64(self.id) } }
enum Outcome[T] { Ready(Token), Impossible((T, Never)) }
fn make[T: Sized](id: I64) -> Outcome[T] { Outcome.Ready(Token { id }) }
fn run[T: Sized](make: fnptr(I64) -> Outcome[T]) -> I64 {
    match make(37) {
        Outcome.Ready(token) => { token.id },
    }
}
fn main() -> I64 { run[Bytes](make[Bytes]) }
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "live-pointer-result");
    expect(&Command::new(binary).output().unwrap(), 37, b"37\n", b"");

    let live = source.replace("Impossible((T, Never))", "Impossible(T)");
    assert_ne!(live, source);
    let error = check_source(&live)
        .err()
        .expect("a publicly possible generic result still needs ownership evidence");
    assert_eq!(error.code, "T010", "{error:?}");
    assert!(error.message.contains("require generic value inputs"));
}

#[test]
fn opaque_and_repeated_pointer_outputs_report_precise_support_gaps() {
    for (source, reason) in [
        (
            "fn bad[T](old:T,make:fnptr()->T)->T{make()}",
            "whole-value relay boundary",
        ),
        (
            "fn bad[T](first:T,second:T,policy:fnptr(T,T)->Result[(T,T),T])->Result[(T,T),T]{policy(first,second)}",
            "unsupported generic owner output shape",
        ),
        (
            "struct Factory[T]{make:fnptr(I64)->T}",
            "require generic value inputs",
        ),
        (
            "fn sort_step[T,E](before:fnptr(ref T,ref T)->Result[Bool,E]){}",
            "do not yet support fresh invocation origins",
        ),
        (
            "struct Refused[T]{item:T}\nfn step[T](item:T,insert:fnptr(T)->Result[void,Refused[T]])->Result[void,Refused[T]]{let _ = 1; insert(item)}",
            "forwarding the owned parameters",
        ),
        (
            "fn first[T,U](value:T,_other:ref U)->T{value}\nfn main()->I64{let f=first[ref[static] I64,I64];0}",
            "checked descriptor ports",
        ),
        (
            "fn pair[T](value:T)->(T,T) where T:Copy{(value,value)}\nfn main()->I64{let f=pair[ref[static] I64];0}",
            "checked descriptor ports",
        ),
        (
            "struct Wrapped[T]{item:T}\nimpl[T] Drop for Wrapped[T]{fn drop(self:mut Wrapped[T]){}}\nfn wrap[T](item:T)->Wrapped[T]{Wrapped{item}}\nfn main()->I64{let f=wrap[ref[static] I64];0}",
            "checked descriptor ports",
        ),
        (
            "type Erase[T]=I64\nfn bad[U]()->I64{let n:Erase[fnptr(I64)->U]=0;n}",
            "require generic value inputs",
        ),
        (
            "enum Hidden{Empty,Full(ByteView['static])}\nfn bad(f:fnptr()->List[Hidden])->void{}",
            "repeated descriptor",
        ),
        (
            "fn bad[T](f:fnptr(mut T)->void)->void{}",
            "writable opaque-family",
        ),
        (
            "type Dependent=for[origin a] fnptr(fnptr(ref[a] I64)->I64)->void",
            "outer invocation origin",
        ),
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, "T010", "{source}\n{error:?}");
        assert!(error.message.contains(reason), "{source}\n{error:?}");
    }
}

#[test]
fn borrowed_slice_pointer_annotations_report_repeated_writable_ports() {
    let contract = "for[origin s] fnptr(mut[s] Slice[Row['d]],int)->(mut[s] Slice[Row['d]],mut[s] Slice[Row['d]])";
    // This is a type-admission boundary, before any function-value adaptation.
    let source =
        format!("struct Row['d]{{key:ref[d] int}};fn bad['d]()->void{{let f:{contract}=loop{{}}}}");
    crate::rejected_at(
        &source,
        "T010",
        "indirect writable opaque-family or repeated descriptor slots",
        contract,
    );
}

#[test]
fn finite_borrowed_pointer_interfaces_are_valid_inside_aliases_and_carriers() {
    for source in [
        "fn accept(f:fnptr(ref I64)->I64)->void{}",
        "type Factory=fnptr()->ByteView['static]",
        "struct Hidden{view:ByteView['static]}\nfn accept(f:fnptr()->Hidden)->void{}",
        "struct Factory{make:fnptr()->ByteView['static]}\nfn accept(f:fnptr()->Factory)->void{}",
        "type Erase[T]=I64\nfn main()->I64{let n:Erase[fnptr()->ByteView['static]]=0;n}",
        "fn view()->ByteView['static]{b\"A\"}\nfn main()->I64{let f=view;I64.from(f().len())}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
}

#[test]
fn indirect_acquisition_preserves_the_source_owners_live_loans() {
    for target in ["consume", "f"] {
        let source = format!(
            "fn consume(b:Bytes)->void{{}}\nfn main()->I64{{let b=bytes();let v=b.view();let f=consume;{target}(b);let _=print_view(v);0}}"
        );
        let error = check_source(&source)
            .err()
            .expect("transferred an owner with a live view");
        assert_eq!(error.code, "B002", "{source}\n{error:?}");
    }
}

#[test]
fn imported_function_values_preserve_privacy_and_survive_generic_forwarding() {
    let directory = Directory::new();
    directory.write(
        "library.vro",
        "pub fn id[T](x:T)->T{x}\nfn hidden(x:I64)->I64{x}\n",
    );
    let main = directory.write("main.vro", "import \"library.vro\" as lib\nfn main()->I64{let f=lib.id[I64];let g=lib.id(f);let _=print_i64(g(37));0}\n");
    let binary = directory.build_file(&main, "imported-functions");
    expect(&Command::new(binary).output().unwrap(), 0, b"37\n", b"");
    let private = directory.write(
        "private.vro",
        "import \"library.vro\" as lib\nfn main()->I64{let f=lib.hidden;f(0)}\n",
    );
    let error = vero::compile(&private)
        .err()
        .expect("formed a pointer to a private function");
    assert!(error.contains("N003"), "{error}");
    let error = check_source("struct Hidden{n:I64}\npub fn leak(f:fnptr(Hidden)->I64)->void{}")
        .err()
        .expect("public pointer exposed a private type");
    assert_eq!(error.code, "N003", "{error:?}");
}
