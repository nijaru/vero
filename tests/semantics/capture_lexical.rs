use crate::support::{Directory, expect};
use std::process::Command;
use vero::check_source;

fn run(source: &str, stdout: &[u8]) {
    let directory = Directory::new();
    let binary = directory.build(source, "lexical-capture");
    expect(&Command::new(binary).output().unwrap(), 0, stdout, b"");
}

fn reject(source: &str, code: &str, site: &str) {
    let error = check_source(source).err().expect(source);
    assert_eq!(error.code, code, "{error:?}\n{source}");
    assert_eq!(&source[error.span.start..error.span.end], site, "{error:?}");
}

#[test]
fn explicit_origin_stays_fixed_through_the_environment_and_returned_view() {
    let source = r#"
fn cut[origin data](input: ref[data] Slice[u8], offset: int) -> ref[data] Slice[u8] {
    let select = fn[offset](bytes: ref[data] Slice[u8]) -> ref[data] Slice[u8] {
        bytes.slice(offset, bytes.len())
    }
    select(input)
}
fn main() -> Result[void, IoError] {
    var input = [b'A', b'B']
    let tail = cut(input.view(), 1)
    print_i64(i64.from(tail[0]))?
    input[1] = b'C'
    print_i64(i64.from(input[1]))
}
"#;
    run(source, b"66\n67\n");
    let write = "    input[1] = b'C'\n";
    let read = "    print_i64(i64.from(tail[0]))?\n";
    let early = source
        .replace(write, "")
        .replace(read, &format!("{write}{read}"));
    assert_ne!(early, source);
    reject(&early, "B002", "input[1]");

    reject(
        r#"
fn probe[origin data](input: ref[data] Slice[u8], offset: int) -> bool {
    let accept = fn[offset](short: ref[data] Slice[u8]) -> bool { offset == 1 }
    let local = [b'A', b'B']
    accept(local.view())
}
"#,
        "B003",
        "local.view()",
    );
}

#[test]
fn lexical_types_are_not_inferred_from_later_calls_even_if_used_only_in_the_body() {
    let source = r#"
fn forward[T: Copy](value: T) -> T {
    let marker = 7
    let apply = fn[marker](actual: T) -> T {
        assert(marker == 7)
        let copy = actual
        let _ = copy
        actual
    }
    apply(value)
}
@derive(Copy)
struct Ticket[origin data] { value: ByteView[origin data] }
fn check_shape[T: Copy](value: T) -> bool {
    let marker = 9
    let check = fn[marker]() -> bool {
        let absent: Option[T] = None
        match absent { Some(_) => false, .None => marker == 9 }
    }
    check()
}
fn main() -> Result[void, IoError] {
    print_i64(forward(42i64))?
    assert(forward(true))
    assert(check_shape(true))
    var data = Bytes.new()
    data.push(b'A').unwrap()
    let ticket = forward(Ticket { value: data.view() })
    assert(check_shape(ticket))
    print_view(ticket.value)?
    data.push(b'B').unwrap()
    print_view(data.view())
}
"#;
    run(source, b"42\nAAB");
    let write = "    data.push(b'B').unwrap()\n";
    let read = "    print_view(ticket.value)?\n";
    let early = source
        .replace(write, "")
        .replace(read, &format!("{write}{read}"));
    assert_ne!(early, source);
    reject(&early, "B002", "data.push");
    reject(
        "fn f[T: Copy](value: T) -> bool { let yes = true; let check = fn[yes](other: T) -> bool {yes}; check(true) }",
        "T001",
        "true",
    );
}
