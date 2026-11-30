use crate::support::{Directory, expect};
use std::process::Command;
use vero::check_source;

fn run(source: &str, stdout: &[u8]) {
    let directory = Directory::new();
    let binary = directory.build(source, "captures");
    expect(&Command::new(binary).output().unwrap(), 0, stdout, b"");
}

fn reject(source: &str, code: &str, site: &str) {
    let error = check_source(source).err().expect(source);
    assert_eq!(error.code, code, "{error:?}\n{source}");
    assert_eq!(&source[error.span.start..error.span.end], site, "{error:?}");
}

#[test]
fn copying_the_environment_keeps_independent_place_and_byte_view_loans() {
    let source = r#"
fn main() -> Result[void, IoError] {
    var count = 5
    var input = Bytes.new()
    input.push(b'A').unwrap()
    let first = fn[ref count, bytes = input.view(), scale = 2]() -> int {
        count * scale + int.from(bytes.at(0))
    }
    let later = first
    print_int(first())?
    print_int(later())?
    count = 9
    input.push(b'B').unwrap()
    print_int(count)?
    print_view(input.view())
}
"#;
    run(source, b"75\n75\n9\nAB");
    for (write, site) in [
        ("    count = 9\n", "count"),
        ("    input.push(b'B').unwrap()\n", "input.push"),
    ] {
        let early = source.replace(write, "").replace(
            "    print_int(later())?\n",
            &format!("{write}    print_int(later())?\n"),
        );
        assert_ne!(early, source);
        reject(&early, "B002", site);
    }
}

#[test]
fn descriptor_value_capture_preserves_the_target_when_the_source_slot_is_rebound() {
    let source = r#"
struct Cell { number: i64 }
fn main() -> Result[void, IoError] {
    var first = Cell { number: 7 }
    let second = Cell { number: 11 }
    var current = ref first
    let read = fn[current]() -> i64 { current.number }
    current = ref second
    print_i64(read())?
    print_i64(current.number)?
    first.number = 19
    print_i64(first.number)
}
"#;
    run(source, b"7\n11\n19\n");
    let write = "    first.number = 19\n";
    let early = source.replace(write, "").replace(
        "    print_i64(read())?\n",
        &format!("{write}    print_i64(read())?\n"),
    );
    assert_ne!(early, source);
    reject(&early, "B002", "first.number");
}

#[test]
fn borrowing_an_affine_place_neither_moves_nor_destroys_its_owner() {
    let source = r#"
struct Row { items: List[int] }
impl Drop for Row {
    fn drop(self) { let _ = print_int(99) }
}
fn main() -> Result[void, IoError] {
    var items = List[int].new()
    items.push(7)
    var row = Row { items }
    let read = fn[ref row]() -> int { row.items[0] + row.items.len() }
    print_int(read())?
    row.items.push(9)
    print_int(row.items[1])
}
"#;
    run(source, b"8\n9\n99\n");
    let write = "    row.items.push(9)\n";
    let early = source.replace(write, "").replace(
        "    print_int(read())?\n",
        &format!("{write}    print_int(read())?\n"),
    );
    assert_ne!(early, source);
    reject(&early, "B002", "row.items.push");
}

#[test]
fn capture_preparation_and_scope_exit_preserve_the_original_loan() {
    reject(
        "fn f() -> int { var data = 1; let f = fn[ref data, n = { data = 2; 3 }]() -> int { data + n }; f() }",
        "B002",
        "data",
    );
    for closure in [
        "fn[ref cutoff](value: int) -> bool { value >= cutoff }",
        "fn[snapshot = ref cutoff](value: int) -> bool { value >= deref snapshot }",
    ] {
        let source = format!(
            "fn f() -> bool {{ let forwards = {{ let cutoff = 2; {closure} }}; forwards(5) }}"
        );
        reject(&source, "B003", closure);
    }
}
