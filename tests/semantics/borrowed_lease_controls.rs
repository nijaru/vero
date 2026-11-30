use crate::support::{Directory, expect};
use std::process::Command;

const POOL: &str = include_str!("../../examples/resources/explicit_pool.vro");
const RECOVERY: &str = include_str!("../fixtures/borrowed_lease_recovery/recovery.vro");
const CONTROLS: &str = r#"
pub struct Decision { pub allow: bool }
pub fn scalar_control[T, U](good: ref bool, item: T, state: U) -> Result[(T, U), Rejected[T, U]] {
    attempt(deref good, item, state)
}
pub fn record_control[T, U](good: ref Decision, item: T, state: U) -> Result[(T, U), Rejected[T, U]] {
    attempt(good.allow, item, state)
}
pub fn package_control[T, U](good: ref Decision, item: T, state: U) -> Result[Rejected[T, U], (T, U)] {
    package(good.allow, item, state)
}
"#;

#[test]
fn imported_shared_controls_preserve_recovery_and_release_argument_loans() {
    let directory = Directory::new();
    directory.write("explicit_pool.vro", POOL);
    directory.write("recovery.vro", format!("{RECOVERY}\n{CONTROLS}"));
    let original = include_str!("../fixtures/borrowed_lease_recovery/main.vro");
    for (name, helper, setup, argument, change) in [
        (
            "scalar",
            "scalar_control",
            "var control=good",
            "ref control",
            "control=false",
        ),
        (
            "record",
            "record_control",
            "var control=recovery.Decision{allow:good}",
            "ref control",
            "control.allow=false",
        ),
        (
            "temporary",
            "record_control",
            "",
            "ref recovery.Decision{allow:good}",
            "",
        ),
    ] {
        let call = format!("recovery.{helper}({argument}, left, right)");
        let main = original
            .replace(
                "var x = 7; var y = 9",
                &format!("var x = 7; var y = 9; {setup}"),
            )
            .replace(
                "recovery.attempt(good, left, right)",
                &format!("{call}; {change}"),
            );
        assert!(main.contains(&call));
        let file = directory.write("main.vro", main);
        let binary = directory.build_file(&file, &format!("{name}-control"));
        expect(
            &Command::new(binary).output().unwrap(),
            0,
            b"7\n7\n9\n24\n7\n7\n9\n24\n",
            b"",
        );
    }
    let main = original
        .replace("var x = 7; var y = 9", "var x = 7; var y = 9; var control=recovery.Decision{allow:good}")
        .replace(
            "let outcome = recovery.attempt(good, left, right)\n            let (actual, state) = recovery.recover(outcome)\n            state.release()\n            print_i64(deref deref actual.get())?\n            actual.release()",
            r#"let outcome = recovery.package_control(ref control, left, right)
            control.allow=false
            let (item, state) = match outcome {
                Ok(value) => { (value.item, value.state) }
                Err(value) => { value }
            }
            item.release()
            state.release()"#,
        );
    assert!(main.contains("recovery.package_control(ref control, left, right)"));
    assert!(!main.contains("recovery.recover(outcome)"));
    let file = directory.write("main.vro", main);
    let binary = directory.build_file(&file, "package-control");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"7\n9\n24\n7\n9\n24\n",
        b"",
    );
}

fn program(before: &str, argument: &str, between: &str, retained: &str, after: &str) -> String {
    format!(
        r#"
{POOL}
{RECOVERY}
{CONTROLS}
fn main()->Result[i64,IoError]{{
    var x=7;var y=9;var control=true
    {before}
    {{
        var a=Pool.new(mut x);var b=Pool.new(mut y)
        {{
            let left=a.checkout() catch _=>{{return Ok(1)}}
            let right=b.checkout() catch _=>{{return Ok(2)}}
            let outcome=scalar_control({argument},left,right)
            {between}
            let (actual,state)=recover(outcome)
            {retained}
            state.release()
            print_i64(deref deref actual.get())?
            actual.release()
        }}
        {after}
        {{let lease=a.checkout() catch _=>{{return Ok(3)}};print_i64(deref deref lease.get())?;lease.release()}}
        {{let lease=b.checkout() catch _=>{{return Ok(4)}};print_i64(deref deref lease.get())?;lease.release()}}
    }}
    x=11;y=13
    Ok(0)
}}
"#
    )
}

fn reject_at(source: &str, operation: &str, access: &str) {
    let error = vero::check_source(source)
        .err()
        .expect("a retained actual loan must prevent this access");
    assert_eq!(error.code, "B002", "{error:?}");
    let start = source.rfind(operation).unwrap() + operation.find(access).unwrap();
    assert_eq!(
        (error.span.start, error.span.end),
        (start, start + access.len()),
        "{error:?}"
    );
}

#[test]
fn shared_controls_do_not_select_private_owner_fates_or_end_backing_loans() {
    vero::check_source(&program("", "ref control", "", "", "")).unwrap();
    for (between, retained, after, operation, access) in [
        (
            "let _=a.checkout()",
            "",
            "",
            "let _=a.checkout()",
            "a.checkout",
        ),
        (
            "let _=b.checkout()",
            "",
            "",
            "let _=b.checkout()",
            "b.checkout",
        ),
        (
            "",
            "let _=a.checkout()",
            "",
            "let _=a.checkout()",
            "a.checkout",
        ),
        (
            "",
            "let _=b.checkout()",
            "",
            "let _=b.checkout()",
            "b.checkout",
        ),
        ("", "", "x=21", "x=21", "x"),
        ("", "", "y=23", "y=23", "y"),
    ] {
        reject_at(
            &program("", "ref control", between, retained, after),
            operation,
            access,
        );
    }
}

#[test]
fn acquiring_a_shared_control_does_not_end_an_outside_holder() {
    let source = program(
        "let outside=ref control",
        "outside",
        "",
        "",
        "control=false;print_i64(if deref outside{1}else{0})?",
    );
    reject_at(&source, "control=false", "control");
}

#[test]
fn a_control_view_into_an_owned_argument_still_prevents_acquisition() {
    let source = format!(
        r#"
{POOL}
{RECOVERY}
{CONTROLS}
fn main()->Result[i64,IoError]{{
    var x=Decision{{allow:true}};var y=Decision{{allow:false}}
    var a=Pool.new(mut x);var b=Pool.new(mut y)
    let left=a.checkout() catch _=>{{return Ok(1)}}
    let right=b.checkout() catch _=>{{return Ok(2)}}
    let observer=ref deref deref left.get()
    let outcome=record_control(observer,left,right)
    let (item,state)=recover(outcome)
    item.release()
    state.release()
    Ok(0)
}}
"#
    );
    reject_at(&source, "record_control(observer,left,right)", "left");
}
