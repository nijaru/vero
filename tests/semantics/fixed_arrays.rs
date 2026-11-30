use crate::support::{Directory, expect, trap};
use std::process::Command;
use vero::check_source;

#[test]
fn inline_storage_constructs_in_written_order_and_views_the_actual_owner() {
    let source = r#"
type Pair = Array[int, 0x2]
fn copy[T: Copy](item: T) -> T { item }
fn set(items: mut Slice[int], index: int, value: int) { items[index] = value }
fn next(counter: mut int) -> int {
    deref counter += 1
    deref counter
}
fn main() {
    var counter = 6
    var values: Pair = [next(mut counter), next(mut counter)]
    let old = copy[Array[int, 2]](values)
    set(values.view_mut(), 0, 10)
    let inferred = [values[0], values[1]]
    assert(counter == 8 and old.len() == 2 and old[0] == 7 and old[1] == 8)
    assert(inferred[0] == 10 and inferred[1] == 8)
    let empty: Array[never, 0] = []
    assert(empty.len() == 0 and empty.view().len() == 0)
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "values");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
}

#[test]
fn bounds_trap_after_index_effects_for_negative_high_and_empty_arrays() {
    let directory = Directory::new();
    for (items, len, index) in [("[7]", 1, -1), ("[7]", 1, 1), ("[]", 0, 0)] {
        let operation = format!("items[{{let _ = print_int(9); {index}}}]");
        let source =
            format!("fn main() {{ let items: Array[u8, {len}] = {items}; let _ = {operation} }}");
        let file = directory.write("bounds.vro", &source);
        let binary = directory.build_file(&file, "bounds");
        expect(
            &Command::new(binary).output().unwrap(),
            70,
            b"9\n",
            trap::message(&file, &operation, "index out of bounds").as_bytes(),
        );
    }
}

#[test]
fn interrupted_initialization_never_evaluates_a_later_element() {
    let source = r#"
fn first() -> int { let _ = print_int(1); 4 }
fn last() -> int { let _ = print_int(3); 6 }
fn main() -> i64 {
    let _: Array[int, 3] = [first(), { let _ = print_int(2); return 5 }, last()]
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "return-during-array");
    expect(&Command::new(binary).output().unwrap(), 5, b"1\n2\n", b"");
}

#[test]
fn repeating_values_evaluates_the_source_once_even_for_empty_arrays() {
    let source = r#"
fn stamp(counter: mut int) -> u8 {
    deref counter += 1
    u8.try_from(deref counter).unwrap()
}
fn main() {
    var count = 0
    var buffer: Array[u8, 257] = [stamp(mut count); 0x101]
    let empty = [stamp(mut count); 0]
    assert(count == 2 and empty.len() == 0)
    assert(buffer[0] == 1 and buffer[256] == 1)
    buffer[0] = 7
    assert(buffer[0] == 7 and buffer[1] == 1)
    let units: Array[void, 20_000] = [(); 20_000]
    assert(units.len() == 20_000)
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "repeat");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");
    let formatted = vero::format_source(source).unwrap();
    assert!(formatted.contains("[stamp(mut count); 0x101]"));
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
}

#[test]
fn array_length_shape_and_element_qualification_are_checked() {
    for (source, code, at) in [
        ("fn f(x: Array[int, -1]) {}", "T001", "-1"),
        ("fn f(x: Array[int, 1u8]) {}", "T001", "1u8"),
        (
            "fn f(x: Array[int, 9223372036854775808]) {}",
            "T001",
            "9223372036854775808",
        ),
        ("fn f() { let _: Array[u8, 2] = [1] }", "T001", "[1]"),
        ("fn f(x: Array[List[int], 2]) {}", "T010", "List[int]"),
        (
            "fn f() { let _ = [List[int].new()] }",
            "T010",
            "List[int].new()",
        ),
        ("fn f() { let _ = [] }", "T001", "[]"),
        ("fn f() { let _ = [0; -1] }", "T001", "-1"),
        ("fn f() { let _: Array[u8, 3] = [1; 2] }", "T001", "2"),
        (
            "fn f() { let _ = [List[int].new(); 0] }",
            "T010",
            "List[int].new()",
        ),
    ] {
        let error = check_source(source).err().expect(source);
        assert_eq!(error.code, code, "{source}\n{error:?}");
        assert_eq!(
            &source[error.span.start..error.span.end],
            at,
            "{source}\n{error:?}"
        );
    }
}

#[test]
fn a_subview_of_the_original_page_blocks_mutation_until_last_use() {
    let source = include_str!("../../examples/fixed-page/main.vro");
    let header = include_str!("../../examples/fixed-page/header.vro");
    let directory = Directory::new();
    directory.write("header.vro", header);
    let path = directory.write("main.vro", source);
    let binary = directory.build_file(&path, "fixed-page");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");

    let before = "    assert(contents[0] == b'a' and contents[1] == b'b')";
    let write = "    page[3] = b'c'";
    let early = source
        .replace(write, "")
        .replace(before, &format!("{write}\n{before}"));
    assert_ne!(early, source);
    let path = directory.write("early.vro", &early);
    let result = Command::new(env!("CARGO_BIN_EXE_vero"))
        .arg("check")
        .arg(path)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(result.stdout.is_empty());
    let message = String::from_utf8_lossy(&result.stderr);
    assert!(
        message.contains("B002") && message.contains(write.trim()),
        "{message}"
    );

    let source = "fn bad() -> ref[static] Slice[int] { var items = [4, 5]; items.view() }";
    let error = check_source(source)
        .err()
        .expect("local inline storage cannot escape");
    assert_eq!(error.code, "B003", "{error:?}");
}
