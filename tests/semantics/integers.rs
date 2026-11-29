use crate::support;
use crate::support::trap;
use std::process::Command;
use support::{Directory, expect};
use vero::check_source;

const TYPES: [(&str, u32, bool); 10] = [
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

#[test]
fn numeric_suffixes_select_types_before_context_and_lower_exact_values() {
    let source = r#"
fn value[T](input: T) -> T { input }
fn low(input: i8) -> bool {
    match input { -128i8..=-120i8 => true, _ => false }
}
fn main() {
    let seed = value(14695981039346656037u64)
    assert(seed == u64.from(14695981039346656037u64))
    assert(low(-(128i8)))
    assert((-128i8).wrapping_add(1) == -127i8)
    assert(0xffu8 == 0b1111_1111u8)
    assert(0x1f32 == 7986)
    assert((1u64 << 63int) == 0x8000_0000_0000_0000u64)
    assert(1uint == uint.from(1))
    assert(1f32 == 1.0)
    assert(1.0000000596046448f32 == 1.00000011920928955078125)
    assert(1f32 / -0f32 == -f32.INFINITY)
    assert(1.2_5e1f64 == 12.5)
}
"#;
    let formatted = vero::format_source(source).unwrap();
    assert_eq!(vero::format_source(&formatted).unwrap(), formatted);
    for literal in ["-128i8", "0xffu8", "1.0000000596046448f32", "1.2_5e1f64"] {
        assert!(
            formatted.contains(literal),
            "missing {literal}: {formatted}"
        );
    }
    let directory = Directory::new();
    let binary = directory.build(&formatted, "numeric-suffixes");
    expect(&Command::new(binary).output().unwrap(), 0, b"", b"");

    for (source, code, detail) in [
        ("fn f()->u16{1u8}", "T001", "expected u16"),
        ("fn f()->f64{1f32}", "T001", "expected f64"),
        ("fn f()->i8{128i8}", "T001", "outside the i8 range"),
        ("fn f(){let _=-0u8}", "T001", "unary negation"),
        ("fn f()->f32{1e70f32}", "T001", "rounds to infinity in f32"),
        (
            "fn f(x:u8)->bool{match x{-1u8=>true,_=>false}}",
            "T001",
            "negative pattern bound",
        ),
        (
            "fn f(x:u8)->bool{if let 1u16=x{true}else{false}}",
            "T001",
            "",
        ),
        ("fn f(){let _=(1,2).0u8}", "parse", "tuple selector"),
        ("fn f(){let _=1.0u8}", "lex", "suffix"),
        ("fn f(){let _=1_i8}", "lex", "separators"),
        ("fn f(){let _=0b1f32}", "lex", "suffix"),
        ("fn f(){let _=1u8more}", "lex", "suffix"),
    ] {
        let program = format!("{source}\nfn main(){{}}");
        let error = vero::check_source(&program).err().expect(source);
        assert_eq!(error.code, code, "{source}: {error:?}");
        assert!(error.message.contains(detail), "{source}: {error:?}");
    }
}

#[test]
fn integer_constraints_precede_defaulting_and_preserve_one_binding_type() {
    for (name, width, signed) in TYPES {
        let min = if signed { -(1_i128 << (width - 1)) } else { 0 };
        let max = (1_i128 << (width - u32::from(signed))) - 1;
        for value in [min, max] {
            check_source(&format!(
                "fn use_value(n:{name})->void{{()}}\nfn main()->i64{{let n={value};use_value(n);0}}"
            ))
            .unwrap();
        }
        for value in [min - 1, max + 1] {
            let source = format!("fn main()->i64{{let n:{name}={value};0}}");
            let error = check_source(&source).err().expect("range failure");
            assert_eq!(error.code, "T001");
            let expected = if !signed && value < 0 {
                "unary negation requires a signed integer or float".into()
            } else {
                format!("integer literal is outside the {name} range")
            };
            assert_eq!(error.message, expected);
        }
    }
    for source in [
        "fn f(n:u8)->void{()}\nfn main()->i64{var n=1;let copy=n;n=2;f(copy);f(n);0}",
        "fn f(p:ref u8)->u8{deref p}\nfn main()->i64{let n=255;i64.from(f(ref n))}",
        "fn f(n:i8)->i8{n}\nfn main()->i64{let n=-(128);i64.from(f(n))}",
        "fn f(n:u8)->void{()}\nfn main()->i64{let n=1;loop{f(n);break};0}",
        "fn main()->i64{let a:u64=0xffff_ffff_ffff_ffff;let n:u8=1;i64.from(n.wrapping_shl(a))}",
        "type Byte=u8\nstruct Pair{a:i8,b:Byte}\nfn main()->i64{let p=Pair{a:-128,b:255};let Pair{a,b}=p;i64.from(a)+i64.from(b)}",
        "fn main()->i64{var values:List[u16]=List[_].new();let n=65535;values.try_push(n).unwrap();i64.from(values[0])}",
        "fn main()->i64{let _=u8.try_from(300);let _=u8.from(-1);0}",
        "fn main()->i64{let n:u8=1;let _=i64.from(deref (ref n));0}",
    ] {
        check_source(source).unwrap_or_else(|e| panic!("{}: {source}", e.message));
    }
    for source in [
        "fn a(n:u8)->void{()}\nfn b(n:i64)->void{()}\nfn main()->i64{let n=1;a(n);b(n);0}",
        "fn a(n:u8)->void{()}\nfn b(n:i64)->void{()}\nfn main()->i64{let n=1;if false{a(n)};b(n);0}",
        "fn stop()->never{loop{}}\nfn eat(a:i64,b:u8,c:i64)->void{()}\nfn main()->i64{let n=1;eat(stop(),n,n)}",
        "fn stop()->never{loop{}}\nfn eat(a:i64,b:u8)->i64{a}\nfn wide(n:i64)->void{()}\nfn main()->i64{let n=1;if true{eat(stop(),n)}else{wide(n);0}}",
        "fn main()->i64{let n:u8=1;let _=-n;0}",
        "fn main()->i64{let n:u8=-0;i64.from(n)}",
        "fn f(n:u8)->void{()}\nfn main()->i64{let n=-0;f(n);0}",
        "fn main()->i64{let n:u8=1;let m:i8=1;let _=n+m;0}",
        "fn main()->i64{let n:u8=1;let _=n==true;0}",
        "fn main()->i64{let _=u8.from(true);0}",
        "fn main()->i64{let n=18446744073709551615;let _=u64.from(n);0}",
        "fn stop()->never{loop{}}\nfn eat(a:i64,b:u8)->void{()}\nfn main()->i64{eat(stop(),256)}",
        "fn main()->i64{if false{let n:u8=256};0}",
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted: {source}"));
        assert_eq!(error.code, "T001", "{}: {source}", error.message);
    }
}

#[test]
fn integer_widths_execute_policies_inference_layouts_and_count_types() {
    let directory = Directory::new();
    let mut source = String::from("import std.process\n");
    for (name, _, _) in TYPES {
        source.push_str(&format!("fn echo_{name}(n:{name})->{name}{{n}}\nfn bump_{name}(n:mut {name})->void{{deref n=n.wrapping_add(1)}}\nfn result_{name}(r:Result[{name},NumericError])->i64{{match r{{Ok(n)=>{{i64.wrapping_from(n)}},Err(e)=>{{match e{{NumericError.Overflow=>{{-101}},NumericError.ZeroDivisor=>{{-102}},NumericError.InvalidShift=>{{-103}},NumericError.OutOfRange=>{{-104}},NumericError.Inexact=>{{-105}}}}}}}}}}\n"));
    }
    source.push_str("fn constrain(n:u8)->void{()}\nfn main()->Result[i64,IoError]{\nlet n=255\nlet sum=n.wrapping_add(1)\nif false{constrain(n)}\nprint_i64(i64.from(sum))?\nlet zero=i64.from(process.args().get(0).ok_or(IoError.Argument)?.len())-1\n");
    let mut expected = String::from("0\n");
    macro_rules! cases {
        ($ty:ty, $name:literal) => {{
            let min = <$ty>::MIN;
            let max = <$ty>::MAX;
            source.push_str(&format!("{{let lo0:{}={min};let hi0: {}={max};let lo=lo0.wrapping_add({}.wrapping_from(zero));let hi=hi0.wrapping_add({}.wrapping_from(zero));\n", $name, $name, $name, $name));
            source.push_str("let count:u64=18446744073709551615\n");
            source.push_str(&format!("print_i64(i64.wrapping_from({}.MIN))?\nprint_i64(i64.wrapping_from({}.MAX))?\n", $name, $name));
            expected.push_str(&format!("{}\n{}\n", min as i64, max as i64));
            for (expression, value) in [
                ("hi.wrapping_add(1)", max.wrapping_add(1)),
                ("lo.wrapping_sub(1)", min.wrapping_sub(1)),
                ("hi.wrapping_mul(3)", max.wrapping_mul(3)),
                ("hi.wrapping_neg()", max.wrapping_neg()),
                ("hi.saturating_add(1)", max.saturating_add(1)),
                ("lo.saturating_sub(1)", min.saturating_sub(1)),
                ("hi.saturating_mul(3)", max.saturating_mul(3)),
                ("lo >> u8.from(1)", min >> 1),
                ("hi << u64.from(1)", max << 1),
                ("hi.rotate_left(u64.from(18446744073709551615))", max.rotate_left(u32::MAX)),
                ("lo.rotate_right(u16.from(65))", min.rotate_right(65)),
                ("~hi", !max),
                ("hi.wrapping_shl(u64.from(64))", max.wrapping_shl(64)),
            ] {
                // The source count needs its own U64 annotation, not implicit
                // destination typing of an otherwise-defaulted int literal.
                let expression = expression.replace("u64.from(18446744073709551615)", "count");
                source.push_str(&format!("print_i64(i64.wrapping_from({expression}))?\n"));
                expected.push_str(&format!("{}\n", value as i64));
            }
            for (expression, value) in [
                ("hi.try_add(1)", max.checked_add(1)),
                ("lo.try_sub(1)", min.checked_sub(1)),
                ("hi.try_mul(3)", max.checked_mul(3)),
                ("hi.try_neg()", max.checked_neg()),
                ("lo.try_neg()", min.checked_neg()),
                ("hi.try_div(hi)", Some(1)),
                ("hi.try_rem(hi)", Some(0)),
                ("hi.try_shr(1)", Some(max >> 1)),
            ] {
                source.push_str(&format!("print_i64(result_{}({expression}))?\n", $name));
                expected.push_str(&format!("{}\n", value.map_or(-101, |v| v as i64)));
            }
            source.push_str(&format!("print_i64(result_{}(hi.try_div(0)))?\nprint_i64(result_{}(hi.try_shl(count)))?\nprint_i64(i64.wrapping_from(echo_{}(hi)))?\nvar live=lo\nbump_{}(mut live)\nprint_i64(i64.wrapping_from(live))?\n", $name, $name, $name, $name));
            expected.push_str(&format!("-102\n-103\n{}\n{}\n", max as i64, min.wrapping_add(1) as i64));
            if min != 0 {
                source.push_str(&format!("print_i64(result_{}(lo.try_div(-1)))?\nprint_i64(result_{}(lo.try_rem(-1)))?\n", $name, $name));
                expected.push_str("-101\n0\n");
            }
            source.push_str("print_i64(if hi>lo{1}else{0})?\n}\n");
            expected.push_str("1\n");
        }};
    }
    cases!(i8, "i8");
    cases!(i16, "i16");
    cases!(i32, "i32");
    cases!(i64, "i64");
    cases!(u8, "u8");
    cases!(u16, "u16");
    cases!(u32, "u32");
    cases!(u64, "u64");
    cases!(i64, "int");
    cases!(u64, "uint");
    source.push_str("let minimum:i8=-(128)\nprint_i64(i64.from(minimum%(-1)))?\nprint_i64(i64.from(minimum.wrapping_div(-1)))?\nprint_i64(i64.from(minimum.saturating_div(-1)))?\nprint_i64(i64.from(minimum.saturating_neg()))?\nlet byte:u8=7\nprint_i64(i64.from(byte.saturating_neg()))?\nstructural(zero)?\nOk(0)}\n@derive(Copy)\nstruct Row{small:i8,large:u64,tail:u16}\nfn structural(zero:i64)->Result[void,IoError]{let input=Row{small:-128,large:u64.wrapping_from(zero).wrapping_sub(1),tail:65535};var values:List[Row]=List[_].new();values.try_push(input).unwrap();let row=values[0];print_i64(i64.from(row.small))?;print_i64(i64.wrapping_from(row.large))?;print_i64(i64.from(row.tail))?;Ok(())}\n");
    expected.push_str("0\n-128\n127\n127\n0\n-128\n-1\n65535\n");
    let binary = directory.build(&source, "policies");
    expect(
        &Command::new(binary).arg("A").output().unwrap(),
        0,
        expected.as_bytes(),
        b"",
    );
}

#[test]
fn integer_conversions_check_mathematical_ranges_across_signedness_and_width() {
    let directory = Directory::new();
    let mut source = String::from(
        "import std.process\ntype Byte=u8\nfn main()->Result[i64,IoError]{let zero=i64.from(process.args().get(0).ok_or(IoError.Argument)?.len())-1\n",
    );
    let mut expected = String::new();
    for (from, width, signed) in TYPES {
        let min = if signed { -(1_i128 << (width - 1)) } else { 0 };
        let max = (1_i128 << (width - u32::from(signed))) - 1;
        let values = if signed {
            vec![min, -1, max]
        } else {
            vec![min, max]
        };
        for value in values {
            source.push_str(&format!(
                "{{let base:{from}={value};let x=base.wrapping_add({from}.wrapping_from(zero));\n"
            ));
            for (to, bits, target_signed) in TYPES {
                let min = if target_signed {
                    -(1_i128 << (bits - 1))
                } else {
                    0
                };
                let max = (1_i128 << (bits - u32::from(target_signed))) - 1;
                let fits = (min..=max).contains(&value);
                let wrapped = value & ((1_i128 << bits) - 1);
                let wrapped = if target_signed && wrapped >= 1_i128 << (bits - 1) {
                    wrapped - (1_i128 << bits)
                } else {
                    wrapped
                };
                let saturated = value.clamp(min, max);
                source.push_str(&format!("print_i64(i64.wrapping_from({to}.wrapping_from(x)))?\nprint_i64(i64.wrapping_from({to}.saturating_from(x)))?\nprint_i64(match {to}.try_from(x){{Ok(n)=>{{i64.wrapping_from(n)}},Err(e)=>{{match e{{NumericError.OutOfRange=>{{-777}},NumericError.Overflow=>{{-666}},NumericError.ZeroDivisor=>{{-666}},NumericError.InvalidShift=>{{-666}},NumericError.Inexact=>{{-666}}}}}}}})?\n"));
                expected.push_str(&format!(
                    "{}\n{}\n{}\n",
                    wrapped as i64,
                    saturated as i64,
                    if fits { value as i64 } else { -777 }
                ));
                if fits {
                    source.push_str(&format!("print_i64(i64.wrapping_from({to}.from(x)))?\n"));
                    expected.push_str(&format!("{}\n", value as i64));
                }
            }
            source.push_str("}\n");
        }
    }
    source.push_str("let value=300+zero\nprint_i64(match Byte.try_from(value){Ok(n)=>{99},Err(e)=>{match e{NumericError.OutOfRange=>{0},NumericError.Overflow=>{99},NumericError.ZeroDivisor=>{99},NumericError.InvalidShift=>{99},NumericError.Inexact=>{99}}}})?\nOk(0)}");
    expected.push_str("0\n");
    let binary = directory.build(&source, "conversions");
    expect(
        &Command::new(binary).arg("A").output().unwrap(),
        0,
        expected.as_bytes(),
        b"",
    );
}

#[test]
fn integer_failures_trap_after_evaluation_without_backend_poison() {
    let directory = Directory::new();
    let binary = directory.build("import std.process\nfn main()->Result[i64,IoError]{let mode=i64.from(process.args().get(0).ok_or(IoError.Argument)?.len());print_view(b\"A\")?;if mode==1{let n:i8=i8.from(127+mode-1);let _=n+1};if mode==2{let n:u8=u8.from(mode-2);let _=n-1};if mode==3{let n:i16=i16.from(-32768+mode-3);let _=-n};if mode==4{let n:i8=1;let count:i16=i16.from(mode+4);let _=n<<count};if mode==5{let n:u32=1;let count:i8=i8.from(4-mode);let _=n>>count};if mode==6{let n:u64=1;let divisor:u64=u64.from(mode-6);let _=n/divisor};if mode==7{let _=u8.from(249+mode)};if mode==8{let n:i8=1;let count:i16=i16.from(7-mode);let _=n.rotate_left(count)};Ok(0)}", "traps");
    for mode in 1..=8 {
        let output = Command::new(&binary)
            .arg("x".repeat(mode))
            .output()
            .unwrap();
        let message = match mode {
            4 | 5 => "shift count outside the integer width",
            7 => "integer conversion outside the destination range",
            8 => "negative wrapping shift or rotation count",
            _ => "integer arithmetic overflow or zero divisor",
        };
        let operation = [
            "n+1",
            "n-1",
            "-n",
            "n<<count",
            "n>>count",
            "n/divisor",
            "u8.from(249+mode)",
            "n.rotate_left(count)",
        ][mode - 1];
        expect(
            &output,
            70,
            b"A",
            trap::message(&binary.with_extension("vro"), operation, message).as_bytes(),
        );
    }
}
