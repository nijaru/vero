use crate::support::{Directory, expect};
use std::process::Command;
use vero::check_source;

#[test]
fn map_err_forwards_an_opaque_success_with_its_actual_drop_and_backing() {
    let source = r#"
struct Token[origin a] { id: i64, mark: mut[a] i64 }
impl [origin a] Drop for Token[origin a] {
    fn drop(self: mut Token[origin a]) {
        deref self.mark += 1
        let _ = print_i64(self.id)
    }
}
struct Failure { id: i64 }
impl Drop for Failure {
    fn drop(self: mut Failure) { let _ = print_i64(self.id) }
}
enum Diagnostic { Reported(i64) }
fn report(error: Failure) -> Diagnostic {
    let _ = print_i64(error.id + 1)
    Diagnostic.Reported(error.id + 2)
}
fn adapt[T](result: Result[T, Failure], convert: fnptr(Failure) -> Diagnostic) -> Result[T, Diagnostic] {
    let saved = move result
    saved.map_err(convert)
}
fn run[origin a](mark: mut[a] i64, success: bool) {
    let input: Result[Token[origin a], Failure] = if success {
        Ok(Token {id: 20, mark: mut deref mark})
    } else {
        Err(Failure {id: 30})
    }
    let mapped = adapt(input, report)
    match mapped {
        Ok(token) => { let _ = print_i64(token.id + 1) },
        Err(Diagnostic.Reported(id)) => { let _ = print_i64(id) },
    }
    let _ = print_i64(deref mark)
}
fn main() {
    var mark: i64 = 41
    run(mut mark, true)
    run(mut mark, false)
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "map-err-generic-ok");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"21\n20\n42\n31\n30\n32\n42\n",
        b"",
    );
    crate::rejected_at(
        &source.replace("Ok(token) => {", "Ok(token) => { deref mark = 77;"),
        "B002",
        "live loan",
        "deref mark = 77",
    );
}

#[test]
fn generic_constructor_calls_preserve_the_actual_document_and_its_loans() {
    let source = include_str!("../fixtures/result_recovery/opaque_callback.vro");
    let directory = Directory::new();
    let binary = directory.build(source, "wrapped-owner-policy");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"16\n16\n1\n17\n19\n2\n20\n20\n3\n17\n17\n4\n17\n21\n5\n17\n17\n6\n21\n21\n7\n16\n16\n8\n17\n19\n9\n20\n20\n10\n16\n16\n11\n17\n23\n12\n15\n15\n13\n24\n24\n14\n17\n25\n15\n26\n26\n16\n17\n27\n17\n91\n31\n92\n16\n91\n",
        b"",
    );

    crate::rejected_at(
        &source.replace(
            "    match capped {",
            "    deref drops = 77\n    match capped {",
        ),
        "B002",
        "live loan",
        "deref drops = 77",
    );
    crate::rejected_at(
        &format!(
            "{source}\nfn wrap[T](document: Document[T], limit: i64, convert: fnptr(Exceeded[T]) -> Problem[T]) -> Result[Document[T], Problem[T]] {{\n    cap(document, limit).map_err(convert)\n}}"
        ),
        "T010",
        "policy relay calls require concrete result capabilities",
        "cap(document, limit).map_err(convert)",
    );
    crate::rejected_at(
        &format!(
            "{source}\nfn repeated[origin a]() {{\n    let f = select_case[List[Ticket[origin a]]](false)\n    let _ = f\n}}"
        ),
        "T010",
        "indirect repeated descriptor outputs",
        "select_case[List[Ticket[origin a]]](false)",
    );
}

#[test]
fn applied_load_errors_keep_the_buffer_and_generic_state_for_retry() {
    let source = include_str!("../fixtures/result_recovery/load_error.vro");
    let directory = Directory::new();
    let binary = directory.build(source, "load-errors");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"42\n7\n48\n1\n42\n1\n42\n12\n49\n",
        b"",
    );
    for use_site in [
        "let _ = print_i64(error.code)",
        "let Utf8Error.InvalidSequence(offset)",
        "let num.ParseIntError.InvalidDigit(offset)",
        "let _ = print_int(error.limit)",
    ] {
        let checked = source.replace(use_site, &format!("drops = 77\n            {use_site}"));
        crate::rejected_at(&checked, "B002", "live loan", "drops = 77");
    }
    crate::rejected_at(
        &format!(
            "{source}\nfn finish_with[T, E](source: text.TextBuilder, state: T, limit: int, convert: fnptr(DocumentError[T]) -> LoadError[T, E]) -> Result[Document[T], LoadError[T, E]] {{\n    parse_validated(source, state, limit).map_err(convert)\n}}"
        ),
        "T010",
        "policy relay calls require concrete result capabilities",
        "parse_validated(source, state, limit).map_err(convert)",
    );
}

#[test]
fn opaque_calls_do_not_infer_constructor_identity_from_unknown_storage() {
    let source = include_str!("../fixtures/result_recovery/opaque_callback.vro");
    for initializer in [
        "var chosen: fnptr(Exceeded[T]) -> Problem[T] = .Limit\n    chosen = .Deferred\n    let saved = chosen",
        "let saved = select_case[T](defer)",
        "let other = select_case[T](defer)\n    let saved: fnptr(Exceeded[T]) -> Problem[T] = if defer { .Limit } else { other }",
    ] {
        crate::rejected_at(
            &format!(
                "{source}\nfn wrap[T](document: Document[T], limit: i64, defer: bool) -> Result[Document[T], Problem[T]] {{\n    {initializer}\n    cap(document, limit).map_err(saved)\n}}"
            ),
            "T010",
            "policy relay calls require concrete result capabilities",
            "cap(document, limit).map_err(saved)",
        );
    }
    crate::rejected_at(
        &format!(
            "{source}\nfn opaque_invoke[T](error: Exceeded[T], defer: bool) -> Problem[T] {{\n    let opaque = select_case[T](defer)\n    opaque(error)\n}}"
        ),
        "T010",
        "opaque policy results are supported only at a whole-value relay boundary",
        "opaque(error)",
    );
}

#[test]
fn a_delegated_error_relay_cannot_observe_or_change_the_result_before_return() {
    let relay = r#"fn instrument[S, E, F](input: Result[S, E], convert: fnptr(E) -> F) -> Result[S, F] {
    let mapped = input.map_err(convert)
    let _ = print_i64(70)
    mapped
}"#;
    crate::rejected_at(
        relay,
        "T010",
        "conditional policy relay must forward Ok unchanged",
        relay,
    );
}

#[test]
fn map_err_does_not_expose_an_opaque_error_to_the_projected_callback() {
    crate::rejected_at(
        "fn f[E](value: Result[i64, E], convert: fnptr(E) -> i64) -> Result[i64, i64] { value.map_err(convert) }",
        "T010",
        "concrete Err input capabilities",
        "value.map_err(convert)",
    );
}

#[test]
fn map_err_prepares_the_callback_before_selection_and_drops_the_actual_owners() {
    let source = r#"
struct Token { id: i64 }
struct Failure { id: i64 }
struct Fresh { id: i64 }
impl Drop for Token { fn drop(self: mut Token) { let _ = print_i64(self.id) } }
impl Drop for Failure { fn drop(self: mut Failure) { let _ = print_i64(self.id) } }
impl Drop for Fresh { fn drop(self: mut Fresh) { let _ = print_i64(self.id) } }
fn choose(ok: bool) -> Result[Token, Failure] {
    let _ = print_i64(5)
    if ok { Ok(Token {id: 20}) } else { Err(Failure {id: 30}) }
}
fn convert(error: Failure) -> Fresh {
    let _ = print_i64(error.id + 1)
    Fresh { id: error.id + 2 }
}
fn callback() -> fnptr(Failure) -> Fresh {
    let _ = print_i64(10)
    convert
}
fn run(ok: bool) {
    let mapped = choose(ok).map_err(callback())
    let saved = move mapped
    match saved {
        Ok(value) => { let _ = print_i64(value.id + 1) },
        Err(converted) => { let _ = print_i64(converted.id + 1) },
    }
}
fn main() { run(true); run(false) }
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "map-err-owners");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"5\n10\n21\n20\n5\n10\n31\n30\n33\n32\n",
        b"",
    );
}

#[test]
fn map_err_accepts_a_typed_captureless_callback_and_cleans_up_the_actual_owners() {
    let source = include_str!("../fixtures/result_recovery/captureless_map_err.vro");
    let directory = Directory::new();
    let binary = directory.build(source, "map-err-inline");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"5\n21\n20\n5\n31\n30\n33\n32\n",
        b"",
    );
}

#[test]
fn map_err_keeps_success_and_callback_result_loans_on_their_own_arms() {
    let source = r#"
struct Failure[origin a] { target: mut[a] i64 }
struct Mapped[origin a] { target: mut[a] i64 }
fn bump[origin a](original: Failure[origin a]) -> Mapped[origin a] {
    var error = original
    deref error.target += 1
    let Failure {target} = error
    Mapped { target: target }
}
fn route[origin a,origin b](left: mut[a] i64, right: mut[b] i64, want_ok: bool) {
    let input: Result[mut[a] i64, Failure[origin b]] = if want_ok {
        Ok(mut deref left)
    } else {
        Err(Failure {target: mut deref right})
    }
    let callback: fnptr(Failure[origin b]) -> Mapped[origin b] = bump
    let mapped = input.map_err[Mapped[origin b]](callback)
    match mapped {
        Ok(target) => {
            var target = target
            deref right = 7
            deref target += 2
        },
        Err(converted) => {
            var converted = converted
            deref left = 8
            deref converted.target += 3
        },
    }
    let _ = print_i64(deref left)
    let _ = print_i64(deref right)
}
fn main() {
    var left: i64 = 30
    var right: i64 = 40
    route(mut left, mut right, true)
    route(mut left, mut right, false)
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "map-err-arm-loans");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"32\n7\n8\n11\n",
        b"",
    );
    for (valid, invalid) in [
        ("deref right = 7", "deref left = 7"),
        ("deref left = 8", "deref right = 8"),
    ] {
        crate::rejected_at(
            &source.replace(valid, invalid),
            "B002",
            "live loan",
            invalid,
        );
    }
}

#[test]
fn map_err_keeps_a_saved_append_outcome_correlated_with_its_collection() {
    let source = r#"
import std.alloc.PushError
import std.alloc.AllocationError
struct Held[origin a] { inner: mut[a] i64 }
fn code[origin a](refusal: PushError[Held[origin a]]) -> AllocationError { refusal.error }
fn run[origin a](target: mut[a] i64) -> i64 {
    var items = List[Held[origin a]].new()
    let pending = items.try_push(Held { inner: mut deref target })
    let convert: fnptr(PushError[Held[origin a]]) -> AllocationError = code
    let changed = pending.map_err[AllocationError](convert)
    let saved = move changed
    match saved {
        Ok(()) => {
            assert(deref items[0].inner == 17)
            0
        },
        Err(_) => {
            deref target = 29
            assert(items.len() == 0)
            5
        },
    }
}
fn main() -> i64 {
    var target: i64 = 17
    let result = run(mut target)
    let _ = print_i64(target)
    result
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "map-err-append");
    expect(&Command::new(binary).output().unwrap(), 0, b"17\n", b"");
    crate::rejected_at(
        &source.replace(
            "assert(deref items[0].inner == 17)",
            "deref target = 31; assert(deref items[0].inner == 17)",
        ),
        "B002",
        "live loan",
        "deref target = 31",
    );
}

#[test]
fn result_unwrap_transfers_the_actual_payload_and_its_loans() {
    let source = r#"
struct Token { id: i64 }
impl Drop for Token {
    fn drop(self: mut Token) { let _ = print_i64(self.id) }
}
type Accepted = Result[Token, bool]
fn take[T, E](value: Result[T, E]) -> T { value.unwrap() }
fn main() {
    let extract: fnptr(Accepted) -> Token = Accepted.unwrap
    {
        let wrapped: Accepted = Ok(Token { id: 41 })
        let token = extract(wrapped)
        let _ = print_i64(token.id + 1)
    }
    var x: i64 = 7
    let wrapped: Result[mut i64, Token] = Ok(mut x)
    let target = take(wrapped)
    deref target += 1
    let _ = print_i64(x)
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "result-unwrap");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"42\n41\n8\n",
        b"",
    );

    crate::rejected_at(
        &source.replace("deref target += 1", "x = 9; deref target += 1"),
        "B002",
        "live loan",
        "x = 9",
    );
    crate::rejected_at(
        "fn f(value: ref Result[Bytes,void])->Bytes { value.unwrap() }\nfn main(){}",
        "B001",
        "borrowed",
        "value.unwrap()",
    );
}

#[test]
fn result_unwrap_drops_the_selected_error_before_trapping_without_unwinding() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Token { id: i64 }
impl Drop for Token {
    fn drop(self: mut Token) { let _ = print_i64(self.id) }
}
fn main() {
    let outer = Token { id: 99 }
    let input: Result[never, Token] = Err(Token { id: 7 })
    input.unwrap()
}
"#,
        "result-unwrap-refusal",
    );
    let stderr = crate::support::trap::source_message(
        "<std/core.vro>",
        include_str!("../../std/core.vro"),
        "_trap(),",
        "precondition failed",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        70,
        b"7\n",
        stderr.as_bytes(),
    );
}

const ROW_FOLD: &str = include_str!("../fixtures/result_recovery/row_step/fold.vro");
fn install_row_fold(directory: &Directory) {
    directory.write("fold.vro", ROW_FOLD);
}

#[test]
fn native_catch_preserves_enclosing_exits_and_grouping_after_formatting() {
    let source = include_str!("../fixtures/result_recovery/control.vro");
    let formatted = vero::format_source(source).unwrap();
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    let directory = Directory::new();
    let binary = directory.build(&formatted, "catch-control");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"120\n9\n130\n91\n91\n10\n22\n22\n22\n34\n23\n",
        b"",
    );
}

#[test]
fn three_owner_envelope_preserves_the_selected_row_and_drops_the_rest() {
    let source = r#"
struct Row[origin a] { target: mut[a] i64, id: i64 }
impl[origin a] Drop for Row[origin a] { fn drop(self: mut Row[origin a]) { let _ = print_i64(self.id) } }
fn step[T](first: T, current: T, tail: T, accept: bool) -> Result[T, T] {
    if accept { Ok(first) } else { Err(current) }
}
fn exercise(accept: bool) {
    var a = 1
    var b = 2
    var c = 3
    match step(Row { target: mut a, id: 10 }, Row { target: mut b, id: 20 }, Row { target: mut c, id: 30 }, accept) {
        Ok(row) => { deref row.target = 11 },
        Err(row) => { deref row.target = 22 },
    }
    assert(a == if accept { 11 } else { 1 })
    assert(b == if accept { 2 } else { 22 })
    assert(c == 3)
}
fn main() -> i64 { exercise(true); exercise(false); 0 }
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "three-owner-envelope");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"30\n20\n10\n30\n10\n20\n",
        b"",
    );
    for write in ["a = 99", "b = 99", "c = 99"] {
        let invalid = source.replace(
            "deref row.target = 22",
            &format!("{write}; deref row.target = 22"),
        );
        crate::rejected_at(&invalid, "B002", "live loan", write);
    }
}

#[test]
fn imported_owned_loop_resumes_after_the_refused_item_without_replay() {
    let directory = Directory::new();
    directory.write(
        "owned_loop.vro",
        include_str!("../fixtures/result_recovery/row_step/owned_loop.vro"),
    );
    let source = include_str!("../fixtures/result_recovery/row_step/owned_loop_main.vro");
    let entry = directory.write("main.vro", source);
    let binary = directory.build_file(&entry, "owned-loop");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"100\n101\n10\n20\n30\n100\n101\n202\n10\n21\n30\n200\n201\n202\n10\n20\n30\n100\n101\n",
        b"",
    );

    let invalid = source.replace(
        "state.try_push(item).unwrap()",
        "state.try_push(item).unwrap()\n                let _ = item",
    );
    assert_ne!(invalid, source);
    let entry = directory.write("main.vro", invalid);
    let error = vero::compile(&entry)
        .err()
        .expect("retry acquired the item");
    assert!(error.contains("B001: item was moved"), "{error}");

    let use_item = "deref failure.item.target = 42";
    for backing in ["prefix", "current", "tail"] {
        let write = format!("{backing} = 99");
        let invalid = source.replace(use_item, &format!("{write}\n            {use_item}"));
        assert_ne!(invalid, source);
        let entry = directory.write("main.vro", invalid);
        let error = vero::compile(&entry).err().expect("live recovery loan");
        assert!(
            error.contains("B002: live loan") && error.contains(&write),
            "{error}"
        );
    }
}

#[test]
fn imported_row_step_preserves_owned_refusal_for_retry_or_disposal() {
    let directory = Directory::new();
    install_row_fold(&directory);
    let entry = directory.write(
        "main.vro",
        include_str!("../fixtures/result_recovery/row_step/main.vro"),
    );
    let binary = directory.build_file(&entry, "row-step");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n10\n20\n30\n0\n1\n2\n10\n20\n30\n",
        b"",
    );

    // The callback cannot return an owner and leave its caller's original live.
    let invalid = ROW_FOLD.replace(
        "let outcome = insert(next)",
        "let outcome = insert(next)\n    let _ = next",
    );
    assert_ne!(invalid, ROW_FOLD);
    directory.write("fold.vro", invalid);
    let error = vero::compile(&entry)
        .err()
        .expect("use after move accepted");
    assert!(error.contains("B001: next was moved"), "{error}");
    assert!(error.contains("moved here"), "{error}");
}

#[test]
fn runtime_selected_callback_and_generic_recovery_keep_the_actual_loan() {
    let directory = Directory::new();
    install_row_fold(&directory);
    let source = include_str!("../fixtures/result_recovery/row_step/borrowed_callback.vro");
    let entry = directory.write("main.vro", source);
    let binary = directory.build_file(&entry, "row-step-borrowed");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"10\n20\n30\n9\n10\n20\n30\n8\n",
        b"",
    );

    for next in ["let packed =", "match packed {"] {
        for write in ["prefix = 4", "item = 4", "tail = 4"] {
            let invalid = source.replace(next, &format!("{write}\n    {next}"));
            assert_ne!(invalid, source);
            let entry = directory.write("invalid.vro", invalid);
            let error = vero::compile(&entry)
                .err()
                .expect("all three carried loans must remain live");
            assert!(
                error.contains("B002: live loan") && error.contains(write),
                "{error}"
            );
        }
    }
}

#[test]
fn named_generic_refusal_can_form_a_concrete_callback() {
    let source = r#"
struct Token { id: i64 }
impl Drop for Token { fn drop(self: mut Token) { let _ = print_i64(self.id) } }
struct Row[origin data] { target: mut[data] i64, token: Token }
struct Refused[T] { reason: i64, item: T }
fn refuse[T](item: T) -> Result[void, Refused[T]] { Err(Refused { reason: 17, item }) }
fn retry[origin data](row: Row[origin data]) -> Row[origin data] {
    let step = refuse[Row[origin data]]
    match step(row) {
        Ok(_) => { loop {} },
        Err(refusal) => { assert(refusal.reason == 17); refusal.item },
    }
}
fn main() -> i64 {
    var value = 3
    {
        let row = retry(Row { target: mut value, token: Token { id: 20 } })
        deref row.target = 4
    }
    let _ = print_i64(value)
    0
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "generic-refusal-item");
    expect(&Command::new(binary).output().unwrap(), 0, b"20\n4\n", b"");

    let invalid = source.replace(
        "deref row.target = 4",
        "value = 5\n        deref row.target = 4",
    );
    crate::rejected_at(&invalid, "B002", "live loan", "value = 5");
}

#[test]
fn concrete_pointer_type_does_not_promise_to_return_the_input_owner() {
    let directory = Directory::new();
    install_row_fold(&directory);
    let source = include_str!("../fixtures/result_recovery/row_step/callback_replacement.vro");
    let entry = directory.write("main.vro", source);
    let binary = directory.build_file(&entry, "row-step-replacement");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"A\n10\n20\n30\nAB/ZY\n20\nZ\n10\n21\n30\nAB/ZY\n",
        b"",
    );

    for write in ["label.push(b'B')", "spare.push(b'Y')"] {
        let invalid = source.replacen(
            "    match packed {",
            &format!("    {write}\n    match packed {{"),
            1,
        );
        assert_ne!(invalid, source);
        let entry = directory.write("main.vro", &invalid);
        let error = vero::compile(&entry)
            .err()
            .expect("the result may still borrow this buffer");
        assert!(
            error.contains("B002: live loan") && error.contains(write),
            "{error}"
        );
    }
}

#[test]
fn imported_generic_policy_relays_actual_refusal_and_fresh_owners() {
    let library = include_str!("../fixtures/result_recovery/row_step/generic_retry.vro");
    let source = include_str!("../fixtures/result_recovery/row_step/generic_retry_main.vro");
    let directory = Directory::new();
    directory.write("generic_retry.vro", library);
    let entry = directory.write("main.vro", source);
    let binary = directory.build_file(&entry, "generic-retry");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n1\n3\n4\n5\n9\n",
        b"",
    );

    for write in ["a = 7", "b = 7"] {
        let invalid = source.replace(
            "deref refused.item.target = 99",
            &format!("{write}; deref refused.item.target = 99"),
        );
        let entry = directory.write("main.vro", &invalid);
        let error = vero::compile(&entry)
            .err()
            .expect("refusal must retain either loan");
        assert!(
            error.contains("B002: live loan") && error.contains(write),
            "{error}"
        );
    }
    let moved = source.replace(
        "let outcome = retry.attempt(Row { target: mut a, id: 1 }, Spare { target: mut b }, policy)",
        "let row = Row { target: mut a, id: 1 }\n        let outcome = retry.attempt(row, Spare { target: mut b }, policy)\n        let _ = row",
    );
    let entry = directory.write("main.vro", &moved);
    let error = vero::compile(&entry)
        .err()
        .expect("policy acquired the row");
    assert!(
        error.contains("B001:") && error.contains("let _ = row"),
        "{error}"
    );
}

#[test]
fn imported_policy_returns_owned_success_and_refusal_in_separate_arms() {
    let directory = Directory::new();
    directory.write(
        "generic_retry.vro",
        include_str!("../fixtures/result_recovery/row_step/generic_retry.vro"),
    );
    let source = include_str!("../fixtures/result_recovery/row_step/generic_outcome_main.vro");
    let entry = directory.write("main.vro", source);
    let binary = directory.build_file(&entry, "generic-outcome");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"20\n10\n10\n20\n30\n40\n",
        b"",
    );

    let wrapped = "deref refusal.item.target = 43";
    let invalid = source.replace(wrapped, &format!("backing = 8; {wrapped}"));
    assert_ne!(invalid, source);
    let entry = directory.write("main.vro", &invalid);
    let error = vero::compile(&entry)
        .err()
        .expect("wrapper must retain the loan");
    assert!(
        error.contains("B002: live loan") && error.contains("backing = 8"),
        "{error}"
    );

    for target in ["deref row.target = 31", "deref row.target = 41"] {
        for write in ["a = 7", "b = 7"] {
            assert_eq!(source.matches(target).count(), 1);
            let invalid = source.replace(target, &format!("{write}; {target}"));
            let entry = directory.write("main.vro", &invalid);
            let error = vero::compile(&entry)
                .err()
                .expect("either loan may survive in either arm");
            assert!(
                error.contains("B002: live loan") && error.contains(write),
                "{error}"
            );
        }
    }
}

#[test]
fn policy_relay_can_propagate_error_and_rewrap_bool() {
    let source = r#"
struct Ticket { value: int }
impl Drop for Ticket {
    fn drop(self: mut Ticket) { let _ = print_int(self.value) }
}
fn relay[E](callback: fnptr() -> Result[bool, E]) -> Result[bool, E] {
    let accepted = callback()?
    Ok(accepted)
}
fn direct[E](callback: fnptr() -> Result[bool, E]) -> Result[bool, E] {
    callback()
}
fn succeed() -> Result[bool, Ticket] { Ok(false) }
fn refuse() -> Result[bool, Ticket] { Err(Ticket { value: 7 }) }
fn main() {
    match direct(refuse) {
        Err(ticket) => { assert(ticket.value == 7); let _ = ticket },
        Ok(_) => { assert(false) },
    }
    match relay(succeed) {
        Ok(value) => { assert(not value) },
        Err(_) => { assert(false) },
    }
    match relay(refuse) {
        Err(ticket) => { assert(ticket.value == 7); let _ = ticket },
        Ok(_) => { assert(false) },
    }
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "propagate-affine-error");
    expect(&Command::new(binary).output().unwrap(), 0, b"7\n7\n", b"");

    let changed = source.replace("Ok(accepted)", "Ok(not accepted)");
    let error = check_source(&changed).err().expect("changed success value");
    assert_eq!(error.code, "T010", "{}", error.message);
}

#[test]
fn shared_comparator_relay_retains_the_error_backing() {
    let source = r#"
struct Refusal[origin a] { value: ref[a] int }
fn relay[origin a,origin b,E](callback: fnptr(ref[a] int, ref[b] int) -> Result[bool,E],
    left: ref[a] int, right: ref[b] int) -> Result[bool,E] {
    Ok(callback(left,right)?)
}
fn ignore_order[origin a,origin b,E](callback: fnptr(ref[a] int, ref[b] int) -> Result[bool,E],
    left: ref[a] int, right: ref[b] int) -> Result[void,E] {
    let _ = callback(left,right)?
    Ok(())
}
fn before[origin a,origin b](left: ref[a] int, right: ref[b] int) -> Result[bool,Refusal[origin a]] {
    if deref left < deref right { Ok(true) } else { Err(Refusal { value: left }) }
}
fn compare[origin a,origin b](left: ref[a] int, right: ref[b] int) -> Result[bool,Refusal[origin a]] {
    let callback: fnptr(ref[a] int, ref[b] int) -> Result[bool,Refusal[origin a]] = before
    relay[origin a,origin b,Refusal[origin a]](callback,left,right)
}
fn check_order[origin a,origin b](left: ref[a] int, right: ref[b] int) -> Result[void,Refusal[origin a]] {
    let callback: fnptr(ref[a] int, ref[b] int) -> Result[bool,Refusal[origin a]] = before
    ignore_order[origin a,origin b,Refusal[origin a]](callback,left,right)
}
fn main() {
    var left=2; var right=1
    match compare(ref right,ref left) {
        Ok(value) => { assert(value) }, Err(_) => { assert(false) },
    }
    match compare(ref left,ref right) {
        Err(error) => { assert(deref error.value == 2) }, Ok(_) => { assert(false) },
    }
    match check_order(ref right,ref left) {
        Ok(()) => {}, Err(_) => { assert(false) },
    }
    match check_order(ref left,ref right) {
        Err(error) => { assert(deref error.value == 2 and deref error.value == left) },
        Ok(()) => { assert(false) },
    }
    left=3; right=4
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "shared-comparator-relay");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
    let invalid = source.replace(
        "assert(deref error.value == 2)",
        "left=99; assert(deref error.value == 2)",
    );
    crate::rejected_at(&invalid, "B002", "live loan", "left=99");
    let invalid = source.replace(
        "assert(deref error.value == 2 and deref error.value == left)",
        "left=98; assert(deref error.value == 2 and deref error.value == left)",
    );
    crate::rejected_at(&invalid, "B002", "live loan", "left=98");
}

#[test]
fn fixed_data_result_does_not_borrow_local_slice_storage() {
    let source = r#"
struct Row[origin data] { key: ref[data] int }
fn borrow_key[origin data](row: ref Row[origin data]) -> ref[data] int { row.key }
fn select[origin data,T](rows: mut Slice[T], callback: fnptr(ref T) -> ref[data] int) -> ref[data] int {
    callback(ref rows[0])
}
fn exchange[origin data](first: ref[data] int, second: ref[data] int) -> ref[data] int {
    var rows: List[Row[origin data]] = List[_].new()
    rows.try_push(Row { key: first }).unwrap()
    rows.try_push(Row { key: second }).unwrap()
    let callback: fnptr(ref Row[origin data]) -> ref[data] int = borrow_key
    let saved = select[origin data,Row[origin data]](rows.view_mut(), callback)
    rows.view_mut().swap(0,1)
    assert(deref rows[0].key == 9)
    saved
}
fn main() {
    var first=7; var second=9
    {
        let saved=exchange(ref first,ref second)
        assert(deref saved == 7)
    }
    first=8
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "fixed-data-slice-result");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
    let invalid = source.replace(
        "assert(deref saved == 7)",
        "first=99; assert(deref saved == 7)",
    );
    crate::rejected_at(&invalid, "B002", "live loan", "first=99");
}

#[test]
fn policy_wrapper_must_keep_the_tag_and_not_run_extra_effects() {
    let source = include_str!("../fixtures/result_recovery/row_step/generic_retry.vro");
    let reconstruct = "Err(item) => { Err(Refused { item, reason: 9 }) }";
    for replacement in [
        "Err(item) => { Ok(item) }",
        "Err(item) => { Err(Refused { item, reason: reason() }) }",
    ] {
        let modified = source.replace(reconstruct, replacement);
        assert_ne!(modified, source);
        let modified = format!("{modified}\nfn reason() -> i64 {{ let _ = print_i64(9); 9 }}");
        let error = check_source(&modified).err().expect("effect or tag change");
        assert_eq!(error.code, "T010", "{}", error.message);
        assert!(
            error.message.contains("returning or wrapping its result"),
            "{}",
            error.message
        );
    }
}

#[test]
fn fixed_policy_origin_preserves_exclusive_refusal_from_either_input() {
    let source =
        include_str!("../fixtures/result_recovery/row_step/callback_exclusive_replacement.vro");
    let directory = Directory::new();
    let binary = directory.build(source, "exclusive-replacement");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n1\n3\n",
        b"",
    );

    for write in ["a = 7", "b = 7"] {
        let invalid = source.replace(
            "deref refused.item.target = 99",
            &format!("{write}; deref refused.item.target = 99"),
        );
        crate::rejected_at(&invalid, "B002", "live loan", write);
    }
    let unrelated = format!(
        "{source}\nfn unrelated[origin a, origin b](row: Row[origin a], spare: Spare[origin a], callback: Step[origin b]) {{ let _ = attempt(row, spare, (callback)) }}"
    );
    crate::rejected_at(&unrelated, "T001", "expected fnptr", "(callback)");
}

#[test]
fn one_pointer_contract_can_return_either_owned_loan() {
    let source = include_str!("../fixtures/result_recovery/row_step/callback_supplier.vro");
    let directory = Directory::new();
    let binary = directory.build(source, "callback-supplier");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"20\n10\n10\n20\n",
        b"",
    );

    for write in ["left = 7", "right = 7"] {
        let invalid = source.replace(
            "deref selected.target = 3",
            &format!("{write}\n        deref selected.target = 3"),
        );
        crate::rejected_at(&invalid, "B002", "live loan", write);
    }
}

#[test]
fn catch_chains_apply_the_parser_budget_incrementally() {
    let source = format!("fn main()->i64{{r{} }}", " catch _=>{r}".repeat(5000));
    let error = check_source(&source)
        .err()
        .expect("deep catch chain must reject");
    assert_eq!(error.code, "T010", "{error:?}");
    // Source after the rejected clause was never recursively constructed.
    assert!(error.span.end < 1000, "{error:?}");
}

#[test]
fn native_catch_finishes_heads_but_preserves_payloads_outer_owners_and_reservations() {
    let source = include_str!("../fixtures/result_recovery/ownership.vro");
    let formatted = vero::format_source(source).unwrap();
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    check_source(&formatted).unwrap();
    let directory = Directory::new();
    let binary = directory.build(source, "catch-ownership");
    expect(&Command::new(binary).output().unwrap(), 0,
        b"10\n10\n20\n900\n21\n30\n21\n901\n149\n150\n150\n154\n151\n151\n40\n41\n41\n101\n65\n102\n102\n66\n71\n72\n1000\n70\n72\n110\n6\n8\n", b"");
}

#[test]
fn catch_uses_public_inhabitation_and_ordinary_branch_inference() {
    for source in [
        "fn f(r:Result[never,i64])->i64{r catch error=>{error}}",
        "fn f[T](r:Result[T,never])->T{r catch _=>{true}}",
        "fn f(r:Result[i64,u8])->i64{r catch b'\\0'..=b'\\xff'=>{0}}",
        "enum One[T]{Only(T),Dead(never)};fn f[T](r:Result[T,One[T]])->T{r catch One.Only(error)=>{error}}",
        "fn f()->i64{Err(7) catch error=>{error}}",
        "fn f()->never{Err(7) catch _=>{loop{}}}",
        "fn f()->i64{let n=Err(7) catch error=>{error};n}",
        "fn f(r:Result[i64,i64])->i64{(r catch error=>{error+1})+1}",
        "fn f(r:Result[Result[i64,i64],i64])->i64{r catch error=>{Ok(error)} catch error=>{error}}",
    ] {
        check_source(&format!("{source}\nfn main()->i64{{0}}"))
            .unwrap_or_else(|error| panic!("{error:?}: {source}"));
    }
}

#[test]
fn catch_rejects_selective_patterns_unknown_components_and_implicit_extraction() {
    for (source, code, message) in [
        (
            "fn f(r:Result[i64,bool])->i64{r catch true=>{0}}",
            "T004",
            "every error case",
        ),
        (
            "fn f()->i64{let r:Result[i64,bool]=Ok(7);r catch true=>{0}}",
            "T004",
            "every error case",
        ),
        (
            "fn f(r:Result[i64,u8])->i64{r catch b'0'..=b'9'=>{0}}",
            "T004",
            "every error case",
        ),
        (
            "fn f[T](r:Result[T,i64])->i64{r catch error=>{error}}",
            "T001",
            "expected",
        ),
        ("fn f()->i64{Ok(7) catch _=>{0}}", "T001", "infer"),
        (
            "fn f(r:Result[i64,never])->i64{r catch _=>{missing}}",
            "N002",
            "unknown",
        ),
        (
            "enum Option[T]{Some(T),None};fn f(r:Option[i64])->i64{r catch _=>{0}}",
            "T001",
            "requires a Result",
        ),
        (
            "fn f(r:ref Result[i64,i64])->i64{r catch error=>{error}}",
            "T001",
            "requires a Result",
        ),
        (
            "fn f(r:ref Result[Bytes,Bytes])->Bytes{(deref r) catch error=>{error}}",
            "B001",
            "borrowed",
        ),
        (
            "fn f(r:Result[i64,i64])->i64{r catch _ if true=>{0}}",
            "parse",
            "'=>'",
        ),
        (
            "fn f(r:Result[i64,bool])->i64{r catch (true|false)=>{0}}",
            "parse",
            "or-patterns",
        ),
        (
            "enum Wrapped{Value(bool)};fn f(r:Result[i64,Wrapped])->i64{r catch Wrapped.Value((true|false))=>{0}}",
            "parse",
            "or-patterns",
        ),
        (
            "fn f(r:Result[i64,i64])->i64{r catch error=>{error}+1}",
            "parse",
            "newline",
        ),
        (
            "struct E{input:Bytes};impl Drop for E{fn drop(self:mut E)->void{}};fn f(r:Result[Bytes,E])->Bytes{r catch E{input}=>{input}}",
            "B001",
            "custom Drop",
        ),
        (
            "fn f()->void{let result=Err(7) catch _=>{loop{}}}",
            "T001",
            "infer",
        ),
    ] {
        let error = check_source(&format!("{source}\nfn main()->i64{{0}}"))
            .err()
            .unwrap_or_else(|| panic!("accepted: {source}"));
        assert_eq!(error.code, code, "{error:?}: {source}");
        assert!(error.message.contains(message), "{error:?}: {source}");
    }
}

#[test]
fn successful_catch_retains_support_but_cannot_extend_the_expression() {
    let prefix = "struct Holder{n:i64};impl Holder{fn read(self:ref Holder)->Result[ref i64,never]{Ok(ref self.n)}}";
    check_source(&format!(
        "{prefix}\nfn main()->i64{{deref ((Holder{{n:1}}).read()?)}}"
    ))
    .unwrap_or_else(|error| {
        panic!("ordinary extraction should keep its expression region: {error:?}")
    });
    check_source(&format!(
        "{prefix}\nfn main()->i64{{deref ((Holder{{n:1}}).read() catch _=>{{loop{{}}}})}}"
    ))
    .unwrap();
    let error = check_source(&format!(
        "{prefix}\nfn main()->i64{{let view=(Holder{{n:1}}).read() catch _=>{{loop{{}}}};deref view}}"
    )).err().expect("catch must not extend the initializer's backing owner");
    assert!(matches!(error.code, "B002" | "B003"), "{error:?}");
}

#[test]
fn native_catch_cleans_failure_before_recovery_and_success_after_consumption() {
    let source = r#"
struct Guard[origin a] { count: mut[a] i64, value: i64 }
impl[origin a] Drop for Guard[origin a] {
    fn drop(self: mut Guard[origin a]) {
        deref self.count = deref self.count + 1
        let _ = print_i64(9)
    }
}
impl[origin a] Guard[origin a] {
    fn attempt(self: ref Guard[origin a], good: bool) -> Result[ref i64, void] {
        if good { Ok(ref self.value) } else { Err(()) }
    }
    fn ready(self: ref Guard[origin a], good: bool) -> Result[i64, void] {
        if good { Ok(self.value) } else { Err(()) }
    }
}
fn observe(value: ref i64) -> Result[i64, IoError] {
    print_i64(deref value)?
    Ok(deref value)
}
fn run(good: bool) -> Result[i64, IoError] {
    var count: i64 = 0
    let fallback: i64 = 42
    let result = observe((Guard { count: mut count, value: 7 }).attempt(good) catch _ => {
        print_i64(count)?
        ref fallback
    })?
    print_i64(count)?
    Ok(result)
}
fn continuing_recovery(good: bool) -> Result[i64, IoError] {
    var count: i64 = 0
    let result = (Guard { count: mut count, value: 7 }).ready(good) catch _ => {
        print_i64(count)?
        42
    }
    print_i64(result)?
    print_i64(count)?
    Ok(result)
}
fn main() -> Result[i64, IoError] {
    let _ = run(true)?
    let _ = run(false)?
    let _ = continuing_recovery(true)?
    let _ = continuing_recovery(false)?
    Ok(0)
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "catch-support");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n1\n9\n1\n42\n1\n9\n7\n1\n9\n1\n42\n1\n",
        b"",
    );
    let conflict = source.replace(
        "})?\n    print_i64(count)?",
        "})? + count\n    print_i64(count)?",
    );
    assert_eq!(check_source(&conflict).err().unwrap().code, "B002");
    let direct = source
        .replace("observe((Guard", "deref ((Guard")
        .replace("})?\n    print_i64(count)?", "})\n    print_i64(count)?");
    check_source(&direct).unwrap();
    let escape = source.replace("observe((Guard", "((Guard").replace(
        "})?\n    print_i64(count)?\n    Ok(result)",
        "})\n    Ok(deref result)",
    );
    assert_eq!(check_source(&escape).err().unwrap().code, "B003");
}

#[test]
fn native_catch_forwards_success_and_recovers_actual_error_without_a_callback() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
fn choose(good:bool)->Result[i64,i64]{if good{Ok(10)}else{Err(20)}}
fn recover[T](value:Result[T,T])->T{value catch error=>{error}}
fn main()->Result[i64,IoError]{
    print_i64(choose(true) catch error=>{error+1})?;
    print_i64(choose(false) catch error=>{error+1})?;
    var payload=Bytes.new();payload.push(65).unwrap();
    let actual=recover[Bytes](Err(payload));
    print_i64(i64.from(actual.at(0)))?;
    Ok(0)
}
"#,
        "result-recovery",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"10\n21\n65\n",
        b"",
    );
}
