use std::process::{Command, Output};
use vero::util::TempDir;

fn simd_cli(action: &str, source: &str) -> Output {
    let directory = TempDir::new(&std::env::temp_dir()).unwrap();
    std::fs::write(directory.path().join("main.vro"), source).unwrap();
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(directory.path())
        .args([action, "main.vro"])
        .output()
        .unwrap()
}

fn simd_run(source: &str) {
    let output = simd_cli("run", source);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn simd_mlir(source: &str) -> String {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let path = dir.path().join("main.vro");
    std::fs::write(&path, source).unwrap();
    let graph = vero::pkg::load(
        dir.path(),
        Some(&path),
        None,
        vero::pkg::Target::host(),
        vero::pkg::Mode::Compile,
    )
    .unwrap();
    let mut sources = vero::diag::SourceMap::default();
    let hir = vero::hir::build(&graph, &mut sources).unwrap();
    let checked = vero::checked::check_package(&hir, &graph).unwrap();
    vero::backend::emit_mlir(&checked, &sources).unwrap()
}

fn simd_reject(source: &str, expected: &str) {
    let output = simd_cli("check", source);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success() && stderr.contains(expected),
        "{stderr}"
    );
}

#[test]
fn fixed_array_subranges_prove_only_immutable_in_bounds_indexes() {
    let source = r#"
fn bump(mut x: int) { x += 1 }
fn update[const H: int](mut p: Array[int, H]) {
    for r in 1..H {
        bump(mut p[r])
        let prev = r - 1
        let x = p[r - 1]
        p[prev] += x
    }
}
fn main() {
    var p = [1, 2, 3]
    update(mut p)
    assert(p[0] == 2 and p[1] == 6 and p[2] == 4)
}
"#;
    for prefix in ["for", "comptime for"] {
        let program = source.replace("for r", &format!("{prefix} r"));
        simd_run(&program);
        assert!(!simd_mlir(&program).contains("llvm.icmp \"ult\""));
    }

    let span = r#"
fn sum(p: [int]) -> int {
    var n = 0
    for r in 1..3 { n += p[r - 1] }
    return n
}
fn main() { let p = [1]; assert(sum(p[..1]) == 1) }
"#;
    super::expect_failure(super::invoke("run", span, &[]), "index out of bounds");

    super::expect_failure(
        super::invoke("check", "fn main() { for r in 1..3 { let r = 3 } }", &[]),
        "would hide",
    );
    for (range, body) in [
        ("start..3", "bump(mut p[r - 1])"),
        ("0..3", "let prev = r - 1; bump(mut p[prev])"),
        ("1..3", "let prev = r - 1; bump(mut p[prev - 1])"),
        ("1..3", "var prev = r - 1; prev = 3; bump(mut p[prev])"),
        ("1..3", "let other = 3; bump(mut p[other])"),
        ("1..3", "bump(mut p[r - -1])"),
        ("1..=3", "bump(mut p[r])"),
        ("1..4", "bump(mut p[r])"),
        ("-1..3", "bump(mut p[r])"),
    ] {
        let bad = format!(
            "fn bump(mut x: int) {{ x += 1 }}\nfn main() {{ let start = 0; var p = [1, 2, 3]; for r in {range} {{ {body} }} }}"
        );
        assert!(simd_mlir(&bad).contains("llvm.icmp \"ult\""), "{bad}");
        super::expect_failure(super::invoke("run", &bad, &[]), "index out of bounds");
    }
}

#[test]
fn index_checks_bounds_and_widens_in_integer_expressions() {
    simd_run(
        r#"
fn main() {
    let .Ok(i) = Index.[4].new(2) else { assert(false); return }
    let .Ok(j) = Index.[3].new(1) else { assert(false); return }
    let .Err(_) = Index.[const -1].new(0) else { assert(false); return }
    let .Err(_) = Index.[0].new(0) else { assert(false); return }
    let .Err(_) = Index.[4].new(-1) else { assert(false); return }
    let .Err(_) = Index.[4].new(4) else { assert(false); return }
    assert(i.widen.[int]() == 2 and j.widen.[i64]() == 1i64)
    let values = [10, 20, 30, 40]
    assert(values[i] == 30)
    assert(i + j == 3)
    assert(5 - i == 3)
    var total = 1
    total += i
    for k in j..=i {
        total += k
    }
    assert(total == 6)
    let copy = i.clone()
    var map = Map.[Index[4], int].new()
    map.insert(i, 71) catch _ => assert(false)
    assert(map.contains(copy))
}
"#,
    );
}

#[test]
fn simd_context_supplies_lane_bounds_and_shift_types() {
    simd_run(
        r#"
import std.simd.Simd

fn carry[const N: int](hi: Simd[u64, N], lo: Simd[u64, N], i: int) -> u64 {
    let shifted = hi.wrapping_shl(Simd.splat(1)) | (lo >> Simd.splat(63))
    return shifted.extract(Index.new(i).or_trap())
}

fn main() {
    let last = Index.[3].new(2).or_trap()
    let hi = Simd.[u64, 3].splat(0).replace(last, 0x8000_0000_0000_0001)
    assert(carry(hi, hi, 2) == 3)
    assert(carry(hi, hi, 0) == 0)
    let x = Simd.[i8, 3].splat(-128)
    assert(x.wrapping_shr(Simd.splat(-1)).extract(last) == -1)
    assert(x.wrapping_shl(Simd.splat(8)).extract(last) == -128)
}
"#,
    );
    for (bound, value) in [(3, -1), (3, 3), (0, 0), (-1, 0)] {
        let trap = simd_cli(
            "run",
            &format!("fn main() {{ let _ = Index.[const {bound}].new({value}).or_trap() }}"),
        );
        assert!(!trap.status.success());
        let stderr = String::from_utf8_lossy(&trap.stderr);
        assert!(stderr.contains("explicit trap"), "{stderr}");
    }
    simd_reject("fn bad() { let _ = Index.new(0) }", "needs an Index bound");
    simd_reject(
        "import std.simd.Simd\nfn bad(v: Simd[u64, 3]) { let _ = v >> 1u8 }",
        "expected Simd[u64, 3], found u8",
    );
    simd_reject(
        "import std.simd.Simd\nfn bad(a: Simd[i32, 4], b: Simd[i32, 4]) { if a == b {} }",
        "Use `.any()` or `.all()`",
    );
    simd_reject(
        "import std.simd.Simd\nfn bad() { let _: Simd[f32, 4] = 1.0 + 2.0 }",
        "expected Simd[f32, 4], found f32",
    );
}

#[test]
fn repeated_buffer_feeds_simd_without_a_whole_array_load() {
    let source = r#"
import std.simd.{Simd, Mask}

fn next(mut calls: int) -> u8 {
    calls += 1
    return 7
}

fn main() {
    var calls = 0
    let buf: Array[u8, 65536] = [next(mut calls); 65536]
    let tail = Simd.masked_load(buf, 65532, Mask.from([true; 4]), Simd.[u8, 4].splat(0))
    assert(calls == 1 and buf[0] == 7 and tail.reduce_sum() == 28)
}
"#;
    let mlir = simd_mlir(source);
    assert!(
        !mlir
            .lines()
            .any(|line| line.contains("llvm.load ") && line.contains("!llvm.array<65536 x i8>"))
    );
    simd_run(source);
}

#[test]
fn simd_masked_access_ignores_inactive_addresses() {
    simd_run(
        r#"
import std.simd.{Simd, Mask}

fn main() {
    let first = Index.[3].new(0).or_trap()
    let second = Index.[3].new(1).or_trap()
    let third = Index.[3].new(2).or_trap()
    let fallback = Simd.[i32, 3].splat(10)
    let mask = Mask.from([false, true, true])
    let never_load = Mask.from([false, false, false])
    let input: Array[i32, 2] = [2, 5]
    let unaligned: Array[i32, 4] = [99, 2, 5, 7]
    let full = Simd.masked_load(unaligned, 1, Mask.from([true; 3]), fallback)
    assert(full.extract(first) == 2 and full.extract(second) == 5 and full.extract(third) == 7)
    let result = Simd.masked_load(input, -1, mask, fallback)
    assert(result.extract(first) == 10)
    assert(result.extract(second) == 2)
    assert(result.extract(third) == 5)
    assert(Simd.masked_load(input, int.max, never_load, fallback).reduce_sum() == 30)
    var output: Array[i32, 3] = [8, 9, 99]
    result.masked_store(mut output, -1, mask)
    result.masked_store(mut output, int.max, never_load)
    assert(output[0] == 2 and output[1] == 5 and output[2] == 99)
}
"#,
    );
}

#[test]
fn simd_arithmetic_comparisons_and_reductions_follow_scalar_rules() {
    simd_run(
        r#"
import std.simd.{Simd, Mask}

fn main() {
    let i = Index.[3].new(1).or_trap()
    let baseline: Simd[i8, 3] = Simd.splat(20)
    let changed = baseline.replace(i, 23)
    let doubled = changed + baseline
    let picked = (doubled > 40).select(doubled, baseline)
    assert(picked.reduce_sum() == 83)
    assert(picked.reduce_min() == 20)
    assert(picked.reduce_max() == 43)
    let wrapped = Simd.[i8, 3].splat(127).wrapping_add(Simd.[i8, 3].splat(1))
    assert(wrapped.reduce_min() == -128)
    let k = Index.[3].new(0).or_trap()
    let j = Index.[3].new(2).or_trap()
    let fp = Simd.[f32, 3].splat(1.0).replace(k, 16777216.0).replace(i, -16777216.0)
    assert(fp.reduce_sum() == 1.0)
    let zeros = Simd.[f32, 3].splat(0.0).replace(j, -0.0)
    assert(1.0 / zeros.reduce_min() < 0.0)
    assert(1.0 / zeros.reduce_max() > 0.0)
    let nan: f32 = 0.0 / 0.0
    let mixed = fp.replace(i, nan)
    assert(mixed.reduce_min() != mixed.reduce_min())
    assert(mixed.reduce_max() != mixed.reduce_max())
    let single = Simd.[f32, 1].splat(-0.0)
    assert(1.0 / single.reduce_sum() < 0.0)
}
"#,
    );
}

#[test]
fn simd_in_place_replacement_stores_only_the_selected_lane() {
    let source = r#"
import std.simd.Simd

fn update(mut rows: [Simd[u64, 3]], base: int, offset: int, lane: Index[3], src: [u64]) {
    rows[base + offset] = rows[base + offset].replace(lane, src[offset])
}

fn main() {
    let lane = Index.[3].new(1).or_trap()
    var rows = [Simd.[u64, 3].splat(2); 3]
    let src: Array[u64, 2] = [4, 9]
    update(mut rows, 1, 1, lane, src)
    assert(rows[0].reduce_sum() == 6)
    assert(rows[1].reduce_sum() == 6)
    assert(rows[2].reduce_sum() == 13)
}
"#;
    simd_run(source);
    assert!(!simd_mlir(source).contains("llvm.insertelement"));
}

#[test]
fn simd_replace_preserves_receiver_when_destination_changes() {
    simd_run(
        r#"
import std.simd.Simd

fn advance(mut index: int) -> u64 {
    index += 1
    return 9
}

fn main() {
    let lane = Index.[3].new(2).or_trap()
    var rows = [Simd.[u64, 3].splat(2), Simd.[u64, 3].splat(5)]
    var i = 0
    rows[i] = rows[i].replace(lane, advance(mut i))
    assert(i == 1)
    assert(rows[0].reduce_sum() == 6)
    assert(rows[1].reduce_sum() == 13)
    let j = 0
    rows[j] = Simd.[u64, 3].splat(5)
    rows[j] = rows[i].replace(lane, 7)
    assert(rows[0].reduce_sum() == 11)
    assert(rows[0].extract(lane) == 7)
    assert(rows[1].extract(lane) == 9)
}
"#,
    );
}

#[test]
fn simd_integer_vectors_preserve_packed_odd_width_lanes() {
    let source = r#"
import std.simd.Simd

fn mix(x: Simd[u64, 3], counts: Simd[u64, 3]) -> Simd[u64, 3] {
    return ((~x & Simd.[u64, 3].splat(7)) | (x >> counts)) ^ x.wrapping_add(Simd.[u64, 3].splat(1))
}

fn main() {
    let i = Index.[3].new(1).or_trap()
    let j = Index.[3].new(2).or_trap()
    let x = Simd.[u64, 3].splat(0).replace(i, u64.max).replace(j, 8)
    let counts = Simd.[u64, 3].splat(0).replace(i, 63).replace(j, 3)
    let values = [x, mix(x, counts)]
    assert(values[1].extract(i) == 1)
    assert(values[1].extract(j) == 14)
    assert(values[1].reduce_sum() == 21)
    let signed = Simd.[i8, 3].splat(-128) >> Simd.[i8, 3].splat(7)
    assert(signed.reduce_sum() == -3)
}
"#;
    simd_run(source);

    let mlir = simd_mlir(source);
    for op in ["and", "or", "xor", "add", "lshr"] {
        assert!(
            mlir.lines()
                .any(|line| line.contains(&format!("llvm.{op} "))
                    && line.ends_with(": vector<3xi64>")),
            "missing vector {op}"
        );
    }
    assert!(mlir.contains("!llvm.array<3 x i64>"));
    assert!(mlir.contains("dense<-1> : vector<3xi64>"));
    assert!(
        mlir.lines()
            .any(|line| line.contains("llvm.ashr ") && line.ends_with(": vector<3xi8>"))
    );
    assert_eq!(mlir.matches("llvm.intr.vector.reduce.and").count(), 2);
    for line in mlir.lines() {
        if [
            "llvm.func ",
            "llvm.call ",
            "llvm.return ",
            "llvm.alloca ",
            "llvm.load ",
            "llvm.store ",
            "llvm.getelementptr ",
        ]
        .iter()
        .any(|op| line.contains(op))
        {
            assert!(
                !line.contains("vector<"),
                "vector crossed a storage or call boundary: {line}"
            );
        }
    }
}

#[test]
fn simd_vectorizes_floats_shifts_comparisons_select_extract_and_reductions() {
    let source = r#"
import std.simd.Simd

fn float_ops(a: Simd[f32, 4], b: Simd[f32, 4]) -> Simd[f32, 4] {
    let sum = -(a + b)
    let diff = (a - b) * (a / b)
    let mask = a < b
    return mask.select(sum, diff)
}

fn int_ops(
    a: Simd[i32, 3],
    b: Simd[i32, 3],
    counts: Simd[i32, 3],
    lane: Index[3],
) -> i32 {
    let shifted = a << counts
    let chosen = (shifted > b).select(shifted, b)
    let updated = chosen.replace(lane, 9)
    return updated.extract(lane) + updated.reduce_min() + updated.reduce_max()
}

fn unsigned_extrema(a: Simd[u16, 4]) -> u16 {
    return a.reduce_min() + a.reduce_max()
}

fn main() {
    let i0 = Index.[4].new(0).or_trap()
    let i1 = Index.[4].new(1).or_trap()
    let i2 = Index.[4].new(2).or_trap()
    let i3 = Index.[4].new(3).or_trap()
    let a = Simd.[f32, 4].splat(2.0).replace(i1, 6.0).replace(i3, 1.0)
    let b = Simd.[f32, 4].splat(4.0).replace(i1, 2.0).replace(i2, 2.0)
    let out = float_ops(a, b)
    assert(out.extract(i0) == -6.0)
    assert(out.extract(i1) == 12.0)
    assert(out.extract(i2) == 0.0)
    assert(out.extract(i3) == -5.0)

    let k1 = Index.[3].new(1).or_trap()
    let k2 = Index.[3].new(2).or_trap()
    let iv = Simd.[i32, 3].splat(2).replace(k1, -3).replace(k2, 5)
    let bv = Simd.[i32, 3].splat(10).replace(k1, -20).replace(k2, 1)
    let sh = Simd.[i32, 3].splat(1).replace(k2, 2)
    assert(int_ops(iv, bv, sh, k1) == 9 + 9 + 20)

    let uv = Simd.[u16, 4].splat(100).replace(i0, 5).replace(i3, 60000)
    assert(unsigned_extrema(uv) == 60005)
}
"#;
    simd_run(source);

    let mlir = simd_mlir(source);
    for needle in [
        "llvm.fneg ",
        "llvm.fadd ",
        "llvm.fsub ",
        "llvm.fmul ",
        "llvm.fdiv ",
        "llvm.fcmp \"olt\" ",
        "llvm.select ",
        "llvm.shl ",
        "llvm.icmp \"sgt\" ",
        "llvm.intr.vector.reduce.and",
        "llvm.intr.vector.reduce.smin",
        "llvm.intr.vector.reduce.smax",
        "llvm.intr.vector.reduce.umin",
        "llvm.intr.vector.reduce.umax",
    ] {
        assert!(mlir.contains(needle), "missing vectorized IR `{needle}`");
    }
    for line in mlir.lines() {
        if [
            "llvm.func ",
            "llvm.call ",
            "llvm.return ",
            "llvm.alloca ",
            "llvm.load ",
            "llvm.store ",
            "llvm.getelementptr ",
        ]
        .iter()
        .any(|op| line.contains(op))
        {
            assert!(
                !line.contains("vector<"),
                "vector crossed a storage or call boundary: {line}"
            );
        }
    }

    // Checked left shift traps both on shift-count bounds and left-shift overflow.
    for (body, expected) in [
        (
            "let _ = Simd.[i8, 3].splat(1) << Simd.splat(8)",
            "shift count out of bounds",
        ),
        (
            "let _ = Simd.[i8, 3].splat(64) << Simd.splat(1)",
            "left shift overflow",
        ),
        (
            "let _ = Simd.[u8, 3].splat(128) << Simd.[u8, 3].splat(1)",
            "left shift overflow",
        ),
    ] {
        let trap = simd_cli(
            "run",
            &format!("import std.simd.Simd\nfn main() {{\n    {body}\n}}\n"),
        );
        assert!(!trap.status.success(), "expected trap for: {body}");
        let stderr = String::from_utf8_lossy(&trap.stderr);
        assert!(stderr.contains(expected), "{body}: {stderr}");
    }
}

#[test]
fn integer_methods_wrap_and_count_at_the_declared_lane_width() {
    simd_run(
        r#"
import std.simd.Simd

fn main() {
    assert(0u8.wrapping_sub(1) == 255)
    assert(127i8.wrapping_mul(2) == -2)
    assert((-1i16).count_ones() == 16)
    assert((-1).count_ones() == 64)
    assert(0u64.count_ones() == 0)
    assert(3u8.wrapping_shl(8) == 3)
    assert(255u8.wrapping_shl(9) == 254)
    assert((-128i8).wrapping_shr(-1) == -1)
    assert(128u8.wrapping_shr(255) == 1)
    assert(1u64.wrapping_shl(127) == 0x8000_0000_0000_0000)

    let i = Index.[3].new(1).or_trap()
    let x = Simd.[u8, 3].splat(0).replace(i, 4)
    let mask = x.wrapping_sub(Simd.[u8, 3].splat(1))
    let y = mask.wrapping_mul(Simd.[u8, 3].splat(2))
    let counts = Simd.[u8, 3].splat(8).replace(i, 9)
    let bits = y.wrapping_shl(counts).count_ones()
    assert(bits.extract(i) == 2 and bits.reduce_sum() == 16)
}
"#,
    );
    simd_reject(
        "import std.simd.Simd\nfn bad(v: Simd[f32, 4]) { let _ = v.count_ones() }",
        "integer methods require integer SIMD lanes",
    );
    simd_reject(
        "fn bad(x: u32) { let _ = x.count_ones.[u8]() }",
        "integer methods take no type arguments",
    );
    simd_reject(
        "fn bad(x: u32) { let _ = x.wrapping_mul(1u64) }",
        "expected u32",
    );
    simd_reject(
        "fn bad(x: i8) { let _ = x.count_ones(1) }",
        "incorrect method arity",
    );
}

#[test]
fn simd_integer_vectors_cover_width_extremes() {
    simd_run(
        r#"
import std.simd.Simd

fn main() {
    let single = ~Simd.[u8, 1].splat(127)
    assert((single >> Simd.[u8, 1].splat(7)).reduce_sum() == 1)
    let last = Index.[64].new(63).or_trap()
    let counts = Simd.[u16, 64].splat(0).replace(last, 15)
    let wide = Simd.[u16, 64].splat(32768) >> counts
    assert(wide.reduce_min() == 1)
    assert(wide.reduce_max() == 32768)
    let high = wide == 1
    assert(high.to_bits() == 0x8000000000000000u64 and high.count() == 1)
    let Some(i) = high.first() else { assert(false); return }
    assert(i + 0 == 63 and high.extract(i))
    assert(high.select(0, wide).extract(i) == 0)
}
"#,
    );
}

#[test]
fn simd_signatures_supply_generic_lane_and_width_constraints() {
    simd_run(
        r#"
import std.simd.{Simd, Mask}

fn doubled[T, const N: int](x: Simd[T, N]) -> Simd[T, N] {
    return x + x
}

fn first[T, const N: int](x: Simd[T, N], i: Index[N]) -> T {
    return x.extract(i)
}

fn main() {
    let i = Index.[64].new(0).or_trap()
    let x = doubled(Simd.[u32, 64].splat(22))
    assert(first(x, i) == 44)
}
"#,
    );
}

#[test]
fn checked_vector_add_tests_every_lane_before_returning() {
    let source = r#"
import std.simd.Simd
fn main() {
    let a = Simd.from([i32.max, i32.min, -1, 1])
    let b = Simd.from([0i32, 0, 1, -1])
    let c = (a + b).to_array()
    assert(c[0] == i32.max and c[1] == i32.min and c[2] == 0 and c[3] == 0)
    let unsigned = Simd.[u8, 32].splat(254) + 1
    assert(unsigned.to_array()[31] == 255)
}
"#;
    simd_run(source);
    let ir = simd_mlir(source);
    assert_eq!(ir.matches("llvm.intr.vector.reduce.or").count(), 2);
    for expression in [
        "Simd.from([0i32, i32.min, 0, 0]) + (-1i32)",
        "Simd.from([0i32, 0, 0, i32.max]) + 1",
        "Simd.[u8, 32].splat(0).replace(Index.new(31).or_trap(), 255) + 1",
    ] {
        let source = format!("import std.simd.Simd\nfn main() {{ let _ = {expression} }}");
        super::expect_failure(simd_cli("run", &source), "integer overflow");
    }
}

#[test]
fn simd_active_out_of_bounds_and_lane_overflow_trap() {
    for first in ["false", "true"] {
        let out_of_bounds = simd_cli(
            "run",
            &r#"
import std.simd.{Simd, Mask}

fn main() {
    let input: Array[i32, 1] = [1337]
    let fallback = Simd.[i32, 2].splat(0)
    let value = Simd.masked_load(input, 0, Mask.from([FIRST, true]), fallback)
    assert(value.reduce_sum() == 0)
}
"#
            .replace("FIRST", first),
        );
        assert!(!out_of_bounds.status.success());
        let stderr = String::from_utf8_lossy(&out_of_bounds.stderr);
        assert!(
            stderr.contains("masked SIMD lane index out of bounds"),
            "{stderr}"
        );
    }

    let overflow = simd_cli(
        "run",
        r#"
import std.simd.Simd

fn main() {
    let v = Simd.[i8, 2].splat(127)
    let w = v + Simd.[i8, 2].splat(1)
    assert(w.reduce_sum() == 0)
}
"#,
    );
    assert!(!overflow.status.success());
    let stderr = String::from_utf8_lossy(&overflow.stderr);
    assert!(stderr.contains("integer overflow"), "{stderr}");

    for count in ["-1", "8"] {
        let source = r#"
import std.simd.Simd

fn main() {
    let last = Index.[3].new(2).or_trap()
    let counts = Simd.[i8, 3].splat(1).replace(last, COUNT)
    let shifted = Simd.[i8, 3].splat(4) >> counts
    assert(shifted.reduce_min() == 2)
}
"#
        .replace("COUNT", count);
        let shift = simd_cli("run", &source);
        assert!(!shift.status.success());
        let stderr = String::from_utf8_lossy(&shift.stderr);
        assert!(stderr.contains("shift count out of bounds"), "{stderr}");
    }
}

#[test]
fn invalid_simd_lanes_widths_and_coordinates_are_rejected() {
    simd_reject(
        "import std.simd.Simd\nfn bad(x: Simd[bool, 4]) {}",
        "SimdLane",
    );
    simd_reject(
        "import std.simd.Simd\nfn bad(x: Simd[Str, 4]) {}",
        "SimdLane",
    );
    simd_reject("import std.simd.Mask\nfn bad(x: Mask[65]) {}", "1..=64");
    simd_reject("import std.simd.Mask\nfn bad(x: Mask[0]) {}", "1..=64");
    simd_reject(
        "import std.simd.Simd\nfn bad(x: Simd[i32, 4], i: Index[3]) -> i32 { x.extract(i) }",
        "Index[4]",
    );
    simd_reject(
        "import std.simd.Simd\nfn bad(x: Simd[i32, 4], i: int) -> i32 { x.extract(i) }",
        "Index[4]",
    );
    simd_reject(
        "import std.simd.SimdLane\nstruct Cell {}\nimpl SimdLane for Cell {}",
        "sealed",
    );
    simd_reject(
        "import std.simd.SimdLane\nfn bad(x: dyn SimdLane) {}",
        "not dyn-compatible",
    );
    simd_reject(
        r#"
import std.simd.Simd

fn make[T, const N: int](x: T) -> Simd[T, N] { return Simd.splat(x) }
fn main() { make.[i32, 0](1); }
"#,
        "1..=64",
    );
    simd_reject(
        r#"
import std.simd.Simd

fn make[T, const N: int](x: T) -> Simd[T, N] { return Simd.splat(x) }
fn main() { make.[bool, 1](false); }
"#,
        "SimdLane",
    );
    simd_reject(
        "import std.simd.Simd\nfn bad(v: Simd[f32, 4]) -> f32 { v.reduce_wrapping_sum() }",
        "reduce_wrapping_sum requires integer SIMD lanes",
    );
    simd_reject(
        "import std.simd.Mask\nfn bad(a: Mask[4], b: Mask[4]) -> bool { a and b }",
        "Use `.any()` or `.all()`",
    );
}

#[test]
fn generic_lane_identity_survives_module_and_trait_boundaries() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("vero.toml"),
        "[package]\nname = \"lanes\"\nroot = \".\"\nentry = \".\"\n",
    )
    .unwrap();
    std::fs::create_dir(root.join("ops")).unwrap();
    std::fs::write(
        root.join("ops/lib.vro"),
        r#"
import std.simd.{Simd, SimdLane, Mask}

fn width[T, const N: int](x: Simd[T, N]) -> int { return N }

pub fn scalar[T: SimdLane](x: T) -> T {
    assert(width(x) == 1)
    var a = Simd.[T, 1].splat(x).reduce_sum()
    a += x.reduce_sum()
    return (a > x).select(a, x + x)
}

pub fn choose[T, const N: int](x: Simd[T, N], a: T) -> Simd[T, N] {
    let m = x < a
    let low = m.select(x, a)
    let high = m.select(a, x)
    let both = m.select(a, a)
    return high - low + both
}

pub trait Width { fn lanes(self) -> int }
impl[const N: int] Width for Simd[f32, N] { fn lanes(self) -> int { return N } }
"#,
    )
    .unwrap();
    std::fs::write(
        root.join("main.vro"),
        r#"
import .ops.{scalar, choose, Width}
import std.simd.Simd
fn main() {
    assert(scalar(4i32) == 8 and scalar(1.5f32) == 3.0)
    assert(choose(2i32, 3i32) == 4)
    let v = choose(Simd.from([1i32, 5, 8]), 4i32)
    assert(v.to_array()[0] == 7 and v.to_array()[1] == 5 and v.to_array()[2] == 8)
    assert(1.0f32.lanes() == 1 and Simd.from([1.0f32, 2.0]).lanes() == 2)
}
"#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(root)
        .arg("run")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    simd_reject(
        "import std.simd.Simd\ntrait Mark { fn tag(self) -> int }\nimpl Mark for f32 { fn tag(self) -> int { return 0 } }\nimpl[const N: int] Mark for Simd[f32, N] { fn tag(self) -> int { return N } }",
        "overlapping impl",
    );
    simd_reject(
        "fn bad[T](x: T) -> T { return x.reduce_sum() }",
        "unknown method",
    );
    simd_reject(
        "import std.simd.Simd\nfn keep[T](x: Simd[T, 1]) -> T { return x }\nfn main() { let _ = keep(true) }",
        "bool does not implement SimdLane",
    );
}

#[test]
fn widening_preserves_shape_and_checks_the_producer_range() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("vero.toml"),
        "[package]\nname = \"samples\"\nroot = \".\"\nentry = \".\"\n",
    )
    .unwrap();
    std::fs::create_dir(root.join("sensor")).unwrap();
    let sensor = root.join("sensor/lib.vro");
    let producer =
        "import std.simd.Simd\npub fn samples() -> Simd[u8, 3] { return Simd.from([255u8, 1, 2]) }";
    std::fs::write(&sensor, producer).unwrap();
    std::fs::write(
        root.join("main.vro"),
        r#"
import .sensor.samples
import std.simd.Simd
fn dot[const N: int](a: Simd[u8, N], b: Simd[u8, N]) -> i32 {
    return (a.widen.[i32]() * b.widen.[i32]()).reduce_sum()
}
fn main() {
    assert(samples().widen.[i32]().reduce_sum() == 258)
    assert(dot(255u8, 255u8) == 65025)
    let v = Simd.[u8, 3].load_or([255u8, 2], 0, 0)
    assert(dot(v, v) == 65029)
}
"#,
    )
    .unwrap();
    let cli = |action: &str| {
        Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(root)
            .arg(action)
            .output()
            .unwrap()
    };
    let output = cli("run");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::write(sensor, producer.replace("u8", "u32")).unwrap();
    let output = cli("check");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success()
            && stderr.contains("cannot widen u32 to i32")
            && stderr.contains("main.vro:"),
        "{stderr}"
    );
}

#[test]
fn widening_is_exact_before_arithmetic() {
    let source = r#"
import std.simd.Simd
fn main() {
    let a = Simd.from([-128i8, 127, -1]).widen.[i16]()
    assert(a.reduce_sum() == -2)
    let b = Simd.[u32, 64].splat(u32.max).widen.[u64]()
    assert(b.reduce_sum() == 274877906880u64)
    assert(u32.max.widen.[i64]() == 4294967295i64)
    let f = Simd.from([-0.0f32, 0.25]).widen.[f64]().to_array()
    assert(f[0].to_bits() == 9223372036854775808u64 and f[1] == 0.25)
    let int_to_f64 = Simd.from([-100i32, 0, i32.max]).widen.[f64]().to_array()
    assert(int_to_f64[0] == -100.0 and int_to_f64[2] == 2147483647.0)
    assert(1000i16.widen.[f32]() == 1000.0f32 and 7.widen.[i64]() == 7i64)
}
"#;
    simd_run(source);
    let ir = simd_mlir(source);
    assert!(ir.contains("vector<3xi8> to vector<3xi16>"));
    for (src, dst) in [
        ("i8", "u16"),
        ("u16", "i16"),
        ("i32", "i32"),
        ("u32", "u8"),
        ("f64", "f32"),
        ("i64", "f64"),
        ("i32", "f32"),
        ("u32", "int"),
    ] {
        simd_reject(
            &format!("fn bad(x: {src}) {{ let _ = x.widen.[{dst}]() }}"),
            &format!("cannot widen {src} to {dst}"),
        );
    }
    simd_reject(
        "fn bad(x: u8) { let _ = x.widen() }",
        "one destination lane type",
    );
    simd_reject(
        "import std.simd.Simd\nfn bad[T](x: Simd[T, 3]) { let _ = x.widen.[i32]() }",
        "cannot widen T",
    );
}

#[test]
fn simd_exact_and_round_to_preserve_shape_and_check_all_lanes() {
    simd_run(
        r#"
import std.simd.Simd

fn main() {
    let ints = Simd.from([0i32, 127, 255])
    let bytes = ints.exact.[u8]().or_trap().to_array()
    assert(bytes[0] == 0u8 and bytes[1] == 127u8 and bytes[2] == 255u8)
    let failing_last = Simd.from([0i32, 127, 256]).exact.[u8]()
    assert(failing_last.is_err())
    let failing_neg = Simd.from([0i32, -1, 10]).exact.[u8]()
    assert(failing_neg.is_err())

    let floats = Simd.from([1.9f64, -2.7, -0.5])
    let trunc_i32 = floats.trunc().exact.[i32]().or_trap().to_array()
    assert(trunc_i32[0] == 1 and trunc_i32[1] == -2 and trunc_i32[2] == 0)
    let floor_i32 = floats.floor().exact.[i32]().or_trap().to_array()
    assert(floor_i32[0] == 1 and floor_i32[1] == -3 and floor_i32[2] == -1)
    let ceil_i32 = floats.ceil().exact.[i32]().or_trap().to_array()
    assert(ceil_i32[0] == 2 and ceil_i32[1] == -2 and ceil_i32[2] == 0)
    let round_i32 = Simd.from([2.5f64, 3.5, -2.5]).round().exact.[i32]().or_trap().to_array()
    assert(round_i32[0] == 2 and round_i32[1] == 4 and round_i32[2] == -2)
    assert(floats.exact.[i32]().is_err())

    let nan = f64.from_bits(0x7ff8000000000000u64)
    let last_nan = Simd.from([1.0f64, 2.0, nan])
    assert(last_nan.trunc().exact.[i32]().is_err())

    let rounded = Simd.from([9007199254740993i64, -4, 7]).round_to.[f64]().to_array()
    assert(rounded[0] == 9007199254740992.0 and rounded[1] == -4.0 and rounded[2] == 7.0)
}
"#,
    );

    // Cross-module metric producer edit: i32 -> i64 must break widen[f64]().
    let dir = vero::util::TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("vero.toml"),
        "[package]\nname = \"metrics\"\nroot = \".\"\nentry = \".\"\n",
    )
    .unwrap();
    let producer = "pub fn requests() -> i32 { return 10 }\n";
    let metrics = root.join("metrics/lib.vro");
    std::fs::create_dir_all(metrics.parent().unwrap()).unwrap();
    std::fs::write(&metrics, producer).unwrap();
    std::fs::write(
        root.join("main.vro"),
        "import .metrics.requests\nfn main() { assert(100.0 / requests().widen.[f64]() == 10.0) }\n",
    )
    .unwrap();
    let cli = |action: &str| {
        Command::new(env!("CARGO_BIN_EXE_vero"))
            .current_dir(root)
            .arg(action)
            .output()
            .unwrap()
    };
    assert!(cli("run").status.success());
    std::fs::write(&metrics, producer.replace("i32", "i64")).unwrap();
    let out = cli("check");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && stderr.contains("cannot widen i64 to f64"),
        "{stderr}"
    );
}

#[test]
fn mask_selection_does_not_guard_arithmetic() {
    let source = r#"
import std.simd.Simd
fn main() {
    let v = Simd.from([2i32, 0])
    let active = v != 0
    let q = active.select(100 / v, 0)
    assert(q.reduce_sum() == 50)
}
"#;
    super::expect_failure(simd_cli("run", source), "division by zero");
    simd_run(&source.replace("100 / v", "100 / active.select(v, 1)"));
}

#[test]
fn partial_load_marks_only_source_lanes_even_when_fill_matches() {
    simd_run(
        r#"
import std.simd.{Mask, Simd}

fn tail[T, const N: int](data: [T], base: int, fill: T) -> (Simd[T, N], Mask[N]) {
    return Simd.load_partial(data, base, fill)
}

fn main() {
    let data = [1u8, 0, 3, 0]
    let (full, all) = tail.[u8, 3](data, 1, 0)
    assert(all.all() and (full == 0).count() == 2)
    let (v, live) = Simd.[u8, 3].load_partial(fill: 0, src: data, base: 2)
    assert(live.to_bits() == 3 and (v == 0).count() == 2)
    assert(((v == 0) & live).count() == 1)
    let (empty, none) = Simd.[u8, 3].load_partial(data, 4, 9)
    assert(not none.any() and (empty == 9).all())
    let (one, yes) = tail.[u8, 1](data, 3, 9)
    let (pad, no) = tail.[u8, 1](data, 4, 9)
    assert(yes and one == 0 and not no and pad == 9)
    let (wide, valid) = Simd.[u8, 64].load_partial(data, 0, 0)
    assert(valid.count() == 4 and ((wide == 0) & valid).count() == 2)
}
"#,
    );
    for base in ["-1", "2"] {
        super::expect_failure(
            simd_cli(
                "run",
                &format!(
                    "import std.simd.Simd\nfn main() {{ let _ = Simd.[i32, 4].load_partial([1i32], {base}, 0) }}"
                ),
            ),
            "out of bounds",
        );
    }
    simd_reject(
        "import std.simd.{Simd, Mask}\nfn bad(a: [i32]) -> (Simd[i32, 3], Mask[4]) { return Simd.load_partial(a, 0, 0) }",
        "expected",
    );
}

#[test]
fn simd_scalar_unification_broadcast_memory_and_masks() {
    let source = r#"
import std.simd.{Mask, Simd}

portable fn damp_gain[const N: int](v: Simd[f32, N], factor: f32) -> Simd[f32, N] {
    let scaled = v * factor
    return (v < 0.0).select(scaled * 0.5, scaled)
}

fn main() {
    # 1. Scalar unification: Simd[T, 1] == T and Mask[1] == bool
    let one: f32 = damp_gain(-4.0, 1.5)
    assert(one == -3.0)
    assert(damp_gain(2.0, 1.5) == 3.0)
    let raw: Array[f32, 5] = [-4.0, 2.0, 0.0, 4.0, -4.0]
    var mapped = 0.0f32
    for v in raw[..] { mapped += damp_gain(v, 1.5) }
    assert(mapped == 3.0)

    let vec = Simd.[f32, 4].load(raw, 0)
    let scaled = damp_gain(vec, 1.5)
    let tail = damp_gain(raw[4], 1.5)
    assert(scaled.reduce_sum() + tail == 3.0)

    # 2. Same-lane scalar broadcast on both sides, shifts, compound assign, wrapping
    var a = Simd.from([10i32, 20, 30, 40])
    a += 5
    a *= 2
    let arr = a.to_array()
    assert(arr[0] == 30 and arr[1] == 50 and arr[2] == 70 and arr[3] == 90)
    let low = a < 60
    let upper = low.select(0, a)
    let lower = low.select(a, 0)
    assert(upper.reduce_sum() == 160 and lower.reduce_sum() == 80)
    assert(low.select(0, 1i32).reduce_sum() == 2)
    assert(true.select(-1, 2i32) == -1i32)
    let rev = 100 - a
    assert(rev.to_array()[0] == 70 and rev.to_array()[3] == 10)
    let shifted = Simd.from([16u8, 32, 64, 128]) >> 2
    assert(shifted.to_array()[0] == 4 and shifted.to_array()[3] == 32)
    let wrapped = Simd.from([200u8, 100, 50, 10]).wrapping_add(10)
    assert(wrapped.reduce_wrapping_sum() == 144)

    # 3. int and uint are valid SimdLane types
    let ints = Simd.from([1, 2, 3, 4]) + 10
    assert(ints.reduce_sum() == 50)
    let uints = Simd.[uint, 2].from([5, 7]) * 2
    assert(uints.reduce_sum() == 24)

    # 4. Safe load, store, load_or, and full-mask masked_store
    var dst: Array[i32, 6] = [0; 6]
    a.store(mut dst, 1)
    assert(dst[0] == 0 and dst[1] == 30 and dst[4] == 90 and dst[5] == 0)
    let partial = Simd.[i32, 4].load_or(dst, 4, -1)
    let pa = partial.to_array()
    assert(pa[0] == 90 and pa[1] == 0 and pa[2] == -1 and pa[3] == -1)
    let empty_tail = Simd.[i32, 4].load_or(dst, 6, -7)
    assert(empty_tail.reduce_sum() == -28)
    Simd.from([1i32, 2, 3, 4]).masked_store(mut dst, 2, Mask.from([true; 4]))
    assert(dst[2] == 1 and dst[5] == 4)

    # 5. Mask.prefix, count, first, and bool == Mask[1]
    let p = Mask.[8].prefix(3)
    assert(p.count() == 3 and p.to_bits() == 0b111)
    assert(Mask.[8].prefix(-5).count() == 0 and Mask.[8].prefix(20).count() == 8)
    let hits = (Simd.from([1u8, 9, 2, 9]) == 9)
    assert(hits.count() == 2)
    let Some(first_hit) = hits.first() else { assert(false); return }
    assert(first_hit + 0 == 1)
    assert((Simd.from([1u8, 2, 3, 4]) == 9).first().is_none())

    let b: bool = true
    let c: bool = false
    assert((b & c) == false and (b | c) == true and (b ^ b) == false and (~c) == true)
    assert(b.select(10i32, 20) == 10 and c.select(10i32, 20) == 20)
    assert(b.count() == 1 and c.count() == 0 and b.to_bits() == 1 and c.to_bits() == 0)
    assert(b.first().is_some() and c.first().is_none())
}
"#;
    simd_run(source);
    let mlir = simd_mlir(source);
    assert!(mlir.contains("llvm.intr.vector.reduce.add"));

    // Verify bounds traps on load, store, and load_or.
    for (body, expected) in [
        (
            "let xs = [1i32, 2]; let _ = Simd.[i32, 4].load(xs, 0)",
            "out of bounds",
        ),
        (
            "var xs = [1i32, 2]; Simd.[i32, 4].splat(0).store(mut xs, 0)",
            "out of bounds",
        ),
        (
            "let xs = [1i32, 2]; let _ = Simd.[i32, 4].load_or(xs, -1, 0)",
            "out of bounds",
        ),
        (
            "let xs = [1i32, 2]; let _ = Simd.[i32, 4].load_or(xs, 3, 0)",
            "out of bounds",
        ),
    ] {
        let trap = simd_cli(
            "run",
            &format!("import std.simd.Simd\nfn main() {{\n    {body}\n}}\n"),
        );
        assert!(!trap.status.success(), "expected trap for: {body}");
        let stderr = String::from_utf8_lossy(&trap.stderr);
        assert!(stderr.contains(expected), "{body}: {stderr}");
    }

    for arms in ["0u8, x", "x, 0u8"] {
        simd_reject(
            &format!(
                "import std.simd.Simd\nfn bad(x: Simd[i32, 3]) {{ let _ = (x > 0).select({arms}) }}"
            ),
            "expected",
        );
    }
    simd_reject(
        "import std.simd.Simd\nfn bad(x: Simd[i32, 3]) { let _ = true.select(0, x) }",
        "expected Mask[3]",
    );

    // Diagnostic hygiene: ordinary scalar errors must never print Simd[..., 1].
    let err = simd_cli("check", "fn bad(x: f32) -> i32 { return x }");
    let stderr = String::from_utf8_lossy(&err.stderr);
    assert!(
        !err.status.success()
            && stderr.contains("expected i32, found f32")
            && !stderr.contains("Simd"),
        "{stderr}"
    );
}

#[test]
fn simd_preferred_width_and_proven_length_chunks() {
    let source = r#"
import std.simd
import std.simd.{Simd, SimdLane}

const W_U8 = simd.preferred_width.[u8]()
const W_I16 = simd.preferred_width.[i16]()
const W_F32 = simd.preferred_width.[f32]()
const W_F64 = simd.preferred_width.[f64]()
const W_INT = simd.preferred_width.[int]()

fn damp_gain[const N: int](x: Simd[f32, N], factor: f32) -> Simd[f32, N] {
    let adjusted = (x < 0.0).select(x * 0.5, x)
    return adjusted * factor
}

fn sum_generic[T: SimdLane](xs: [T], zero: T) -> T {
    let (chunks, tail) = xs.simd_chunks.[const simd.preferred_width.[T]()]()
    var acc = Simd.[T, const simd.preferred_width.[T]()].splat(zero)
    for v in chunks {
        acc += v
    }
    var total = acc.reduce_sum()
    for x in tail {
        total += x
    }
    return total
}

fn scale_in_place(mut speeds: [f32], factor: f32) {
    var (chunks, tail) = speeds.simd_chunks.[W_F32]()
    for mut chunk in chunks {
        chunk = damp_gain(chunk, factor)
    }
    for mut x in tail {
        x = damp_gain(x, factor)
    }
}

fn find_first_negative(xs: [i32]) -> int? {
    let (chunks, tail) = xs.simd_chunks.[4]()
    var base = 0
    for v in chunks {
        if let Some(lane) = (v < 0).first() {
            return Some(base + lane)
        }
        base += 4
    }
    for x in tail {
        if x < 0 {
            return Some(base)
        }
        base += 1
    }
    return None
}

fn main() {
    assert(W_U8 == 16 and W_I16 == 8 and W_F32 == 4 and W_F64 == 2 and W_INT == 2)
    assert(simd.preferred_width.[u8]() == 16 and simd.preferred_width.[f32]() == 4)

    # Read-only chunks across empty, short, exact, and non-multiple lengths.
    let empty: Array[i32, 0] = []
    assert(sum_generic(empty, 0i32) == 0)
    let short: Array[i32, 3] = [2, 4, 6]
    assert(sum_generic(short, 0i32) == 12)
    let exact: Array[i32, 8] = [1, 2, 3, 4, 5, 6, 7, 8]
    assert(sum_generic(exact, 0i32) == 36)
    let odd: Array[u8, 19] = [1; 19]
    assert(sum_generic(odd, 0u8) == 19)

    # Early exit via return inside simd_chunks.
    let vals: Array[i32, 10] = [1, 2, 3, 4, 5, -9, 7, 8, 9, 10]
    assert(find_first_negative(vals) == Some(5))
    let tail_neg: Array[i32, 10] = [1, 2, 3, 4, 5, 6, 7, 8, 9, -2]
    assert(find_first_negative(tail_neg) == Some(9))
    let all_pos: Array[i32, 6] = [1, 2, 3, 4, 5, 6]
    assert(find_first_negative(all_pos) == None)

    # Scalar width N == 1 unifies with T.
    let (single_chunks, single_tail) = short[..].simd_chunks.[1]()
    assert(single_tail.is_empty())
    var s = 0i32
    for x in single_chunks {
        s += x
    }
    assert(s == 12)

    # Mutable chunks + disjoint tail using one width-generic formula.
    var speeds: Array[f32, 11] = [-4.0, 2.0, 0.0, 4.0, -2.0, 6.0, -6.0, 8.0, -4.0, 2.0, 10.0]
    scale_in_place(mut speeds, 1.5)
    let expected: Array[f32, 11] = [-3.0, 3.0, 0.0, 6.0, -1.5, 9.0, -4.5, 12.0, -3.0, 3.0, 15.0]
    for i in 0..11 {
        assert(speeds[i] == expected[i])
    }
}
"#;
    simd_run(source);

    // Confirm the chunk loop contains zero bounds checks in MLIR.
    let chunk_only = r#"
import std.simd.Simd
fn scale_chunks(mut xs: [f32], factor: f32) {
    var (chunks, _tail) = xs.simd_chunks.[4]()
    for mut v in chunks {
        v = v * factor
    }
}
fn main() {
    var xs: Array[f32, 8] = [1.0; 8]
    scale_chunks(mut xs, 2.0)
}
"#;
    let mlir = simd_mlir(chunk_only);
    assert!(
        !mlir.contains("call @__vero_trap"),
        "simd_chunks float loop should emit zero traps/bounds checks:\n{mlir}"
    );

    // Exclusive borrow discipline: overlapping access to the parent MutSpan
    // while chunks or tail is live must be rejected statically.
    simd_reject(
        r#"
fn bad(mut xs: [f32]) {
    var (chunks, _tail) = xs.simd_chunks.[4]()
    for mut chunk in chunks {
        xs[0] = 1.0
        chunk = chunk
    }
}
"#,
        "conflicts with a live loan",
    );
    simd_reject(
        r#"
fn bad(mut xs: [f32]) {
    var (chunks, _tail) = xs.simd_chunks.[4]()
    for mut chunk in chunks {
        let _ = xs[0]
        chunk = chunk
    }
}
"#,
        "conflicts with a live loan",
    );

    // Invalid lane type and widths are rejected.
    simd_reject(
        "import std.simd\nconst W = simd.preferred_width.[Str]()\n",
        "SimdLane",
    );
    simd_reject(
        "fn bad(xs: [Str]) { let _ = xs.simd_chunks.[4]() }",
        "SimdLane",
    );
    simd_reject(
        "fn bad(xs: [f32]) { let _ = xs.simd_chunks.[0]() }",
        "1..=64",
    );
    simd_reject(
        "fn bad(xs: [f32]) { let _ = xs.simd_chunks.[65]() }",
        "1..=64",
    );
}
