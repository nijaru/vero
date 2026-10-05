use kero::check_source;

fn rejects(source: &str, code: &str) {
    let error = match check_source(source) {
        Ok(_) => panic!("invalid program was accepted: {source}"),
        Err(error) => error,
    };
    assert_eq!(error.code, code, "{}", error.message);
    assert!(error.span.start <= error.span.end && error.span.end <= source.len());
}

#[test]
fn resolved_types_calls_and_exhaustive_patterns() {
    let valid = "enum Error { Bad(I64), Empty }\nfn parse(x: I64) -> Result[I64, Error] { if x < 0 { return Err(Error.Bad(x)) }\nOk(x) }\nfn main() -> I64 { match parse(3) { Ok(x) => { x }, Err(e) => { match e { Error.Bad(n) => { n }, Error.Empty => { 0 } } } } }";
    check_source(valid).unwrap_or_else(|error| panic!("{}", error.message));
    for (source, code) in [
        ("fn main() -> I64 { missing() }", "N002"),
        ("fn main() -> I64 { let x: Unknown = 1\n0 }", "N002"),
        ("fn main() -> I64 { let x: I64 = IoError.Open\n0 }", "T001"),
        ("fn main() -> I64 { true }", "T001"),
        (
            "enum Error { Bad, Empty }\nfn main() -> I64 { match Error.Bad { Error.Bad => { 0 } } }",
            "T004",
        ),
        ("fn main() -> I64 { print_i64(1)?\n0 }", "T001"),
        ("fn main() -> I64 { print_i64(1)\n0 }", "T003"),
    ] {
        rejects(source, code);
    }
}

#[test]
fn affine_transfer_and_exclusive_access() {
    for source in [
        "fn use(move x: Bytes) -> I64 { x.len() }\nfn main() -> I64 { let x = bytes()\nuse(x) }",
        "fn use(move x: Bytes) -> I64 { x.len() }\nfn main() -> I64 { let x = bytes()\nlet n = use(move x)\nx.len() }",
        "fn steal(x: Bytes) -> Bytes { move x }\nfn main() -> I64 { 0 }",
        "fn use(move x: Bytes) -> Bool { true }\nfn main() -> I64 { let x = bytes()\nwhile use(move x) {}\n0 }",
    ] {
        rejects(source, "B001");
    }
    rejects("fn main() -> I64 { let x = bytes()\nx.push(1)\n0 }", "B004");
    rejects(
        "fn use(mut x: Bytes) -> I64 { x.len() }\nfn main() -> I64 { var xs: List[Bytes] = list()\nxs.push(bytes())\nuse(xs.at(0)) }",
        "B004",
    );
    rejects(
        "fn use(mut x: Bytes, y: View) -> I64 { y.len() }\nfn main() -> I64 { var x = bytes()\nuse(x, x.view()) }",
        "B002",
    );
    rejects(
        "fn main() -> Result[I64, IoError] { var x = bytes()\nlet v = x.view()\nx.push(1)\nprint_view(v)?\nOk(0) }",
        "B002",
    );
}

#[test]
fn view_provenance_survives_control_flow() {
    rejects(
        "fn main() -> Result[I64, IoError] { var x = bytes()\nlet v = if true { x.view() } else { x.view() }\nx.push(1)\nprint_view(v)?\nOk(0) }",
        "B002",
    );
    rejects(
        "fn main() -> Result[I64, IoError] { var x = bytes()\nvar y = bytes()\nvar v = x.view()\nwhile false { v = y.view() }\ny.push(1)\nprint_view(v)?\nOk(0) }",
        "B002",
    );
    rejects(
        "fn main() -> I64 { let v = bytes().view()\nv.len() }",
        "B003",
    );
    rejects(
        "enum Choice { Owned(Bytes), Empty }\nfn main() -> I64 { let v = match Choice.Owned(bytes()) { Choice.Owned(owner) => { owner.view() }, Choice.Empty => { \"\" } }\nv.len() }",
        "B003",
    );
    rejects(
        "fn main() -> I64 { let v = { let x = bytes()\nx.view() }\nv.len() }",
        "B003",
    );
    rejects(
        "fn view(x: Bytes) -> View { x.view() }\nfn main() -> I64 { 0 }",
        "B003",
    );
}

#[test]
fn loop_backedges_and_condition_exits_preserve_view_origins() {
    for source in [
        "fn main() -> I64 { let x = bytes()\nvar y = bytes()\nvar v = x.view()\nvar i = 0\nwhile i < 2 { y.push(1)\nlet n = v.len()\nv = y.view()\ni = i + 1 }\n0 }",
        "fn main() -> I64 { let x = bytes()\nlet y = bytes()\nvar z = bytes()\nvar v = x.view()\nvar w = y.view()\nvar i = 0\nwhile i < 3 { z.push(1)\nlet n = v.len()\nv = w\nw = z.view()\ni = i + 1 }\n0 }",
        "fn main() -> I64 { let x = bytes()\nvar y = bytes()\nvar v = x.view()\nwhile { v = y.view()\nfalse } { return 0 }\ny.push(1)\nv.len() }",
    ] {
        rejects(source, "B002");
    }
}

#[test]
fn taking_a_view_still_borrows_its_storage_during_the_call() {
    rejects(
        "fn use(move v: View, mut owner: Bytes) -> I64 { owner.push(1)\nv.len() }\nfn main() -> I64 { var owner = bytes()\nuse(owner.view(), owner) }",
        "B002",
    );
}

#[test]
fn last_use_and_disjoint_record_fields_are_useful() {
    for source in [
        "fn main() -> I64 { var x = bytes()\nlet v = x.view()\nlet n = v.len()\nx.push(1)\nn }",
        "struct Pair { left: Bytes, right: Bytes }\nfn main() -> I64 { var pair = Pair { left: bytes(), right: bytes() }\nlet view = pair.left.view()\npair.right.push(1)\nview.len() }",
        "fn size(input: View) -> I64 { input.len() }\nfn main() -> I64 { size(bytes().view()) }",
        "struct Pair { left: I64, right: I64 }\nfn bump(mut a: I64, mut b: I64) -> I64 { a = a + 1\nb = b + 1\na + b }\nfn main() -> I64 { var pair = Pair { left: 1, right: 2 }\nbump(pair.left, pair.right) }",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{}", error.message));
    }
}
