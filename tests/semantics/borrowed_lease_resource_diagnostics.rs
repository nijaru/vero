use crate::support::{Directory, expect};
use std::process::Command;

const POOL: &str = include_str!("../../examples/resources/pool.vro");
const RECOVERY: &str = include_str!("../fixtures/borrowed_lease_resource_diagnostics/recovery.vro");
const MAIN: &str = include_str!("../fixtures/borrowed_lease_resource_diagnostics/main.vro");

fn sources(text: bool, reset: bool) -> (String, String) {
    let mut helper = RECOVERY.to_owned();
    let mut main = MAIN.to_owned();
    if reset {
        helper = helper.replace(
            "    diagnostic.code=diagnostic.code+1\n",
            "    let previous=replace(mut deref diagnostic,Diagnostic{code:0,message:replacement})\n    let _=previous\n    diagnostic.code=diagnostic.code+1\n",
        );
    }
    if text {
        helper = helper.replace("ByteView", "TextView").replace(
            "print_view(self.message)",
            "print_view(self.message.as_bytes())",
        );
        // Backing may become invalid UTF-8 only after the observing owner ends.
        main = main
            .replace(
                "message:before.view()",
                "message:(TextView.validate(before.view()) catch _=>{return Ok(5)})",
            )
            .replace(
                "mut diagnostic,after.view(),",
                "mut diagnostic,(TextView.validate(after.view()) catch _=>{return Ok(5)}),",
            )
            .replace("before.push(67)", "before.push(255)")
            .replace("after.push(68)", "after.push(255)");
    }
    (helper, main)
}

fn program(helper: &str, main: &str) -> String {
    format!(
        "{POOL}\n{helper}\n{}",
        main.replace("import \"pool.vro\"\nimport \"recovery.vro\"\n", "")
            .replace("pool.", "")
            .replace("recovery.", "")
    )
}

fn reject_at(source: &str, operation: &str, access: &str) {
    let error = vero::check_source(source)
        .err()
        .expect("retained loan accepted");
    assert_eq!(error.code, "B002", "{error:?}");
    let start = source.rfind(operation).unwrap() + operation.find(access).unwrap();
    assert_eq!(
        (error.span.start, error.span.end),
        (start, start + access.len()),
        "{error:?}"
    );
}

#[test]
fn imported_borrowed_observers_preserve_recovery_replacement_and_actual_drop() {
    for text in [false, true] {
        for reset in [false, true] {
            let (helper, main) = sources(text, reset);
            let directory = Directory::new();
            directory.write("pool.vro", POOL);
            directory.write("recovery.vro", helper);
            let file = directory.write("main.vro", main);
            let binary = directory.build_file(&file, "observer");
            let mut expected = Vec::new();
            for counter in [101, 111] {
                if reset {
                    expected.extend_from_slice(b"A\n");
                }
                expected.extend_from_slice(format!("7\n7\n9\n24\n{counter}\nB\n").as_bytes());
                expected.extend_from_slice(if text { b"A\xffB\xff\n" } else { b"ACBD\n" });
            }
            expect(&Command::new(binary).output().unwrap(), 0, &expected, b"");
        }
    }
}

#[test]
fn observing_cleanup_alone_retains_both_eligible_message_backings() {
    for text in [false, true] {
        let (helper, main) = sources(text, false);
        let hook_start = helper.find("impl [origin data] Drop").unwrap();
        let hook_end = helper.find("pub struct Rejected").unwrap();
        let plain = format!("{}{}", &helper[..hook_start], &helper[hook_end..]);
        let site = "        print_i64(diagnostic.code)?";
        assert_eq!(main.matches(site).count(), 1);
        for owner in ["before", "after"] {
            let operation = format!("{owner}.push(254).unwrap()");
            let access = format!("{owner}.push");
            let mutation = main.replace(site, &format!("{site}\n        {operation}"));
            reject_at(&program(&helper, &mutation), &operation, &access);
        }
        // Without the observing hook both edits are legal in one program. Keep
        // them separate only for the negatives, where the first error masks the second.
        let mutation = main.replace(
            site,
            &format!("{site}\n        before.push(254).unwrap()\n        after.push(254).unwrap()"),
        );
        vero::check_source(&program(&plain, &mutation)).unwrap();
    }
}

#[test]
fn recovery_does_not_release_outcomes_pools_or_independent_message_copies() {
    for text in [false, true] {
        let (helper, main) = sources(text, false);
        let original = program(&helper, &main);
        // Exercise these slot and pool conflicts once; vary the view type
        // for the copied backing loan below.
        if !text {
            for (operation, access) in [
                ("diagnostic.code=43", "diagnostic.code"),
                ("let _=a.checkout()", "a.checkout"),
                ("let _=b.checkout()", "b.checkout"),
            ] {
                let conflict = original.replace(
                    "                let actual=recover(outcome)",
                    &format!(
                        "                {operation}\n                let actual=recover(outcome)"
                    ),
                );
                reject_at(&conflict, operation, access);
            }
            for (operation, access) in [("x=21", "x"), ("y=23", "y")] {
                let conflict = original.replace(
                    "            {let lease=a.checkout()",
                    &format!("            {operation}\n            {{let lease=a.checkout()"),
                );
                reject_at(&conflict, operation, access);
            }
        }
        let copied = original
            .replace(
                "    {\n        var diagnostic=",
                "    let saved={\n        var diagnostic=",
            )
            .replace(
                "        print_i64(diagnostic.code)?\n    }",
                "        print_i64(diagnostic.code)?\n        diagnostic.message\n    }",
            );
        let observed = if text { "saved.as_bytes()" } else { "saved" };
        let safe = copied.replace(
            "    before.push(",
            &format!("    print_view({observed})?\n    before.push("),
        );
        vero::check_source(&safe).unwrap();
        let conflict = copied.replace(
            "    Ok(0)",
            &format!("    print_view({observed})?\n    Ok(0)"),
        );
        let operation = if text {
            "before.push(255).unwrap()"
        } else {
            "before.push(67).unwrap()"
        };
        reject_at(&conflict, operation, "before.push");
    }
}

#[test]
fn abandoned_calls_return_acquired_leases_without_destroying_the_borrowed_observer() {
    let mut main = MAIN
        .replace("exercise(good:bool)", "exercise(good:bool,cancel:bool)")
        .replace("exercise(true)", "exercise(true,true)")
        .replace("exercise(false)", "exercise(false,true)")
        .replace(
            "            {\n                let left=",
            "            loop {\n                let left=",
        )
        .replace(
            "after.view(),left,right)",
            "after.view(),left,{if cancel{break};right})",
        )
        .replace(
            "                print_i64(deref deref actual.get())?",
            "                print_i64(deref deref actual.get())?\n                break",
        );
    assert!(main.contains("if cancel{break}"));
    let directory = Directory::new();
    directory.write("pool.vro", POOL);
    directory.write("recovery.vro", RECOVERY);
    let file = directory.write("main.vro", &main);
    let binary = directory.build_file(&file, "abandoned");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n24\n0\nA\nACBD\n7\n9\n24\n0\nA\nACBD\n",
        b"",
    );
    main = main.replace(
        "        print_i64(diagnostic.code)?",
        "        print_i64(diagnostic.code)?\n        before.push(90).unwrap()",
    );
    reject_at(
        &program(RECOVERY, &main),
        "before.push(90).unwrap()",
        "before.push",
    );
}
