use crate::support::{Directory, expect};
use std::process::Command;
use vero::check_source;

#[test]
fn generic_decimal_writers_emit_exact_unsigned_and_signed_boundaries() {
    let source = r#"
import std.io
fn main() -> Result[void, IoError] {
    var out = io.stdout()
    io.write_u64(mut out, u64.MAX)?
    out.write_all(b"\n")?
    io.write_i64(mut out, i64.MIN)?
    out.write_all(b"\n")?
    io.write_i64(mut out, 0)?
    out.write_all(b"\n")?
    io.write_i64(mut out, i64.MAX)
}
"#;
    let directory = Directory::new();
    let binary = directory.build(source, "integer-text");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"18446744073709551615\n-9223372036854775808\n0\n9223372036854775807",
        b"",
    );
}

#[test]
fn refusal_after_one_success_keeps_the_real_sink_backing_after_the_formatter_returns() {
    let source = include_str!("../fixtures/traits/projected_write/decimal.vro");
    let directory = Directory::new();
    let binary = directory.build(source, "decimal-refusal");
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        b"1\n2\nXYZ\nA\nAaBb",
        b"",
    );

    for (head, byte) in [("a.push", 97), ("b.push", 98)] {
        let write = format!("    {head}({byte}).unwrap()\n");
        let early = source.replace(&write, "").replace(
            "    print_view(message)?",
            &format!("{write}    print_view(message)?"),
        );
        assert_ne!(early, source);
        let error = check_source(&early)
            .err()
            .expect("the actual output still borrows a candidate backing");
        assert_eq!(error.code, "B002", "{error:?}");
        assert_eq!(&early[error.span.start..error.span.end], head, "{error:?}");
    }
}

#[test]
fn the_embedded_byte_slice_bridge_is_not_a_user_intrinsic() {
    let source = "fn probe(bytes: ref Slice[u8]) -> ByteView { _slice_bytes(bytes) }";
    let error = check_source(source).err().expect("private intrinsic");
    assert_eq!(error.code, "N002", "{error:?}");
    assert_eq!(
        &source[error.span.start..error.span.end],
        "_slice_bytes(bytes)"
    );
}
