use crate::support;

use std::process::Command;
use support::{Directory, expect};

const HEADERS: &str = r#"
fn exclusive['slot,'data](slot:&'slot mut &'data mut I64)->&'slot mut I64 where 'data:'slot {&mut deref deref slot}
fn shared['slot,'data](slot:&'slot &'data mut I64)->&'slot I64 where 'data:'slot {&deref deref slot}
fn copied['slot,'data](slot:&'slot &'data I64)->&'data I64 where 'data:'slot {deref slot}
struct Descriptors['data]{previous:&'data mut I64,current:&'data mut I64}
fn displaced['data](var slot:&'data mut I64,next:&'data mut I64)->Descriptors['data]{let previous=replace(&mut slot,next);Descriptors{previous:previous,current:slot}}
"#;

#[test]
fn continuing_exclusive_slots_limit_child_lifetimes_without_limiting_displacement_or_shared_copy() {
    vero::check_source(&format!("{HEADERS}\nfn main()->I64{{0}}")).unwrap();
    for (ty, expression) in [
        ("&'data I64", "&deref deref slot"),
        ("&'data mut I64", "&mut deref deref slot"),
    ] {
        let source = format!(
            "fn bad['slot,'data](slot:&'slot mut &'data mut I64)->{ty} where 'data:'slot {{{expression}}}\nfn main()->I64{{0}}"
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
            "var slot=&mut n;let child=&mut deref deref (&mut slot);slot=&mut m;deref child",
            "B002",
            "slot",
        ),
        (
            "var slot=&mut n;let child=&deref deref (&mut slot);slot=&mut m;deref child",
            "B002",
            "slot",
        ),
        (
            "let child={var slot=&mut n;&deref deref (&mut slot)};deref child",
            "B003",
            "",
        ),
        (
            "var slot=&mut n;let child=shared(&slot);let copy={let independent=child;copied(&independent)};slot=&mut m;deref copy",
            "B002",
            "slot",
        ),
        (
            "var slot=&mut n;let child=exclusive(&mut slot);slot=&mut m;deref child",
            "B002",
            "slot",
        ),
        (
            "var slot=&mut n;let child=shared(&slot);slot=&mut m;deref child",
            "B002",
            "slot",
        ),
    ] {
        let source = format!("{HEADERS}\nfn main()->I64{{var n=1;var m=2;{body}}}");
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
        "var slot=&mut n;let child=exclusive(&mut slot);deref child=3;n",
        "var slot=&mut n;let child=exclusive(&mut slot);deref child=3;slot=&mut m;deref slot",
        "let parent=&mut n;let child=&mut deref parent;deref child=3;let moved=parent;deref moved",
        "let copy={var slot=&n;copied(&slot)};deref copy",
        "var Descriptors{previous:old,current:slot}=displaced(&mut n,&mut m);deref old=3;slot=&mut m;n",
    ] {
        vero::check_source(&format!(
            "{HEADERS}\nfn main()->I64{{var n=1;var m=2;{body}}}"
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
fn main()->I64{{
    var n=1;var m=2;var slot=&mut n;
    {{let child=exclusive(&mut slot);deref child=3;let _=print_i64(deref child)}};
    let Descriptors{{previous:previous,current:current}}=displaced(slot,&mut m);
    deref previous=4;deref current=5;
    let _=print_i64(n);let _=print_i64(m);
    let copy={{let descriptor=&n;copied(&descriptor)}};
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
