use crate::support;

use std::process::Command;
use support::{Directory, expect};

const SOURCE: &str = include_str!("../fixtures/borrowed_lease_lending/source.vro");

const LENDING: &str = include_str!("../fixtures/borrowed_lease_lending/lending.vro");

fn lending_directory() -> Directory {
    let directory = Directory::new();
    directory.write(
        "pool.vro",
        include_str!("../../examples/resources/pool.vro"),
    );
    directory.write("source.vro", SOURCE);
    directory
}

#[test]
fn generic_filter_retry_returns_hooked_lists_before_final_payload_cleanup() {
    let directory = lending_directory();
    let binary = directory.build(LENDING, "filtered-lending");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n2\n7\n9\n3\n0\n909\n7\n9\n16\n",
        b"",
    );
}

#[test]
fn returning_frames_keep_receivers_and_possible_republished_backings_suspended() {
    let directory = lending_directory();
    let program = |inside: &str, after: &str| {
        format!(
            r#"
import "source.vro"
import "pool.vro"
fn main()->Result[i64,IoError]{{
    var x=7;var y=9
    {{
        var a=pool.Pool.new(mut x);var b=pool.Pool.new(mut y)
        {{
            let left=match a.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(1)}}}}
            let right=match b.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(2)}}}}
            var items:List[pool.Lease[mut i64]]=List[_].new();items.try_push(left).unwrap();items.try_push(right).unwrap()
            var input=source.Source.new(items)
            let frame=match input.next(){{Ok(frame)=>{{frame}},Err(_)=>{{return Ok(3)}}}}
            {inside}
            let _=frame
        }}
        {after}
        {{let lease=match a.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(4)}}}};print_i64(deref deref lease.get())?}}
        {{let lease=match b.checkout(){{Ok(lease)=>{{lease}},Err(_)=>{{return Ok(5)}}}};print_i64(deref deref lease.get())?}}
    }}
    print_i64(x+y)?;Ok(0)
}}
"#
        )
    };
    let path = directory
        .write("retained.vro", program("", ""))
        .canonicalize()
        .unwrap();
    vero::compile(&path).expect("the complete frame and cleanup prefix is valid");
    for (inside, after, access) in [
        ("let _=input.next()", "", "input.next"),
        ("let _=a.checkout()", "", "a.checkout"),
        ("let _=b.checkout()", "", "b.checkout"),
        ("", "x=21", "x"),
        ("", "y=23", "y"),
    ] {
        let source = program(inside, after);
        let operation = if inside.is_empty() { after } else { inside };
        let start = source.rfind(operation).unwrap() + operation.find(access).unwrap();
        let line = source[..start]
            .bytes()
            .filter(|byte| *byte == b'\n')
            .count()
            + 1;
        let column = start - source[..start].rfind('\n').map_or(0, |index| index + 1) + 1;
        directory.write("retained.vro", source);
        let error = vero::compile(&path).err().unwrap_or_else(|| {
            panic!("a retained frame or possibly republished backing must block {operation}")
        });
        let location = format!("{}:{line}:{column}: B002:", path.display());
        assert!(error.starts_with(&location), "{error}");
    }
}

#[test]
fn empty_whole_payloads_survive_recheckout_and_run_their_hook_once() {
    let directory = lending_directory();
    let binary = directory.build(
        include_str!("../fixtures/borrowed_lease_lending/empty_whole_payloads_survive_recheckout_and_run_their_hook_once.vro"),
        "empty-lending",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"0\n0\n909\n",
        b"",
    );
}

const REENTRANT: &str = include_str!("../fixtures/borrowed_lease_lending/reentrant.vro");

#[test]
fn nested_generic_hooks_keep_outer_captures_and_survivor_images() {
    let directory = Directory::new();
    let binary = directory.build(REENTRANT, "reentrant-disposition");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n9\n16\n",
        b"",
    );
}

#[test]
fn nested_checkout_and_result_cleanup_preserve_inner_pool_publication() {
    let directory = Directory::new();
    directory.write(
        "pool.vro",
        include_str!("../../examples/resources/pool.vro"),
    );
    let binary = directory.build(
        include_str!("../fixtures/borrowed_lease_lending/nested_checkout_and_result_cleanup_preserve_inner_pool_publication.vro"),
        "nested-checkout",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n16\n",
        b"",
    );
}
