use crate::support::{Directory, expect};
use std::process::Command;

const POOL: &str = include_str!("../../examples/resources/explicit_pool.vro");
const RECOVERY: &str = include_str!("../fixtures/borrowed_lease_writable_messages/recovery.vro");
const MAIN: &str = include_str!("../fixtures/borrowed_lease_writable_messages/main.vro");

fn sources(text: bool) -> (String, String) {
    if !text {
        return (RECOVERY.to_owned(), MAIN.to_owned());
    }
    (
        RECOVERY.replace("ByteView", "TextView"),
        MAIN.replace(
            "message:before.view()",
            "message:(TextView.validate(before.view()) catch _=>{return Ok(5)})",
        )
        .replace(
            "after.view(),left,right",
            "(TextView.validate(after.view()) catch _=>{return Ok(6)}),left,right",
        )
        .replace(
            "print_view(diagnostic.message)",
            "print_view(diagnostic.message.as_bytes())",
        )
        .replace("print_view(saved)", "print_view(saved.as_bytes())")
        .replace(
            "before.push(33).unwrap();after.push(63).unwrap()",
            "before.push(255).unwrap();after.push(255).unwrap()",
        ),
    )
}

fn program(helper: &str, main: &str) -> String {
    format!(
        "{POOL}\n{helper}\n{}",
        main.replace("import \"explicit_pool.vro\" as pool\n", "")
            .replace("import \"recovery.vro\"\n", "")
            .replace("import \"optional_recovery.vro\"\n", "")
            .replace("pool.", "")
            .replace("optional_recovery.", "")
            .replace("recovery.", "")
    )
}

fn reject_at(source: &str, operation: &str, access: &str) {
    let error = vero::check_source(source)
        .err()
        .expect("retained loan must prevent this operation");
    assert_eq!(error.code, "B002", "{error:?}");
    let start = source.rfind(operation).unwrap() + operation.find(access).unwrap();
    assert_eq!(
        (error.span.start, error.span.end),
        (start, start + access.len()),
        "{error:?}"
    );
}

#[test]
fn imported_writable_messages_preserve_writes_and_whole_owner_recovery() {
    for text in [false, true] {
        let (helper, main) = sources(text);
        let directory = Directory::new();
        directory.write("explicit_pool.vro", POOL);
        directory.write("recovery.vro", helper);
        let file = directory.write("main.vro", main);
        let binary = directory.build_file(&file, "writable-message");
        expect(
            &Command::new(binary).output().unwrap(),
            0,
            b"B\n7\n7\n9\n24\n101\nB\nB\n7\n7\n9\n24\n111\nB\n",
            b"",
        );
    }
}

#[test]
fn writable_messages_retain_both_sources_outcomes_and_released_resource_backings() {
    for text in [false, true] {
        let (helper, main) = sources(text);
        let original = program(&helper, &main);
        // Slot and pool conflicts are independent of the shared view type.
        // Keep both view types for the backing-loan mutations below.
        if !text {
            for (operation, access, needle) in [
                (
                    "diagnostic.code=43",
                    "diagnostic.code",
                    "            let (actual,state)=recover(outcome)",
                ),
                (
                    "let _=a.checkout()",
                    "a.checkout",
                    "            diagnostic.code=diagnostic.code+100",
                ),
                (
                    "let _=b.checkout()",
                    "b.checkout",
                    "            diagnostic.code=diagnostic.code+100",
                ),
                ("x=21", "x", "        {let lease=a.checkout()"),
                ("y=23", "y", "        {let lease=a.checkout()"),
            ] {
                let source = original.replace(needle, &format!("{operation}\n{needle}"));
                reject_at(&source, operation, access);
            }
        }
        for owner in ["before", "after"] {
            let operation = format!("{owner}.push(254).unwrap()");
            let access = format!("{owner}.push");
            let source = original.replace(
                "    let saved=diagnostic.message",
                &format!("    {operation}\n    let saved=diagnostic.message"),
            );
            reject_at(&source, &operation, &access);
            let needle = if text {
                "print_view(saved.as_bytes())"
            } else {
                "print_view(saved)"
            };
            let source = original.replace(needle, &format!("{operation};{needle}"));
            reject_at(&source, &operation, &access);
        }
    }
}

#[test]
fn initially_absent_message_slots_do_not_invent_opaque_suppliers() {
    let helper = include_str!("../fixtures/borrowed_lease_writable_messages/optional_recovery.vro");
    let main = include_str!("../fixtures/borrowed_lease_writable_messages/optional_main.vro");
    let directory = Directory::new();
    directory.write("explicit_pool.vro", POOL);
    directory.write("optional_recovery.vro", helper);
    let file = directory.write("main.vro", main);
    let binary = directory.build_file(&file, "absent-slot");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n7\n9\n24\nN\n",
        b"",
    );
    let source = program(helper, main);
    let conflict = source.replace(
        "    x=11;y=13;print_i64(x+y)?",
        "    var left=1;var right=2\n    let selected=match ref diagnostic.message{Ok(_)=>{ref left},Err(_)=>{ref right}}\n    left=21\n    print_i64(deref selected)?\n    x=11;y=13;print_i64(x+y)?",
    );
    reject_at(&conflict, "left=21", "left");
}

#[test]
fn releasing_opaque_views_returns_them_to_the_pool_not_the_message_slot() {
    let helper = include_str!("../fixtures/borrowed_lease_writable_messages/optional_recovery.vro");
    let main = include_str!("../fixtures/borrowed_lease_writable_messages/optional_main.vro")
        .replace("var x=7;var y=9", "var x=Bytes.new();x.push(65).unwrap();var y=Bytes.new();y.push(66).unwrap()")
        .replace("mut x", "x.view()")
        .replace("mut y", "y.view()")
        .replace("print_i64(deref deref actual.get())?", "print_view(deref actual.get())?;print_view(b\"\\n\")?")
        .replace("print_i64(deref deref lease.get())?", "print_view(deref lease.get())?;print_view(b\"\\n\")?")
        .replace("x=11;y=13;print_i64(x+y)?", "x.push(33).unwrap();y.push(33).unwrap();print_view(x.view())?;print_view(b\"\\n\")?;print_view(y.view())?;print_view(b\"\\n\")?");
    let directory = Directory::new();
    directory.write("explicit_pool.vro", POOL);
    directory.write("optional_recovery.vro", helper);
    let file = directory.write("main.vro", &main);
    let binary = directory.build_file(&file, "released-views");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"A\nA\nB\nA!\nB!\nN\n",
        b"",
    );
    let source = program(helper, &main);
    for owner in ["x", "y"] {
        let operation = format!("{owner}.push(254).unwrap()");
        let access = format!("{owner}.push");
        let conflict = source.replace(
            "        {let lease=a.checkout()",
            &format!("        {operation}\n        {{let lease=a.checkout()"),
        );
        reject_at(&conflict, &operation, &access);
    }
}

#[test]
fn swapped_shared_slots_keep_data_not_intermediate_storage_or_matching_opaque_owners() {
    let source = include_str!("../fixtures/borrowed_lease_writable_messages/indirect.vro");
    let directory = Directory::new();
    let file = directory.write("main.vro", source);
    let binary = directory.build_file(&file, "indirect-swap");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"C\n201\nB\nC\n201\nA\n",
        b"",
    );
    for owner in ["before", "after"] {
        let operation = format!("{owner}.push(255).unwrap()");
        let access = format!("{owner}.push");
        let conflict = source.replace(
            "    print_view(saved)?",
            &format!("    {operation}\n    print_view(saved)?"),
        );
        reject_at(&conflict, &operation, &access);
    }
    for owner in ["first", "second"] {
        let operation = format!("{owner}.push(255).unwrap()");
        let access = format!("{owner}.push");
        let conflict = source.replace(
            "        print_view(deref actual.view)?",
            &format!("        {operation}\n        print_view(deref actual.view)?"),
        );
        reject_at(&conflict, &operation, &access);
    }
}
