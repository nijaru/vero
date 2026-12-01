use crate::support::{Directory, expect, trap};
use std::process::Command;
use vero::check_source;

#[test]
fn nominal_calls_preserve_method_preparation_refusal_and_cleanup() {
    let source = include_str!("../fixtures/nominal_callables/budget.vro");
    let explicit = source
        .replace("budget(", "budget.call(")
        .replace("receiver()(", "receiver().call(");
    let directory = Directory::new();
    for (name, program) in [("nominal-call", source), ("explicit-call", &explicit)] {
        let binary = directory.build(program, name);
        expect(
            &Command::new(binary).output().unwrap(),
            0,
            b"10\n20\n31\n41\n1\n10\n20\n52\n51\n1\n61\n64\n5\n6\n71\n70\n8\n",
            b"",
        );
    }
}

#[test]
fn nominal_call_heads_can_be_projected_values() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
pub enum Offset { Add(i64) }
impl Offset {
    pub fn call(self: ref Offset, n: i64) -> i64 {
        match ref self { Offset.Add(delta) => n + deref delta }
    }
}
struct Plan { offset: Offset }
fn main() {
    let pair = (Offset.Add(1),)
    let plan = Plan {offset: Offset.Add(2)}
    var items = List[Offset].new()
    items.push(Offset.Add(3))
    let _ = print_i64(pair.0(40))
    let _ = print_i64(plan.offset(n: 40))
    let _ = print_i64(items[0](40))
}
"#,
        "projected-call-heads",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"41\n42\n43\n",
        b"",
    );
}

#[test]
fn nominal_calls_need_a_public_receiver_and_respect_live_loans() {
    let source = include_str!("../fixtures/nominal_callables/budget.vro");
    let private = source
        .replace("pub fn call(self: mut Budget", "fn call(self: mut Budget")
        .replace("budget(bonus:", "budget.call(bonus:");
    check_source(&private.replace("budget(Work", "budget.call(Work")).unwrap();
    crate::rejected_at(
        &private,
        "T001",
        "value is not a function pointer",
        "budget(Work {units: 1, ticket: 61})",
    );
    let held = source.replace(
        "    let _ = print_i64(budget(Work {units: 1, ticket: 61}).unwrap())",
        "    let held = ref budget.remaining\n    let _ = budget(Work {units: 1, ticket: 61})\n    let _ = print_i64(deref held)",
    );
    crate::rejected_at(
        &held,
        "B002",
        "live loan prevents conflicting storage access",
        "budget(Work {units: 1, ticket: 61})",
    );
}

#[test]
fn quantified_comparator_infers_the_older_error_origin_across_sort_and_retry() {
    let algorithm = include_str!("../fixtures/function_values/borrowed_sort/algorithm.vro");
    let source = include_str!("../fixtures/function_values/borrowed_sort/main.vro");
    let directory = Directory::new();
    directory.write("algorithm.vro", algorithm);
    let binary = directory.build(source, "borrowed-sort");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"40\n30\n11\nC\nABC!",
        b"",
    );
    let before_use = source.replace("    keys.push(33).unwrap()\n", "").replace(
        "            let _ = print_view(error.key)",
        "            keys.push(33).unwrap()\n            let _ = print_view(error.key)",
    );
    assert_ne!(source, before_use);
    let bad = directory.write("early-growth.vro", before_use);
    let output = Command::new(env!("CARGO_BIN_EXE_vero"))
        .arg("check")
        .arg(bad)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        error.contains("B002: live loan prevents conflicting storage access")
            && error.contains("|             keys.push(33).unwrap()"),
        "{error}"
    );
}

#[test]
fn a_generic_comparator_item_correlates_fixed_row_and_error_origins() {
    let algorithm = include_str!("../fixtures/function_values/borrowed_sort/algorithm.vro");
    let source = include_str!("../fixtures/function_values/borrowed_sort/main.vro");
    let direct = source
        .lines()
        .filter(|line| {
            let line = line.trim_start();
            !line.starts_with("let compare:") && !line.starts_with("let order:")
        })
        .collect::<Vec<_>>()
        .join("\n")
        .replace("mut rows, compare", "mut rows, checked_before")
        .replace("mut rows, order", "mut rows, before");
    assert_ne!(source, direct);
    let directory = Directory::new();
    directory.write("algorithm.vro", algorithm);
    let binary = directory.build(&direct, "generic-comparator-item");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"40\n30\n11\nC\nABC!",
        b"",
    );
    let mismatched = direct
        .replace(
            "sort_then_retry[origin data]",
            "sort_then_retry[origin data, origin other]",
        )
        .replace(
            "sort.try_insertion_sort(mut rows, checked_before)",
            "sort.try_insertion_sort[origin other, Row[origin data]](mut rows, checked_before)",
        );
    assert_ne!(direct, mismatched);
    let bad = directory.write("different-named-origins.vro", mismatched);
    let output = Command::new(env!("CARGO_BIN_EXE_vero"))
        .arg("check")
        .arg(bad)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        error.contains("T001: expected for[")
            && error.contains("Refusal[origin other]")
            && error.contains("](mut rows, checked_before)"),
        "{error}"
    );
}

#[test]
fn captureless_literals_keep_file_scope_and_independent_control_flow() {
    let directory = Directory::new();
    directory.write("plus.vro", "pub fn add(n: i64) -> i64 { n + 1 }");
    directory.write(
        "pointers.vro",
        r#"
import "plus.vro" as ops
fn helper(n: i64) -> Result[i64, i64] {
    if n == 0 { Err(9) } else { Ok(ops.add(n)) }
}
pub fn select(first: bool) -> fnptr(i64) -> Result[i64, i64] {
    let value: bool = false
    if first {
        (fn[](value: i64) -> Result[i64, i64] {
            let result = helper(value)?
            return Ok(result)
        })
    } else {
        fn[](value: i64) -> Result[i64, i64] { Ok(ops.add(value) + 1) }
    }
}
"#,
    );
    let binary = directory.build(
        r#"
import "pointers.vro" as pointers
fn main() {
    let first = pointers.select(true)
    let second = pointers.select(false)
    let _ = print_i64(first(40).unwrap())
    let _ = print_i64(second(40).unwrap())
    match first(0) {
        Ok(v) => { let _ = print_i64(v) },
        Err(e) => { let _ = print_i64(e) },
    }
}
"#,
        "empty-environment",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"41\n42\n9\n",
        b"",
    );
}

#[test]
fn captureless_literals_bind_lexical_types_even_when_only_the_body_uses_them() {
    let source = include_str!("../fixtures/function_values/lexical_types.vro");
    let directory = Directory::new();
    let binary = directory.build(source, "lexical-types");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"41\n42\n42\n39\n42\n",
        b"",
    );
    crate::rejected_at(
        &source.replace("score[T: Ranked]", "score[T]"),
        "N002",
        "unknown method rank",
        "item.rank()",
    );
    crate::rejected_at(
        &source.replace("make[T: Copy]", "make[T]"),
        "T001",
        "does not satisfy the declaration's Copy requirement",
        "needs_copy[T]()",
    );
    crate::rejected_at(
        &source.replace("discard[T: Sized]", "discard[T]"),
        "T001",
        "does not satisfy the declaration's Sized requirement",
        "fn[](value: T) -> i64 {\n        let _ = value\n        42\n    }",
    );
}

#[test]
fn captureless_literals_cannot_capture_or_jump_to_the_enclosing_scope() {
    crate::rejected_at(
        "fn helper(n: i64) -> i64 { n }
fn take() -> fnptr() -> i64 {
    let helper = 8
    fn[]() -> i64 { helper(41) }
}",
        "T001",
        "fn[] cannot capture outer local helper",
        "helper(41)",
    );
    crate::rejected_at(
        "fn bad() {
    loop {
        let pointer: fnptr() -> void = fn[]() -> void { break }
        break
    }
}",
        "T005",
        "jump needs an enclosing loop",
        "break }",
    );
    crate::rejected_at(
        "fn bad() { let pointer = fn[]() -> i64 { 41 } }",
        "T010",
        "requires a known fnptr destination",
        "fn[]() -> i64 { 41 }",
    );
}

#[test]
fn a_captureless_literal_can_leave_a_function_with_an_associated_parameter() {
    let source = r#"
trait Read { type Item }
struct Source {}
impl Read for Source { type Item = Bytes }
fn make[R: Read](reader: R, value: R.Item) -> fnptr() -> i64 {
    fn[]() -> i64 { 41 }
}
fn main() -> Result[void, IoError] {
    var bytes = Bytes.new()
    bytes.push(b'A').unwrap()
    let pointer = make(Source {}, bytes)
    print_i64(pointer())
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "projection-lexical-pointer");
    expect(&Command::new(binary).output().unwrap(), 0, b"41\n", b"");
}

#[test]
fn conditional_policy_relay_checks_saved_values_and_rejects_extra_effects() {
    let adapter = r#"
fn adapt[T,E,F](convert: fnptr(E) -> F, result: Result[T,E]) -> Result[T,F] {
    let saved = move result
    return match saved {
        Ok(value) => Ok(value),
        Err(error) => {
            let converted = convert(error)
            Err(converted)
        },
    }
}
"#;
    let source = format!(
        "{adapter}{}",
        r#"
fn convert(error: i64) -> bool { error == 7 }
fn main() {
    let good: Result[i64,i64] = Ok(42)
    let bad: Result[i64,i64] = Err(7)
    assert(adapt(convert, good).unwrap() == 42)
    let Err(converted) = adapt(convert, bad) else { assert(false); return }
    assert(converted)
}
"#,
    );
    let directory = Directory::new();
    let binary = directory.build(&source, "conditional-policy-relay");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
    for impure in [
        adapter.replace(
            "Ok(value) => Ok(value)",
            "Ok(value) => { let _ = print_i64(1); Ok(value) }",
        ),
        adapter.replace("Err(converted)", "let _ = print_i64(2); Err(converted)"),
    ] {
        let error = check_source(&format!("{impure}\nfn main() {{}}"))
            .err()
            .expect("unverified relay");
        assert_eq!(error.code, "T010");
        assert!(
            error.message.contains("conditional policy relay"),
            "{}",
            error.message
        );
    }
}

#[test]
fn pointer_admission_waits_for_nominal_component_inference() {
    check_source("struct Box[T]{value:T}\nfn same(x:Box[i64])->Box[i64]{x}\nfn main()->i64{let f:fnptr(Box[_])->Box[i64]=same;0}").unwrap();
}

#[test]
fn generic_forwarding_preserves_fixed_pointer_contract_origins() {
    for source in [
        "struct Marker[origin a]{}\nfn make()->Marker[origin static]{Marker[origin static]{}}\nfn id[T](x:T)->T{x}\nfn main()->i64{let f=make;let g=id(f);let result=g();0}",
        "struct Marker[origin a]{}\nstruct Pair[origin a]{view:ByteView[origin a],make:fnptr()->Marker[origin static]}\nfn make()->Marker[origin static]{Marker[origin static]{}}\nfn id[T](x:T)->T{x}\nfn main()->i64{let pair=id(Pair{view:b\"A\",make:make});let result=pair.make();0}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
}

#[test]
fn fixed_pointer_context_infers_an_item_type_without_generalizing_its_origin() {
    let declarations = "struct Row[origin a]{field:mut[a] i64}\nfn id[T](x:T)->T{x}\n";
    check_source(&format!(
        "{declarations}fn ok[origin a](row:Row[origin a])->Row[origin a]{{let f:fnptr(Row[origin a])->Row[origin a]=id;f(row)}}"
    ))
    .unwrap();
    for body in [
        "fn conflict[origin a,origin b](row:Row[origin a])->Row[origin b]{let f:fnptr(Row[origin a])->Row[origin b]=id;f(row)}",
        "fn promoted[origin a](row:Row[origin a])->Row[origin a]{let fixed:fnptr(Row[origin a])->Row[origin a]=id;let f:for[origin b]fnptr(Row[origin b])->Row[origin b]=fixed;f(row)}",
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
struct Row[origin a] { target: mut[a] i64 }
impl[origin a] Drop for Row[origin a] {
    fn drop(self: mut Row[origin a]) { deref self.target = deref self.target + 1 }
}
fn consume[T](item: T) {}
fn dispatch[T](callback: fnptr(T) -> void, item: T) { callback(item) }
fn exercise[origin a](row: Row[origin a]) {
    let callback = consume[Row[origin a]]
    dispatch(callback, row)
}
fn main() -> i64 {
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
        "fn plus(x:i64)->i64{x+1}\nfn minus(x:i64)->i64{x-1}\nfn main()->i64{var f:fnptr(i64)->i64=plus;let copy=f;f=minus;copy(f(7))}",
        "fn id[T](x:T)->T{x}\nfn main()->i64{let f:fnptr(i64)->i64=id;f(7)}",
        "fn id[T](x:T)->T{x}\nfn main()->i64{let f=id[i64];f(7)}",
        "fn id[T](x:T)->T{x}\nfn main()->i64{let f=id;f(7)}",
        "fn make[origin a]()->i64{42}\nfn main()->i64{let f=make[origin static];f()}",
        "struct Factory{next:fnptr()->Factory}\nfn accept(f:fnptr()->Factory)->void{}\nfn main()->i64{0}",
        "fn plus(x:i64)->i64{x+1}\nfn apply(f:fnptr(i64)->i64)->i64{let plus=f;plus(7)}\nfn main()->i64{let f=plus;apply(f)}",
        "struct Maker{}\nimpl Maker{fn answer()->i64{42}}\nfn main()->i64{let f=Maker.answer;f()}",
        "struct Maker[T]{}\nimpl[T] Maker[T]{fn id(value:T)->T{value}}\nfn main()->i64{let f=Maker[i64].id;f(8)}",
        "type Factory=fnptr()->Bytes\nfn make()->Bytes{Bytes.new()}\nstruct Job{run:Factory}\nfn select()->Factory{make}\nfn main()->i64{let job=Job{run:select()};i64.from(job.run().len())}",
        "fn id[T](x:T)->T{x}\nfn main()->i64{let f:fnptr(Bytes)->Bytes=id;let b=f(Bytes.new());i64.from(b.len())}",
        "fn id[T](x:T)->T{x}\nfn main()->i64{let f=id[ref[static] i64];0}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
        let formatted = vero::format_source(source).unwrap();
        check_source(&formatted).unwrap();
        assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    }
    for (code, source) in [
        (
            "T001",
            "fn id[T](x:T)->T{x}\nfn main()->i64{let f=id[i64];let _=f(Bytes.new());0}",
        ),
        (
            "T001",
            "fn id[T](x:T)->T{x}\nfn main()->i64{let f=id;let _=f(1);let _=f(Bytes.new());0}",
        ),
        (
            "T001",
            "fn id[T:Copy](x:T)->T{x}\nfn main()->i64{let f:fnptr(Bytes)->Bytes=id;0}",
        ),
        (
            "B001",
            "fn take(x:Bytes)->Bytes{x}\nfn main()->i64{let f=take;let b=Bytes.new();let _=f(b);i64.from(b.len())}",
        ),
        (
            "T001",
            "fn same(x:i64)->i64{x}\nfn main()->i64{let f:fnptr(u64)->i64=same;0}",
        ),
        (
            "T001",
            "fn same(x:i64)->i64{x}\nfn main()->i64{let f=same;f()}",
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
        "fn stop[T](value:ref T)->never{loop{}}\nfn main()->i64{let f:fnptr(ref i64)->i64=stop;0}",
        "fn stop[T](value:ref T)->never{loop{}}\nfn main()->i64{let f:fnptr(ref i64)->i64=stop[i64];0}",
        "fn stop[T](value:ref T)->never{loop{}}\nfn main()->i64{let original=stop[i64];let adapted:fnptr(ref i64)->i64=original;0}",
        "enum Empty{Dead(never)}\nfn stop[T](value:ref T)->Empty{loop{}}\nfn main()->i64{let f:fnptr(ref i64)->i64=stop;0}",
        "fn stop[T](value:ref T)->never{loop{}}\nfn direct(value:ref i64)->i64{stop(value)}",
        "fn empty[T]()->(T,never){loop{}}\nfn main()->i64{let f:fnptr()->(i64,never)=empty;0}",
        "fn empty[T]()->(T,never){loop{}}\nfn relay[F](value:F)->F{value}\nfn main()->i64{let original=empty;let f:fnptr()->(i64,never)=relay(original);0}",
        "fn accept[T](callback:fnptr(ref T)->i64)->i64{0}\nfn main()->i64{let f:fnptr(fnptr(ref u8)->never)->i64=accept;0}",
        "fn stop()->never{loop{}}\nfn factory[T](value:ref T)->fnptr()->never{stop}\nfn main()->i64{let f:fnptr(ref i64)->fnptr()->i64=factory;0}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
}

#[test]
fn uninhabited_pointer_adaptation_preserves_direction_and_storage_invariance() {
    for (source, operation) in [
        (
            "fn integer(value:ref i64)->i64{0}\nfn main()->i64{let f:fnptr(ref i64)->never=integer;0}",
            "=integer",
        ),
        (
            "fn hidden(value:ref i64)->i64{loop{}}\nfn main()->i64{let f:fnptr(ref i64)->never=hidden;0}",
            "=hidden",
        ),
        (
            "fn require[T](callback:fnptr(ref T)->never)->i64{0}\nfn main()->i64{let f:fnptr(fnptr(ref u8)->i64)->i64=require;0}",
            "=require",
        ),
        (
            "fn stop()->never{loop{}}\nfn integer()->i64{0}\nfn set_pointer(slot:mut fnptr()->i64)->void{deref slot=integer}\nfn main()->i64{var f:fnptr()->never=stop;set_pointer(mut f);0}",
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
            r#"fn stop[T](value:ref T)->never{assert(false);loop{}}
struct Token{id:i64}
impl Drop for Token{fn drop(self:mut Token)->void{let _=print_i64(self.id)}}
fn invoke(callback:fnptr(ref i64)->i64)->i64{callback(ref 7)}
fn main()->i64{
    {
        let original=(stop[i64],Token{id:11})
        let adapted:(fnptr(ref i64)->i64,Token)=original
        let callback=adapted.0
    }
    let callback:fnptr(ref i64)->i64=stop
    let _=print_i64(17)
    invoke(callback)
}
"#,
            "11\n17\n",
        ),
        (
            "uninhabited-generic-pointer-result",
            r#"fn stop[T:Sized](value:ref T)->(T,never){assert(false);loop{}}
fn invoke[T:Sized](value:ref T, callback:fnptr(ref T)->(T,never))->i64{callback(value)}
fn main()->i64{
    let value=Bytes.new()
    let _=print_i64(37)
    invoke(ref value,stop[Bytes])
}
"#,
            "37\n",
        ),
        (
            "nested-never-function-pointer",
            r#"fn stop()->never{assert(false);loop{}}
fn factory[T](value:ref T)->fnptr()->never{stop}
fn main()->i64{
    let make:fnptr(ref i64)->fnptr()->i64=factory
    let callback=make(ref 7)
    callback()
}
"#,
            "",
        ),
        (
            "wide-never-function-pointer",
            r#"fn stop(value:ref i64)->never{let _=print_i64(deref value);assert(false);loop{}}
fn main()->i64{
    let callback:fnptr(ref i64)->(i64,i64,i64,i64,i64,i64,i64,i64)=stop
    let _=callback(ref 73)
    0
}
"#,
            "73\n",
        ),
        (
            "affine-returning-function-pointer",
            r#"fn stop()->never{assert(false);loop{}}
struct Token{id:i64}
impl Drop for Token{fn drop(self:mut Token)->void{let _=print_i64(self.id)}}
fn factory()->(fnptr()->never,Token){(stop,Token{id:29})}
fn main()->i64{
    var callback:fnptr()->i64=stop
    {
        let make:fnptr()->(fnptr()->i64,Token)=factory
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
            r#"fn stop()->never{assert(false);loop{}}
struct Token{id:i64}
impl Drop for Token{fn drop(self:mut Token)->void{let _=print_i64(self.id)}}
fn consume(pair:(fnptr()->i64,Token))->i64{
    let _=print_i64(pair.1.id)
    pair.0()
}
fn main()->i64{
    let callback:fnptr((fnptr()->never,Token))->i64=consume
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
            "_trap()\n    }",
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
fn plus(x:i64)->i64{x+1}
fn minus(x:i64)->i64{x-1}
fn id[T](x:T)->T{x}
fn make()->List[i64]{var xs:List[i64]=List[_].new();xs.try_push(17).unwrap();xs}
struct Factory{produce:fnptr()->List[i64]}
struct Maker[T]{}
impl[T] Maker[T]{fn keep(value:T)->T{value}}
struct Chain{next:fnptr()->Chain,id:i64}
fn chain()->Chain{Chain{next:chain,id:29}}
fn select()->fnptr()->List[i64]{make}
fn main()->i64{
    var f:fnptr(i64)->i64=plus
    let _=print_i64(f({f=minus;10}))
    let _=print_i64(f(10))
    let _=print_i64(({let _=print_i64(1);f})({let _=print_i64(2);10}))
    let byte:fnptr(u8)->u8=id
    let signed:fnptr(i8)->i8=id
    let flag:fnptr(bool)->bool=id
    let real32:fnptr(f32)->f32=id
    let real64:fnptr(f64)->f64=id
    assert(byte(255)==255)
    assert(signed(-127)==-127)
    assert(flag(true))
    assert(real32(1.25)==1.25)
    assert(real64(-1.25)==-1.25)
    let factory=Factory{produce:select()}
    let xs=factory.produce()
    let _=print_i64(xs[0])
    let identity:fnptr(List[i64])->List[i64]=id
    let from_type=Maker[List[i64]].keep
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
struct Token{id:i64}
impl Drop for Token{fn drop(self:mut Token)->void{let _=print_i64(self.id)}}
fn consume(value:Token,n:i64)->void{let _=print_i64(n)}
fn attempt()->Result[i64,i64]{
    let f:fnptr(Token,i64)->void=consume
    ({let _=print_i64(6);f})(Token{id:7},Err(1)?)
    Ok(0)
}
fn callee_exits()->i64{({return 23})(Token{id:99})}
fn main()->i64{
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
struct Token { id: i64 }
impl Drop for Token { fn drop(self: mut Token) { let _ = print_i64(self.id) } }
enum Outcome[T] { Ready(Token), Impossible((T, never)) }
fn make[T: Sized](id: i64) -> Outcome[T] { Outcome.Ready(Token { id }) }
fn run[T: Sized](make: fnptr(i64) -> Outcome[T]) -> i64 {
    match make(37) {
        Outcome.Ready(token) => { token.id },
    }
}
fn main() -> i64 { run[Bytes](make[Bytes]) }
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "live-pointer-result");
    expect(&Command::new(binary).output().unwrap(), 37, b"37\n", b"");

    let live = source.replace("Impossible((T, never))", "Impossible(T)");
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
            "struct Pair[T]{first:T, second:T}\nenum Inner[T]{One(T), Two(Pair[T])}\nenum Outer[T]{Nested(Inner[T]), Empty}\nstruct Policy[T]{apply:fnptr(T)->Outer[T]}",
            "unsupported generic owner output shape",
        ),
        (
            "struct Record[origin a, T]{item:T, view:ref[a] i64}\nstruct Policy[origin a,T]{apply:fnptr(T)->Record[origin a,T]}",
            "unsupported generic owner output shape",
        ),
        (
            "struct Audit{id:i64}\nimpl Drop for Audit{fn drop(self:mut Audit){let _ = print_i64(self.id)}}\nstruct Record[T]{item:T, audit:Audit}\nstruct Policy[T]{apply:fnptr(T)->Record[T]}",
            "unsupported generic owner output shape",
        ),
        (
            "struct Factory[T]{make:fnptr(i64)->T}",
            "require generic value inputs",
        ),
        (
            "fn search_step[T,E](before:fnptr(ref T)->Result[bool,E]){}",
            "do not yet support fresh invocation origins",
        ),
        (
            "struct Refused[T]{item:T}\nfn step[T](item:T,insert:fnptr(T)->Result[void,Refused[T]])->Result[void,Refused[T]]{let _ = 1; insert(item)}",
            "forwarding the owned parameters",
        ),
        (
            "fn first[T,U](value:T,_other:ref U)->T{value}\nfn main()->i64{let f=first[ref[static] i64,i64];0}",
            "checked descriptor ports",
        ),
        (
            "fn pair[T](value:T)->(T,T) where T:Copy{(value,value)}\nfn main()->i64{let f=pair[ref[static] i64];0}",
            "checked descriptor ports",
        ),
        (
            "struct Wrapped[T]{item:T}\nimpl[T] Drop for Wrapped[T]{fn drop(self:mut Wrapped[T]){}}\nfn wrap[T](item:T)->Wrapped[T]{Wrapped{item}}\nfn main()->i64{let f=wrap[ref[static] i64];0}",
            "checked descriptor ports",
        ),
        (
            "type Erase[T]=i64\nfn bad[U]()->i64{let n:Erase[fnptr(i64)->U]=0;n}",
            "require generic value inputs",
        ),
        (
            "enum Hidden{Empty,Full(ByteView[origin static])}\nfn bad(f:fnptr()->List[Hidden])->void{}",
            "repeated descriptor",
        ),
        (
            "fn bad[T](f:fnptr(mut T)->void)->void{}",
            "writable opaque-family",
        ),
        (
            "type Dependent=for[origin a] fnptr(fnptr(ref[a] i64)->i64)->void",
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
    let contract = "for[origin s] fnptr(mut[s] Slice[Row[origin d]],int)->(mut[s] Slice[Row[origin d]],mut[s] Slice[Row[origin d]])";
    // This is a type-admission boundary, before any function-value adaptation.
    let source = format!(
        "struct Row[origin d]{{key:ref[d] int}};fn bad[origin d]()->void{{let f:{contract}=loop{{}}}}"
    );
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
        "fn accept(f:fnptr(ref i64)->i64)->void{}",
        "type Factory=fnptr()->ByteView[origin static]",
        "struct Hidden{view:ByteView[origin static]}\nfn accept(f:fnptr()->Hidden)->void{}",
        "struct Factory{make:fnptr()->ByteView[origin static]}\nfn accept(f:fnptr()->Factory)->void{}",
        "type Erase[T]=i64\nfn main()->i64{let n:Erase[fnptr()->ByteView[origin static]]=0;n}",
        "fn view()->ByteView[origin static]{b\"A\"}\nfn main()->i64{let f=view;i64.from(f().len())}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
}

#[test]
fn indirect_acquisition_preserves_the_source_owners_live_loans() {
    for target in ["consume", "f"] {
        let source = format!(
            "fn consume(b:Bytes)->void{{}}\nfn main()->i64{{let b=Bytes.new();let v=b.view();let f=consume;{target}(b);let _=print_view(v);0}}"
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
        "pub fn id[T](x:T)->T{x}\nfn hidden(x:i64)->i64{x}\n",
    );
    let main = directory.write("main.vro", "import \"library.vro\" as lib\nfn main()->i64{let f=lib.id[i64];let g=lib.id(f);let _=print_i64(g(37));0}\n");
    let binary = directory.build_file(&main, "imported-functions");
    expect(&Command::new(binary).output().unwrap(), 0, b"37\n", b"");
    let private = directory.write(
        "private.vro",
        "import \"library.vro\" as lib\nfn main()->i64{let f=lib.hidden;f(0)}\n",
    );
    let error = vero::compile(&private)
        .err()
        .expect("formed a pointer to a private function");
    assert!(error.contains("N003"), "{error}");
    let error = check_source("struct Hidden{n:i64}\npub fn leak(f:fnptr(Hidden)->i64)->void{}")
        .err()
        .expect("public pointer exposed a private type");
    assert_eq!(error.code, "N003", "{error:?}");
}
