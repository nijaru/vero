//! Slice 5 Wave 1A numeric lane: f32/f64 IEEE conversion builtins and
//! `mul_add`, qualified through the real CLI routes (`vero run`, `vero test`,
//! `vero check`). Positive witnesses execute natively; intended rejections are
//! checker-only and never executed.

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
    let directory = temp();
    let root = directory.path();
    write(root, "numeric.vro", &format!("fn main() {{\n{body}\n}}\n"));
    silent_success(output(&mut vero(root, &["run", "numeric.vro"])));
}

#[test]
fn round_from_rounds_int_and_float_sources_to_the_destination() {
    run_main(
        r#"
    let a: f64 = f64.round_from(3)
    assert(a == 3.0)
    let b: f32 = f32.round_from(0.1)
    assert(b.to_bits() == 1036831949)
    let c: f64 = f64.round_from(9007199254740993)
    assert(c == 9007199254740992.0)
    let d: f32 = f32.round_from(16777217i64)
    assert(d == 16777216.0f32)
    let e: f32 = f32.round_from(1.1f64)
    assert(e.to_bits() == 1066192077)
    let f: f64 = f64.round_from(1.1f32)
    assert(f != 1.1f64)
    let g: f32 = f32.round_from(-0.0f64)
    assert(g.to_bits() == 2147483648)
    let h: f64 = f64.round_from(f32.round_from(5e-324f64))
    assert(h == 0.0f64)
    let i: f32 = f32.round_from(1e300)
    assert(i.to_bits() == 2139095040)
    let j: f64 = f64.round_from(f64.from_bits(3936146074321813504u64))
    assert(j.to_bits() == 3936146074321813504)
"#,
    );
}

#[test]
fn float_try_from_requires_exactness() {
    run_main(
        r#"
    let a = f32.try_from(0.5)
    match a {
        .Ok(v) => assert(v == 0.5f32),
        .Err(_) => assert(false),
    }
    let b = f32.try_from(0.1)
    match b {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let c = f32.try_from(16777217)
    match c {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let d = f32.try_from(16777216)
    match d {
        .Ok(v) => assert(v == 16777216.0f32),
        .Err(_) => assert(false),
    }
    let e = f64.try_from(9007199254740993)
    match e {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let f = f64.try_from(9007199254740992)
    match f {
        .Ok(v) => assert(v == 9007199254740992.0),
        .Err(_) => assert(false),
    }
    let g = f32.try_from(f64.from_bits(9221120237041090560u64))
    match g {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let h = f64.try_from(f64.from_bits(9218868437227405312u64))
    match h {
        .Ok(v) => assert(v.to_bits() == 9218868437227405312),
        .Err(_) => assert(false),
    }
    let i = f32.try_from(1e300)
    match i {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let j = f32.try_from(f32.round_from(1e300))
    match j {
        .Ok(v) => assert(v.to_bits() == 2139095040),
        .Err(_) => assert(false),
    }
    let k = f64.try_from(-0.0f64)
    match k {
        .Ok(v) => assert(v.to_bits() == 9223372036854775808),
        .Err(_) => assert(false),
    }
    let l = f64.try_from(f64.from_bits(3936146074321813504u64))
    match l {
        .Ok(v) => assert(v.to_bits() == 3936146074321813504),
        .Err(_) => assert(false),
    }
"#,
    );
}

#[test]
fn int_try_from_checks_range_before_fraction() {
    run_main(
        r#"
    let a = i32.try_from(2.0)
    match a {
        .Ok(v) => assert(v == 2),
        .Err(_) => assert(false),
    }
    let b = i32.try_from(2.5)
    match b {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let c = i32.try_from(3000000000.0)
    match c {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let d = i32.try_from(-2147483649.0)
    match d {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let e = i32.try_from(-2147483648.0)
    match e {
        .Ok(v) => assert(v == -2147483648),
        .Err(_) => assert(false),
    }
    let f = i64.try_from(-9223372036854775808.0)
    match f {
        .Ok(v) => assert(v == -9223372036854775808),
        .Err(_) => assert(false),
    }
    let g = u64.try_from(9223372036854775808.0)
    match g {
        .Ok(v) => assert(v == 9223372036854775808),
        .Err(_) => assert(false),
    }
    let h = u64.try_from(18446744073709551616.0)
    match h {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let i = u8.try_from(255.0)
    match i {
        .Ok(v) => assert(v == 255),
        .Err(_) => assert(false),
    }
    let j = u8.try_from(255.5)
    match j {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let k = u8.try_from(1.5)
    match k {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let l = i32.try_from(-0.0f64)
    match l {
        .Ok(v) => assert(v == 0),
        .Err(_) => assert(false),
    }
    let m = u8.try_from(-0.0f64)
    match m {
        .Ok(v) => assert(v == 0),
        .Err(_) => assert(false),
    }
    let n = i32.try_from(f64.from_bits(9221120237041090560u64))
    match n {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let o = i32.try_from(f64.from_bits(9218868437227405312u64))
    match o {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
"#,
    );
}

#[test]
fn trunc_conversions_truncate_then_check_finite_range() {
    run_main(
        r#"
    let a: i32 = i32.from_trunc(2.9)
    assert(a == 2)
    let b: i32 = i32.from_trunc(-2.9)
    assert(b == -2)
    let c: i32 = i32.from_trunc(-0.5)
    assert(c == 0)
    let d: i32 = i32.from_trunc(-2147483648.0)
    assert(d == -2147483648)
    let e: i32 = i32.from_trunc(2147483647.0)
    assert(e == 2147483647)
    let f: u8 = u8.from_trunc(255.9)
    assert(f == 255)
    let g: u8 = u8.from_trunc(-0.5)
    assert(g == 0)
    let h: i64 = i64.from_trunc(9007199254740993.0)
    assert(h == 9007199254740992)
    let i: i32 = i32.from_trunc(2.9f32)
    assert(i == 2)
    let j = i32.try_from_trunc(2.9)
    match j {
        .Ok(v) => assert(v == 2),
        .Err(_) => assert(false),
    }
    let k = u8.try_from_trunc(-0.5)
    match k {
        .Ok(v) => assert(v == 0),
        .Err(_) => assert(false),
    }
    let l = i32.try_from_trunc(f64.from_bits(9221120237041090560u64))
    match l {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let m = i32.try_from_trunc(f64.from_bits(9218868437227405312u64))
    match m {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let n = i32.try_from_trunc(3000000000.0)
    match n {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let o = i32.try_from_trunc(-3000000000.0)
    match o {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
    let p = u8.try_from_trunc(256.0)
    match p {
        .Ok(_) => assert(false),
        .Err(_) => {},
    }
"#,
    );
}

#[test]
fn from_trunc_traps_nan_infinity_and_out_of_range() {
    let directory = temp();
    let root = directory.path();
    let source = write(
        root,
        "trunc_traps.vro",
        r#"
test "nan trunc" { let x = i32.from_trunc(f64.from_bits(0x7ff8000000000000u64)) }
test "inf trunc" { let x = i32.from_trunc(f64.from_bits(0x7ff0000000000000u64)) }
test "range trunc" { let x = i32.from_trunc(3000000000.0) }
test "negative range trunc" { let x = u8.from_trunc(-1.5) }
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
    assert_eq!(values.len(), 5);
    for (index, value) in values.iter().take(4).enumerate() {
        assert_eq!(value["status"], "trap");
        assert_eq!(value["stdout_b64"], "");
        let error = value["error"].as_str().unwrap();
        assert!(
            error.starts_with(&format!("{}:{}:", source.display(), index + 2)),
            "{error}"
        );
        assert!(
            error.ends_with(": trap: float to integer conversion out of range"),
            "{error}"
        );
    }
    assert_eq!(values.last().unwrap()["trapped"], 4);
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
    let v = f32.round_from(1.1f64)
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
    let two = f64.round_from(2.0)
    let three = f64.round_from(3.0)
    let four = f64.round_from(4.0)
    let s = two.mul_add(three, four)
    assert(s == 10.0f64)
"#,
    );
}

#[test]
fn unsupported_conversions_are_rejected_by_the_checker() {
    let directory = temp();
    let root = directory.path();
    let rejections = [
        (
            "fn main() {\n    let x: f64 = f64.from(1)\n}\n",
            "float destinations offer round_from and try_from",
        ),
        (
            "fn main() {\n    let x = i32.round_from(1)\n}\n",
            "integer destinations do not offer round_from",
        ),
        (
            "fn main() {\n    let x: f64 = f64.from_bits(1u32)\n}\n",
            "expected u64, found u32",
        ),
        (
            "fn main() {\n    let x: i32 = i32.from(1.5)\n}\n",
            "float sources convert to integers with from_trunc or try_from_trunc",
        ),
        (
            "fn main() {\n    let x: f32 = f32.from_trunc(1.0)\n}\n",
            "from_trunc and try_from_trunc target integer types",
        ),
        (
            "fn main() {\n    let x: i32 = i32.from_trunc(1)\n}\n",
            "from_trunc and try_from_trunc require float operands",
        ),
        (
            "fn main() {\n    let x: f32 = f32.round_from(1, 2)\n}\n",
            "round_from requires one operand",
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
    let a: f64 = f64.round_from(9007199254740993)
    assert(a == 9007199254740992.0)
    let b = i32.try_from_trunc(-0.5)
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
