use crate::support::{Directory, expect};
use std::process::Command;

fn native(source: &str, output: &[u8]) {
    let directory = Directory::new();
    let binary = directory.build(source, "pipe");
    expect(&Command::new(binary).output().unwrap(), 0, output, b"");
}

#[test]
fn the_input_precedes_the_computed_callee_and_written_arguments() {
    let source = r#"
fn tag(tag: int, value: int) -> int { tag * 10 + value }

fn tap(step: int, value: int) -> int {
    print_int(step).unwrap()
    value
}

fn output() -> fnptr(int, int) -> int {
    print_int(2).unwrap()
    tag
}

fn increment(value: int, by: int = 1) -> int { value + by }

fn join(input: int, delta: int) -> int { input + delta }

fn main() {
    let simple = 7 |> tag(value: _, tag: 2)
    assert(simple == 27)
    let actual = tap(1, 7)
        |> output()(tap(3, 2), join(_, tap(4, 1)))
        |> increment(_)
    print_int(actual).unwrap()
    let scoped = 7 |> tag(tag: (2 |> increment(_)), value: _)
    assert(scoped == 37)
}
"#;
    native(source, b"1\n2\n3\n4\n29\n");
    native(&vero::format_source(source).unwrap(), b"1\n2\n3\n4\n29\n");
}

#[test]
fn preparation_is_protected_even_when_the_slot_is_last() {
    crate::rejected_at(
        r#"
fn inspect_owner(owner: ref Bytes) -> bool { owner.len() > 0 }
fn save(pre: bool, owner: Bytes) -> bool { pre and owner.len() > 0 }
fn piped(owner: Bytes) -> bool { owner |> save(inspect_owner(ref owner), _) }
fn main() {}
"#,
        "B001",
        "owner was moved",
        "ref owner",
    );
    crate::rejected_at(
        r#"
fn inspect_after(value: ref int, after: int) -> int { deref value + after }
fn main() {
    var n: int = 1
    let _ = n |> inspect_after(after: { n = 2; 0 }, value: _)
}
"#,
        "B002",
        "overlapping call arguments",
        "n = 2",
    );
    crate::rejected_at(
        r#"
fn add(value: mut int, by: int) { deref value = deref value + by }
fn main() {
    var n: int = 2
    mut n |> add(by: { n = 3; 2 }, value: _)
}
"#,
        "B002",
        "pending call protects reserved storage",
        "n = 3",
    );
    crate::rejected_at(
        r#"
fn overwrite(value: mut int, saved: ref int) { deref value = deref saved }
fn main() {
    var n: int = 2
    mut n |> overwrite(_, ref n)
}
"#,
        "B002",
        "overlapping call arguments",
        "mut n |> overwrite(_, ref n)",
    );
}

#[test]
fn reservation_uses_the_original_index_and_allows_a_temporary_read() {
    let source = r#"
fn add(value: mut int, by: int) { deref value += by }
fn main() {
    var rows = List[int].new()
    rows.push(10)
    rows.push(20)
    var i: int = 0
    mut rows[i] |> add(by: { i = 1; rows[1] }, value: _)
    assert(rows[0] == 30 and rows[1] == 20)
    let previous = 0 |> rows.remove(_)
    assert(previous == 30)
}
"#;
    native(source, b"");
}

#[test]
fn a_stage_can_select_an_ordinary_indexed_place() {
    let source = r#"
fn id(n: int) -> int { n }
fn add(value: mut int, by: int) { deref value += by }
fn main() {
    var values = List[int].new()
    values.push(3)
    add(mut (0 |> values[id(_)]), 4)
    (0 |> values[id(_)]) += 1
    assert(values[0] == 8)
}
"#;
    native(source, b"");
}

#[test]
fn the_receiving_call_retains_its_returned_backing() {
    let source = r#"
fn id[origin a](value: ByteView[origin a]) -> ByteView[origin a] { value }
fn main() {
    var data = Bytes.new()
    data.push(65).unwrap()
    let saved = data.view() |> id(_)
    print_view(saved).unwrap()
    data.push(66).unwrap()
}
"#;
    native(source, b"A");
    crate::rejected_at(
        &source.replace(
            "    print_view(saved).unwrap()\n    data.push(66).unwrap()",
            "    data.push(66).unwrap()\n    print_view(saved).unwrap()",
        ),
        "B002",
        "live loan",
        "data.push(66)",
    );
}

#[test]
fn exchange_and_variant_construction_share_prepared_inputs() {
    native(
        r#"
enum Slot[origin a] { Held(mut[a] int) }
fn main() {
    var a: int = 1
    var b: int = 2
    mut a |> swap(mut b, _)
    assert(a == 2 and b == 1)
    let previous = 3 |> replace(mut a, _)
    assert(previous == 2 and a == 3)
    let exclusive = mut b
    exclusive |> swap(_, mut a)
    assert(deref exclusive == 3)
    let wrapped = mut b |> Slot.Held(_)
    match wrapped {
        Slot.Held(site) => { deref site = 4 },
    }
    assert(b == 4 and a == 1)
}
"#,
        b"",
    );
}

#[test]
fn catch_and_map_err_keep_their_ordinary_result_contracts() {
    native(
        r#"
enum Refusal { Parse(int) }
fn parse(n: int) -> Result[int, int] { if n > 0 { Ok(n) } else { Err(n) } }
fn add(left: int, right: int = 1) -> int { left + right }
fn lookup() -> Result[int, int] { Err(7) }

fn read(n: int) -> Result[int, Refusal] {
    let parsed = n
        |> parse(_) catch err => { return Err(.Parse(err)) }
        |> add(_)
    Ok(parsed)
}

fn main() {
    assert(read(1).unwrap() == 2)
    match read(-3) {
        Err(Refusal.Parse(n)) => assert(n == -3),
        Ok(n) => assert(n < -10),
    }
    let mapped: Result[int, Refusal] = Refusal.Parse |> lookup().map_err(_)
    match mapped {
        Err(Refusal.Parse(n)) => assert(n == 7),
        Ok(n) => assert(n < -10),
    }
}
"#,
        b"",
    );
}

#[test]
fn a_nonreturning_input_callee_or_peer_does_not_activate() {
    native(
        r#"
fn choose(n: int, m: int) -> int { n + m }
fn use_earlier() -> int {
    { return 7 } |> choose(9, _)
}
fn use_later() -> int {
    1 |> choose({ return 8 }, _)
}
fn use_callee() -> int {
    1 |> ({return 9})(_)
}
fn main() {
    assert(use_earlier() == 7)
    assert(use_later() == 8)
    assert(use_callee() == 9)
}
"#,
        b"",
    );
}

#[test]
fn abandoned_operands_unwind_in_preparation_order_not_written_slot_order() {
    let source = include_str!("../fixtures/pipe_cleanup.vro");
    let trace = b"2\n1\n3\n13\n4\n93\n5\n11\n6\n7\n3\n";
    native(source, trace);
    native(
        &source.replace("receive(_, prepare()?)", "receive(n: prepare()?, owner: _)"),
        trace,
    );
}
