use crate::support::{Directory, expect};
use std::process::Command;
use vero::check_source;

const SWAP: &str = include_str!("../fixtures/traits/bound_writable/swap.vro");
const INVOKE: &str = "    counter.tick(delta)";

fn run(source: &str, name: &str, output: &[u8]) {
    let directory = Directory::new();
    let binary = directory.build(source, name);
    expect(&Command::new(binary).output().unwrap(), 0, output, b"");
}

#[test]
fn mutable_bound_receivers_recompute_both_possible_backings_of_a_surviving_field() {
    run(SWAP, "bound-swap", b"12\nBAaBb");
    let idle = SWAP.replace(INVOKE, "    delta + 9");
    assert_ne!(idle, SWAP);
    run(&idle, "bound-idle", b"12\nAAaBb");

    for source in [SWAP, &idle] {
        for (buffer, suffix) in [("first", 97), ("second", 98)] {
            let growth = format!("    {buffer}.push({suffix}).unwrap()\n");
            let invalid = source.replace(&growth, "").replace(
                "    print_view(selected)?\n",
                &format!("{growth}    print_view(selected)?\n"),
            );
            assert_ne!(invalid, source);
            let error = check_source(&invalid)
                .err()
                .expect("backing retained by receiver");
            assert_eq!(error.code, "B002", "{error:?}");
            assert_eq!(error.span.start, invalid.find(&growth).unwrap() + 4);
        }
    }
}

#[test]
fn nested_named_and_bound_calls_share_a_public_receiver_with_already_checked_defaults() {
    run(
        include_str!("../fixtures/traits/bound_writable/compose.vro"),
        "bound-compose",
        b"13\nAAaBb",
    );
    run(
        include_str!("../fixtures/traits/bound_writable/absent.vro"),
        "bound-absent",
        b"12\nK",
    );
}

#[test]
fn an_exit_in_an_argument_does_not_activate_the_bound_receiver() {
    let cancelled = SWAP.replace(INVOKE, "    counter.tick({ return 6 })");
    assert_ne!(cancelled, SWAP);
    run(&cancelled, "cancelled-bound", b"6\nAAaBb");

    let invalid = r#"
fn take(arg: mut[static] int, other: int) -> int { other }
fn invalid() -> int {
    var local = 0
    take(mut local, { return 6 })
}"#;
    let error = check_source(invalid)
        .err()
        .expect("reservation does not make local storage static");
    assert_eq!(error.code, "B003", "{error:?}");
    assert_eq!(error.span.start, invalid.find("mut local").unwrap());
}

#[test]
fn a_shared_descriptor_reached_through_the_receiver_can_supply_its_sibling_field() {
    let source = include_str!("../fixtures/traits/bound_writable/reachable.vro");
    run(source, "borrowed-supplier", b"1\nAAB");
    let early = source.replace(
        "    print_view(selected)?\n    buffer.push(66).unwrap()",
        "    buffer.push(66).unwrap()\n    print_view(selected)?",
    );
    assert_ne!(early, source);
    let error = check_source(&early).err().expect("transitive source");
    assert_eq!(error.code, "B002", "{error:?}");
    assert_eq!(error.span.start, early.find("buffer.push(66)").unwrap());
}

#[test]
fn mutating_calls_cannot_claim_that_opaque_owned_transport_preserves_the_original_graph() {
    for body in ["owner.tick(3)", "advance(mut owner, 3)"] {
        let invalid = format!(
            "{SWAP}\nfn escaped[C: Tick](value: C) -> C {{ var owner = value; let _ = {body}; owner }}"
        );
        let error = check_source(&invalid)
            .err()
            .expect("no public writable receiver port");
        assert_eq!(error.code, "T010", "{error:?}");
        assert!(
            error.message.contains("original opaque receiver slot"),
            "{error:?}"
        );
        assert_eq!(error.span.start, invalid.rfind(body).unwrap());
    }
}

#[test]
fn an_exclusive_actual_descriptor_layout_is_not_opened_by_the_shared_projection() {
    let invalid = format!(
        r#"{SWAP}
struct Exclusive[origin value] {{ item: mut[value] int }}
impl[origin value] Tick for Exclusive[origin value] {{
    fn tick(self, delta) {{ deref self.item += delta; deref self.item }}
}}
fn unknown() {{
    var field = 9
    var counter = Exclusive {{ item: mut field }}
    let _ = advance(mut counter, 3)
}}"#
    );
    let error = check_source(&invalid)
        .err()
        .expect("unsupported mutable descriptor layout");
    assert_eq!(error.code, "T010", "{error:?}");
    assert!(
        error
            .message
            .contains("finite shared-descriptor receiver layout"),
        "{error:?}"
    );
    assert_eq!(
        error.span.start,
        invalid.rfind("advance(mut counter, 3)").unwrap()
    );
}

#[test]
fn applying_the_mutable_bound_helper_is_not_a_drop_publication_escape() {
    let code = |operation: &str| {
        format!(
            r#"{SWAP}
struct Cleanup[origin data, origin slot] where origin data: slot {{
    own: Counter[origin data],
    target: mut[slot] Counter[origin data],
}}
impl[origin data, origin slot] Drop for Cleanup[origin data, origin slot] {{
    fn drop(self) {{ let _ = {operation} }}
}}"#
        )
    };
    let valid = code("advance(mut self.own, 1)");
    check_source(&valid).unwrap_or_else(|error| panic!("{valid}: {error:?}"));
    let operation = "advance(self.target, 1)";
    let invalid = code(operation);
    let error = check_source(&invalid)
        .err()
        .expect("surviving descriptor publication");
    assert_eq!(error.code, "B005", "{error:?}");
    assert!(
        error.message.contains("surviving writable storage"),
        "{error:?}"
    );
    assert_eq!(error.span.start, invalid.rfind(operation).unwrap());
}
