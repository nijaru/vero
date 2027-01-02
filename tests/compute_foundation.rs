use std::fs;
use std::process::{Command, Output};
use vero::util::TempDir;

#[path = "compute_foundation/consts.rs"]
mod consts;
#[path = "compute_foundation/markers.rs"]
mod markers;
#[path = "compute_foundation/numeric.rs"]
mod numeric;
#[path = "compute_foundation/simd.rs"]
mod simd;

fn invoke(tool: &str, source: &str, options: &[&str]) -> Output {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(dir.path().join("main.vro"), source).unwrap();
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(dir.path())
        .arg(tool)
        .arg("main.vro")
        .args(options)
        .output()
        .unwrap()
}

fn expect_success(out: Output) {
    assert!(
        out.status.success(),
        "{out:?}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn expect_failure(out: Output, needle: &str) {
    assert!(!out.status.success(), "unexpected success: {out:?}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains(needle), "expected {needle:?} in {stderr}");
}

#[test]
fn portable_lane_bounds_join_paths_and_forget_mutated_values() {
    let source = r#"portable fn write(mut n: u32, x: u32) { n = x }
portable fn calc(x: u32, f: bool) -> u32 {
    var n = x & 15
    if f { n = x & 31 }
    let m = if f { x & 1 } else { x & 7 }
    return n * 100 + m
}
fn main() {
    assert(calc(u32.max, true) == 3101)
    assert(calc(u32.max, false) == 1507)
}
"#;
    for opt in ["0", "2"] {
        expect_success(invoke("run", source, &["--opt", opt]));
    }
    for edit in [
        "if f { n = x }",
        "n = x.wrapping_add(1)",
        "write(mut n, x)",
        "n = x; for _ in 0..0 { n = x & 7 }",
        "for _ in 0..2 { let _ = n * 100; n = x }",
    ] {
        let changed = source.replace("if f { n = x & 31 }", edit);
        expect_failure(invoke("check", &changed, &[]), "u32 multiplication");
    }
}

const BLEND: &str = r#"portable fn blend(a: u8, b: u8, weight: u8) -> u8 {
    let src = a.widen.[u32]()
    let dst = b.widen.[u32]()
    let w = weight.widen.[u32]()
    let inv = 255u32 - w
    let result = (src * w + dst * inv) / 255u32
    return result.exact.[u8]().or_trap()
}
"#;

#[test]
fn complementary_weights_prove_scalar_symbolic_and_kernel_lanes() {
    let stencil = BLEND
        .replace("255u32", "256u32")
        .replace("src * w + dst * inv", "src * inv + dst * w");
    for (scalar, scale) in [(BLEND, 255), (stencil.as_str(), 256)] {
        let vector = scalar
            .replace("blend(", "vector[const N: int](")
            .replace(": u8", ": Simd[u8, N]")
            .replace("-> u8", "-> Simd[u8, N]")
            .replace(
                &format!("{scale}u32"),
                &format!("Simd.[u32, N].splat({scale}u32)"),
            );
        let kernel = scalar
            .replace(
                "portable fn blend(",
                "kernel[gpu] fn pixel(grid: gpu.Grid[1, 1], ",
            )
            .replace(" -> u8", "")
            .replace("return result", "let _ = result");
        let source = format!("import std.gpu\nimport std.simd.Simd\n{scalar}{vector}{kernel}");
        expect_success(invoke("check", &source, &[]));
    }
    for source in [
        BLEND.replace("a.widen.[u32]()", "a.widen.[u32]() % 201"),
        BLEND.replace("src * w", "w * src"),
        BLEND.replace("255u32 - w", "(255u8 - weight).widen.[u32]()"),
    ] {
        expect_success(invoke("check", &source, &[]));
    }
}

#[test]
fn complementary_weights_require_each_proof_and_the_same_weight() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let check = |options: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(dir.path())
            .args(["check", "main.vro", "--message-format", "json"])
            .args(options)
            .output()
            .unwrap()
    };
    let file = dir.path().join("main.vro");
    fs::write(&file, BLEND).unwrap();
    expect_success(check(&[]));
    for (from, to, reason) in [
        ("/ 255u32", "/ 254u32", "conservative range 0..=256"),
        (
            "let inv = 255u32 - w",
            "var inv = 255u32 - w; inv = dst",
            "exact conversion",
        ),
        (
            "let inv = 255u32 - w",
            "var inv = 255u32 - w; if a == b { inv = dst }",
            "exact conversion",
        ),
        (
            "255u32 - w",
            "if a == b { 255u32 - w } else { dst }",
            "exact conversion",
        ),
        // The product is bounded above by w, but subtracting that estimate
        // would lose the case where src is even and inv remains 255.
        ("255u32 - w", "255u32 - w * (src & 1)", "exact conversion"),
        ("src * w", "(a * weight).widen.[u32]()", "u8 multiplication"),
        ("/ 255u32", "/ w", "divisor"),
        ("255u32 - w", "254u32 - w", "subtraction"),
        ("return result.", "return 256u32.", "value 256 exceeds 255"),
    ] {
        fs::write(&file, BLEND.replace(from, to)).unwrap();
        let cached = check(&[]);
        let fresh = check(&["--no-cache"]);
        assert_eq!(cached.stderr, fresh.stderr);
        let err = String::from_utf8_lossy(&cached.stderr);
        assert!(
            !cached.status.success() && err.contains("V1010") && err.contains(reason),
            "{err}"
        );
        assert!(
            !["truncat", "wrapp", "saturat"]
                .iter()
                .any(|word| err.contains(word)),
            "{err}"
        );
    }
}

#[test]
fn portable_integer_proofs_check_every_lane_before_selection() {
    let source = r#"import std.simd.Simd
portable fn mean[const W: int](x: Simd[u32, W], y: Simd[u32, W]) -> Simd[u32, W] {
    let high = (x >> 1) + (y >> 1)
    let carry = ((x & 1) + (y & 1)) >> 1
    return high + carry
}
fn main() {
    let x = Simd.from([u32.max, 1, 2, 5])
    let y = Simd.from([u32.max, 0, 3, 7])
    let result = mean(x, y).to_array()
    assert(result[0] == u32.max and result[1] == 0 and result[2] == 2 and result[3] == 6)
}
"#;
    expect_success(invoke("run", source, &[]));
    for (expr, why) in [
        ("(x + y) >> 1", "u32 addition"),
        ("(x == x).select(high, x + 1)", "u32 addition"),
        ("x >> 32", "below 32"),
        ("x / (y & 3)", "divisor"),
        ("x << 1", "may trap"),
    ] {
        let changed = source.replace("high + carry", expr);
        expect_failure(invoke("check", &changed, &[]), why);
    }
    expect_failure(
        invoke(
            "check",
            "portable fn bad(n: u64) -> u64 { return n * n }",
            &[],
        ),
        "340282366920938463426481119284349108225",
    );
}

#[test]
fn exact_or_trap_keeps_host_checks_and_evaluates_once() {
    let source = r#"import std.simd.Simd
fn samples(mut calls: int) -> Simd[u32, 4] {
    calls += 1
    return Simd.from([0u32, 1, 2, 255])
}
fn main() {
    var calls = 0
    let lanes = samples(mut calls).exact.[u8]().or_trap().to_array()
    assert(calls == 1 and lanes[3] == 255)
}
"#;
    for opt in ["0", "2"] {
        expect_success(invoke("run", source, &["--opt", opt]));
        let failed = invoke(
            "run",
            &source.replace("2, 255]", "2, 256]"),
            &["--opt", opt],
        );
        expect_failure(failed, "explicit trap");
    }
    let guarded = "pure portable fn byte(x: u32) -> u8 { return (x & 255).exact.[u8]().or_trap() }";
    expect_success(invoke("check", guarded, &[]));
    expect_failure(
        invoke(
            "check",
            &guarded.replace("portable ", "").replace("x & 255", "x"),
            &[],
        ),
        "pure contract",
    );
    // A user-written handler is not the fused intrinsic.
    expect_failure(
        invoke(
            "check",
            &guarded.replace(".or_trap()", " catch _ => trap()"),
            &[],
        ),
        "nontrapping portable operation",
    );
}

#[test]
fn imported_polynomial_accepts_nominals_scalars_and_multiple_vector_widths() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("src/math")).unwrap();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'app'\nentry = 'src'\n",
    )
    .unwrap();
    fs::write(
        root.join("src/math/lib.vro"),
        r#"import std.ops.{Add, Mul}
pub fn poly[T: Add + Mul](x: T, a: T, b: T, c: T) -> T { return (a * x + b) * x + c }
"#,
    )
    .unwrap();
    fs::write(root.join("src/main.vro"), r#"import .math.poly
import std.ops.{Add, Sub, Mul, Div, Neg, BitAnd}
import std.simd.{Simd, SimdLane}
struct Dual { v: int, d: int }
impl Add for Dual { fn add(self, y: Self) -> Self { return Dual { v: self.v + y.v, d: self.d + y.d } } }
impl Mul for Dual { fn mul(self, y: Self) -> Self { return Dual { v: self.v * y.v, d: self.d * y.v + self.v * y.d } } }
struct Complex { r: int, i: int }
impl Add for Complex { fn add(self, y: Self) -> Self { return Complex { r: self.r + y.r, i: self.i + y.i } } }
impl Mul for Complex { fn mul(self, y: Self) -> Self { return Complex { r: self.r * y.r - self.i * y.i, i: self.i * y.r + self.r * y.i } } }
fn supports_add[T]() -> bool { return comptime if T implements Add { true } else { false } }
fn eval_w[const N: int](x: Simd[f32, N]) -> Simd[f32, N] { return poly(x, x, x, x) }
fn via_real[T: Real](x: T) -> T { return poly(x, x, x, x) }
fn real_ops[T: Real](x: T) -> T { return Neg.neg(Div.div(Sub.sub(x, x), x)) }
portable fn square[T: Real](x: T) -> T { return x * x }
fn lanes[T: SimdLane, const N: int](x: Simd[T, N]) -> Simd[T, N] { return Div.div(Sub.sub(poly(x, x, x, x), x), x) }
fn bits[T: SimdLane + BitAnd, const N: int](x: Simd[T, N]) -> Simd[T, N] { return BitAnd.bit_and(x, x) }
fn main() {
    assert(poly(2.0f64, 1.0, 2.0, 3.0) == 11.0)
    let d = poly(Dual { v: 2, d: 1 }, Dual { v: 1, d: 0 }, Dual { v: 2, d: 0 }, Dual { v: 3, d: 0 })
    assert(d.v == 11 and d.d == 6)
    let z = poly(Complex { r: 0, i: 1 }, Complex { r: 1, i: 0 }, Complex { r: 2, i: 0 }, Complex { r: 3, i: 0 })
    assert(z.r == 2 and z.i == 2)
    assert(supports_add.[Simd[f32, 1]]() and supports_add.[Simd[f32, 4]]())
    assert(not supports_add.[bool]())
    assert(eval_w.[1](2.0f32) == 14.0)
    assert((eval_w.[3](Simd.splat(2.0)) == 14.0).all())
    let v = Simd.[f32, 4].splat(2.0)
    assert((eval_w(v) == 14.0).all())
    assert((eval_w.[64](Simd.splat(2.0)) == 14.0).all())
    assert(via_real(2.0) == 14.0 and (via_real(v) == 14.0).all())
    assert((real_ops(v) == 0.0).all() and (square(v) == 4.0).all())
    let i = Simd.[i32, 4].splat(2)
    assert((lanes(i) == 6).all() and (bits(i) == i).all())
}
"#).unwrap();
    for action in ["check", "run"] {
        expect_success(
            Command::new(env!("CARGO_BIN_EXE_vero"))
                .current_dir(root)
                .arg(action)
                .output()
                .unwrap(),
        );
    }
}

#[test]
fn homogeneous_operator_witnesses_match_direct_lane_operations() {
    let ops = [
        ("Add", "add", "+"),
        ("Sub", "sub", "-"),
        ("Mul", "mul", "*"),
        ("Div", "div", "/"),
        ("Neg", "neg", "-"),
        ("Rem", "rem", "%"),
        ("BitAnd", "bit_and", "&"),
        ("BitOr", "bit_or", "|"),
        ("BitXor", "bit_xor", "^"),
        ("BitNot", "bit_not", "~"),
        ("Shl", "shl", "<<"),
        ("Shr", "shr", ">>"),
    ];
    let mut source = String::from(
        "import std.simd.Simd\nimport std.ops.{Add, Sub, Mul, Div, Neg, Rem, BitAnd, BitOr, BitXor, BitNot, Shl, Shr}\n",
    );
    for (tr, method, op) in ops {
        let expr = if matches!(tr, "Neg" | "BitNot") {
            format!("{op}x")
        } else {
            format!("x {op} y")
        };
        source.push_str(&format!(
            "fn via_{method}[T: {tr}](x: T, y: T) -> T {{ return {expr} }}\n"
        ));
    }
    source.push_str("fn main() {\n");
    for (lane, width) in [
        ("f32", 4),
        ("f64", 2),
        ("i32", 1),
        ("i32", 3),
        ("i32", 4),
        ("i32", 64),
        ("u8", 4),
    ] {
        let float = lane.starts_with('f');
        let suffix = if float { ".0" } else { "" };
        source.push_str(&format!("{{ let x = Simd.[{lane}, {width}].splat(7{suffix}); let y = Simd.[{lane}, {width}].splat(2{suffix})\n"));
        for (tr, method, op) in ops {
            if (float && !matches!(tr, "Add" | "Sub" | "Mul" | "Div" | "Neg"))
                || (lane == "u8" && tr == "Neg")
            {
                continue;
            }
            let (expr, args) = if matches!(tr, "Neg" | "BitNot") {
                (format!("{op}x"), "x")
            } else {
                (format!("x {op} y"), "x, y")
            };
            let all = if width == 1 { "" } else { ".all()" };
            source.push_str(&format!("assert(({tr}.{method}({args}) == ({expr})){all})\nassert((via_{method}(x, y) == ({expr})){all})\n"));
        }
        source.push_str("}\n");
    }
    source.push_str("}\n");
    for action in ["check", "run"] {
        expect_success(invoke(action, &source, &[]));
    }
}

#[test]
fn generic_lane_syntax_and_dot_lookup_use_operator_evidence() {
    let mut source = String::from(
        r#"import std.simd.{Simd, SimdLane}
import std.ops.{Add, Sub, Mul, Div, Neg, Rem, BitAnd, BitOr, BitXor, BitNot, Shl, Shr}
fn one[T: SimdLane](x: Simd[T, 1]) { let _ = Add.add(x, x) }
fn three[T: SimdLane](x: Simd[T, 3]) { let _ = Add.add(x, x) }
fn many[T: SimdLane, const N: int](x: Simd[T, N]) { let _ = Add.add(x, x) }
fn lane[T: SimdLane](x: T) -> T { return x.add(x).sub(x).mul(x).div(x) }
fn real[T: Real](x: T) -> T { return x.add(x).sub(x).mul(x).div(x).neg() }
fn bits[T: SimdLane + BitAnd](x: Simd[T, 4]) -> Simd[T, 4] { return x & x }
"#,
    );
    let mut main = String::from(
        r#"fn main() {
    let x = Simd.[i32, 4].splat(2)
    one.[i32](2); three(Simd.[i32, 3].splat(2)); many(x)
    assert(lane(2) == 2 and real(2.0) == -2.0)
    assert((bits(x) == x).all())
"#,
    );
    for (tr, op) in [
        ("Neg", "-"),
        ("BitNot", "~"),
        ("Rem", "%"),
        ("BitAnd", "&"),
        ("BitOr", "|"),
        ("BitXor", "^"),
        ("Shl", "<<"),
        ("Shr", ">>"),
    ] {
        let unary = matches!(tr, "Neg" | "BitNot");
        let expr = if unary {
            format!("{op}x")
        } else {
            format!("x {op} x")
        };
        let update = if unary {
            String::new()
        } else {
            format!("var y = x; y {op}= x; assert((y == ({expr})).all());")
        };
        source.push_str(&format!("fn use_{tr}[T: SimdLane + {tr}](x: Simd[T, 4]) -> Simd[T, 4] {{ {update} return {expr} }}\n"));
        main.push_str(&format!("assert((use_{tr}(x) == ({expr})).all())\n"));
    }
    source.push_str(&main);
    source.push('}');
    expect_success(invoke("inspect", &source, &["--mir"]));
    for tool in ["check", "run"] {
        expect_success(invoke(tool, &source, &[]));
    }
}

#[test]
fn branch_local_lane_operators_specialize_for_vectors_and_scalars() {
    let source = r#"import std.simd.{Simd, SimdLane}
import std.ops.BitAnd
fn bits[T: SimdLane, const N: int](x: Simd[T, N], y: T) -> Simd[T, N] {
    comptime if T implements BitAnd {
        var z = x & x
        z &= z
        z &= y
        return z
    } else { return x }
}
fn one[T: SimdLane](x: Simd[T, 1], y: T) -> T {
    return comptime if T implements BitAnd { x & y } else { x }
}
fn on_vector[T: SimdLane](x: Simd[T, 4]) -> Simd[T, 4] {
    return comptime if Simd.[T, 4] implements BitAnd { x & x } else { x }
}
fn conditional[T](x: T) {
    comptime if T implements SimdLane {
        var v = Simd.[T, 4].splat(x)
        v += v
        comptime if T implements BitAnd { v &= v }
    }
}
fn main() {
    assert((on_vector(Simd.[i32, 4].splat(2)) == 2).all())
    assert((on_vector(Simd.[f32, 4].splat(2.0)) == 2.0).all())
    conditional(3i32)
    conditional(2.0f32)
    conditional(true)
    assert((bits(Simd.[i32, 4].splat(6), 3) == 2).all())
    assert((bits(Simd.[f32, 4].splat(6.0), 3.0) == 6.0).all())
    assert(bits.[i32, 1](6, 3) == 2)
    assert(bits.[f32, 1](6.0, 3.0) == 6.0)
    assert(one.[i32](6, 3) == 2)
    assert(one.[f32](6.0, 3.0) == 6.0)
}"#;
    expect_success(invoke("inspect", source, &["--mir"]));
    expect_success(invoke("run", source, &[]));
    for ty in ["Simd[f32, 4]", "Simd[f32, 1]", "Simd[T, 4]", "Simd[T, 1]"] {
        let bad = format!(
            "import std.simd.{{Simd, SimdLane}}\nfn bad[T: SimdLane](x: {ty}) {{ let _ = x & x }}\nfn main() {{}}"
        );
        expect_failure(invoke("check", &bad, &[]), "operator is not available");
    }
}

#[test]
fn simd_operator_witnesses_keep_checked_arithmetic_and_trait_limits() {
    for (call, trap) in [
        ("Add.add(x, Simd.[i32, 4].splat(1))", "integer overflow"),
        (
            "Shl.shl(x, Simd.[i32, 4].splat(32))",
            "shift count out of bounds",
        ),
    ] {
        let source = format!(
            "import std.simd.Simd\nimport std.ops.{{Add, Shl}}\nfn main() {{ let x = Simd.[i32, 4].splat(i32.max); let _ = {call} }}"
        );
        expect_success(invoke("check", &source, &[]));
        expect_failure(invoke("run", &source, &[]), trap);
    }
    for (lane, tr) in [
        ("u8", "Neg"),
        ("f32", "Rem"),
        ("f32", "BitAnd"),
        ("f32", "Equal"),
        ("f32", "Order"),
        ("f32", "PartialOrder"),
    ] {
        let source = format!(
            "import std.simd.Simd\nimport std.ops.{tr}\nfn need[T: {tr}](x: T) {{}}\nfn bad(x: Simd[{lane}, 4]) {{ need(x) }}\nfn main() {{}}"
        );
        expect_failure(
            invoke("check", &source, &[]),
            &format!("does not implement {tr}"),
        );
    }
    for (limit, reason) in [
        ("portable", "no supported portable storage"),
        ("pure", "requires a pure contract"),
    ] {
        let source = format!(
            "import std.ops.{{Add, Mul}}\n{limit} fn poly[T: Add + Mul](x: T) -> T {{ return x * x + x }}\nfn main() {{}}"
        );
        expect_failure(invoke("check", &source, &[]), reason);
    }
    expect_failure(
        invoke(
            "check",
            "import std.simd.Simd\nimport std.ops.Add\nimpl Add for Simd[f32, 4] { fn add(self, other: Self) -> Self { return self } }\nfn main() {}",
            &[],
        ),
        "orphan",
    );
}

#[test]
fn comptime_width_evidence_is_local_and_specializes_only_live_chunks() {
    let source = r#"
import std.simd.Simd
fn declared[const W: int](x: Simd[f32, const W + 1], xs: [f32]) {
    let _ = xs.simd_chunks.[const W + 1]()
}
fn hull[const B: bool](xs: [f32]) {
    let _ = xs.simd_chunks.[const if B { 1 } else { 64 }]()
}
fn run[const W: int](mut xs: [f32]) {
    comptime if W >= 1 and W <= 64 {
        var (c, t) = xs.simd_chunks.[W]()
        for mut v in c { v = v + 1.0 }
    }
}
fn nested[const W: int](mut xs: [f32]) {
    comptime if W >= 1 { comptime if W <= 64 {
        var (c, t) = xs.simd_chunks.[W]()
        for mut v in c { v = v + 1.0 }
    } }
    comptime if W == 4 {
        var (c, t) = xs.simd_chunks.[W]()
        for mut v in c { v = v + 1.0 }
    }
    comptime if W < 1 or W > 64 { return } else {
        var (c, t) = xs.simd_chunks.[W]()
        for mut v in c { v = v + 1.0 }
    }
}
fn indexed[const W: Index[64]](mut xs: [f32]) -> int {
    var (c, t) = xs.simd_chunks.[const W + 1]()
    var count = 0
    for mut v in c { v = v + 1.0; count += 1 }
    return count
}
fn twice[const W: int](mut xs: [f32]) {
    comptime if W >= 1 and W <= 32 {
        var (c, t) = xs.simd_chunks.[const W * 2]()
        for mut v in c { v = v + 1.0 }
    }
}
fn reversed[const W: int](xs: [f32]) {
    let _ = xs.simd_chunks.[const if W == 0 { 1 } else { 4 }]()
    comptime if W != 0 and W >= 0 and W <= 64 { let _ = xs.simd_chunks.[W]() }
    comptime if W >= 0 and W != 0 and W <= 64 { let _ = xs.simd_chunks.[W]() }
    comptime if not (W == 0 or W < 0 or W > 64) { let _ = xs.simd_chunks.[W]() }
    comptime for i in 0..3 {
        comptime if W >= 1 and W <= 64 and i == 1 { let _ = xs.simd_chunks.[W]() }
    }
    comptime if not (0 > W or 64 < W) and W != 0 { let _ = xs.simd_chunks.[W]() }
    comptime if 1 <= W and 64 >= W { let _ = xs.simd_chunks.[const 65 - W]() }
    comptime if W + 0 == 4 { let _ = xs.simd_chunks.[const W + 0]() }
    comptime if W >= 1 and W <= 64 { let _ = xs.simd_chunks.[const -W + 65]() }
}
fn main() {
    var xs: Array[f32, 64] = [0.0; 64]
    run.[0](mut xs)
    run.[65](mut xs)
    assert(xs[0] == 0.0)
    run.[4](mut xs)
    nested.[4](mut xs)
    twice.[2](mut xs)
    reversed.[4](xs)
    declared.[3](Simd.splat(1.0), xs)
    hull.[true](xs)
    hull.[false](xs)
    assert(xs[63] == 5.0)
    assert(indexed.[0](mut xs) == 64)
    assert(indexed.[3](mut xs) == 16)
    assert(indexed.[63](mut xs) == 1)
    assert(xs[0] == 8.0)
}
"#;
    for action in ["check", "run"] {
        expect_success(invoke(action, source, &[]));
    }
}

#[test]
fn conflicting_singleton_widths_reject_both_comparison_orders() {
    for (v, comparison) in [
        (0, "V == W"),
        (0, "W == V"),
        (0, "V > W"),
        (0, "W < V"),
        (4, "V != W"),
        (4, "W != V"),
    ] {
        let source = format!(
            "fn bad[const W: int, const V: int](xs: [f32]) {{
                comptime if W == 4 and V == {v} and {comparison} {{
                    let _ = xs.simd_chunks.[W]()
                }}
            }}\nfn main() {{}}"
        );
        let out = invoke("check", &source, &[]);
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && err.contains("SIMD width"),
            "{source}: {err}"
        );
    }
}

#[test]
fn insufficient_or_contradictory_width_evidence_fails_before_specialization() {
    for (ty, guard, width) in [
        ("int", "", "W"),
        ("int", "comptime if W >= 0 and W <= 64", "W"),
        ("int", "comptime if W >= 1 and W <= 65", "W"),
        ("int", "comptime if W >= 1", "W"),
        ("int", "comptime if W == 0", "W"),
        ("int", "comptime if W == 65", "W"),
        ("int", "comptime if W == 0 and W == 4", "W"),
        ("int", "comptime if W == 4 and 0 == W", "W"),
        ("int", "comptime if W == 4 and 0 + 0 == W", "W"),
        ("int", "comptime if W == 4 and (0 / 1) == W", "W"),
        ("int", "comptime if W == 4 and (0 % 1) == W", "W"),
        ("int", "comptime if W == 4 and (0 & 1) == W", "W"),
        ("int", "comptime if W == 4 and W == 0 + 0", "W"),
        ("int", "", "const if W + 1 == 0 { 1 } else { 4 }"),
        ("int", "", "const if 1 / W == 0 { 1 } else { 4 }"),
        ("int", "", "const if 1 % W == 0 { 1 } else { 4 }"),
        ("int", "", "const if 1 << W == 0 { 1 } else { 4 }"),
        ("int", "", "const if W == 4 { 4 } else { 65 }"),
        ("Index[64]", "", "const W + 0"),
        ("int", "comptime if W == 4 {} else", "W"),
        ("int", "comptime if W == 4 {};", "W"),
        ("Index[64]", "", "W"),
        ("Index[65]", "", "const W + 1"),
        ("int", "comptime if W >= 0", "const W + 1"),
        ("int", "comptime if W >= 0", "const (W + 1) * 0 + 4"),
        ("int", "if W >= 1 and W <= 64", "W"),
    ] {
        let stmt = format!("let _ = xs.simd_chunks.[{width}]()");
        let body = if guard.is_empty() {
            stmt
        } else {
            format!("{guard} {{ {stmt} }}")
        };
        for call in ["", "bad.[4]([1.0])"] {
            let source =
                format!("fn bad[const W: {ty}](xs: [f32]) {{ {body} }}\nfn main() {{ {call} }}");
            let out = invoke("check", &source, &[]);
            let err = String::from_utf8_lossy(&out.stderr);
            assert!(
                !out.status.success()
                    && err.contains("V1010")
                    && (err.contains("SIMD width")
                        || (ty == "Index[64]" && err.contains("expected int, found Index[64]"))),
                "{source}: {err}"
            );
        }
    }
}

#[test]
fn physics_table_energy_runs_natively() {
    let specimen = include_str!("specimens/physics-table/main.vro");
    let energy = specimen.split("portable fn energy").nth(1).unwrap();
    let energy = &energy[..energy.find("\n}\n").unwrap() + 2];
    let source = format!(
        "portable fn energy{energy}\nfn main() {{\n    assert(energy.[0](4.0) == 16.0)\n    assert(energy.[1](4.0) == 8.0)\n    assert(energy.[4](4.0) == 1.0)\n}}"
    );
    expect_success(invoke("check", &source, &[]));
    expect_success(invoke("run", &source, &[]));
}

#[test]
fn comptime_specializes_capabilities_target_and_nested_induction() {
    let source = r#"
struct Owner { value: int }
fn keep[T](take item: T) -> T {
    return comptime if T implements Copy {
        let again = item
        let _ = item
        again
    } else {
        item
    }
}
const fn limit(n: int) -> int { return n + 1 }
fn sum[const N: int]() -> int {
    var total = 0
    comptime for i in 0..limit(N) {
        comptime if i == 1 { continue }
        defer { total += 1 }
        comptime for j in 0..i {
            total += j
        }
        total += i
    }
    return total
}
fn selected() -> bool {
    return comptime if target.space == .Host {
        comptime if target.arch == .Aarch64 { true } else { false }
    } else {
        false
    }
}
fn main() {
    assert(keep(take 7) == 7)
    let x = keep(take Owner { value: 11 })
    assert(x.value == 11)
    assert(sum.[3]() == 12)
    assert(sum.[const -1]() == 0)
    assert(selected() == EXPECTED_ARCH)
}
"#;
    let source = source.replace(
        "EXPECTED_ARCH",
        if cfg!(target_arch = "aarch64") {
            "true"
        } else {
            "false"
        },
    );
    expect_success(invoke("run", &source, &[]));
}

#[test]
fn specialization_does_not_instantiate_types_in_the_unselected_arm() {
    let source = r#"
fn choose[const Selected: bool, const N: int]() -> int {
    return comptime if Selected {
        1
    } else {
        let temporary = [0; N - 2]
        temporary.len()
    }
}
fn main() {
    assert(choose.[true, 0]() == 1)
    assert(choose.[false, 5]() == 3)
}
"#;
    expect_success(invoke("run", source, &[]));
}

#[test]
fn const_binders_and_defaults_are_exported_in_api() {
    let source = r#"
pub const fn scale[const Enabled: bool = true, const K: i16 = 3](n: i16) -> i16 {
    return if Enabled { n * K } else { n }
}
pub struct Buffer[const Size: int = 8] { pub elems: Array[u8, Size] }
pub enum Width[const Bits: u8 = 8] { Fixed }
pub trait HasTag[const Bits: uint = 64] { fn tag(self) -> uint }
fn main() { assert(scale(2) == 6 and scale.[false](2) == 2) }
"#;
    let out = invoke("inspect", source, &["--api"]);
    assert!(out.status.success(), "{out:?}");
    let api = String::from_utf8(out.stdout).unwrap();
    for signature in [
        "pub const fn scale[const Enabled: bool = true, const K: i16 = 3]",
        "pub struct Buffer[const Size: int = 8]",
        "pub enum Width[const Bits: u8 = 8]",
        "pub trait HasTag[const Bits: uint = 64]",
    ] {
        assert!(api.contains(signature), "missing {signature:?} in {api}");
    }
    expect_success(invoke("run", source, &[]));
}

#[test]
fn comptime_checks_dead_arms_and_the_loop_back_edges() {
    expect_failure(
        invoke(
            "check",
            r#"
fn bad[T](value: T) {
    comptime if true {} else { value.not_declared() }
}
fn main() { bad(1) }
"#,
            &[],
        ),
        "unknown method not_declared",
    );

    expect_failure(
        invoke(
            "check",
            r#"
struct Owner { value: int }
fn bad[const N: int]() {
    let item = Owner { value: 12 }
    comptime for i in 0..N {
        drop(take item)
        continue
    }
}
"#,
            &[],
        ),
        "comptime for back edge carries a moved-out place",
    );

    expect_failure(
        invoke(
            "check",
            r#"
struct Owner { value: int }
fn bad[const N: int]() -> int {
    var item = Owner { value: 12 }
    drop(take item)
    comptime for i in 0..N {
        item = Owner { value: i }
    }
    return item.value
}
"#,
            &[],
        ),
        "moved",
    );

    expect_failure(
        invoke(
            "check",
            r#"
fn dynamic(input: bool) {
    comptime if input {}
}
"#,
            &[],
        ),
        "compile-time scalar expression",
    );
}

#[test]
fn portable_indexing_uses_the_checked_induction_bound() {
    let source = r#"
portable fn sum[const N: int](values: Array[f32, N]) -> f32 {
    var sum: f32 = 0.0
    comptime for i in 0..N { sum += values[i] }
    return sum
}
fn main() {
    assert(sum([1.0f32, 2.0f32, 3.0f32]) == 6.0)
}
"#;
    expect_success(invoke("run", source, &[]));
    expect_failure(
        invoke("check", &source.replace("values[i]", "values[i + 1]"), &[]),
        "portable indexing needs a checked bound",
    );
    expect_failure(
        invoke("check", "portable fn bad() { assert(false) }", &[]),
        "nontrapping portable operation",
    );
}

#[test]
fn bounded_const_values_and_nominal_generic_methods() {
    let source = r#"
const fn next[const N: int, const I: Index[N] = 1]() -> int { return I + 1 }
const NEXT = next.[4, 2]()
trait Marker[const N: int = 3] {
    fn get(self) -> int
    fn plus[const I: int = 2](self) -> int
}
struct Cell[const W: int = 4] { value: int }
impl[const W: int] Marker for Cell[W] {
    fn get(self) -> int { return W }
    fn plus(self) { return I + W }
}
impl[const W: int] Cell[W] {
    fn at[const I: Index[W] = 0](self) -> int { return self.value + I }
}
enum Data[const N: int = 2] { Values(Array[int, N]) }
fn main() {
    let cell = Cell.[4] { value: 10 }
    assert(NEXT == 3 and next.[4]() == 2)
    assert(cell.at.[3]() == 13 and cell.at() == 10)
    assert(cell.plus.[1]() == 5 and cell.plus() == 6)
    assert(Marker.get(cell) == 4 and Marker.[3].plus.[9](cell) == 13)
    let data: Data = .Values([1, 2])
    match data { .Values(xs) => assert(xs.len() == 2) }
}
"#;
    expect_success(invoke("run", source, &[]));
    expect_failure(
        invoke("check", &source.replace("next.[4, 2]", "next.[4, 4]"), &[]),
        "Index const argument is out of bounds",
    );
    expect_failure(
        invoke("check", &source.replace("next.[4, 2]", "next.[0]"), &[]),
        "Index const argument is out of bounds",
    );
}

#[test]
fn index_zeroability_requires_an_inhabited_bound() {
    let source = r#"
import std.simd.Simd
fn needs_zero[T: Zeroable]() {}
fn needs_transfer[T: Transfer]() {}
fn main() {
    needs_zero.[Simd[u16, 8]]()
    needs_zero.[Index[1]]()
    needs_transfer.[Index[0]]()
}
"#;
    expect_success(invoke("run", source, &[]));
    expect_failure(
        invoke(
            "check",
            &source.replace("needs_zero.[Index[1]]", "needs_zero.[Index[0]]"),
            &[],
        ),
        "does not implement Zeroable",
    );
}

#[test]
fn comptime_subranges_use_both_endpoints_and_charge_only_the_trip_count() {
    let source = r#"
const fn total[const L: int]() -> int {
    var sum = 0
    comptime for i in L..3 {
        comptime for j in i..3 { sum += j }
    }
    comptime for _ in 5..2 { sum += 100 }
    comptime for k in 1000000..1000001 { sum += k }
    return sum
}
const RESULT = total.[const -1]()
fn main() { assert(RESULT == 1000010 and total.[const -1]() == RESULT) }
"#;
    expect_success(invoke("run", source, &[]));
    expect_failure(
        invoke("check", "fn bad() { comptime for i in 1u8..3 {} }", &[]),
        "expected int, found u8",
    );
    expect_failure(
        invoke("check", "fn bad(n: int) { comptime for i in n..3 {} }", &[]),
        "compile-time scalar expression",
    );
    expect_failure(
        invoke("check", "fn bad() { comptime for i in 1..=3 {} }", &[]),
        "half-open range",
    );
}

#[test]
fn comptime_expansion_has_a_deterministic_limit() {
    expect_failure(
        invoke(
            "build",
            r#"
fn expand[const N: int]() {
    comptime for i in 0..N {}
}
fn main() { expand.[1000000]() }
"#,
            &["--message-format", "json"],
        ),
        "implementation_limit",
    );
}
