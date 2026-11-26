use crate::{
    rejected_at,
    support::{Directory, expect},
};
use std::process::Command;

const HELPERS: &str = include_str!("../fixtures/lookup/nested.vro");
const SETUP: &str = "struct Cell[origin key]{key:ref[key] int,value:int};fn main()->i64{let ka=100;let kb=200;let kc=300;var a=Cell{key:ref ka,value:1};var b=Cell{key:ref kb,value:2};var c=Cell{key:ref kc,value:3};var sa=mut a;var sb=mut b;";

#[test]
fn native_imported_nested_exchange_retains_two_results_with_borrowing_referents() {
    let directory = Directory::new();
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/lookup/nested-use.vro");
    let binary = directory.build_file(&source, "nested-exchange");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"333\n66\n533\n",
        b"",
    );
}

#[test]
fn displaced_children_retain_actual_inner_slots_after_both_carriers_end() {
    let source = format!(
        "{HELPERS}{SETUP}let held={{var link=Link{{slot:mut sa}};let first=advance(mut link,mut sb);mut first.value}};sa=mut c;let _=print_int(deref held);0}}"
    );
    rejected_at(&source, "B002", "storage", "sa=mut c");
}

#[test]
fn long_children_cannot_borrow_continuing_storage_or_reinstall_suspended_parents() {
    rejected_at(
        &format!(
            "{HELPERS}fn invalid[origin outer,origin last,origin data,T](link:mut[outer] Link[origin last,origin data,T])->mut[last] T{{mut deref deref link.slot}}"
        ),
        "B003",
        "origin",
        "mut deref deref link.slot",
    );
    rejected_at(
        &format!(
            "{HELPERS}fn invalid[origin outer,origin last,origin data,T](link:mut[outer] Link[origin last,origin data,T],spare:mut[last] mut[data] T)->mut[last] T{{let old=replace(mut link.slot,spare);let child=mut deref deref old;link.slot=old;child}}"
        ),
        "B002",
        "live",
        "link.slot=old",
    );
}

#[test]
fn ordinary_borrowed_children_still_suspend_current_nested_receivers() {
    let source = format!(
        "{HELPERS}fn lend[origin outer,origin last,origin data,T](link:mut[outer] Link[origin last,origin data,T])->mut[outer] T{{mut deref deref link.slot}};{SETUP}var link=Link{{slot:mut sa}};let first=lend(mut link);let second=advance(mut link,mut sb);let _=print_int(first.value+second.value);0}}"
    );
    rejected_at(&source, "B002", "storage", "advance(mut link,mut sb)");
}
