use crate::rejected_at;
use crate::support::{Directory, expect};
use std::process::Command;

#[test]
fn target_parameters_share_the_reference_abi_and_preserve_replacement_cleanup() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/borrowed_parameters.vro"),
        "borrowed-parameters",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"90\n1\n90\n2\n3\n",
        b"",
    );
}

#[test]
fn target_parameters_do_not_expose_the_hidden_slot_or_erase_loans() {
    for (source, code, message, operation) in [
        (
            "fn invalid(ref value: i64) { value = 3 }",
            "B004",
            "modification requires",
            "value = 3",
        ),
        (
            "fn invalid(mut value: Bytes) -> Bytes { value }",
            "B001",
            "cannot extract ownership from borrowed storage",
            "value }",
        ),
        (
            "fn invalid(ref slot: mut i64) { deref slot = 3 }",
            "B004",
            "modification requires",
            "deref slot = 3",
        ),
        (
            "fn invalid(mut value: int) { let child = mut value; value = 4; deref child = 2 }",
            "B002",
            "live loan",
            "value = 4",
        ),
        (
            "fn relay(ref x: int) -> ref int { ref x }; fn escape() -> ref[static] int { relay(42) }",
            "B003",
            "does not outlive",
            "relay(42)",
        ),
        (
            "fn invalid(mut value: int) -> mut int { value }",
            "T001",
            "found int",
            "value }",
        ),
    ] {
        rejected_at(source, code, message, operation);
    }
}

#[test]
fn pattern_targets_alias_the_adjusted_layer_and_preserve_cleanup() {
    let source = r#"
struct Token { id: i64 }
impl Drop for Token {
    fn drop(self: mut Token) { let _ = print_i64(self.id) }
}
struct Holder[origin a] { field: mut[a] i64 }
fn main() {
    let left: i64 = 2
    var right: i64 = 3
    let (ref read, mut write, var delta, _) = (ref left, mut right, 1i64, Token { id: 10 })
    delta += read
    write += delta
    let _ = print_i64(right)
    {
        var holder = Holder { field: mut right }
        let Holder { field: mut slot } = mut holder
        deref slot += 1
    }
    let _ = print_i64(right)
    if let Some(mut slot) = Some(mut right) { slot *= 2 }
    match Some((mut right, Token { id: 20 })) {
        Some((mut slot, _)) if slot < 0 => { slot += 900 },
        Some((mut slot, _)) => { slot += 1 },
        .None => {},
    }
    let _ = print_i64(right)
}
"#;
    let formatted = vero::format_source(source).unwrap();
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    let directory = Directory::new();
    let binary = directory.build(&formatted, "pattern-targets");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"10\n6\n7\n20\n15\n",
        b"",
    );
}

#[test]
fn pattern_targets_reject_wrong_access_and_keep_ordinary_storage_restrictions() {
    for (source, code, message, operation) in [
        (
            "fn f(value: (int,)) { let (ref read,) = value; let _ = read }",
            "T001",
            "requires a shared reference",
            "ref read",
        ),
        (
            "fn f(value: (mut int,)) { let (ref read,) = value; let _ = read }",
            "T001",
            "requires a shared reference",
            "ref read",
        ),
        (
            "fn f(value: ref (i64,)) { let (mut write,) = value; write = 3 }",
            "T001",
            "requires an exclusive reference",
            "mut write",
        ),
        (
            "fn f[T](value: (T,)) { let (ref read,) = value; let _ = read }",
            "T001",
            "requires a shared reference",
            "ref read",
        ),
        (
            "fn f(value: (ref int,)) { var (ref read,) = value; let _ = read }",
            "T001",
            "require 'let'",
            "ref read",
        ),
        (
            "fn f(value: Result[ref int,ref int])->int{match value{Ok(ref x)|Err(x)=>x}}",
            "T001",
            "same binding permissions",
            "x)=>x",
        ),
        (
            "fn f(value: mut Bytes) -> Bytes { match value { mut alias => alias } }",
            "B001",
            "cannot extract ownership from borrowed storage",
            "alias }",
        ),
        (
            "fn f(value: ref (mut int,)) { let (ref slot,) = value; deref slot = 7 }",
            "B004",
            "modification requires",
            "deref slot = 7",
        ),
        (
            "fn f(value: (mut int,)) { let (mut x,) = value; let child = mut x; x = 7; deref child = 8 }",
            "B002",
            "live loan",
            "x = 7",
        ),
        (
            "fn edit(v: mut int) -> bool {deref v = 7; true}; fn f(v: Option[mut int]) { match v { Some(mut x) if edit(mut x) => {}, Some(mut x) => {}, .None => {} } }",
            "B004",
            "modification requires",
            "edit(mut x)",
        ),
        (
            "struct Guard[origin a]{port:mut[a] i64};impl[origin a] Drop for Guard[origin a]{fn drop(self:mut Guard[origin a]){}};fn f(value:Guard){let Guard{port:mut x}=value; x=3}",
            "B001",
            "cannot move a field out of a type with custom Drop",
            "mut x",
        ),
    ] {
        let program = format!("{source}\nfn main(){{}}");
        rejected_at(&program, code, message, operation);
    }
}

#[test]
fn formatter_preserves_the_side_of_the_colon_that_has_the_access_prefix() {
    let formatted = vero::format_source(
        "fn lend[origin a](mut[a]   value: int)->mut[a] int {mut value}\n\
         fn forward[origin a](value:mut[a]int)->mut[a]int{value}",
    )
    .unwrap();
    assert!(formatted.contains("(mut[a] value: int)"), "{formatted}");
    assert!(formatted.contains("(value: mut[a] int)"), "{formatted}");
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    vero::check_source(&formatted).unwrap();
}
