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
