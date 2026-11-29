use crate::rejected_at;
use crate::support::{Directory, expect};
use std::process::Command;

#[test]
fn reference_parameters_preserve_descriptor_access_and_replacement_cleanup() {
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
fn reference_parameters_distinguish_slots_from_targets_and_retain_loans() {
    for (source, code, message, operation) in [
        (
            "fn invalid(value: ref i64) { deref value = 3 }",
            "B004",
            "modification requires",
            "deref value = 3",
        ),
        (
            "fn invalid(value: mut Bytes) -> Bytes { deref value }",
            "B001",
            "cannot extract ownership from borrowed storage",
            "deref value",
        ),
        (
            "fn invalid(slot: ref mut i64) { deref deref slot = 3 }",
            "B004",
            "modification requires",
            "deref deref slot = 3",
        ),
        (
            "fn invalid(value: mut int) { let child = mut deref value; deref value = 4; deref child = 2 }",
            "B002",
            "live loan",
            "deref value = 4",
        ),
        (
            "fn relay(x: ref int) -> ref int { x }; fn escape() -> ref[static] int { relay(42) }",
            "B003",
            "does not outlive",
            "relay(42)",
        ),
        (
            "fn invalid(value: mut int) -> int { value }",
            "T001",
            "found mut",
            "value }",
        ),
        (
            "fn invalid[origin a](value: mut[a] int, other: mut[a] int) { value = other }",
            "B004",
            "modification requires",
            "value = other",
        ),
    ] {
        rejected_at(source, code, message, operation);
    }
}

#[test]
fn reference_patterns_bind_descriptors_and_preserve_cleanup() {
    let source = r#"
struct Token { id: i64 }
impl Drop for Token {
    fn drop(self: mut Token) { let _ = print_i64(self.id) }
}
struct Holder[origin a] { field: mut[a] i64 }
fn main() {
    let left: i64 = 2
    var right: i64 = 3
    let (read, write, var delta, _) = (ref left, mut right, 1i64, Token { id: 10 })
    delta += deref read
    deref write += delta
    let _ = print_i64(right)
    {
        var holder = Holder { field: mut right }
        let Holder { field: slot } = mut holder
        deref deref slot += 1
    }
    let _ = print_i64(right)
    if let Some(slot) = Some(mut right) { deref slot *= 2 }
    match Some((mut right, Token { id: 20 })) {
        Some((slot, _)) if deref slot < 0 => { deref slot += 900 },
        Some((slot, _)) => { deref slot += 1 },
        .None => {},
    }
    let _ = print_i64(right)
    var spare: i64 = 20
    {
        let .Some(var slot) = Some(mut right) else { return }
        slot = mut spare
        deref slot += 1
    }
    assert(right == 15 and spare == 21)
    {
        let failure: Result[void, mut i64] = Err(mut right)
        failure catch slot => { deref slot += 1 }
    }
    assert(right == 16)
}
"#;
    let formatted = vero::format_source(source).unwrap();
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    let directory = Directory::new();
    let binary = directory.build(&formatted, "reference-patterns");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"10\n6\n7\n20\n15\n",
        b"",
    );
}

#[test]
fn reference_patterns_keep_access_and_storage_restrictions() {
    for (source, code, message, operation) in [
        (
            "fn f(value: ref (i64,)) { let (read,) = value; deref read = 3 }",
            "B004",
            "modification requires",
            "deref read = 3",
        ),
        (
            "fn f(value: Result[ref int,ref int])->int{match value{Ok(var x)|Err(x)=>deref x}}",
            "T001",
            "same binding permissions",
            "x)=>deref x",
        ),
        (
            "fn f(value: mut Bytes) -> Bytes { match value { alias => deref alias } }",
            "B001",
            "cannot extract ownership from borrowed storage",
            "deref alias",
        ),
        (
            "fn f(value: ref (mut int,)) { let (slot,) = value; deref deref slot = 7 }",
            "B004",
            "modification requires",
            "deref deref slot = 7",
        ),
        (
            "fn f(value: (mut int,)) { let (x,) = value; let child = mut deref x; deref x = 7; deref child = 8 }",
            "B002",
            "live loan",
            "deref x = 7",
        ),
        (
            "fn edit(v: mut int) -> bool {deref v = 7; true}; fn f(v: Option[mut int]) { match v { Some(x) if edit(mut deref x) => {}, Some(x) => {}, .None => {} } }",
            "B004",
            "modification requires",
            "edit(mut deref x)",
        ),
        (
            "struct Guard[origin a]{port:mut[a] i64};impl[origin a] Drop for Guard[origin a]{fn drop(self:mut Guard[origin a]){}};fn f(value:Guard){let Guard{port:x}=value; deref x=3}",
            "B001",
            "cannot move a field out of a type with custom Drop",
            "x}=value",
        ),
    ] {
        let program = format!("{source}\nfn main(){{}}");
        rejected_at(&program, code, message, operation);
    }
}

#[test]
fn retired_local_and_pattern_prefixes_reject_in_compiler_and_formatter() {
    for (source, operation) in [
        ("fn f() { let ref x: int = 1 }", "ref x"),
        ("fn f() { let mut x = 1 }", "mut x"),
        ("fn f() { var mut x = 1 }", "mut x"),
        ("fn f(v: (ref int,)) { let (ref x,) = v }", "ref x"),
        ("fn f(v: Box[int]) { let Box { item: mut x } = v }", "mut x"),
        ("fn f(v: ref int) { match v { ref x => {} } }", "ref x"),
        (
            "fn f(v: Option[mut int]) { if let Some(mut x) = v {} }",
            "mut x",
        ),
        (
            "fn f(v: Option[mut int]) { while let Some(mut x) = v {} }",
            "mut x",
        ),
        (
            "fn f(v: Result[void,ref int]) { v catch ref x => {} }",
            "ref x",
        ),
    ] {
        let message = "borrowed binding prefixes are retired";
        rejected_at(source, "parse", message, operation);
        let diagnostic = vero::format_source(source).unwrap_err();
        assert_eq!(diagnostic.code, "parse");
        assert!(diagnostic.message.contains(message), "{diagnostic:?}");
    }
}

#[test]
fn retired_parameter_prefixes_reject_in_compiler_and_formatter() {
    for (source, operation) in [
        ("fn f(ref x: int) {}", "ref x"),
        ("fn f(x: ref int, mut y: int) {}", "mut y"),
        ("fn f[origin a](var ref[a] x: int) {}", "ref[a] x"),
        ("struct A {}\nimpl A { fn f(mut self: A) {} }", "mut self"),
        (
            "trait T { fn f[origin a](ref[a] self: Self) -> int }",
            "ref[a] self",
        ),
        (
            "trait T { fn f(self: mut Self) }\nstruct A {}\nimpl T for A { fn f[origin a](mut[a] self: Self) {} }",
            "mut[a] self",
        ),
    ] {
        let message = "borrowed parameter prefixes are retired";
        rejected_at(source, "parse", message, operation);
        let diagnostic = vero::format_source(source).unwrap_err();
        assert_eq!(diagnostic.code, "parse");
        assert!(diagnostic.message.contains(message), "{diagnostic:?}");
    }
}

#[test]
fn formatter_preserves_reference_parameter_types_and_slot_writability() {
    let formatted = vero::format_source(
        "trait Read {fn read[origin a](self:ref[a]Self)->int}\n\
         fn forward[origin a](var value:mut[a]int,next:mut[a]int)->mut[a]int{value=next;value}",
    )
    .unwrap();
    assert!(formatted.contains("(self: ref[a] Self)"), "{formatted}");
    assert!(
        formatted.contains("(var value: mut[a] int, next: mut[a] int)"),
        "{formatted}"
    );
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    vero::check_source(&formatted).unwrap();
}
