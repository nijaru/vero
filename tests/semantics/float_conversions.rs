use crate::support;
use crate::support::trap;
use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

const INTEGERS: [(&str, u32, bool); 10] = [
    ("i8", 8, true),
    ("i16", 16, true),
    ("i32", 32, true),
    ("i64", 64, true),
    ("u8", 8, false),
    ("u16", 16, false),
    ("u32", 32, false),
    ("u64", 64, false),
    ("int", 64, true),
    ("uint", 64, false),
];
const PRELUDE: &str = "import std.process\nfn code(e:NumericError)->i64{match e{NumericError.OutOfRange=>{2},NumericError.Inexact=>{3},NumericError.Overflow=>{9},NumericError.ZeroDivisor=>{9},NumericError.InvalidShift=>{9}}}\nfn main()->Result[i64,IoError]{let zero=i64.from(process.args().get(0).ok_or(IoError.Argument)?.len())-1\n";

fn result_check(source: &mut String, operation: &str, expected: Result<&str, i64>) {
    let (ok, err) = match expected {
        Ok(predicate) => (format!("if {predicate}{{1}}else{{0}}"), "0".into()),
        Err(error) => ("0".into(), format!("if code(e)=={error}{{1}}else{{0}}")),
    };
    source.push_str(&format!(
        "print_i64(match {operation}{{Ok(n)=>{{{ok}}},Err(e)=>{{{err}}}}})?\n"
    ));
}

#[test]
fn conversions_keep_source_typing_policies_and_result_obligations_explicit() {
    for source in [
        "fn main()->i64{let _:f32=f32.round_from(16777217);let _=f64.try_from(1);0}",
        "type Small=f32\nfn main()->i64{let _:Result[Small,NumericError]=Small.try_from(1.0);let _=u8.try_from(1.0);let _=u8.try_from_trunc(-0.5);0}",
        "fn use32(x:f32)->void{()}\nfn main()->i64{let x=1.0;let _=i64.try_from(x);use32(x);0}",
        "fn stop()->never{loop{}}\nfn main()->i64{f32.round_from(stop())}",
        "fn main()->i64{let n:f32=1;let _=f64.round_from(deref (ref n));0}",
    ] {
        check_source(source).unwrap_or_else(|e| panic!("{}: {source}", e.message));
    }
    for source in [
        "fn main()->i64{let _=f32.from(1);0}",
        "fn main()->i64{let _=f64.wrapping_from(1);0}",
        "fn main()->i64{let _=f32.saturating_from(1);0}",
        "fn main()->i64{let _=f32.from_trunc(1.0);0}",
        "fn main()->i64{let _=u8.round_from(1);0}",
        "fn main()->i64{let _=i64.from(1.0);0}",
        "fn main()->i64{let _=u8.wrapping_from(1.0);0}",
        "fn main()->i64{let n:i64=1;let _=u8.from_trunc(n);0}",
        "fn main()->i64{let _=f32.try_from(true);0}",
        "fn main()->i64{let _=f32.round_from(1,2);0}",
        "fn main()->i64{let _:i64=f32.round_from(1);0}",
        "fn main()->i64{let _=f32.round_from(18446744073709551615);0}",
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted: {source}"));
        assert_eq!(error.code, "T001", "{source}");
    }
    for source in [
        "fn main()->i64{f32.try_from(1);0}",
        "fn main()->i64{i8.try_from_trunc(1.0);0}",
    ] {
        assert_eq!(check_source(source).err().unwrap().code, "T003");
    }
}

#[test]
fn integers_round_directly_to_both_formats_and_report_only_real_precision_loss() {
    let directory = Directory::new();
    let mut source = String::from(PRELUDE);
    let mut lines = 0;
    for (kind, width, signed) in INTEGERS {
        let min = if signed { -(1_i128 << (width - 1)) } else { 0 };
        let max = (1_i128 << (width - u32::from(signed))) - 1;
        for value in [min, max, 0, 1, 16777217, -16777217, 9007199254740993] {
            if !(min..=max).contains(&value) {
                continue;
            }
            source.push_str(&format!(
                "{{let base:{kind}={value};let x=base.wrapping_add({kind}.wrapping_from(zero));\n"
            ));
            for target in ["f32", "f64"] {
                let rounded = if target == "f32" {
                    (value as f32) as f64
                } else {
                    value as f64
                };
                let expected = format!("{rounded:?}");
                source.push_str(&format!("if {target}.round_from(x)=={expected}{{print_i64(1)?;}}else{{print_i64(0)?;}}\n"));
                let predicate = format!("n=={expected}");
                result_check(
                    &mut source,
                    &format!("{target}.try_from(x)"),
                    if rounded as i128 == value {
                        Ok(predicate.as_str())
                    } else {
                        Err(3)
                    },
                );
                lines += 2;
            }
            source.push_str("}\n");
        }
    }
    source.push_str("Ok(0)}");
    let binary = directory.build(&source, "int-to-float");
    expect(
        &Command::new(binary).arg("A").output().unwrap(),
        0,
        "1\n".repeat(lines).as_bytes(),
        b"",
    );
}

#[test]
fn floating_integer_conversions_check_raw_or_truncated_mathematical_ranges_before_casts() {
    let directory = Directory::new();
    let mut source = String::from(PRELUDE);
    let mut helpers = String::new();
    let mut lines = 0;
    for float in ["f32", "f64"] {
        for (kind, width, signed) in INTEGERS {
            // Bound each function's control-flow graph while retaining one native build.
            let helper = format!("test_{float}_{kind}");
            source.push_str(&format!("{helper}(zero)?\n"));
            helpers.push_str(&format!("fn {helper}(zero:i64)->Result[void,IoError]{{\n"));
            let min = if signed { -(1_i128 << (width - 1)) } else { 0 };
            let max = (1_i128 << (width - u32::from(signed))) - 1;
            let values = [
                0.0,
                -0.0,
                1.5,
                -0.5,
                127.5,
                255.5,
                min as f64,
                max as f64,
                min as f64 - 0.5,
                max as f64 + 0.5,
                -128.5,
                65535.5,
                -(2_f64.powi(63)),
                2_f64.powi(63),
                2_f64.powi(64),
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NAN,
            ];
            let mut seen = std::collections::BTreeSet::new();
            for value in values {
                let value = if float == "f32" {
                    (value as f32) as f64
                } else {
                    value
                };
                // Boundaries can round to the same source value. Use bits so
                // positive and negative zero still exercise separate cases.
                if !seen.insert(value.to_bits()) {
                    continue;
                }
                let literal = if value.is_nan() {
                    format!("{float}.NAN")
                } else if value.is_infinite() {
                    format!(
                        "{}{float}.INFINITY",
                        if value.is_sign_negative() { "-" } else { "" }
                    )
                } else {
                    format!("{value:?}")
                };
                helpers.push_str(&format!("{{let z:{float}=if zero==0{{0.0}}else{{1.0}};let base:{float}={literal};let x=base+z;\n"));
                let truncated = value.trunc();
                let integer = truncated as i128;
                let fits = value.is_finite() && (min..=max).contains(&integer);
                // floor/ceil preserve the original fractional range without
                // rounding an integer MAX to the floating upper power of two.
                let raw_fits = value.is_finite()
                    && value.floor() as i128 >= min
                    && value.ceil() as i128 <= max;
                let predicate = format!("n=={integer}");
                result_check(
                    &mut helpers,
                    &format!("{kind}.try_from_trunc(x)"),
                    if fits { Ok(predicate.as_str()) } else { Err(2) },
                );
                result_check(
                    &mut helpers,
                    &format!("{kind}.try_from(x)"),
                    if raw_fits && value == truncated {
                        Ok(predicate.as_str())
                    } else {
                        Err(if raw_fits { 3 } else { 2 })
                    },
                );
                lines += 2;
                if fits {
                    helpers.push_str(&format!("if {kind}.from_trunc(x)=={integer}{{print_i64(1)?;}}else{{print_i64(0)?;}}\n"));
                    lines += 1;
                }
                helpers.push_str("}\n");
            }
            helpers.push_str("Ok(())}\n");
        }
    }
    source.push_str("Ok(0)}\n");
    source.push_str(&helpers);
    let binary = directory.build(&source, "float-to-int");
    expect(
        &Command::new(binary).arg("A").output().unwrap(),
        0,
        "1\n".repeat(lines).as_bytes(),
        b"",
    );
}

#[test]
fn float_format_conversions_preserve_signed_values_errors_cleanup_and_operand_effects() {
    let directory = Directory::new();
    directory.write("numbers.vro", "pub type Small=f32\ntype Hidden=f64\n");
    let mut source = format!("import \"numbers.vro\" as nums\n{PRELUDE}");
    source.push_str("if nums.Small.round_from(3)==3.0{print_i64(1)?;}else{print_i64(0)?;}\nlet _=nums.Small.try_from(1.5);\n");
    let mut lines = 1;
    for from in ["f32", "f64"] {
        for to in ["f32", "f64"] {
            for value in [
                0.0,
                -0.0,
                1.5,
                1.0000000596046448,
                1e100,
                1e-100,
                f64::from(f32::from_bits(1)),
                f64::from(f32::from_bits(1)) / 2.0,
                f64::from(f32::from_bits(1)) * 1.5,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NAN,
            ] {
                let value = if from == "f32" {
                    (value as f32) as f64
                } else {
                    value
                };
                let literal = if value.is_nan() {
                    format!("{from}.NAN")
                } else if value.is_infinite() {
                    format!(
                        "{}{from}.INFINITY",
                        if value.is_sign_negative() { "-" } else { "" }
                    )
                } else {
                    format!("{value:?}")
                };
                let rounded = if to == "f32" {
                    (value as f32) as f64
                } else {
                    value
                };
                let predicate = if rounded.is_nan() {
                    "n!=n".into()
                } else if rounded.is_infinite() {
                    format!(
                        "n=={}{to}.INFINITY",
                        if rounded.is_sign_negative() { "-" } else { "" }
                    )
                } else if rounded == 0.0 {
                    format!(
                        "1.0/n=={}{to}.INFINITY",
                        if rounded.is_sign_negative() { "-" } else { "" }
                    )
                } else {
                    format!("n=={rounded:?}")
                };
                source.push_str(&format!("{{let z:{from}=if zero==0{{0.0}}else{{1.0}};let base:{from}={literal};let x=if base==0.0{{base}}else{{base+z}};let n={to}.round_from(x);if {predicate}{{print_i64(1)?;}}else{{print_i64(0)?;}}\n"));
                result_check(
                    &mut source,
                    &format!("{to}.try_from(x)"),
                    if value == rounded {
                        Ok(predicate.as_str())
                    } else {
                        Err(if value.is_finite() && rounded.is_infinite() {
                            2
                        } else {
                            3
                        })
                    },
                );
                lines += 2;
                source.push_str("}\n");
            }
        }
    }
    source.push_str("let _=exact(f64.NAN);let _=exact(1.5);print_i64(match i8.try_from_trunc(effect()){Ok(n)=>{i64.from(n)},Err(e)=>{99}})?;Ok(0)}\nfn effect()->f64{let _=print_view(b\"E\");128.0}\nfn exact(x:f64)->Result[f32,NumericError]{var owner=Bytes.new();owner.push(65).unwrap();let y=f32.try_from(x)?;Ok(y)}");
    let binary = directory.build(&source, "float-formats");
    expect(
        &Command::new(binary).arg("A").output().unwrap(),
        0,
        format!("{}E99\n", "1\n".repeat(lines)).as_bytes(),
        b"",
    );
    let hidden = directory.write(
        "hidden.vro",
        "import \"numbers.vro\" as nums\nfn main()->i64{let _=nums.Hidden.try_from(unknown);0}",
    );
    let error = vero::compile(&hidden).err().expect("private numeric alias");
    assert!(error.contains("N003"), "{error}");
    let binary=directory.build("import std.process\nfn main()->Result[i64,IoError]{let mode=i64.from(process.args().get(0).ok_or(IoError.Argument)?.len());print_view(b\"A\")?;let _=i8.from_trunc(effect(mode));print_view(b\"B\")?;Ok(0)}\nfn effect(mode:i64)->f64{let _=print_view(b\"E\");if mode==1{f64.NAN}else{if mode==2{128.0}else{-129.0}}}","float-trap");
    for argument in ["A", "AA", "AAA"] {
        expect(
            &Command::new(&binary).arg(argument).output().unwrap(),
            70,
            b"AE",
            trap::message(
                &binary.with_extension("vro"),
                "i8.from_trunc(effect(mode))",
                "integer conversion outside the destination range",
            )
            .as_bytes(),
        );
    }
}
