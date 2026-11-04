use crate::support::{Directory, expect};
use std::process::Command;

const POOL: &str = include_str!("../../examples/resources/pool.vro");
const RECOVERY: &str = include_str!("../fixtures/borrowed_lease_diagnostics/recovery.vro");
const MAIN: &str = include_str!("../fixtures/borrowed_lease_diagnostics/main.vro");

#[test]
fn imported_borrowed_diagnostics_compose_with_recovery_and_complete_disposal() {
    let directory = Directory::new();
    directory.write("pool.vro", POOL);
    directory.write("recovery.vro", RECOVERY);
    for (name, attempt, recover) in [
        ("direct", "attempt", "recover"),
        ("nested", "stage", "finish"),
        ("discard", "package", "abandon"),
    ] {
        let call = format!("recovery.{attempt}(good, &diagnostic, left, right)");
        let finish = if name == "discard" {
            "recovery.abandon(outcome)".to_owned()
        } else {
            format!("let actual = recovery.{recover}(outcome)")
        };
        let mut main = MAIN
            .replace("recovery.attempt(good, &diagnostic, left, right)", &call)
            .replace("let actual = recovery.recover(outcome)", &finish);
        if name == "discard" {
            main = main.replace("            print_i64(**actual.get())?\n", "");
        }
        assert!(main.contains(&call) && main.contains(&finish));
        let file = directory.write("main.vro", main);
        let binary = directory.build_file(&file, name);
        let output = if name == "discard" {
            b"7\n9\n24\n42\n7\n9\n24\n42\n".as_slice()
        } else {
            b"7\n7\n9\n24\n42\n7\n7\n9\n24\n42\n".as_slice()
        };
        expect(&Command::new(binary).output().unwrap(), 0, output, b"");
    }
}

fn program() -> String {
    format!(
        "{POOL}\n{RECOVERY}\n{}",
        MAIN.replace("import \"pool.vro\"\nimport \"recovery.vro\"\n", "")
            .replace("pool.", "")
            .replace("recovery.", "")
    )
}

fn reject_at(source: &str, operation: &str, access: &str) {
    let error = vero::check_source(source)
        .err()
        .expect("the actual retained loan must prevent this operation");
    assert_eq!(error.code, "B002", "{error:?}");
    let start = source.rfind(operation).unwrap() + operation.find(access).unwrap();
    assert_eq!(
        (error.span.start, error.span.end),
        (start, start + access.len()),
        "{error:?}"
    );
}

#[test]
fn an_unrefined_outcome_retains_its_diagnostic_and_both_possible_pool_receivers() {
    let original = program();
    vero::check_source(&original).unwrap();
    for (operation, access, before) in [
        ("diagnostic.code = 43", "diagnostic.code", true),
        ("let _ = a.checkout()", "a.checkout", true),
        ("let _ = b.checkout()", "b.checkout", true),
        ("let _ = a.checkout()", "a.checkout", false),
        ("let _ = b.checkout()", "b.checkout", false),
    ] {
        let needle = if before {
            "            let actual = recover(outcome)"
        } else {
            "            diagnostic.code = 42"
        };
        let source = original.replace(needle, &format!("            {operation}\n{needle}"));
        reject_at(&source, operation, access);
    }
    for (operation, access) in [("x = 21", "x"), ("y = 23", "y")] {
        let source = original.replace(
            "        { let lease = a.checkout()",
            &format!("        {operation}\n        {{ let lease = a.checkout()"),
        );
        reject_at(&source, operation, access);
    }
}

const SHARED: &str = r#"
fn exercise(good:Bool)->Result[I64,IoError]{
    var diagnostic=Diagnostic{code:41}
    var first=Diagnostic{code:7};var second=Diagnostic{code:9}
    let outcome=attempt(good,&diagnostic,&first,&second)
    let actual=recover(outcome)
    diagnostic.code=42
    print_i64(actual.code)?;print_i64(diagnostic.code)?
    Ok(0)
}
fn main()->Result[I64,IoError]{let _=exercise(true)?;exercise(false)}
"#;

#[test]
fn concrete_type_equality_does_not_make_diagnostics_opaque_owner_suppliers() {
    let directory = Directory::new();
    let source = format!("{RECOVERY}\n{SHARED}");
    let file = directory.write("main.vro", &source);
    let binary = directory.build_file(&file, "shared");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n42\n7\n42\n",
        b"",
    );
    let aliases = source.replace("&first,&second", "&diagnostic,&diagnostic");
    reject_at(&aliases, "diagnostic.code=42", "diagnostic.code");
}

#[test]
fn optional_metadata_relay_does_not_invent_hidden_sources_or_erase_real_ones() {
    let directory = Directory::new();
    directory.write("pool.vro", POOL);
    let relay = include_str!("../fixtures/borrowed_lease_diagnostics/relay.vro");
    let file = directory.write("main.vro", relay);
    let binary = directory.build_file(&file, "relay");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n7\n41\n7\n",
        b"",
    );
    let source = format!(
        "{POOL}\n{}",
        relay
            .replace("import \"pool.vro\"\n", "")
            .replace("pool.", "")
    );
    for (operation, access) in [
        ("diagnostic.code=43", "diagnostic.code"),
        ("let _=a.checkout()", "a.checkout"),
    ] {
        let conflict = source.replace(
            "            match outcome",
            &format!("            {operation}\n            match outcome"),
        );
        reject_at(&conflict, operation, access);
    }
}

#[test]
fn retained_diagnostic_copies_outlive_recovery_without_retaining_the_carrier_slot() {
    let source = program().replace(
        "            let actual = recover(outcome)",
        "            let note = match &outcome { Ok(_) => { &diagnostic }, Err(rejected) => { rejected.diagnostic } }\n            let actual = recover(outcome)\n            print_i64(note.code)?",
    );
    vero::check_source(&source).unwrap();
    let conflict = source.replace(
        "            diagnostic.code = 42",
        "            diagnostic.code = 42; print_i64(note.code)?",
    );
    reject_at(&conflict, "diagnostic.code = 42", "diagnostic.code");
}
