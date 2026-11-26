use crate::support;

use std::process::Command;
use support::{Directory, expect};

const HEADERS: &str = r#"
fn exclusive[origin slot,origin data](slot:mut[slot] mut[data] i64)->mut[slot] i64 where origin data:slot {mut deref deref slot}
fn shared[origin slot,origin data](slot:ref[slot] mut[data] i64)->ref[slot] i64 where origin data:slot {ref deref deref slot}
fn copied[origin slot,origin data](slot:ref[slot] ref[data] i64)->ref[data] i64 where origin data:slot {deref slot}
struct Descriptors[origin data]{previous:mut[data] i64,current:mut[data] i64}
fn displaced[origin data](var slot:mut[data] i64,next:mut[data] i64)->Descriptors[origin data]{let previous=replace(mut slot,next);Descriptors{previous:previous,current:slot}}
"#;

#[test]
fn continuing_exclusive_slots_limit_child_lifetimes_without_limiting_displacement_or_shared_copy() {
    vero::check_source(&format!("{HEADERS}\nfn main()->i64{{0}}")).unwrap();
    for (ty, expression) in [
        ("ref[data] i64", "ref deref deref slot"),
        ("mut[data] i64", "mut deref deref slot"),
    ] {
        let source = format!(
            "fn bad[origin slot,origin data](slot:mut[slot] mut[data] i64)->{ty} where origin data:slot {{{expression}}}\nfn main()->i64{{0}}"
        );
        let error = vero::check_source(&source)
            .err()
            .expect("child cannot leave continuing slot");
        assert_eq!(error.code, "B003", "{source}: {error:?}");
        assert!(
            source[error.span.start..error.span.end].contains("deref deref slot"),
            "{error:?}"
        );
    }
}

#[test]
fn slot_guards_block_replacement_and_expiration_but_not_child_data_access() {
    for (body, code, rejected) in [
        (
            "var slot=mut n;let child=mut deref deref (mut slot);slot=mut m;deref child",
            "B002",
            "slot",
        ),
        (
            "var slot=mut n;let child=ref deref deref (mut slot);slot=mut m;deref child",
            "B002",
            "slot",
        ),
        (
            "let child={var slot=mut n;ref deref deref (mut slot)};deref child",
            "B003",
            "",
        ),
        (
            "var slot=mut n;let child=shared(ref slot);let copy={let independent=child;copied(ref independent)};slot=mut m;deref copy",
            "B002",
            "slot",
        ),
        (
            "var slot=mut n;let child=exclusive(mut slot);slot=mut m;deref child",
            "B002",
            "slot",
        ),
        (
            "var slot=mut n;let child=shared(ref slot);slot=mut m;deref child",
            "B002",
            "slot",
        ),
    ] {
        let source = format!("{HEADERS}\nfn main()->i64{{var n=1;var m=2;{body}}}");
        let error = vero::check_source(&source)
            .err()
            .expect("live child retains descriptor storage");
        assert_eq!(error.code, code, "{body}: {error:?}");
        assert!(
            source[error.span.start..error.span.end].contains(rejected),
            "{body}: {error:?}"
        );
    }
    for body in [
        "var slot=mut n;let child=exclusive(mut slot);deref child=3;n",
        "var slot=mut n;let child=exclusive(mut slot);deref child=3;slot=mut m;deref slot",
        "let parent=mut n;let child=mut deref parent;deref child=3;let moved=parent;deref moved",
        "let copy={var slot=ref n;copied(ref slot)};deref copy",
        "var Descriptors{previous:old,current:slot}=displaced(mut n,mut m);deref old=3;slot=mut m;n",
    ] {
        vero::check_source(&format!(
            "{HEADERS}\nfn main()->i64{{var n=1;var m=2;{body}}}"
        ))
        .unwrap_or_else(|error| panic!("{body}: {error:?}"));
    }
}

#[test]
fn native_slot_lending_copy_and_whole_descriptor_exchange_preserve_independent_data() {
    let directory = Directory::new();
    let binary = directory.build(
        &format!(
            r#"{HEADERS}
fn main()->i64{{
    var n=1;var m=2;var slot=mut n;
    {{let child=exclusive(mut slot);deref child=3;let _=print_i64(deref child)}};
    let Descriptors{{previous:previous,current:current}}=displaced(slot,mut m);
    deref previous=4;deref current=5;
    let _=print_i64(n);let _=print_i64(m);
    let copy={{let descriptor=ref n;copied(ref descriptor)}};
    let _=print_i64(deref copy);
    0
}}
"#
        ),
        "storage-validity",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"3\n4\n5\n4\n",
        b"",
    );
}
