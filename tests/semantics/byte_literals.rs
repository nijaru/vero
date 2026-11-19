use crate::support::{Directory, expect, trap};
use std::process::Command;
use vero::check_source;

#[test]
fn byte_literals_fix_inference_patterns_and_generic_applications_to_u8() {
    for source in [
        "fn identity[T](value:T)->T{value}\nfn main()->I64{let byte=identity(b'A');let n:U8=byte;I64.from(n)}",
        "fn main()->I64{let n=1;let _=match n{b'A'=>{0},_=>{1}};let byte:U8=n;I64.from(byte)}",
        "fn main()->I64{let n=1;let _=match ref n{b'0'..=b'9'=>{0},_=>{1}};let byte:U8=n;I64.from(byte)}",
        "fn main()->I64{let n=1;let _=match n{0..=b'9'=>{0},b':'..=255=>{1}};I64.from(n)}",
        "fn main()->I64{let b'\\0'..=b'\\xff'=42;0}",
        "fn main()->I64{let n=b'\\xff';I64.from(U16.from(n)+1)}",
        "fn read(value:ref U8)->I64{I64.from(deref value)}\nfn main()->I64{read(ref b'A')}",
        "fn main()->I64{let value=b'\\xff';I64.from(~value)}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{error:?}: {source}"));
    }
}

#[test]
fn byte_literals_do_not_widen_retype_rigid_parameters_or_acquire_static_storage() {
    for source in [
        "fn main()->I64{let wide:U16=b'A';0}",
        "fn main()->I64{let wide:I64=b'A';wide}",
        "fn main()->I64{let wide:F32=b'A';0}",
        "fn identity[T](value:T)->T{value}\nfn main()->I64{let wide:U16=identity(b'A');0}",
        "fn identity[T](value:T)->T{value}\nfn main()->I64{I64.from(identity[U16](b'A'))}",
        "fn bad[T]()->T{b'A'}\nfn main()->I64{0}",
        "fn main()->I64{let wide:U16=65;match wide{b'A'=>{0},_=>{1}}}",
        "fn main()->I64{let wide=300;match wide{b'A'=>{0},_=>{1}}}",
        "fn bad[T](value:T)->I64{match value{b'A'=>{0},_=>{1}}}\nfn main()->I64{0}",
        "fn main()->I64{match b'A'{0..=256=>{0},_=>{1}}}",
        "fn main()->I64{let _=b'A'+U16.from(1);0}",
        "fn main()->I64{let _=-b'\\0';0}",
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted: {source}"));
        assert_eq!(error.code, "T001", "{error:?}: {source}");
    }
    let error = check_source("fn main()->I64{let byte=ref b'A';I64.from(deref byte)}")
        .err()
        .expect("a borrowed scalar temporary must not acquire static storage");
    assert_eq!(error.code, "B003", "{error:?}");
}

#[test]
fn native_byte_literals_parse_decimal_bytes_and_preserve_owned_values() {
    let directory = Directory::new();
    let binary = directory.build(
        include_str!("../fixtures/byte_literals/decimal.vro"),
        "decimal",
    );
    expect(
        &Command::new(binary).output().unwrap(),
        0,
        // The unselected owner drops (65), then the retained byte is read
        // (255), and explicitly disposing that owner runs its hook (255).
        b"65\n255\n120\n0\n233\n2\n65\n255\n255\n0\n1\n256\n",
        b"",
    );
}

#[test]
fn native_byte_literal_arithmetic_traps_before_implicit_widening() {
    let directory = Directory::new();
    let binary = directory.build(
        "fn main()->Result[I64,IoError]{print_view(b\"before\")?;let value=b'\\xff'+1;print_i64(I64.from(value))?;Ok(0)}",
        "overflow",
    );
    expect(
        &Command::new(&binary).output().unwrap(),
        70,
        b"before",
        trap::message(
            &binary.with_extension("vro"),
            "b'\\xff'+1",
            "integer arithmetic overflow or zero divisor",
        )
        .as_bytes(),
    );
}
