use crate::support;

use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

#[test]
fn copy_pattern_destroys_the_consumed_owner_before_the_next_statement() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/drop_patterns/copy_pattern_destroys_the_consumed_owner_before_the_next_statement.vro"),
        "copy-pattern",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"8\n1\n5\n4\n10\n11\n",
        b"",
    );
}

#[test]
fn nested_residual_owners_use_field_order_and_post_hook_contents_in_a_loop() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/drop_patterns/nested_residual_owners_use_field_order_and_post_hook_contents_in_a_loop.vro"),
        "nested-copy-pattern",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n2\n3\n5\n8\n22\n4\n2\n1\n2\n3\n5\n8\n22\n4\n2\n",
        b"",
    );
}

#[test]
fn enum_guards_retry_without_disposal_and_borrowed_patterns_keep_the_owner() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/drop_patterns/enum_guards_retry_without_disposal_and_borrowed_patterns_keep_the_owner.vro"),
        "enum-copy-pattern",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"80\n80\n9\n23\n7\n7\n9\n0\n6\n70\n9\n24\n",
        b"",
    );
}

#[test]
fn generic_copy_acquisition_and_declaration_alternatives_keep_whole_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/drop_patterns/generic_copy_acquisition_and_declaration_alternatives_keep_whole_cleanup.vro"),
        "generic-copy-pattern",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"9\n4\n9\nA2\n8\n6\n",
        b"",
    );
}

#[test]
fn lending_declarations_handoff_the_owner_before_projection_and_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/drop_patterns/lending_declarations_handoff_the_owner_before_projection_and_cleanup.vro"),
        "lending-pattern-handoff",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"11\n11\n21\n21\n31\n80\n31\n41\n41\n51\n51\n61\n61\n71\n71\n",
        b"",
    );
}

#[test]
fn copy_patterns_do_not_allow_affine_extraction_source_reuse_or_loan_erasure() {
    for (source, code, message) in [
        (
            "struct R{value:Bytes};impl Drop for R{fn drop(self:mut R)->void{}};fn f(owner:R)->Bytes{let R{value}=owner;value}",
            "B001",
            "custom Drop",
        ),
        (
            "enum E{Value(Bytes)};impl Drop for E{fn drop(self:mut E)->void{}};fn f(owner:E)->Bytes{match owner{E.Value(value)=>{value}}}",
            "B001",
            "custom Drop",
        ),
        (
            "struct R[T]{value:T};impl[T] Drop for R[T]{fn drop(self:mut R[T])->void{}};fn extract[T](owner:R[T])->T{let R{value}=owner;value};fn main()->i64{extract(R{value:7})}",
            "B001",
            "custom Drop",
        ),
        (
            "struct R{value:i64};impl Drop for R{fn drop(self:mut R)->void{}};fn f(owner:R)->i64{let R{value}=owner;let _=owner;value}",
            "B001",
            "moved",
        ),
        (
            "struct R[origin a]{view:ByteView[origin a]};impl[origin a] Drop for R[origin a]{fn drop(self:mut R[origin a])->void{let _=self.view.len()}};fn f()->int{var owner=Bytes.new();let R{view}=R{view:owner.view()};owner.push(65).unwrap();view.len()}",
            "B002",
            "",
        ),
    ] {
        let error = check_source(source)
            .err()
            .expect("invalid ownership accepted");
        assert_eq!(error.code, code, "{source}\n{error:?}");
        assert!(error.message.contains(message), "{source}\n{error:?}");
    }
}
