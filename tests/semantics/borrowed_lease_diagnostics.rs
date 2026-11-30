use crate::support::{Directory, expect};
use std::process::Command;

const POOL: &str = include_str!("../../examples/resources/explicit_pool.vro");
const RECOVERY: &str = include_str!("../fixtures/borrowed_lease_diagnostics/recovery.vro");
const MAIN: &str = include_str!("../fixtures/borrowed_lease_diagnostics/main.vro");

#[test]
fn imported_borrowed_diagnostics_compose_with_recovery_and_explicit_release() {
    let directory = Directory::new();
    directory.write("explicit_pool.vro", POOL);
    directory.write("recovery.vro", RECOVERY);
    for (name, attempt, recover) in [
        ("direct", "attempt", "recover"),
        ("nested", "stage", "finish"),
        ("packaged", "package", "unpack"),
    ] {
        let call = format!("recovery.{attempt}(good,ref diagnostic, left, right)");
        let finish = format!("let (actual, state) = recovery.{recover}(outcome)");
        let mut main = MAIN
            .replace("recovery.attempt(good, ref diagnostic, left, right)", &call)
            .replace("let (actual, state) = recovery.recover(outcome)", &finish);
        if name == "packaged" {
            main = main.replace("            print_i64(deref deref actual.get())?\n", "");
        }
        assert!(main.contains(&call) && main.contains(&finish));
        let file = directory.write("main.vro", main);
        let binary = directory.build_file(&file, name);
        let output = if name == "packaged" {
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
        MAIN.replace(
            "import \"explicit_pool.vro\" as pool\nimport \"recovery.vro\"\n",
            ""
        )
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
            "            let (actual, state) = recover(outcome)"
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
fn exercise(good:bool)->Result[i64,IoError]{
    var diagnostic=Diagnostic{code:41}
    var first=Diagnostic{code:7};var second=Diagnostic{code:9}
    let outcome=attempt(good,ref diagnostic,ref first,ref second)
    let (actual,_)=recover(outcome)
    diagnostic.code=42
    print_i64(actual.code)?;print_i64(diagnostic.code)?
    Ok(0)
}
fn main()->Result[i64,IoError]{let _=exercise(true)?;exercise(false)}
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
    let aliases = source.replace("ref first,ref second", "ref diagnostic,ref diagnostic");
    reject_at(&aliases, "diagnostic.code=42", "diagnostic.code");
}

#[test]
fn optional_metadata_relay_does_not_invent_hidden_sources_or_erase_real_ones() {
    let directory = Directory::new();
    directory.write("explicit_pool.vro", POOL);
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
            .replace("import \"explicit_pool.vro\" as pool\n", "")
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
fn absent_owner_relay_keeps_the_diagnostic_after_legal_disposal() {
    let directory = Directory::new();
    let binary = directory.build(
        r#"
struct Diagnostic { code: i64 }
struct Observe[origin a] { count: mut[a] i64 }
impl[origin a] Drop for Observe[origin a] {
    fn drop(self: mut Self) { deref self.count = deref self.count + 1 }
}
fn seed[origin a, T](good: bool, note: ref[a] Diagnostic, item: T) -> Result[T, ref[a] Diagnostic] {
    if good { Ok(item) } else { drop(item); Err(note) }
}
fn relay[origin a, T](input: Result[T, ref[a] Diagnostic]) -> Result[T, ref[a] Diagnostic] { input }
fn exercise(good: bool) {
    var count = 0
    var diagnostic = Diagnostic {code: 41}
    let outcome = relay(seed(good, ref diagnostic, Observe {count: mut count}))
    match outcome {
        Ok(item) => { assert(good); assert(deref item.count == 0); drop(item) }
        Err(note) => { assert(not good); assert(count == 1); assert(note.code == 41) }
    }
    assert(count == 1)
    diagnostic.code = 42
}
fn main() { exercise(true); exercise(false) }
"#,
        "absent-owner-relay",
    );
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn retained_diagnostic_copies_outlive_recovery_without_retaining_the_carrier_slot() {
    let source = program().replace(
        "            let (actual, state) = recover(outcome)",
        "            let note = match ref outcome { Ok(_) => { ref diagnostic }, Err(rejected) => { rejected.diagnostic } }\n            let (actual, state) = recover(outcome)\n            print_i64(note.code)?",
    );
    vero::check_source(&source).unwrap();
    let conflict = source.replace(
        "            diagnostic.code = 42",
        "            diagnostic.code = 42; print_i64(note.code)?",
    );
    reject_at(&conflict, "diagnostic.code = 42", "diagnostic.code");
}

fn message_sources(text: bool) -> (String, String) {
    view_sources(
        text,
        include_str!("../fixtures/borrowed_lease_diagnostics/messages.vro"),
        include_str!("../fixtures/borrowed_lease_diagnostics/messages_main.vro"),
    )
}

fn view_sources(text: bool, helper: &str, main: &str) -> (String, String) {
    let mut helper = helper.to_owned();
    let mut main = main.to_owned();
    if text {
        helper = helper
            .replace("ByteView", "TextView")
            .replace(".at(0)", ".count_scalars()");
        main = main
            .replace(
                "message:message.view()",
                "message:(TextView.validate(message.view()) catch _=>{return Ok(5)})",
            )
            .replace(
                "let message_view=message.view()",
                "let message_view=TextView.validate(message.view()) catch _=>{return Ok(5)}",
            )
            .replace(
                "let fallback_view=fallback.view()",
                "let fallback_view=TextView.validate(fallback.view()) catch _=>{return Ok(6)}",
            )
            .replace("print_view(saved)", "print_view(saved.as_bytes())")
            .replace("ByteView", "TextView")
            .replace("message.push(33)", "message.push(255)");
    }
    (helper, main)
}

fn message_program(helper: &str, main: &str) -> String {
    format!(
        "{POOL}\n{helper}\n{}",
        main.replace(
            "import \"explicit_pool.vro\" as pool\nimport \"messages.vro\"\n",
            ""
        )
        .replace("pool.", "")
        .replace("messages.", "")
    )
}

#[test]
fn imported_message_views_compose_with_recovery_and_explicit_release() {
    for text in [false, true] {
        let (helper, main) = message_sources(text);
        let directory = Directory::new();
        directory.write("explicit_pool.vro", POOL);
        directory.write("messages.vro", &helper);
        vero::check_source(&message_program(&helper, &main)).unwrap();
        let conflict = message_program(&helper, &main).replace(
            "            let (actual,state)=recover(outcome)",
            "            message.push(44).unwrap()\n            let (actual,state)=recover(outcome)",
        );
        reject_at(&conflict, "message.push(44).unwrap()", "message.push");
        let mut driver = String::new();
        let mut calls = String::new();
        let mut expected = Vec::new();
        for (name, attempt, recover) in [
            ("direct", "attempt", "recover"),
            ("nested", "stage", "finish"),
            ("packaged", "package", "unpack"),
        ] {
            let mut main = main
                .replace(
                    "messages.attempt(good,diagnostic,left,right)",
                    &format!("messages.{attempt}(good,diagnostic,left,right)"),
                )
                .replace(
                    "let (actual,state)=messages.recover(outcome)",
                    &format!("let (actual,state)=messages.{recover}(outcome)"),
                );
            if name == "packaged" {
                main = main.replace("            print_i64(deref deref actual.get())?\n", "");
            }
            assert!(
                main.contains(&format!("messages.{attempt}(good,diagnostic,left,right)"))
                    && main.contains(&format!("messages.{recover}(outcome)"))
            );
            // Keep each client in a separate module but link all three routes once.
            assert_eq!(main.matches("fn main()").count(), 1);
            let module = main.replace("fn main()", "pub fn run()");
            directory.write(&format!("{name}.vro"), module);
            driver.push_str(&format!("import \"{name}.vro\"\n"));
            calls.push_str(&format!("    assert({name}.run()? == 0)\n"));
            for _ in 0..2 {
                expected.extend_from_slice(if name == "packaged" {
                    b"7\n9\n24\nm"
                } else {
                    b"7\n7\n9\n24\nm"
                });
                expected.extend_from_slice(if text { b"\xff\n" } else { b"!\n" });
            }
        }
        driver.push_str(&format!(
            "fn main() -> Result[i64,IoError] {{\n{calls}    Ok(0)\n}}"
        ));
        let binary = directory.build(&driver, "message-recovery");
        expect(&Command::new(binary).output().unwrap(), 0, &expected, b"");
    }
}

#[test]
fn copied_message_views_outlive_carriers_and_retain_their_backing() {
    for text in [false, true] {
        let (helper, main) = message_sources(text);
        let fallback = if text {
            "(TextView.validate(message.view()) catch _=>{return Ok(5)})"
        } else {
            "message.view()"
        };
        let observed = if text { "saved.as_bytes()" } else { "saved" };
        let main = main.replace("            let (actual,state)=messages.recover(outcome)", &format!("            let saved=match ref outcome{{Ok(_)=>{{{fallback}}},Err(rejected)=>{{rejected.diagnostic.message}}}}\n            let (actual,state)=messages.recover(outcome)\n            print_view({observed})?;print_view(b\"\\n\")?"));
        let directory = Directory::new();
        directory.write("explicit_pool.vro", POOL);
        directory.write("messages.vro", &helper);
        let file = directory.write("main.vro", &main);
        let binary = directory.build_file(&file, "copied");
        let mut expected = b"m\n7\n7\n9\n24\nm".to_vec();
        expected.extend_from_slice(if text { b"\xff\n" } else { b"!\n" });
        expect(
            &Command::new(binary).output().unwrap(),
            0,
            &expected.repeat(2),
            b"",
        );
        let mutation = if text {
            "message.push(255).unwrap()"
        } else {
            "message.push(33).unwrap()"
        };
        let conflict = message_program(&helper, &main)
            .replace(mutation, &format!("{mutation};print_view({observed})?"));
        reject_at(&conflict, mutation, "message.push");
    }
}

#[test]
fn known_message_ports_do_not_become_opaque_view_suppliers_or_erase_acquisition_loans() {
    for text in [false, true] {
        let (helper, _) = message_sources(text);
        let view = |owner: &str| {
            if text {
                format!("(TextView.validate({owner}.view()) catch _=>{{return Ok(1)}})")
            } else {
                format!("{owner}.view()")
            }
        };
        let observed = if text { "actual.as_bytes()" } else { "actual" };
        let source = format!(
            r#"{helper}
fn exercise(good:bool)->Result[i64,IoError]{{
    var message=Bytes.new();message.push(109).unwrap()
    var first=Bytes.new();first.push(97).unwrap();var second=Bytes.new();second.push(98).unwrap()
    let message_view={}
    let first_view={};let second_view={}
    let diagnostic=Diagnostic{{code:41,message:message_view}}
    let outcome=attempt(good,diagnostic,first_view,second_view)
    let (actual,_)=recover(outcome)
    message.push(33).unwrap()
    print_view({observed})?;print_view(message.view())?;print_view(b"\n")?
    Ok(0)
}}
fn main()->Result[i64,IoError]{{let _=exercise(true)?;exercise(false)}}"#,
            view("message"),
            view("first"),
            view("second")
        );
        let directory = Directory::new();
        let file = directory.write("main.vro", &source);
        let binary = directory.build_file(&file, "same-type");
        expect(
            &Command::new(binary).output().unwrap(),
            0,
            b"am!\nam!\n",
            b"",
        );
        let aliases = source.replace(
            "diagnostic,first_view,second_view",
            "diagnostic,message_view,message_view",
        );
        reject_at(&aliases, "message.push(33).unwrap()", "message.push");
        let acquisition = format!(
            r#"{helper}
fn main()->Result[i64,IoError]{{
    var first=Bytes.new();first.push(109).unwrap();let second=Bytes.new()
    let diagnostic=Diagnostic{{code:41,message:{}}}
    let _=attempt(false,diagnostic,first,second)
    Ok(0)
}}"#,
            view("first")
        );
        reject_at(&acquisition, "first,second", "first");
    }
}

#[test]
fn indirect_message_copies_outlive_diagnostic_slots_but_not_their_backing() {
    for text in [false, true] {
        let (helper, main) = view_sources(
            text,
            include_str!("../fixtures/borrowed_lease_diagnostics/indirect.vro"),
            include_str!("../fixtures/borrowed_lease_diagnostics/indirect_main.vro"),
        );
        let directory = Directory::new();
        directory.write("explicit_pool.vro", POOL);
        directory.write("messages.vro", &helper);
        let file = directory.write("main.vro", &main);
        let binary = directory.build_file(&file, "indirect");
        let mut expected = b"m\n7\n7\n9\n24\nm".to_vec();
        expected.extend_from_slice(if text { b"\xff\n" } else { b"!\n" });
        expect(
            &Command::new(binary).output().unwrap(),
            0,
            &expected.repeat(2),
            b"",
        );
        let original = message_program(&helper, &main);
        let mutation = if text {
            "message.push(255).unwrap()"
        } else {
            "message.push(33).unwrap()"
        };
        let observed = if text { "saved.as_bytes()" } else { "saved" };
        let conflict = original.replace(mutation, &format!("{mutation};print_view({observed})?"));
        reject_at(&conflict, mutation, "message.push");

        if !text {
            // This borrow is of the diagnostic slot, not of its view's backing.
            let retained = original
                .replace("let (actual,state)=recover(outcome)", "let note=match ref outcome{Ok(_)=>{ref diagnostic},Err(rejected)=>{rejected.diagnostic}}\n                let (actual,state)=recover(outcome)")
                .replace("diagnostic.code=42", "diagnostic.code=42;print_i64(note.code)?");
            reject_at(&retained, "diagnostic.code=42", "diagnostic.code");
        }

        let declaration = if text {
            "let message_view=TextView.validate(message.view()) catch _=>{return Ok(5)}"
        } else {
            "let message_view=message.view()"
        };
        let outside = original
            .replace(declaration, "let message_view=outside")
            .replace(
                "var message=Bytes.new();message.push(109).unwrap()",
                &format!(
                    "var message=Bytes.new();message.push(109).unwrap()\n    {}",
                    declaration.replace("message_view", "outside")
                ),
            )
            .replace(
                mutation,
                &format!(
                    "{mutation};print_view({})?",
                    if text {
                        "outside.as_bytes()"
                    } else {
                        "outside"
                    }
                ),
            );
        reject_at(&outside, mutation, "message.push");
    }
}

#[test]
fn indirect_metadata_keeps_opaque_suppliers_and_acquisition_loans_distinct() {
    let helper = include_str!("../fixtures/borrowed_lease_diagnostics/indirect.vro");
    let source = format!(
        r#"{helper}
fn exercise(good:bool)->Result[i64,IoError]{{
    var message=Bytes.new();message.push(109).unwrap()
    var first_data=Bytes.new();first_data.push(97).unwrap();var second_data=Bytes.new();second_data.push(98).unwrap()
    var diagnostic=Diagnostic{{code:41,message:message.view()}}
    let first=Diagnostic{{code:7,message:first_data.view()}}
    let second=Diagnostic{{code:9,message:second_data.view()}}
    let outcome=attempt(good,ref diagnostic,ref first,ref second)
    let (actual,_)=recover(outcome)
    diagnostic.code=42
    message.push(33).unwrap()
    print_view(actual.message)?;print_view(message.view())?;print_view(b"\n")?
    Ok(0)
}}
fn main()->Result[i64,IoError]{{let _=exercise(true)?;exercise(false)}}
"#
    );
    let directory = Directory::new();
    let file = directory.write("main.vro", &source);
    let binary = directory.build_file(&file, "same-referent");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"am!\nam!\n",
        b"",
    );
    let aliases = source.replace("ref first,ref second", "ref diagnostic,ref diagnostic");
    reject_at(&aliases, "diagnostic.code=42", "diagnostic.code");

    let acquisition = format!(
        r#"{helper}
fn main()->Result[i64,IoError]{{
    var first=Bytes.new();first.push(109).unwrap();let second=Bytes.new()
    let diagnostic=Diagnostic{{code:41,message:first.view()}}
    let _=attempt(false,ref diagnostic,first,second)
    Ok(0)
}}"#
    );
    reject_at(&acquisition, "first,second", "first");

    let shared_data = format!(
        r#"{helper}
fn main()->Result[i64,IoError]{{
    var message=Bytes.new();message.push(109).unwrap()
    let view=message.view()
    var diagnostic=Diagnostic{{code:41,message:view}}
    let (actual,_)=recover(attempt(false,ref diagnostic,view,view))
    diagnostic.code=42
    print_view(actual)?;message.push(33).unwrap()
    Ok(0)
}}"#
    );
    vero::check_source(&shared_data).unwrap();
    let conflict = shared_data.replace(
        "message.push(33).unwrap()",
        "message.push(33).unwrap();print_view(actual)?",
    );
    reject_at(&conflict, "message.push(33).unwrap()", "message.push");
}

#[test]
fn indirect_optional_message_fields_preserve_present_and_absent_data() {
    for text in [false, true] {
        let (helper, main) = view_sources(
            text,
            include_str!("../fixtures/borrowed_lease_diagnostics/indirect_optional.vro"),
            include_str!("../fixtures/borrowed_lease_diagnostics/indirect_optional_main.vro"),
        );
        let directory = Directory::new();
        directory.write("explicit_pool.vro", POOL);
        directory.write("messages.vro", &helper);
        let file = directory.write("main.vro", &main);
        let binary = directory.build_file(&file, "optional");
        let mut suffix = b"7\n7\n9\n24\nm".to_vec();
        suffix.extend_from_slice(if text { b"\xff\n" } else { b"!\n" });
        let mut expected = Vec::new();
        for head in [b"m\n", b"m\n", b"m\n", b"n\n"] {
            expected.extend_from_slice(head);
            expected.extend_from_slice(&suffix);
        }
        expect(&Command::new(binary).output().unwrap(), 0, &expected, b"");
        let mutation = if text {
            "message.push(255).unwrap()"
        } else {
            "message.push(33).unwrap()"
        };
        let observed = if text { "saved.as_bytes()" } else { "saved" };
        let conflict = message_program(&helper, &main)
            .replace(mutation, &format!("{mutation};print_view({observed})?"));
        reject_at(&conflict, mutation, "message.push");
    }
}

fn joint_message_sources(text: bool) -> (String, String) {
    let mut helper = include_str!("../fixtures/borrowed_lease_diagnostics/joint.vro").to_owned();
    let mut main = include_str!("../fixtures/borrowed_lease_diagnostics/joint_main.vro").to_owned();
    if text {
        helper = helper.replace("ByteView", "TextView");
        for (name, literal) in [("first", "N"), ("second", "M")] {
            helper = helper.replace(
                &format!("let {name} = b\"{literal}\""),
                &format!("let {name} = TextView.validate(b\"{literal}\") catch _ => {{ return Err(Rejected {{ item, state, metadata }}) }}"),
            );
        }
        main = main
            .replace("ByteView", "TextView")
            .replace("seed.len()", "seed.count_scalars()")
            .replace("print_view(view)", "print_view(view.as_bytes())")
            .replace(
                "exercise(seed.view(),",
                "exercise(TextView.validate(seed.view()) catch _ => { return Ok(5) },",
            );
    }
    (helper, main)
}

#[test]
fn joint_owner_and_sourceless_message_results_preserve_the_call_boundary() {
    for text in [false, true] {
        let (helper, main) = joint_message_sources(text);
        let directory = Directory::new();
        directory.write("joint.vro", helper);
        let file = directory.write("main.vro", main);
        let binary = directory.build_file(&file, "joint");
        expect(
            &Command::new(binary).output().unwrap(),
            0,
            b"17\n18\n10\n17\n29\nNM18\n30\n",
            b"",
        );
    }
}

#[test]
fn joint_results_do_not_restore_parent_authority_or_release_message_suppliers() {
    for text in [false, true] {
        let (helper, main) = joint_message_sources(text);
        let source = format!(
            "{helper}\n{}",
            main.replace("import \"joint.vro\"\n", "")
                .replace("joint.", "")
        );
        if !text {
            let conflict = source.replace(
                "    match outcome {",
                "    deref parent = 99\n    match outcome {",
            );
            reject_at(&conflict, "deref parent = 99", "deref parent");
        }

        // Even a producer that installs literals can retain either old supplier
        // under its public type. The caller may not use its private body.
        let view = if text {
            "TextView.validate(seed.view()) catch _ => { return Ok(6) }"
        } else {
            "seed.view()"
        };
        let mut valid = String::new();
        for (name, first, second) in [
            ("left_supplier", format!("Ok({view})"), "Err(0)".to_owned()),
            ("right_supplier", "Err(0)".to_owned(), format!("Ok({view})")),
        ] {
            let body = format!(
                "\nfn {name}()->Result[i64,IoError]{{\n    var x=1;var y=2\n    var seed=Bytes.new();seed.push(65).unwrap()\n    let outcome=forward(false,Batch{{first:{first},second:{second}}},mut x,mut y)\n    let _=outcome\n    Ok(0)\n}}"
            );
            let invalid = body.replace(
                "    let _=outcome",
                "    seed.push(67).unwrap()\n    let _=outcome",
            );
            reject_at(
                &format!("{helper}{invalid}"),
                "seed.push(67).unwrap()",
                "seed.push",
            );
            valid.push_str(&body);
        }
        vero::check_source(&format!("{helper}{valid}")).unwrap();
    }
}

#[test]
fn collapsed_message_tags_preserve_independent_lease_release() {
    let helper = include_str!("../fixtures/borrowed_lease_diagnostics/joint.vro");
    let source = format!(
        r#"{POOL}
{helper}
struct Refused[origin data,T,U]{{item:T,state:U,metadata:Batch[origin data]}}
fn route[origin data,T,U](good:bool,metadata:Batch[origin data],item:T,state:U)->Result[(T,U),Refused[origin data,T,U]]{{
    let _=metadata
    if good{{Ok((item,state))}}
    else{{Err(Refused{{item,state,metadata:Batch{{first:Ok(b"N"),second:Ok(b"M")}}}})}}
}}
fn exercise(good:bool,present:bool)->Result[i64,IoError]{{
    var first=Bytes.new();first.push(97).unwrap()
    var second=Bytes.new();second.push(98).unwrap()
    {{
        var a=Pool.new(first.view());var b=Pool.new(second.view())
        {{
            let left=a.checkout() catch _=>{{return Ok(1)}}
            let right=b.checkout() catch _=>{{return Ok(2)}}
            let metadata=Batch{{
                first:if present{{Ok(first.view())}}else{{Err(0)}},
                second:if present{{Ok(second.view())}}else{{Err(0)}}
            }}
            let outcome=route(good,metadata,left,right)
            let (item,state)=match outcome{{
                Ok((item,state))=>{{print_view(deref item.get())?;(item,state)}},
                Err(Refused{{item,state,metadata}})=>{{
                    let _=metadata
                    print_view(deref item.get())?;print_view(deref state.get())?
                    (item,state)
                }}
            }}
            item.release()
            state.release()
        }}
        {{let lease=a.checkout() catch _=>{{return Ok(3)}};print_view(deref lease.get())?;lease.release()}}
        {{let lease=b.checkout() catch _=>{{return Ok(4)}};print_view(deref lease.get())?;lease.release()}}
    }}
    first.push(33).unwrap();second.push(33).unwrap()
    print_view(first.view())?;print_view(second.view())?;print_view(b"\n")?
    Ok(0)
}}
fn main()->Result[i64,IoError]{{
    let _=exercise(true,true)?;let _=exercise(true,false)?
    let _=exercise(false,true)?;exercise(false,false)
}}
"#
    );
    let directory = Directory::new();
    let binary = directory.build(&source, "released-views");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"aaba!b!\naaba!b!\nababa!b!\nababa!b!\n",
        b"",
    );
    for (operation, access) in [
        ("first.push(67).unwrap()", "first.push"),
        ("second.push(67).unwrap()", "second.push"),
    ] {
        let conflict = source.replace(
            "        {let lease=a.checkout()",
            &format!("        {operation}\n        {{let lease=a.checkout()"),
        );
        reject_at(&conflict, operation, access);
    }
}

#[test]
fn shared_message_batches_with_opaque_owners_do_not_expand_metadata_case_products() {
    let fields = (0..10)
        .map(|index| format!("f{index}:Result[ByteView[origin a],i64]"))
        .collect::<Vec<_>>()
        .join(",");
    let source = format!(
        "struct Batch[origin a]{{{fields}}}\nstruct Rejected[origin a,T]{{item:T,state:T,meta:Batch[origin a]}}\nfn attempt[origin a,T](ok:bool,meta:Batch[origin a],item:T,state:T)->Result[T,Rejected[origin a,T]]{{\n if ok{{let _=state;let _=meta;Ok(item)}}else{{Err(Rejected{{item,state,meta}})}}\n}}\nfn forward[origin a](meta:Batch[origin a],left:mut[a] i64,right:mut[a] i64)->Result[mut[a] i64,Rejected[origin a,mut[a] i64]]{{\n attempt(false,meta,left,right)\n}}"
    );
    vero::check_source(&source).unwrap();
}

#[test]
fn known_only_message_batches_do_not_expand_opaque_owner_cases() {
    // Known Shared ports need ordinary reference analysis, not a Cartesian
    // product of source/result tags for an interface with no opaque owners.
    let fields = (0..10)
        .map(|index| format!("f{index}:Result[ByteView[origin a],i64]"))
        .collect::<Vec<_>>()
        .join(",");
    let source = format!(
        "struct Batch[origin a]{{{fields}}}
fn relay[origin a,T](batch:Batch[origin a])->Batch[origin a]{{batch}}
fn forward[origin a](batch:Batch[origin a])->Batch[origin a]{{relay[origin a,i64](batch)}}
fn main()->i64{{0}}"
    );
    vero::check_source(&source).unwrap();
}
