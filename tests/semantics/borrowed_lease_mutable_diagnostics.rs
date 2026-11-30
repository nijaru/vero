use crate::support::{Directory, expect};
use std::process::Command;

const POOL: &str = include_str!("../../examples/resources/explicit_pool.vro");
const RECOVERY: &str = include_str!("../fixtures/borrowed_lease_mutable_diagnostics/recovery.vro");
const MAIN: &str = include_str!("../fixtures/borrowed_lease_mutable_diagnostics/main.vro");

fn program(main: &str) -> String {
    format!(
        "{POOL}\n{RECOVERY}\n{}",
        main.replace(
            "import \"explicit_pool.vro\" as pool\nimport \"recovery.vro\"\n",
            ""
        )
        .replace("pool.", "")
        .replace("recovery.", "")
    )
}

fn staged(main: &str) -> String {
    main.replace(
        "recovery.attempt(good, mut diagnostic, left, right)",
        "recovery.stage(good, recovery.Control { diagnostic: mut diagnostic }, left, right)",
    )
}

fn reject_at(source: &str, code: &str, operation: &str, access: &str) {
    let error = vero::check_source(source)
        .err()
        .expect("invalid access accepted");
    assert_eq!(error.code, code, "{error:?}");
    let start = source.rfind(operation).unwrap() + operation.find(access).unwrap();
    assert_eq!(
        (error.span.start, error.span.end),
        (start, start + access.len()),
        "{error:?}"
    );
}

#[test]
fn imported_mutable_diagnostics_preserve_writes_and_resource_recovery() {
    for (name, main) in [("direct", MAIN.to_owned()), ("owned-shell", staged(MAIN))] {
        let directory = Directory::new();
        directory.write("explicit_pool.vro", POOL);
        directory.write("recovery.vro", RECOVERY);
        let file = directory.write("main.vro", main);
        let binary = directory.build_file(&file, name);
        expect(
            &Command::new(binary).output().unwrap(),
            0,
            b"1\n7\n7\n9\n24\n101\n11\n7\n7\n9\n24\n111\n",
            b"",
        );
    }
}

#[test]
fn mutable_metadata_cannot_free_held_pools_or_backing_returned_by_release() {
    let original = program(MAIN);
    vero::check_source(&original).unwrap();
    for (operation, access, before) in [
        ("diagnostic.code = 43", "diagnostic.code", true),
        ("let _ = a.checkout()", "a.checkout", true),
        ("let _ = b.checkout()", "b.checkout", true),
        ("let _ = a.checkout()", "a.checkout", false),
        ("let _ = b.checkout()", "b.checkout", false),
    ] {
        let needle = if before {
            "            let (actual, state) = recover(outcome)"
        } else {
            "            diagnostic.code = diagnostic.code + 100"
        };
        let source = original.replace(needle, &format!("            {operation}\n{needle}"));
        reject_at(&source, "B002", operation, access);
    }
    for name in ["x", "y"] {
        let operation = format!("{name} = 21");
        let source = original.replace(
            "        { let lease = a.checkout()",
            &format!("        {operation}\n        {{ let lease = a.checkout()"),
        );
        reject_at(&source, "B002", &operation, name);
    }
}

#[test]
fn mutable_metadata_cannot_preserve_pre_call_tag_assumptions() {
    for main in [MAIN.to_owned(), staged(MAIN)] {
        let original = program(&main.replace(
            "    var x = 7; var y = 9",
            "    var x = 7; var y = 9; var tag_left = 3; var tag_right = 5",
        ));
        let needle = "            diagnostic.code = diagnostic.code + 100";
        let source = original.replace(
            needle,
            &format!(
                "            let selected = match ref diagnostic.phase {{\n                Phase.Fresh(_) => {{ref tag_right }}, Phase.Advanced(_) => {{ref tag_left }}\n            }}\n            tag_left = 21\n            print_i64(deref selected)?\n{needle}"
            ),
        );
        reject_at(&source, "B002", "tag_left = 21", "tag_left");
    }
}

#[test]
fn explicit_children_end_without_resurrecting_transferred_descriptors() {
    let parent = MAIN
        .replace(
            "    {\n        var a",
            "    let parent = mut diagnostic\n    {\n        var a",
        )
        .replace(
            "mut diagnostic, left, right",
            "mut deref parent, left, right",
        )
        .replace(
            "diagnostic.code = diagnostic.code + 100",
            "parent.code = parent.code + 100",
        )
        .replace("match ref diagnostic.phase", "match ref parent.phase");
    let directory = Directory::new();
    directory.write("explicit_pool.vro", POOL);
    directory.write("recovery.vro", RECOVERY);
    let file = directory.write("main.vro", &parent);
    let binary = directory.build_file(&file, "explicit-child");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n7\n7\n9\n24\n101\n11\n7\n7\n9\n24\n111\n",
        b"",
    );
    let transferred =
        program(&parent.replace("mut deref parent, left, right", "move parent, left, right"));
    reject_at(&transferred, "B001", "parent.code + 100", "parent.code");
    let moved_local = parent
        .replace(
            "    let parent = mut diagnostic",
            "    let parent = mut diagnostic\n    let argument = parent",
        )
        .replace("mut deref parent, left, right", "argument, left, right");
    reject_at(
        &program(&moved_local),
        "B001",
        "parent.code + 100",
        "parent.code",
    );
}

#[test]
fn joint_exclusive_outputs_keep_opaque_sources_distinct_in_both_result_arms() {
    let main = include_str!("../fixtures/borrowed_lease_mutable_diagnostics/ports.vro");
    let directory = Directory::new();
    directory.write("recovery.vro", RECOVERY);
    let file = directory.write("main.vro", main);
    let binary = directory.build_file(&file, "joint-ports");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n1011\n1102\n7\n1101\n1012\n",
        b"",
    );
    let source = format!(
        "{RECOVERY}\n{}",
        main.replace("import \"recovery.vro\"\n", "")
            .replace("recovery.", "")
    );
    let conflict = source.replace(
        "    print_i64(item.code)?",
        "    third.code = 21\n    print_i64(item.code)?",
    );
    reject_at(&conflict, "B002", "third.code = 21", "third.code");
}

#[test]
fn a_view_into_an_owned_argument_still_blocks_its_acquisition() {
    let source = format!(
        r#"
{RECOVERY}
struct Holder {{ diagnostic: Diagnostic }}
fn main()->i64 {{
    var owner = Holder {{ diagnostic: Diagnostic {{ code:0, phase:Phase.Fresh(0) }} }}
    let control = mut owner.diagnostic
    let other = Holder {{ diagnostic: Diagnostic {{ code:1, phase:Phase.Fresh(0) }} }}
    let actual = attempt(true,control,owner,other)
    let _ = actual
    0
}}
"#
    );
    reject_at(
        &source,
        "B002",
        "attempt(true,control,owner,other)",
        "owner",
    );
}
