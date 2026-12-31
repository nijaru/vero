//! Exercise numeric conversions, bit preservation and fused `mul_add` through
//! the CLI. Run valid programs natively and use `vero check` for rejections.

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use vero::util::TempDir;

fn temp() -> TempDir {
    TempDir::new(&std::env::temp_dir()).unwrap()
}

fn write(root: &Path, path: &str, text: &str) -> PathBuf {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, text).unwrap();
    path
}

fn vero(root: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_vero"));
    command.current_dir(root).args(args);
    command
}

fn output(command: &mut Command) -> Output {
    command.output().unwrap()
}

fn expect_code(output: &Output, code: i32) {
    assert_eq!(
        output.status.code(),
        Some(code),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

fn silent_success(output: Output) {
    expect_code(&output, 0);
    assert!(output.stdout.is_empty());
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn events(output: Output, code: i32) -> Vec<Value> {
    expect_code(&output, code);
    assert!(
        output.stderr.is_empty(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| {
            let event: Value = serde_json::from_str(line).unwrap();
            assert_eq!(event["schema_version"], 1);
            event
        })
        .collect()
}

/// Run a silent-success `main` program through the real executable route.
fn run_main(body: &str) {
    run_program(&format!("fn main() {{\n{body}\n}}\n"), &["2"]);
}

fn run_program(source: &str, levels: &[&str]) {
    let directory = temp();
    let root = directory.path();
    write(root, "numeric.vro", source);
    for opt in levels {
        silent_success(output(&mut vero(
            root,
            &["run", "--opt", opt, "numeric.vro"],
        )));
    }
}

#[test]
fn round_to_rounds_int_and_float_sources_to_the_destination() {
    run_main(
        r#"
    let a: f64 = 3.round_to.[f64]()
    assert(a == 3.0)
    let b: f32 = 0.1.round_to.[f32]()
    assert(b.to_bits() == 1036831949)
    let c: f64 = 9007199254740993.round_to.[f64]()
    assert(c == 9007199254740992.0)
    let d: f32 = 16777217i64.round_to.[f32]()
    assert(d == 16777216.0f32)
    let e: f32 = 1.1f64.round_to.[f32]()
    assert(e.to_bits() == 1066192077)
    let f: f64 = 1.1f32.round_to.[f64]()
    assert(f != 1.1f64)
    let g: f32 = (-0.0f64).round_to.[f32]()
    assert(g.to_bits() == 2147483648)
    let h: f64 = 5e-324f64.round_to.[f32]().round_to.[f64]()
    assert(h == 0.0f64)
    let i: f32 = 1e300.round_to.[f32]()
    assert(i.to_bits() == 2139095040)
    let j: f64 = f64.from_bits(3936146074321813504u64).round_to.[f64]()
    assert(j.to_bits() == 3936146074321813504)
"#,
    );
}

#[test]
fn float_exact_requires_exactness() {
    run_main(
        r#"
    let a = 0.5.exact.[f32]()
    match a {
        .Ok(v) => assert(v == 0.5f32),
        .Err(_) => assert(false),
    }
    let b = 0.1.exact.[f32]()
    match b {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let c = 16777217.exact.[f32]()
    match c {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let d = 16777216.exact.[f32]()
    match d {
        .Ok(v) => assert(v == 16777216.0f32),
        .Err(_) => assert(false),
    }
    let e = 9007199254740993.exact.[f64]()
    match e {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let f = 9007199254740992.exact.[f64]()
    match f {
        .Ok(v) => assert(v == 9007199254740992.0),
        .Err(_) => assert(false),
    }
    assert(1e300.exact.[f32]().is_err())
    assert(1e300.round_to.[f32]().exact.[f32]().is_err())
    assert((-0.0f64).exact.[f64]().or_trap().to_bits() == 0x8000000000000000u64)
    let tiny = f64.from_bits(3936146074321813504u64)
    assert(tiny.exact.[f64]().or_trap().to_bits() == tiny.to_bits())
"#,
    );
}

#[test]
fn float_exact_requires_every_lane_to_be_finite() {
    run_program(
        r#"
import std.simd.Simd
fn reject(x: f64) {
    assert(x.exact.[f64]().is_err())
    assert(x.exact.[f32]().is_err())
    assert(x.round_to.[f32]().exact.[f64]().is_err())
    assert(Simd.from([0.5, x, 1.0]).exact.[f32]().is_err())
}
fn main() {
    let inf = f64.from_bits(0x7ff0000000000000u64)
    reject(inf)
    reject(-inf)
    reject(f64.from_bits(0x7ff8000000000000u64))
    let lanes = Simd.from([0.5f64, -0.0, 1.0]).exact.[f32]().or_trap().to_array()
    assert(lanes[0] == 0.5f32 and lanes[1].to_bits() == 0x80000000u32)
}
"#,
        &["0", "3"],
    );
}

#[test]
fn int_exact_checks_range_and_fraction() {
    run_main(
        r#"
    let a = 2.0.exact.[i32]()
    match a {
        .Ok(v) => assert(v == 2),
        .Err(_) => assert(false),
    }
    let b = 2.5.exact.[i32]()
    match b {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let c = 3000000000.0.exact.[i32]()
    match c {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let d = (-2147483649.0).exact.[i32]()
    match d {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let e = (-2147483648.0).exact.[i32]()
    match e {
        .Ok(v) => assert(v == -2147483648),
        .Err(_) => assert(false),
    }
    let f = (-9223372036854775808.0).exact.[i64]()
    match f {
        .Ok(v) => assert(v == -9223372036854775808),
        .Err(_) => assert(false),
    }
    let g = 9223372036854775808.0.exact.[u64]()
    match g {
        .Ok(v) => assert(v == 9223372036854775808),
        .Err(_) => assert(false),
    }
    let h = 18446744073709551616.0.exact.[u64]()
    match h {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let i = 255.0.exact.[u8]()
    match i {
        .Ok(v) => assert(v == 255),
        .Err(_) => assert(false),
    }
    let j = 255.5.exact.[u8]()
    match j {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let k = 1.5.exact.[u8]()
    match k {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let l = (-0.0f64).exact.[i32]()
    match l {
        .Ok(v) => assert(v == 0),
        .Err(_) => assert(false),
    }
    let m = (-0.0f64).exact.[u8]()
    match m {
        .Ok(v) => assert(v == 0),
        .Err(_) => assert(false),
    }
    let n = f64.from_bits(9221120237041090560u64).exact.[i32]()
    match n {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let o = f64.from_bits(9218868437227405312u64).exact.[i32]()
    match o {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
"#,
    );
}

#[test]
fn trunc_composed_with_exact_truncates_then_checks_finite_range() {
    run_main(
        r#"
    let a: i32 = 2.9.trunc().exact.[i32]().or_trap()
    assert(a == 2)
    let b: i32 = (-2.9).trunc().exact.[i32]().or_trap()
    assert(b == -2)
    let c: i32 = (-0.5).trunc().exact.[i32]().or_trap()
    assert(c == 0)
    let d: i32 = (-2147483648.0).trunc().exact.[i32]().or_trap()
    assert(d == -2147483648)
    let e: i32 = 2147483647.0.trunc().exact.[i32]().or_trap()
    assert(e == 2147483647)
    let f: u8 = 255.9.trunc().exact.[u8]().or_trap()
    assert(f == 255)
    let g: u8 = (-0.5).trunc().exact.[u8]().or_trap()
    assert(g == 0)
    let h: i64 = 9007199254740993.0.trunc().exact.[i64]().or_trap()
    assert(h == 9007199254740992)
    let i: i32 = 2.9f32.trunc().exact.[i32]().or_trap()
    assert(i == 2)
    assert((-128.5).trunc().exact.[i8]().or_trap() == -128i8)
    assert(2.1.ceil().exact.[i32]().or_trap() == 3)
    assert((-2.1).floor().exact.[i32]().or_trap() == -3)
    assert(2.5.round().exact.[i32]().or_trap() == 2)
    let j = 2.9.trunc().exact.[i32]()
    match j {
        .Ok(v) => assert(v == 2),
        .Err(_) => assert(false),
    }
    let k = (-0.5).trunc().exact.[u8]()
    match k {
        .Ok(v) => assert(v == 0),
        .Err(_) => assert(false),
    }
    let l = f64.from_bits(9221120237041090560u64).trunc().exact.[i32]()
    match l {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let m = f64.from_bits(9218868437227405312u64).trunc().exact.[i32]()
    match m {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let n = 3000000000.0.trunc().exact.[i32]()
    match n {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let o = (-3000000000.0).trunc().exact.[i32]()
    match o {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let p = 256.0.trunc().exact.[u8]()
    match p {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
"#,
    );
}

#[test]
fn or_trap_reports_exact_caller_location_for_result_and_option() {
    let directory = temp();
    let root = directory.path();
    let source = write(
        root,
        "trunc_traps.vro",
        r#"
test "nan trunc" { let _ = f64.from_bits(0x7ff8000000000000u64).trunc().exact.[i32]().or_trap() }
test "inf trunc" { let _ = f64.from_bits(0x7ff0000000000000u64).trunc().exact.[i32]().or_trap() }
test "range trunc" { let _ = 3000000000.0.trunc().exact.[i32]().or_trap() }
test "negative range trunc" { let _ = (-1.5).trunc().exact.[u8]().or_trap() }
test "none or_trap" { let x: int? = None; let _ = x.or_trap() }
"#,
    )
    .canonicalize()
    .unwrap();
    let values = events(
        output(&mut vero(
            root,
            &["test", "trunc_traps.vro", "--message-format", "json"],
        )),
        1,
    );
    assert_eq!(values.len(), 6);
    for (index, value) in values.iter().take(5).enumerate() {
        assert_eq!(value["status"], "trap");
        assert_eq!(value["stdout_b64"], "");
        let error = value["error"].as_str().unwrap();
        assert!(
            error.starts_with(&format!("{}:{}:", source.display(), index + 2)),
            "{error}"
        );
        assert!(error.ends_with(": trap: explicit trap"), "{error}");
    }
    assert_eq!(values.last().unwrap()["trapped"], 5);
}

#[test]
fn or_trap_preserves_affine_payloads_and_dependent_view_loans() {
    run_main(
        r#"
    let owned: Result[Text, NumericError] = Ok(text("ok")?)
    let extracted = (take owned).or_trap()
    assert(extracted.str() == "ok")
    let slice: Str? = Some(extracted.str())
    assert(slice.or_trap() == "ok")
"#,
    );
    let directory = temp();
    let root = directory.path();
    let bad = write(
        root,
        "dangling.vro",
        r#"
fn main() {
    var owner = text("hello")?
    let res: Result[Str, NumericError] = Ok(owner.str())
    let slice = res.or_trap()
    drop(take owner)
    assert(slice == "hello")
}
"#,
    );
    let out = output(&mut vero(root, &["check", bad.to_str().unwrap()]));
    expect_code(&out, 1);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("live loan"), "{stderr}");
}

#[test]
fn const_fn_supports_widen_round_to_and_exact_or_trap() {
    let directory = temp();
    let root = directory.path();
    let src = write(
        root,
        "const_conv.vro",
        r#"
const fn wide_i64(x: i32) -> i64 { return x.widen.[i64]() }
const fn wide_f64(x: i32) -> f64 { return x.widen.[f64]() }
const fn rounded(x: i64) -> f64 { return x.round_to.[f64]() }
const fn narrowed(x: int) -> u8 { return x.exact.[u8]().or_trap() }
const A: i64 = wide_i64(-7)
const B: f64 = wide_f64(42)
const C: f64 = rounded(9007199254740993)
const D: u8 = narrowed(200)
fn main() {
    assert(A == -7 and B == 42.0 and C == 9007199254740992.0 and D == 200u8)
}
"#,
    );
    silent_success(output(&mut vero(root, &["run", src.to_str().unwrap()])));
}

#[test]
fn exact_const_conversions_never_fall_back_to_rounding() {
    let directory = temp();
    let root = directory.path();
    for source in [
        "const X = 1e300.round_to.[f32]().exact.[f64]().or_trap()\nfn main() {}",
        "fn flag[const B: bool]() {}\nfn main() { flag.[const 0.1.exact.[f32]().or_trap() > 0.0]() }",
    ] {
        write(root, "exact.vro", source);
        let out = output(&mut vero(root, &["check", "exact.vro"]));
        expect_code(&out, 1);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("constant conversion is not exact"),
            "{stderr}"
        );
    }
    run_program(
        r#"fn pick[const N: int]() -> int { return N }
fn main() { assert(pick.[const 1.0.exact.[int]().or_trap()]() == 1) }"#,
        &["2"],
    );
}

#[test]
fn mut_view_enforces_exclusivity_and_retains_sink_after_error() {
    let directory = temp();
    let root = directory.path();
    let ok = write(
        root,
        "mut_ok.vro",
        r#"
import std.json
fn emit(mut out: TextBuilder, n: int) -> ! json.WriteError[AllocationError] {
    var w = json.Writer.new(mut out)
    w.begin_object()?
    w.key("n")?
    w.integer(n)?
    w.end_object()?
    (take w).finish()?
}
fn main() {
    var out = TextBuilder.new()
    emit(mut out, 1).or_trap()
    out.append("\n").or_trap()
    emit(mut out, 2).or_trap()
    assert(out.str() == "{\"n\":1}\n{\"n\":2}")
}
"#,
    );
    silent_success(output(&mut vero(root, &["run", ok.to_str().unwrap()])));

    let conflict = write(
        root,
        "mut_conflict.vro",
        r#"
import std.json
fn bad() {
    var out = TextBuilder.new()
    var w = json.Writer.new(mut out)
    let _ = out.len()
    let _ = w.null()
}
"#,
    );
    let out = output(&mut vero(root, &["check", conflict.to_str().unwrap()]));
    expect_code(&out, 1);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("live loan"), "{stderr}");
}

#[test]
fn to_bits_and_from_bits_preserve_exact_bits() {
    run_main(
        r#"
    let a: u64 = 1.5f64.to_bits()
    assert(a == 4609434218613702656)
    let b: f64 = f64.from_bits(4609434218613702656u64)
    assert(b == 1.5f64)
    let z = -0.0f64
    let c: u64 = z.to_bits()
    assert(c == 9223372036854775808)
    let w = f64.from_bits(9223372036854775808u64)
    let d: u64 = w.to_bits()
    assert(d == 9223372036854775808)
    let e: f32 = f32.from_bits(2147483648u32)
    assert(e.to_bits() == 2147483648)
    let v = 1.1f64.round_to.[f32]()
    let f: u32 = v.to_bits()
    assert(f == 1066192077)
    let nan = f64.from_bits(9221120237041090560u64)
    let g: f64 = f64.from_bits(nan.to_bits())
    assert(g.to_bits() == 9221120237041090560)
    let h: f64 = f64.from_bits(3936146074321813504u64)
    assert(h.to_bits() == 3936146074321813504)
"#,
    );
}

#[test]
fn mul_add_fuses_exactly() {
    run_main(
        r#"
    let x = 134217729.0f64
    let p = x.mul_add(x, -18014398509481984.0)
    assert(p == 268435457.0)
    let q = x * x - 18014398509481984.0
    assert(q == 268435456.0)
    let r: f32 = 1.5f32.mul_add(2.0f32, 3.0f32)
    assert(r == 6.0f32)
    let two = 2.0.round_to.[f64]()
    let three = 3.0.round_to.[f64]()
    let four = 4.0.round_to.[f64]()
    let s = two.mul_add(three, four)
    assert(s == 10.0f64)
"#,
    );
}

#[test]
fn only_explicit_mul_add_fuses_at_runtime() {
    // (n + 1)(n - 1) = n² - 1 rounds to n² for n = 2^13 (f32) and
    // 2^27 (f64, ties to even). Only a fused operation retains the -1.
    run_program(
        r#"
import std.env.args
fn main() {
    let offset = args().len() + 1
    let a = offset.round_to.[f32]()
    let x = 8192.0f32 + a
    let y = 8192.0f32 - a
    assert((x * y + -67108864.0f32).to_bits() == 0)
    assert(x.mul_add(y, -67108864.0f32).to_bits() == 0xbf800000)

    let b = offset.round_to.[f64]()
    let u = 134217728.0f64 + b
    let v = 134217728.0f64 - b
    assert((u * v + -18014398509481984.0f64).to_bits() == 0)
    assert(u.mul_add(v, -18014398509481984.0f64).to_bits() == 0xbff0000000000000)
}
"#,
        &["0", "3"],
    );
}

#[test]
fn unsupported_conversions_are_rejected_by_the_checker() {
    let directory = temp();
    let root = directory.path();
    let rejections = [
        (
            "fn main() {\n    let x: f64 = 1i64.widen.[f64]()\n}\n",
            "cannot widen i64 to f64",
        ),
        (
            "fn main() {\n    let x = 1.round_to.[i32]()\n}\n",
            "round_to requires a floating-point destination",
        ),
        (
            "fn main() {\n    let x: f64 = f64.from_bits(1u32)\n}\n",
            "expected u64, found u32",
        ),
        (
            "fn main() {\n    let x = 1.exact.[bool]()\n}\n",
            "expected a numeric lane type",
        ),
        (
            "fn main() {\n    let x = 1u32.widen.[int]()\n}\n",
            "cannot widen u32 to int",
        ),
        (
            "fn main() {\n    let x = 1i32.widen.[f32]()\n}\n",
            "cannot widen i32 to f32",
        ),
        (
            "fn main() {\n    let x = 1.round_to.[f32](2)\n}\n",
            "invalid SIMD method round_to or incorrect argument count",
        ),
        (
            "fn main() {\n    let x: u8 = 5; let _ = x.popcount()\n}\n",
            "unknown method popcount",
        ),
    ];
    for (index, (source, message)) in rejections.iter().enumerate() {
        let path = write(root, &format!("reject{index}.vro"), source);
        let output = output(&mut vero(root, &["check", path.to_str().unwrap()]));
        expect_code(&output, 1);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(message),
            "rejection {index} missing {message:?}: {stderr}"
        );
    }
}

#[test]
fn numeric_programs_qualify_through_build_and_run() {
    let directory = temp();
    let root = directory.path();
    let binary = directory.path().join("numeric-build");
    let source = write(
        root,
        "built.vro",
        r#"
fn main() {
    let a: f64 = 9007199254740993.round_to.[f64]()
    assert(a == 9007199254740992.0)
    let b = (-0.5).trunc().exact.[i32]()
    match b {
        .Ok(v) => assert(v == 0),
        .Err(_) => assert(false),
    }
    let x = 134217729.0f64
    assert(x.mul_add(x, -18014398509481984.0) == 268435457.0)
}
"#,
    );
    silent_success(output(&mut vero(
        root,
        &[
            "build",
            source.to_str().unwrap(),
            "-o",
            binary.to_str().unwrap(),
        ],
    )));
    silent_success(output(&mut Command::new(&binary)));
}
