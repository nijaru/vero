use crate::support::{Directory, expect};
use std::process::Command;

const RECOVERY: &str = include_str!("../fixtures/borrowed_lease_recovery/recovery.vro");
const POOL: &str = include_str!("../../examples/resources/explicit_pool.vro");

// The single-parameter case can still discard a state whose cleanup does not
// publish. Keep that distinct from the two independent owner routes in RECOVERY.
const DISCARDING_RECOVERY: &str = r#"
struct Rejected[T] { item: T, state: T }
fn attempt[T](good: bool, item: T, state: T) -> Result[T, Rejected[T]] {
    let current = (if good { Ok(item) } else { Err(item) }) catch item => {
        return Err(Rejected { item, state })
    }
    drop(state)
    Ok(current)
}
fn recover[T](input: Result[T, Rejected[T]]) -> T {
    input catch Rejected { item, state } => { drop(state); item }
}
"#;

#[test]
fn imported_recovery_returns_both_owners_for_explicit_release() {
    let directory = Directory::new();
    directory.write("explicit_pool.vro", POOL);
    directory.write("recovery.vro", RECOVERY);
    let main = include_str!("../fixtures/borrowed_lease_recovery/main.vro");
    let packaged = main.replace(
        "let outcome = recovery.attempt(good, left, right)\n            let (actual, state) = recovery.recover(outcome)\n            state.release()\n            print_i64(deref deref actual.get())?\n            actual.release()",
        r#"let (item, state) = match recovery.package(good, left, right) {
                Ok(value) => { (value.item, value.state) }
                Err(value) => { value }
            }
            item.release()
            state.release()"#,
    );
    assert_ne!(packaged, main);
    for (name, source, output) in [
        ("recovery", main.to_owned(), "7\n7\n9\n24\n7\n7\n9\n24\n"),
        (
            "nested-recovery",
            main.replace("recovery.attempt", "recovery.stage")
                .replace("recovery.recover", "recovery.finish"),
            "7\n7\n9\n24\n7\n7\n9\n24\n",
        ),
        ("packaged-recovery", packaged, "7\n9\n24\n7\n9\n24\n"),
    ] {
        let file = directory.write("main.vro", source);
        expect(
            &Command::new(env!("CARGO_BIN_EXE_vero"))
                .arg("check")
                .arg(&file)
                .output()
                .unwrap(),
            0,
            b"checked 8 source file(s)\n", // The pool's owning loop loads std.iter.
            b"",
        );
        let binary = directory.build_file(&file, name);
        expect(
            &Command::new(binary).output().unwrap(),
            0,
            output.as_bytes(),
            b"",
        );
    }
}

#[test]
fn rigid_owner_colors_do_not_merge_when_actual_resource_types_coincide() {
    let directory = Directory::new();
    directory.write("explicit_pool.vro", POOL);
    directory.write("recovery.vro", RECOVERY);
    let main = include_str!("../fixtures/borrowed_lease_recovery/distinct.vro");
    let file = directory.write("main.vro", main);
    let binary = directory.build_file(&file, "distinct-recovery");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"9\n7\n7\n",
        b"",
    );
}

fn program(before: &str, between: &str, retained: &str, after: &str) -> String {
    format!(
        r#"
{POOL}
{RECOVERY}
fn main()->Result[i64,IoError]{{
    var x=7;var y=9
    {{
        var a=Pool.new(mut x);var b=Pool.new(mut y)
        {{
            let left=a.checkout() catch _=>{{return Ok(1)}}
            let right=b.checkout() catch _=>{{return Ok(2)}}
            {before}
            let outcome=attempt(true,left,right)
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

#[test]
fn public_recovery_fates_retain_both_receivers_and_returned_backings() {
    vero::check_source(&program("", "", "", "")).unwrap();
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
        let source = program("", between, retained, after);
        let start = source.rfind(operation).unwrap() + operation.find(access).unwrap();
        let error = vero::check_source(&source)
            .err()
            .expect("retained leases and their released payloads still borrow storage");
        assert_eq!(error.code, "B002", "{error:?}: {operation}");
        assert_eq!(
            (error.span.start, error.span.end),
            (start, start + access.len()),
            "{error:?}"
        );
    }
}

#[test]
fn recovery_cannot_acquire_an_owner_with_a_live_getter_view() {
    let source = program(
        "let held=left.get()",
        "print_i64(deref deref held)?",
        "",
        "",
    );
    let start = source.rfind("attempt(true,left,right)").unwrap() + "attempt(true,".len();
    let error = vero::check_source(&source)
        .err()
        .expect("the generic header cannot consume a borrowed lease");
    assert_eq!(error.code, "B002", "{error:?}");
    assert_eq!(
        (error.span.start, error.span.end),
        (start, start + "left".len()),
        "{error:?}"
    );

    let source = program(
        "",
        "let held=match ref outcome{Ok((item,_))=>{item.get()},Err(Rejected{item,state:_})=>{item.get()}}",
        "print_i64(deref deref held)?",
        "",
    );
    let start = source.rfind("recover(outcome)").unwrap() + "recover(".len();
    let error = vero::check_source(&source)
        .err()
        .expect("recovery cannot evacuate a borrowed sum's owner");
    assert_eq!(error.code, "B002", "{error:?}");
    assert_eq!(
        (error.span.start, error.span.end),
        (start, start + "outcome".len()),
        "{error:?}"
    );
}

#[test]
fn same_type_recovery_drops_unused_state_at_the_consuming_call() {
    let source = format!(
        r#"
{DISCARDING_RECOVERY}
struct Observe {{ value: i64 }}
impl Drop for Observe {{ fn drop(self: mut Self) {{ let _ = print_i64(self.value) }} }}
fn exercise(good: bool) -> Result[void, IoError] {{
    let outcome = attempt(good, Observe {{value: 7}}, Observe {{value: 9}})
    print_i64(100)?
    let item = recover(outcome)
    print_i64(item.value)?
    drop(item)
    Ok(())
}}
fn main() -> Result[i64, IoError] {{ exercise(true)?; exercise(false)?; Ok(0) }}
"#,
    );
    let directory = Directory::new();
    let binary = directory.build(&source, "same-type-recovery");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"9\n100\n7\n7\n100\n9\n7\n7\n",
        b"",
    );
}

#[test]
fn recovery_keeps_empty_and_inactive_opaque_values_as_whole_owners() {
    let source = format!(
        r#"
{DISCARDING_RECOVERY}
fn main()->Result[i64,IoError]{{
    let empty:List[i64]=List[_].new()
    var full:List[i64]=List[_].new();full.try_push(7).unwrap()
    let outcome=attempt(false,empty,full)
    let kept=recover(outcome)
    print_i64(i64.from(kept.len()))?
    let empty:Result[Bytes,i64]=Err(3)
    let full:Result[Bytes,i64]=Ok(Bytes.new())
    let kept=recover(attempt(false,empty,full))
    match kept{{Ok(value)=>{{print_i64(i64.from(value.len()))?}},Err(code)=>{{print_i64(code)?}}}}
    Ok(0)
}}
"#
    );
    let directory = Directory::new();
    let binary = directory.build(&source, "empty-opaque-recovery");
    expect(&Command::new(binary).output().unwrap(), 0, b"0\n3\n", b"");
}

#[test]
fn concrete_unknown_sum_entries_preserve_returned_reference_provenance() {
    let source = format!(
        r#"
{DISCARDING_RECOVERY}
fn relay[origin a](input:Result[mut[a] i64,Rejected[mut[a] i64]])->mut[a] i64{{recover(input)}}
fn produce[origin a](good:bool,left:mut[a] i64,right:mut[a] i64)->Result[mut[a] i64,Rejected[mut[a] i64]]{{
    if good{{let _=right;Ok(left)}}else{{Err(Rejected{{item:left,state:right}})}}
}}
@derive(Copy) struct CopyRejected[T]{{item:T,state:T}}
fn copy_recover[T](input:Result[T,CopyRejected[T]])->T{{input catch CopyRejected{{item,state}}=>{{let _=state;item}}}}
fn read[origin a](input:ref Result[ref[a] i64,CopyRejected[ref[a] i64]])->ref[a] i64{{copy_recover(deref input)}}
fn main()->Result[i64,IoError]{{
    var x=7;var y=9
    let actual=relay(Err(Rejected{{item:mut x,state:mut y}}))
    deref actual=8
    let _=actual
    let actual=recover(produce(true,mut x,mut y))
    deref actual=10
    let _=actual
    let input=Err(CopyRejected{{item:ref x,state:ref y}})
    print_i64(deref read(ref input))?
    print_i64(x+y)?
    Ok(0)
}}
"#
    );
    let directory = Directory::new();
    let binary = directory.build(&source, "concrete-recovery-relay");
    expect(&Command::new(binary).output().unwrap(), 0, b"10\n19\n", b"");
}

#[test]
fn incompatible_owner_case_pairs_share_the_alternative_work_budget() {
    let mut source = String::from("enum C0[T]{A(T),B(T)}\n");
    for depth in 1..=9 {
        let inner = depth - 1;
        source.push_str(&format!(
            "enum C{depth}[T]{{A(C{inner}[T]),B(C{inner}[T])}}\n"
        ));
    }
    // Each side has 1,024 cases, but none can supply the other's color.
    // Even candidates that produce no image must consume bounded work.
    source
        .push_str("fn impossible[T,U](input:C9[T])->C9[U]{impossible(input)}\nfn main()->i64{0}\n");
    let error = vero::check_source(&source)
        .err()
        .expect("incompatible alternatives must not bypass the work budget");
    assert_eq!(error.code, "T010", "{error:?}");
    assert!(error.message.contains("implementation budget"), "{error:?}");
    let start = source.find("impossible(input)").unwrap();
    assert_eq!(
        (error.span.start, error.span.end),
        (start, start + "impossible(input)".len()),
        "{error:?}"
    );
}

#[test]
fn recovered_copy_values_do_not_consume_outside_shared_holders() {
    let source = format!(
        r#"
{DISCARDING_RECOVERY}
fn main()->i64{{
    var x=7;var y=9
    let left=ref x;let right=ref y
    let actual=recover(attempt(true,left,right))
    let _=actual
    x=11
    deref left+deref right
}}
"#
    );
    let error = vero::check_source(&source)
        .err()
        .expect("an acquired Copy cannot erase the original holder");
    let start = source.rfind("x=11").unwrap();
    assert_eq!(error.code, "B002", "{error:?}");
    assert_eq!(
        (error.span.start, error.span.end),
        (start, start + 1),
        "{error:?}"
    );
}
