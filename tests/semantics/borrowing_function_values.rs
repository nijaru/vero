use crate::support::{Directory, expect};
use std::process::Command;
use vero::check_source;

#[test]
fn pointer_inputs_bind_fresh_origins_and_outputs_preserve_their_relations() {
    for source in [
        "fn read(value:ref i64)->i64{deref value}\nfn main()->i64{let f:fnptr(ref i64)->i64=read;let left=3;let _=f(ref left);let right=7;f(ref right)}",
        "type Inspect=fnptr(ref i64)->i64\nfn read(value:ref i64)->i64{deref value}\nfn main()->i64{let f:Inspect=read;let n=7;f(ref n)}",
        "fn view(data:ref Bytes)->ByteView{data.view()}\nfn main()->i64{let f:fnptr(ref Bytes)->ByteView=view;var data=Bytes.new();data.push(65).unwrap();let part=f(ref data);i64.from(part.len())}",
        "fn first[origin a,origin b](left:ref[a] i64,right:ref[b] i64)->ref[a] i64{left}\nfn main()->i64{let f:for[origin a,origin b] fnptr(ref[a] i64,ref[b] i64)->ref[a] i64=first;let left=7;let result={let right=9;f(ref left,ref right)};deref result}",
        "fn less[origin a](left:ref[a] i64,right:ref[a] i64)->bool{deref left<deref right}\nfn main()->i64{let f:fnptr(ref i64,ref i64)->bool=less;let left=3;let right=7;if f(ref left,ref right){0}else{1}}",
        "struct Row[origin data]{key:ByteView[origin data],rank:i64}\ntype Compare=fnptr(ref Row,ref Row)->bool\nfn less(left:ref Row,right:ref Row)->bool{left.rank<right.rank}\nfn main()->i64{let f:Compare=less;let left=Row{key:b\"a\",rank:3};let right=Row{key:b\"b\",rank:7};if f(ref left,ref right){0}else{1}}",
        "fn apply[T](f:fnptr(ref T)->bool,value:ref T)->bool{f(value)}\nfn positive(value:ref i64)->bool{deref value>0}\nfn main()->i64{let n=7;if apply(positive,ref n){0}else{1}}",
        "fn apply[origin data](f:fnptr(ByteView[origin data])->int,value:ByteView[origin data])->int{f(value)}\nfn length(value:ByteView)->int{value.len()}\nfn main()->i64{i64.from(apply(length,b\"a\"))}",
        "fn id[T](value:T)->T{value}\nfn read(value:ref i64)->i64{deref value}\nfn main()->i64{let f=id(read);let n=3;let _=f(ref n);let m=7;f(ref m)}",
        "type Consumer[T]=fnptr(T)->i64\nfn consume[T](value:T)->i64{7}\nfn id[T](value:T)->T{value}\nfn main()->i64{let f:Consumer[_]=consume;let g=id(f);g(7)}",
        "type Factory[T]=fnptr(T)->fnptr(ref i64)->i64\nfn read(value:ref i64)->i64{deref value}\nfn supply[T](value:T)->fnptr(ref i64)->i64{read}\nfn id[T](value:T)->T{value}\nfn main()->i64{let f:Factory[_]=supply;let g=id(f(7));let n=3;g(ref n)}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
        let formatted = vero::format_source(source).unwrap();
        check_source(&formatted).unwrap();
        assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    }
}

#[test]
fn captureless_literals_keep_fixed_lexical_origins_and_use_their_bounds() {
    let source = include_str!("../fixtures/function_values/lexical_origins.vro");
    let directory = Directory::new();
    let binary = directory.build(source, "lexical-origins");
    expect(&Command::new(binary).output().unwrap(), 0, b"AAB", b"");
    crate::rejected_at(
        &source.replacen(" where origin long: short", "", 1),
        "B003",
        "borrow does not outlive",
        "        input\n",
    );
    crate::rejected_at(
        &source.replace(
            "    print_view(result)?\n    data.push(66).unwrap()",
            "    data.push(66).unwrap()\n    print_view(result)?",
        ),
        "B002",
        "live loan",
        "data.push(66)",
    );
}

#[test]
fn captureless_method_literals_inherit_types_but_not_the_receiver() {
    let source = include_str!("../fixtures/function_values/lexical_methods.vro");
    let directory = Directory::new();
    let binary = directory.build(source, "lexical-methods");
    expect(&Command::new(binary).output().unwrap(), 0, b"AAB", b"");
    let early = source.replace(
        "    print_view(view)?\n    data.push(66).unwrap()",
        "    data.push(66).unwrap()\n    print_view(view)?",
    );
    crate::rejected_at(&early, "B002", "live loan", "data.push(66)");
    let captured = source.replace("                entry.view", "                self.view");
    crate::rejected_at(
        &captured,
        "T001",
        "fn[] cannot capture outer local self",
        "self.view",
    );
}

#[test]
fn captureless_literals_lend_through_the_same_pointer_contract() {
    let source = r#"
fn callback() -> fnptr(ref i64) -> ref i64 {
    fn[](input: ref i64) -> ref i64 { input }
}
fn main() {
    var value: i64 = 41
    let apply = callback()
    let returned = apply(ref value)
    let _ = print_i64(deref returned)
    value = 42
    let _ = print_i64(value)
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "empty-environment-lending");
    expect(&Command::new(binary).output().unwrap(), 0, b"41\n42\n", b"");
    crate::rejected_at(
        &source.replace(
            "    let _ = print_i64(deref returned)\n    value = 42",
            "    value = 42\n    let _ = print_i64(deref returned)",
        ),
        "B002",
        "live loan",
        "value = 42",
    );
}

#[test]
fn indirect_borrowing_keeps_direct_call_retention_and_fixed_origins() {
    for (declarations, body) in [
        (
            "fn view(data:ref Bytes)->ByteView{data.view()}",
            "var data=Bytes.new();let part=CALL(ref data);data.push(65).unwrap();let _=print_view(part);0",
        ),
        (
            "fn exclusive(value:mut i64)->mut i64{value}",
            "var value=1;let p=CALL(mut value);value=2;deref p",
        ),
        (
            "fn read(value:ref[static] i64)->i64{deref value}",
            "let value=7;CALL(ref value)",
        ),
        (
            "fn add(value:mut i64,amount:i64)->void{deref value=deref value+amount}",
            "var value=1;CALL(mut value,{value=value+1;10});value",
        ),
    ] {
        for target in ["direct", "indirect"] {
            let name = if declarations.starts_with("fn view") {
                "view"
            } else if declarations.starts_with("fn read") {
                "read"
            } else if declarations.starts_with("fn exclusive") {
                "exclusive"
            } else {
                "add"
            };
            let formation = if target == "indirect" {
                format!("let callback={name};")
            } else {
                String::new()
            };
            let target = if target == "indirect" {
                "callback"
            } else {
                name
            };
            let body = body.replace("CALL", target);
            let source = format!("{declarations}\nfn main()->i64{{{formation}{body}}}");
            let error = check_source(&source)
                .err()
                .expect("lost a live loan or fixed origin");
            assert!(error.code.starts_with('B'), "{source}\n{error:?}");
        }
    }
}

#[test]
fn native_callback_results_keep_data_not_slots_and_cleanup_transferred_owners() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!(
            "../fixtures/borrowing_function_values/native_callback_results_and_cleanup.vro"
        ),
        "callback-results-cleanup",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"3\n5\nA3\n8\n11\n1\n7\n2\n",
        b"",
    );
}

#[test]
fn invocation_domains_are_not_outer_promises_and_must_hold_at_use_sites() {
    for (code, source) in [
        (
            "B001",
            "fn leak[T](f:for[where T:Copy] fnptr()->bool,value:T)->T{let second=value;value}\nfn main()->i64{0}",
        ),
        (
            "T001",
            "fn invoke[T](f:for[where T:Copy] fnptr()->bool)->bool{f()}\nfn main()->i64{0}",
        ),
        (
            "T001",
            "fn copied[T:Copy](value:ref T)->bool{true}\nfn forward[T](value:ref T)->bool{copied(value)}\nfn main()->i64{0}",
        ),
        (
            "T001",
            "fn copied[T:Copy](value:ref T)->bool{true}\nfn forward[T](value:ref T)->bool{let f=copied[T];f(value)}\nfn main()->i64{0}",
        ),
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted {source}"));
        assert_eq!(error.code, code, "{source}\n{error:?}");
        if code == "T001" {
            assert!(error.message.contains("Copy"), "{error:?}");
        }
    }
    for source in [
        "fn copied[T:Copy](x:ref T)->bool{true}\nfn forward[T:Copy](x:ref T)->bool{let f:fnptr(ref T)->bool=copied[T];f(x)}\nfn main()->i64{0}",
        "fn shorten[origin a,origin b](f:fnptr(ByteView[origin b])->int)->fnptr(ByteView[origin a])->int where origin a:b {f}\nfn main()->i64{0}",
        "fn call[T](f:fnptr()->bool)->bool{f()}\nfn adapt[T]()->for[where T:Copy] fnptr(for[where T:Copy] fnptr()->bool)->bool{call[T]}\nfn main()->i64{0}",
        "fn invoke[T:Copy](f:for[where T:Copy] fnptr()->bool)->bool{f()}\nfn main()->i64{0}",
        "fn yes()->bool{true}\nfn hold[T](value:T)->T{let f:for[where T:Copy] fnptr()->bool=yes;value}\nfn main()->i64{0}",
        "fn copied[T:Copy](value:ref T)->bool{true}\nfn forward[T:Copy](value:ref T)->bool{let f=copied[T];f(value)}\nfn main()->i64{0}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
}

#[test]
fn incomplete_contract_diagnostics_name_pending_inputs_and_leave_outputs_unresolved() {
    for (source, expected) in [
        (
            "struct Box[T]{value:T}\nfn main()->i64{let f:fnptr(ref Box[_])->bool=7;0}",
            "expected for[origin call0 where _: Sized] fnptr(ref[call0] Box[_]) -> bool, found number",
        ),
        (
            "struct Box[T]{value:T}\nfn main()->i64{let f:fnptr()->ref Box[_]=7;0}",
            "expected for[where _: Sized] fnptr() -> ref[_] Box[_], found number",
        ),
        (
            "struct Box[T]{value:T}\ntype Callback[T]=fnptr(ref Box[T])->bool\nfn main()->i64{let f:Callback[_]=7;0}",
            "expected for[origin call0 where Box[_]: origin call0, _: Sized] fnptr(ref[call0] Box[_]) -> bool, found number",
        ),
        (
            "struct Box[T]{value:T}\nfn bad[origin call0,T]()->void{let f:for[origin a where origin a:call0,T:Copy,T:origin a] fnptr(ref[a] Box[_])->ref i64=7;}",
            "expected for[origin call1 where origin call1: call0, T: Copy, T: origin call1, _: Sized] fnptr(ref[call1] Box[_]) -> ref[_] i64, found number",
        ),
        (
            "struct Box[T]{value:T}\nfn bad[origin call0]()->void{let f:for[origin outer] fnptr(ref[outer] Box[_],for[origin inner] fnptr(ref[inner] Box[_],ref[outer] i64,ref[call0] i64)->ref i64)->ref i64=7;}",
            "expected for[origin call1 where _: Sized] fnptr(ref[call1] Box[_], for[origin call2 where _: Sized] fnptr(ref[call2] Box[_], ref[call1] i64, ref[call0] i64) -> ref[_] i64) -> ref[_] i64, found number",
        ),
        (
            "struct Box[T]{value:T}\nfn main()->i64{let f:for[origin outer where origin outer:outer] fnptr(ref[outer] Box[_],fnptr(ref[outer] i64)->ref[outer] i64)->bool=7;0}",
            "expected for[origin call0 where origin call0: call0, _: Sized] fnptr(ref[call0] Box[_], fnptr(ref[call0] i64) -> ref[call0] i64) -> bool, found number",
        ),
    ] {
        let error = check_source(source)
            .err()
            .expect("accepted a numeric callback");
        assert_eq!(error.code, "T001", "{source}\n{error:?}");
        assert!(!error.message.contains("Span"), "{error:?}");
        assert!(
            !error.message.contains(&usize::MAX.to_string()),
            "{error:?}"
        );
        assert!(!error.message.contains('@'), "{error:?}");
        assert_eq!(error.message, expected, "{source}\n{error:?}");
        assert_eq!(&source[error.span.start..error.span.end], "7");
    }
}

#[test]
fn contract_mismatch_diagnostics_show_invocation_domains() {
    for (source, expected) in [
        (
            "fn forget[T](callback:for[where T:Copy] fnptr()->bool)->fnptr()->bool{callback}\nfn main()->i64{0}",
            "expected fnptr() -> bool, found for[where T: Copy] fnptr() -> bool",
        ),
        (
            "fn forget(callback:for[origin a,origin b where origin a:b] fnptr(ref[a] i64,ref[b] i64)->ref[b] i64)->for[origin a,origin b] fnptr(ref[a] i64,ref[b] i64)->ref[b] i64{callback}\nfn main()->i64{0}",
            "expected for[origin call0, origin call1] fnptr(ref[call0] i64, ref[call1] i64) -> ref[call1] i64, found for[origin call0, origin call1 where origin call0: call1] fnptr(ref[call0] i64, ref[call1] i64) -> ref[call1] i64",
        ),
        (
            "fn forget[origin data,T](callback:for[where T:origin data] fnptr()->bool)->fnptr()->bool{callback}\nfn main()->i64{0}",
            "expected fnptr() -> bool, found for[where T: origin data] fnptr() -> bool",
        ),
        (
            "fn forget[T](callback:fnptr()->for[where T:Copy] fnptr()->bool)->fnptr()->fnptr()->bool{callback}\nfn main()->i64{0}",
            "expected fnptr() -> fnptr() -> bool, found fnptr() -> for[where T: Copy] fnptr() -> bool",
        ),
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("lost a callable domain: {source}"));
        assert_eq!(error.code, "T001", "{source}\n{error:?}");
        assert_eq!(error.message, expected, "{source}\n{error:?}");
        assert_eq!(&source[error.span.start..error.span.end], "callback");
    }
}

#[test]
fn contract_diagnostics_keep_nested_binders_distinct_from_captured_fixed_origins() {
    let source = "fn mismatch[origin call0,T](callback:for[origin outer where T:Copy] fnptr(ref[outer] i64,for[origin inner] fnptr(ref[inner] i64,ref[call0] i64)->ref[inner] i64)->bool)->for[origin outer] fnptr(ref[outer] i64,for[origin inner] fnptr(ref[inner] i64,ref[call0] i64)->ref[inner] i64)->bool{callback}\nfn main()->i64{0}";
    let error = check_source(source).err().expect("lost a callable domain");
    assert_eq!(error.code, "T001", "{error:?}");
    assert_eq!(
        error.message,
        "expected for[origin call1] fnptr(ref[call1] i64, for[origin call2] fnptr(ref[call2] i64, ref[call0] i64) -> ref[call2] i64) -> bool, found for[origin call1 where T: Copy] fnptr(ref[call1] i64, for[origin call2] fnptr(ref[call2] i64, ref[call0] i64) -> ref[call2] i64) -> bool"
    );
    assert_eq!(&source[error.span.start..error.span.end], "callback");
}

#[test]
fn public_adaptation_preserves_result_correlations_instead_of_inspecting_bodies() {
    let source = "fn same[origin a](a:ref[a] i64,b:ref[a] i64)->ref[a] i64{a}\nfn main()->i64{let f:for[origin a,origin b] fnptr(ref[a] i64,ref[b] i64)->ref[a] i64=same;0}";
    let error = check_source(source).err().expect(
        "used the private first-argument return to strengthen a correlated public contract",
    );
    assert_eq!(error.code, "T001", "{error:?}");
    assert_eq!(
        error.message,
        "expected for[origin call0, origin call1] fnptr(ref[call0] i64, ref[call1] i64) -> ref[call0] i64, found for[origin call0] fnptr(ref[call0] i64, ref[call0] i64) -> ref[call0] i64"
    );
    let source = "fn same[origin a](a:ref[a] i64,b:ref[a] i64)->ref[a] i64{a}\nfn main()->i64{let f:for[origin a,origin b where origin a:b] fnptr(ref[a] i64,ref[b] i64)->ref[b] i64=same;let n=3;let m=7;deref f(ref n,ref m)}";
    check_source(source).unwrap();
}

#[test]
fn native_borrowing_callbacks_reuse_inputs_retain_results_and_freeze_callees() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/borrowing_function_values/native_borrowing_callbacks_reuse_inputs_retain_results_and_freeze_callees.vro"),
        "borrowing-callbacks",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"3\n7\n12\n2\nAB2\n3\n1\n",
        b"",
    );
}

#[test]
fn native_recursive_contracts_preserve_independent_values_and_callee_snapshots() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/borrowing_function_values/native_recursive_contracts_and_independent_values.vro"),
        "recursive-contracts",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n1\n1\n1\n1\n1\n9\n",
        b"",
    );
}

#[test]
fn unused_function_values_do_not_gate_unrelated_publication() {
    for source in [
        "fn relay(value:ref i64)->ref i64{let unused=relay;value}\nfn main()->i64{let n=7;deref relay(ref n)}",
        "fn relay(value:mut i64)->mut i64{let unused=relay;value}\nfn main()->i64{var n=7;deref relay(mut n)}",
        "fn ghost()->ref[static] i64{ghost()}\nfn independent()->ByteView[origin static]{let unused=ghost;b\"A\"}\nfn main()->i64{i64.from(independent().len())}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{source}\n{error:?}"));
    }
    // An unused target still has its own body and ordinary escape obligations.
    let source =
        "fn escape()->ref[static] i64{let local=7;ref local}\nfn main()->i64{let unused=escape;0}";
    let error = check_source(source)
        .err()
        .expect("unused invalid producer accepted");
    assert!(error.code.starts_with('B'), "{error:?}");
    assert!(error.span.start < source.find("fn main").unwrap());
}
