use crate::support::{Directory, expect, trap};
use std::process::Command;
use vero::check_source;

#[test]
fn byte_literals_fix_inference_patterns_and_generic_applications_to_u8() {
    for source in [
        "fn identity[T](value:T)->T{value}\nfn main()->i64{let byte=identity(b'A');let n:u8=byte;i64.from(n)}",
        "fn main()->i64{let n=1;let _=match n{b'A'=>{0},_=>{1}};let byte:u8=n;i64.from(byte)}",
        "fn main()->i64{let n=1;let _=match ref n{b'0'..=b'9'=>{0},_=>{1}};let byte:u8=n;i64.from(byte)}",
        "fn main()->i64{let n=1;let _=match n{0..=b'9'=>{0},b':'..=255=>{1}};i64.from(n)}",
        "fn main()->i64{let b'\\0'..=b'\\xff'=42;0}",
        "fn main()->i64{let n=b'\\xff';i64.from(u16.from(n)+1)}",
        "fn read(value:ref u8)->i64{i64.from(deref value)}\nfn main()->i64{read(ref b'A')}",
        "fn main()->i64{let value=b'\\xff';i64.from(~value)}",
    ] {
        check_source(source).unwrap_or_else(|error| panic!("{error:?}: {source}"));
    }
}

#[test]
fn byte_literals_do_not_widen_retype_rigid_parameters_or_acquire_static_storage() {
    for source in [
        "fn main()->i64{let wide:u16=b'A';0}",
        "fn main()->i64{let wide:i64=b'A';wide}",
        "fn main()->i64{let wide:f32=b'A';0}",
        "fn identity[T](value:T)->T{value}\nfn main()->i64{let wide:u16=identity(b'A');0}",
        "fn identity[T](value:T)->T{value}\nfn main()->i64{i64.from(identity[u16](b'A'))}",
        "fn bad[T]()->T{b'A'}\nfn main()->i64{0}",
        "fn main()->i64{let wide:u16=65;match wide{b'A'=>{0},_=>{1}}}",
        "fn main()->i64{let wide=300;match wide{b'A'=>{0},_=>{1}}}",
        "fn bad[T](value:T)->i64{match value{b'A'=>{0},_=>{1}}}\nfn main()->i64{0}",
        "fn main()->i64{match b'A'{0..=256=>{0},_=>{1}}}",
        "fn main()->i64{let _=b'A'+u16.from(1);0}",
        "fn main()->i64{let _=-b'\\0';0}",
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted: {source}"));
        assert_eq!(error.code, "T001", "{error:?}: {source}");
    }
    let error = check_source("fn main()->i64{let byte=ref b'A';i64.from(deref byte)}")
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
        "fn main()->Result[i64,IoError]{print_view(b\"before\")?;let value=b'\\xff'+1;print_i64(i64.from(value))?;Ok(0)}",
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
