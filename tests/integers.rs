use kero::check_source;
use std::{
    fs,
    path::PathBuf,
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

const TYPES: [(&str, u32, bool); 8] = [
    ("I8", 8, true),
    ("I16", 16, true),
    ("I32", 32, true),
    ("I64", 64, true),
    ("U8", 8, false),
    ("U16", 16, false),
    ("U32", 32, false),
    ("U64", 64, false),
];

#[test]
fn integer_constraints_precede_defaulting_and_preserve_one_binding_type() {
    for (name, width, signed) in TYPES {
        let min = if signed { -(1_i128 << (width - 1)) } else { 0 };
        let max = (1_i128 << (width - u32::from(signed))) - 1;
        for value in [min, max] {
            check_source(&format!(
                "fn use_value(n:{name})->Unit{{()}}\nfn main()->I64{{let n={value};use_value(n);0}}"
            ))
            .unwrap();
        }
        for value in [min - 1, max + 1] {
            let source = format!("fn main()->I64{{let n:{name}={value};0}}");
            let error = check_source(&source).err().expect("range failure");
            assert_eq!(error.code, "T001");
            assert_eq!(
                error.message,
                format!("integer literal is outside the {name} range")
            );
        }
    }
    for source in [
        "fn f(n:U8)->Unit{()}\nfn main()->I64{var n=1;let copy=n;n=2;f(copy);f(n);0}",
        "fn f(p:&U8)->U8{*p}\nfn main()->I64{let n=255;I64.from(f(&n))}",
        "fn f(n:I8)->I8{n}\nfn main()->I64{let n=-(128);I64.from(f(n))}",
        "fn f(n:U8)->Unit{()}\nfn main()->I64{let n=1;loop{f(n);break};0}",
        "fn main()->I64{let a:U64=0xffff_ffff_ffff_ffff;let n:U8=1;I64.from(n.wrapping_shl(a))}",
        "type Byte=U8\nstruct Pair{a:I8,b:Byte}\nfn main()->I64{let p=Pair{a:-128,b:255};let Pair{a,b}=p;I64.from(a)+I64.from(b)}",
        "fn main()->I64{var values:List[U16]=list();let n=65535;values.push(n);I64.from(values.at(0))}",
        "fn main()->I64{let _=U8.try_from(300);let _=U8.from(-1);0}",
        "fn main()->I64{let n:U8=-0;I64.from(n)}",
    ] {
        check_source(source).unwrap_or_else(|e| panic!("{}: {source}", e.message));
    }
    for source in [
        "fn a(n:U8)->Unit{()}\nfn b(n:I64)->Unit{()}\nfn main()->I64{let n=1;a(n);b(n);0}",
        "fn a(n:U8)->Unit{()}\nfn b(n:I64)->Unit{()}\nfn main()->I64{let n=1;if false{a(n)};b(n);0}",
        "fn stop()->Never{loop{}}\nfn eat(a:I64,b:U8,c:I64)->Unit{()}\nfn main()->I64{let n=1;eat(stop(),n,n)}",
        "fn stop()->Never{loop{}}\nfn eat(a:I64,b:U8)->I64{a}\nfn wide(n:I64)->Unit{()}\nfn main()->I64{let n=1;if true{eat(stop(),n)}else{wide(n);0}}",
        "fn main()->I64{let n:U8=1;let _=-n;0}",
        "fn main()->I64{let n:U8=1;let m:I8=1;let _=n+m;0}",
        "fn main()->I64{let n:U8=1;let _=n==true;0}",
        "fn main()->I64{let _=U8.from(true);0}",
        "fn main()->I64{let n:U8=1;let _=I64.from(&n);0}",
        "fn main()->I64{let n=18446744073709551615;let _=U64.from(n);0}",
        "fn stop()->Never{loop{}}\nfn eat(a:I64,b:U8)->Unit{()}\nfn main()->I64{eat(stop(),256)}",
        "fn main()->I64{if false{let n:U8=256};0}",
    ] {
        let error = check_source(source)
            .err()
            .unwrap_or_else(|| panic!("accepted: {source}"));
        assert_eq!(error.code, "T001", "{}: {source}", error.message);
    }
}

struct Directory(PathBuf);
impl Directory {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "kero-integers-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn build(&self, source: &str, name: &str) -> PathBuf {
        let path = self.0.join(format!("{name}.kero"));
        fs::write(&path, source).unwrap();
        let binary = self.0.join(name);
        let output = Command::new(env!("CARGO_BIN_EXE_kero"))
            .args(["build"])
            .arg(path)
            .arg("-o")
            .arg(&binary)
            .output()
            .unwrap();
        expect(&output, 0, b"", b"");
        binary
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}
fn expect(output: &Output, status: i32, stdout: &[u8], stderr: &[u8]) {
    assert_eq!(output.status.code(), Some(status), "{output:?}");
    assert_eq!(output.stdout, stdout, "{output:?}");
    assert_eq!(output.stderr, stderr, "{output:?}");
}

#[test]
fn integer_widths_execute_policies_inference_layouts_and_count_types() {
    let directory = Directory::new();
    let mut source = String::new();
    for (name, _, _) in TYPES {
        source.push_str(&format!("fn echo_{name}(n:{name})->{name}{{n}}\nfn bump_{name}(mut n:{name})->Unit{{n=n.wrapping_add(1)}}\nfn result_{name}(r:Result[{name},NumericError])->I64{{match r{{Ok(n)=>{{I64.wrapping_from(n)}},Err(e)=>{{match e{{NumericError.Overflow=>{{-101}},NumericError.ZeroDivisor=>{{-102}},NumericError.InvalidShift=>{{-103}},NumericError.OutOfRange=>{{-104}},NumericError.Inexact=>{{-105}}}}}}}}}}\n"));
    }
    source.push_str("fn constrain(n:U8)->Unit{()}\nfn main()->Result[I64,IoError]{\nlet n=255\nlet sum=n.wrapping_add(1)\nif false{constrain(n)}\nprint_i64(I64.from(sum))?\nlet zero=argument(1)?.len()-1\n");
    let mut expected = String::from("0\n");
    macro_rules! cases {
        ($ty:ty, $name:literal) => {{
            let min = <$ty>::MIN;
            let max = <$ty>::MAX;
            source.push_str(&format!("{{let lo0:{}={min};let hi0: {}={max};let lo=lo0.wrapping_add({}.wrapping_from(zero));let hi=hi0.wrapping_add({}.wrapping_from(zero));\n", $name, $name, $name, $name));
            source.push_str("let count:U64=18446744073709551615\n");
            for (expression, value) in [
                ("hi.wrapping_add(1)", max.wrapping_add(1)),
                ("lo.wrapping_sub(1)", min.wrapping_sub(1)),
                ("hi.wrapping_mul(3)", max.wrapping_mul(3)),
                ("hi.wrapping_neg()", max.wrapping_neg()),
                ("hi.saturating_add(1)", max.saturating_add(1)),
                ("lo.saturating_sub(1)", min.saturating_sub(1)),
                ("hi.saturating_mul(3)", max.saturating_mul(3)),
                ("lo >> U8.from(1)", min >> 1),
                ("hi << U64.from(1)", max << 1),
                ("hi.rotate_left(U64.from(18446744073709551615))", max.rotate_left(u32::MAX)),
                ("lo.rotate_right(U16.from(65))", min.rotate_right(65)),
                ("~hi", !max),
                ("hi.wrapping_shl(U64.from(64))", max.wrapping_shl(64)),
            ] {
                // The source count needs its own U64 annotation, not implicit
                // destination typing of an otherwise-defaulted I64 literal.
                let expression = expression.replace("U64.from(18446744073709551615)", "count");
                source.push_str(&format!("print_i64(I64.wrapping_from({expression}))?\n"));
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
            source.push_str(&format!("print_i64(result_{}(hi.try_div(0)))?\nprint_i64(result_{}(hi.try_shl(count)))?\nprint_i64(I64.wrapping_from(echo_{}(hi)))?\nvar live=lo\nbump_{}(live)\nprint_i64(I64.wrapping_from(live))?\n", $name, $name, $name, $name));
            expected.push_str(&format!("-102\n-103\n{}\n{}\n", max as i64, min.wrapping_add(1) as i64));
            if min != 0 {
                source.push_str(&format!("print_i64(result_{}(lo.try_div(-1)))?\nprint_i64(result_{}(lo.try_rem(-1)))?\n", $name, $name));
                expected.push_str("-101\n0\n");
            }
            source.push_str("print_i64(if hi>lo{1}else{0})?\n}\n");
            expected.push_str("1\n");
        }};
    }
    cases!(i8, "I8");
    cases!(i16, "I16");
    cases!(i32, "I32");
    cases!(i64, "I64");
    cases!(u8, "U8");
    cases!(u16, "U16");
    cases!(u32, "U32");
    cases!(u64, "U64");
    source.push_str("let minimum:I8=-(128)\nprint_i64(I64.from(minimum%(-1)))?\nprint_i64(I64.from(minimum.wrapping_div(-1)))?\nprint_i64(I64.from(minimum.saturating_div(-1)))?\nprint_i64(I64.from(minimum.saturating_neg()))?\nlet byte:U8=7\nprint_i64(I64.from(byte.saturating_neg()))?\nstructural(zero)?\nOk(0)}\nstruct Row{small:I8,large:U64,tail:U16}\nfn structural(zero:I64)->Result[Unit,IoError]{let input=Row{small:-128,large:U64.wrapping_from(zero).wrapping_sub(1),tail:65535};var values:List[Row]=list();values.push(input);let row=values.at(0);print_i64(I64.from(row.small))?;print_i64(I64.wrapping_from(row.large))?;print_i64(I64.from(row.tail))?;Ok(())}\n");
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
        "type Byte=U8\nfn main()->Result[I64,IoError]{let zero=argument(1)?.len()-1\n",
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
                source.push_str(&format!("print_i64(I64.wrapping_from({to}.wrapping_from(x)))?\nprint_i64(I64.wrapping_from({to}.saturating_from(x)))?\nprint_i64(match {to}.try_from(x){{Ok(n)=>{{I64.wrapping_from(n)}},Err(e)=>{{match e{{NumericError.OutOfRange=>{{-777}},NumericError.Overflow=>{{-666}},NumericError.ZeroDivisor=>{{-666}},NumericError.InvalidShift=>{{-666}},NumericError.Inexact=>{{-666}}}}}}}})?\n"));
                expected.push_str(&format!(
                    "{}\n{}\n{}\n",
                    wrapped as i64,
                    saturated as i64,
                    if fits { value as i64 } else { -777 }
                ));
                if fits {
                    source.push_str(&format!("print_i64(I64.wrapping_from({to}.from(x)))?\n"));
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
    let binary = directory.build("fn main()->Result[I64,IoError]{let mode=argument(1)?.len();print_view(\"A\")?;if mode==1{let n:I8=I8.from(127+mode-1);let _=n+1};if mode==2{let n:U8=U8.from(mode-2);let _=n-1};if mode==3{let n:I16=I16.from(-32768+mode-3);let _=-n};if mode==4{let n:I8=1;let count:I16=I16.from(mode+4);let _=n<<count};if mode==5{let n:U32=1;let count:I8=I8.from(4-mode);let _=n>>count};if mode==6{let n:U64=1;let divisor:U64=U64.from(mode-6);let _=n/divisor};if mode==7{let _=U8.from(249+mode)};if mode==8{let n:I8=1;let count:I16=I16.from(7-mode);let _=n.rotate_left(count)};Ok(0)}", "traps");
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
        expect(
            &output,
            70,
            b"A",
            format!("kero trap: {message}\n").as_bytes(),
        );
    }
}
