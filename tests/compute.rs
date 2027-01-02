use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use vero::util::TempDir;

const SPECIMEN: &str = include_str!("specimens/physics-table/main.vro");
const MANIFEST: &str = "[package]\nname = \"physics-table\"\nroot = \".\"\nentry = \".\"\n";

fn cli(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vero"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn source(args: &[&str], text: &str) -> Output {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(dir.path().join("main.vro"), text).unwrap();
    cli(dir.path(), args)
}

fn success(output: Output) -> Vec<u8> {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn rejection(output: Output, needle: &str) -> serde_json::Value {
    assert!(!output.status.success(), "unexpected success: {output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let detail: serde_json::Value = serde_json::from_str(stderr.lines().next().unwrap()).unwrap();
    assert_eq!(detail["class"], "invalid_source", "{stderr}");
    assert!(
        detail["message"].as_str().unwrap().contains(needle),
        "expected {needle:?} in {stderr}"
    );
    detail
}

#[test]
fn integer_bits_match_across_compute_targets() {
    success(source(
        &["run", "main.vro"],
        include_str!("fixtures/integer_bits.vro"),
    ));
}

#[test]
fn physics_table_qualifies_unchanged() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    let actual =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/specimens/physics-table/main.vro");
    let actual = actual.to_str().unwrap();
    success(cli(root, &["check", actual]));
    success(cli(root, &["run", actual]));
    success(cli(root, &["build", actual, "-o", "standalone"]));
    success(Command::new(root.join("standalone")).output().unwrap());

    // The specimen ships in standalone mode. Also qualify manifest mode
    // using the exact same source in a temporary fixture, never in docs/.
    fs::write(root.join("vero.toml"), MANIFEST).unwrap();
    fs::write(root.join("main.vro"), SPECIMEN).unwrap();
    success(cli(root, &["check", "--manifest", "vero.toml"]));
    success(cli(root, &["run", "--manifest", "vero.toml"]));
    success(cli(
        root,
        &["build", "--manifest", "vero.toml", "-o", "physics"],
    ));
    success(Command::new(root.join("physics")).output().unwrap());

    let witness = SPECIMEN.replace(
        "let velocities = shared.vx",
        "let velocities = shared.vx\n    particles.push(Particle { x: 0.0, vx: 0.0 })?",
    );
    fs::write(root.join("main.vro"), &witness).unwrap();
    let error = rejection(
        cli(
            root,
            &[
                "check",
                "--manifest",
                "vero.toml",
                "--message-format",
                "json",
            ],
        ),
        "conflicts with a live loan",
    );
    let line = error["primary"]["line"].as_u64().unwrap() as usize;
    assert!(
        witness
            .lines()
            .nth(line - 1)
            .unwrap()
            .contains("particles.push"),
        "{error}"
    );
}

#[test]
fn portable_real_arithmetic_specializes_for_host_and_gpu() {
    let program = r#"import std.gpu
import std.simd.{Simd, SimdLane}
portable fn lerp[T: Real](a: T, b: T, t: T) -> T { return a + (b - a) * t }
portable fn ratio[T: Real](a: T, b: T) -> T { return -(a - b) / b }
portable fn lanes[T: Real + SimdLane](a: Simd[T, 4], b: Simd[T, 4]) -> Simd[T, 4] {
    return -(a - b) / b
}
kernel[gpu] fn direct[T: Real](grid: gpu.Grid[1, 1], a: T, b: T) {
    let _ = -(a - b) / b
}
kernel[gpu] fn vector[T: Real + SimdLane](grid: gpu.Grid[1, 1], a: Simd[T, 4], b: Simd[T, 4]) {
    let _ = -(a - b) / b
}
kernel[gpu] fn small(grid: gpu.Grid[1, 1], x: f32) {
    let _ = ratio(lerp(x, 6.0f32, 0.25f32), x)
}
kernel[gpu, f64] fn wide(grid: gpu.Grid[1, 1], x: f64) {
    let _ = ratio(lerp(x, 6.0f64, 0.25f64), x)
}
fn main() {
    assert(lerp(2.0f32, 6.0f32, 0.25f32) == 3.0f32)
    assert(lerp(2.0f64, 6.0f64, 0.25f64) == 3.0f64)
    assert(ratio(6.0f32, 2.0f32) == -2.0f32)
    assert(ratio(6.0f64, 2.0f64) == -2.0f64)
    let a = Simd.[f32, 4].splat(6.0)
    let b = Simd.[f32, 4].splat(2.0)
    assert((ratio(a, b) == -2.0f32).all())
    assert((lanes(a, b) == -2.0f32).all())
}
"#;
    success(source(&["run", "main.vro"], program));
}

#[test]
fn portable_rejects_unproven_integer_subtraction_and_division() {
    for ty in ["int", "u32", "i32"] {
        for op in ["-", "/"] {
            let program =
                format!("portable fn bad(a: {ty}, b: {ty}) -> {ty} {{ return a {op} b }}");
            let error = rejection(
                source(&["check", "main.vro", "--message-format", "json"], &program),
                "trap",
            );
            assert_eq!(error["primary"]["byte_start"], program.find("a ").unwrap());
        }
    }
}

#[test]
fn signature_capabilities_are_instantiated_at_each_call() {
    let check = ["check", "main.vro", "--message-format", "json"];
    let shared = r#"import std.gpu
import std.compute.DeviceMutSpan
portable fn square[T: Real](x: T) -> T { return x * x }
portable fn precise(x: f64) -> f64 { return square(x) }
portable[f64] fn mix(a: f32, b: f32) -> f32 {
    return (a.widen.[f64]() + b.widen.[f64]()).round_to.[f32]()
}
fn host() { let _ = square(1.0f64) }
kernel[gpu] fn storage(grid: gpu.Grid[1, 1], mut xs: DeviceMutSpan[f64]) { let _ = precise(1.0f64) }
kernel[gpu] fn small(grid: gpu.Grid[1, 1], x: f32) { let _ = square(x) }
kernel[gpu, f64] fn wide(grid: gpu.Grid[1, 1], x: f32) {
    let _ = square(1.0f64); let _ = precise(1.0f64); let _ = mix(x, x)
}
"#;
    success(source(&check, shared));
    for bad in [
        shared.replace("portable[f64]", "portable"),
        shared.replace("DeviceMutSpan[f64]", "DeviceMutSpan[f32]"),
        shared.replace("let _ = square(x)", "let _ = square(1.0f64)"),
        shared.replace("let _ = square(x)", "let _ = mix(x, x)"),
    ] {
        assert_eq!(rejection(source(&check, &bad), "f64")["code"], "V1010");
    }
}

#[test]
fn associated_capabilities_follow_the_projection_not_its_base() {
    let check = ["check", "main.vro", "--message-format", "json"];
    let good = r#"import std.gpu
trait Pick { type Item: Transfer + Copy }
struct S {}
impl Pick for S { type Item = f64 }
impl Pick for f64 { type Item = f32 }
portable fn id[T: Transfer + Copy](x: T) -> T { return x }
portable fn relay[T: Pick + Transfer](x: T.Item) -> T.Item { return id(x) }
fn host() { let _ = relay.[S](1.0f64) }
kernel[gpu] fn k(grid: gpu.Grid[1, 1], x: f32) { let _ = relay.[f64](x) }
"#;
    success(source(&check, good));
    // caps(T) alone cannot cover caps(T.Item), even with no current caller.
    let hidden = format!(
        "{good}portable fn hidden[T: Pick + Transfer](x: T) {{ let item: Option[T.Item] = None }}"
    );
    assert_eq!(
        rejection(source(&check, &hidden), "T.Item")["code"],
        "V1010"
    );
    success(source(
        &check,
        &hidden.replace("portable fn hidden", "portable[f64] fn hidden"),
    ));
    let bad = good.replace("relay.[f64](x)", "relay.[S](1.0f64)");
    let portable =
        |text: &str| text.replace("kernel[gpu] fn k(grid: gpu.Grid[1, 1], ", "portable fn k(");
    success(source(&check, &portable(good)));
    assert_eq!(
        rejection(source(&check, &portable(&bad)), "f64")["code"],
        "V1010"
    );
    assert_eq!(rejection(source(&check, &bad), "f64")["code"], "V1010");
    success(source(
        &check,
        &bad.replace("kernel[gpu]", "kernel[gpu, f64]"),
    ));
}

#[test]
fn chained_capabilities_follow_the_final_projection() {
    let check = ["check", "main.vro", "--message-format", "json"];
    let types = r#"import std.gpu
trait Root {
    type A: Pick
    portable fn value() -> Self.A.B
}
trait Pick { type B: Transfer + Copy }
impl Root for f32 {
    type A = f32
    portable fn value() -> f64 { return 1.0f64 }
}
impl Root for f64 {
    type A = f64
    portable fn value() -> f32 { return 1.0f32 }
}
impl Pick for f32 { type B = f64 }
impl Pick for f64 { type B = f32 }
portable fn relay[T: Root + Transfer]() -> T.A.B { return T.value() }
"#;
    for caller in [
        "portable fn test()",
        "kernel[gpu] fn k(grid: gpu.Grid[1, 1])",
    ] {
        // Only the projected result can require f64 in the caller.
        let good = format!("{types}{caller} {{ let _ = relay.[f64]() }}");
        success(source(&check, &good));
        let bad = good.replace("relay.[f64]", "relay.[f32]");
        assert_eq!(rejection(source(&check, &bad), "f64")["code"], "V1010");
    }
}

#[test]
fn nominal_capabilities_follow_fields_not_type_arguments() {
    let check = ["check", "main.vro", "--message-format", "json"];
    let types = r#"trait Pick { type Item: Transfer + Copy }
impl Pick for f64 { type Item = f32 }
struct Wrap[T: Pick + Transfer] { x: T.Item }
struct Tag[T] {}
"#;
    for body in [
        "portable fn f(x: f32) { let w = Wrap.[f64] { x: x } }",
        "portable fn f() { let tag = Tag.[f64] {} }",
    ] {
        success(source(&check, &format!("{types}{body}")));
    }
    for ty in ["Wrap[f64]", "Tag[f64]"] {
        let bad = format!("{types}portable fn f(w: {ty}) {{ let _ = 1.0f64 }}");
        assert_eq!(rejection(source(&check, &bad), "f64")["code"], "V1010");
    }
}

#[test]
fn method_and_closure_capabilities_follow_checked_signatures() {
    let check = ["check", "main.vro", "--message-format", "json"];
    let good = r#"import std.compute
trait Op {
    portable fn go[A: Transfer + Copy](self, x: A) -> A
    portable fn tag[A: Transfer](self)
}
struct S {}
impl Op for S {
    portable fn go[A: Transfer + Copy](self, x: A) -> A { return x }
    portable fn tag[A: Transfer](self) {}
}
portable fn apply[T: Transfer + Copy](x: T) -> T {
    let f = own |v: T| S {}.go(v)
    return f(x)
}
portable fn tag[T: Op + Transfer](x: T) { x.tag.[f64]() }
portable fn small(s: S) { s.tag.[f64](); let _ = s.go(1.0f32) }
fn map[T: Transfer + Copy](x: T) -> ! compute.Error {
    let input = compute.Tensor.from_span([x])?
    let _ = compute.map_to_host(.Cpu, input, own |v| apply(v))?
}
fn host() -> ! compute.Error { map(1.0f32)?; map(1.0f64)? }
"#;
    success(source(&check, good));
    for bad in [
        good.replace("s.go(1.0f32)", "s.go(1.0f64)"),
        good.replace(
            "tag[A: Transfer](self) {}",
            "tag[A: Transfer](self) { let item: Option[A] = None }",
        ),
        good.replace("S {}.go(v)", "{ let _ = 1.0f64; return v }"),
        good.replace("own |v| apply(v)", "own |v| { let _ = 1.0f64; return v }"),
    ] {
        assert_eq!(rejection(source(&check, &bad), "f64")["code"], "V1010");
    }
}

#[test]
fn baseline_compute_excludes_f64_through_storage_and_calls() {
    let check = ["check", "main.vro", "--message-format", "json"];
    for text in [
        "portable fn bad(x: f32 = 1.0f64.round_to.[f32]()) {}",
        "trait T { fn go(self) }\nstruct S {}\nimpl T for S { portable[f64] fn go(self) {} }\nportable fn bad(s: S) { s.go() }",
        "portable fn bad() { return; let x: Option[f64] = None }",
        "portable fn bad() { comptime if 1.0f64 == 1.0f64 {} }",
        "const fn helper() -> f32 { return 1.0f64.round_to.[f32]() }\nportable fn bad(x: f32 = helper()) {}",
        "portable fn bad[T: Transfer](x: T) { let _ = 1.0f64 }",
        "portable fn bad() { let _ = 1.0f64 == 2.0f64 }",
        "portable fn bad() { comptime if false { let _ = 1.0f64 } }",
        "portable fn bad() { return; let _ = 1.0f64 }",
        "portable[f64] fn wide() {}\nportable fn bad() { return; wide() }",
        "portable fn bad() { let _ = own |x: f32| x.widen.[f64]().round_to.[f32]() }",
        "portable[f64] fn wide() {}\nportable fn bad() { wide() }",
        "import std.gpu\nfn helper() { let _ = 1.0f64 }\nkernel[gpu] fn bad(grid: gpu.Grid[1, 1]) { helper() }",
        "trait T { portable fn go(self) }\nstruct S {}\nimpl T for S { portable[f64] fn go(self) {} }",
        "trait T { portable[f64] fn go(self) }\nportable fn bad[A: T + Transfer](x: A) { x.go() }",
    ] {
        let diagnostic = rejection(source(&check, text), "f64");
        assert_eq!(diagnostic["code"], "V1010", "{text}");
    }
    for modifier in ["portable[float64]", "kernel[gpu, fp64]"] {
        rejection(
            source(&check, &format!("{modifier} fn bad() {{}}")),
            "expected `f64`",
        );
    }
    success(source(
        &check,
        r#"import std.gpu
trait T { portable[f64] fn go(self); portable fn precise(self, x: f64) }
struct S {}
impl T for S { portable fn go(self) {}; portable[f64] fn precise(self, x: f64) {} }
struct Storage { xs: (int, Array[f64, 2]) }
portable fn signature(s: Storage, x: f32 = 1.0f64.round_to.[f32]()) { let _ = 1.0f64 }
portable fn base(x: f32) -> f32 { return x }
portable[f64] fn wide(x: f32) -> f32 { return base(x).widen.[f64]().round_to.[f32]() }
portable[f64] fn relay(x: f32) -> f32 { return wide(x) }
kernel[gpu, f64] fn apply(grid: gpu.Grid[1, 1], x: f32) { let _ = relay(base(x)) }
"#,
    ));
}

#[test]
fn portable_ceiling_rejects_effects_and_unbounded_calls() {
    const CHECK: &[&str] = &["check", "main.vro", "--message-format", "json"];
    for (text, message) in [
        (
            "portable fn bad() { print(17) catch _ => assert(false) }",
            "nontrapping portable operation",
        ),
        (
            "portable fn bad() { var xs = List.[u8].new(); let _ = xs.push(1) }",
            "portable storage or cleanup",
        ),
        (
            "import std.time.{Duration, sleep}\nportable fn bad() { sleep(Duration.ms(1)) catch _ => {} }",
            "nontrapping portable operation",
        ),
        (
            "portable fn bad() -> f32 { return unsafe { 1.0 } }",
            "unsafe blocks are not portable",
        ),
        (
            "import std.mem.Ptr\nportable fn bad(p: Ptr[u8]) {}",
            "portable storage or cleanup",
        ),
        (
            "portable fn bad(x: f32) -> f32 { return bad(x) }",
            "recursive calls",
        ),
        (
            "portable fn first(x: f32) -> f32 { return second(x) }\nportable fn second(x: f32) -> f32 { return first(x) }",
            "recursive calls",
        ),
        (
            "portable fn bad() { for true {} }",
            "loop has no checked portable bound",
        ),
        (
            "portable fn bad() { let larger = [0.0f32; 3]; var out = [0.0f32; 2]; for i in 0..larger.len() { out[i] = 1.0 } }",
            "portable indexing needs a checked bound",
        ),
        (
            "fn host() {}\nportable fn bad() { defer { host() } }",
            "nontrapping portable operation",
        ),
        (
            "trait T { portable fn go(self) }\nstruct S {}\nimpl T for S { fn go(self) {} }",
            "trait requirement needs a portable fn",
        ),
        (
            "trait T { portable fn go(self) }\nstruct S {}\nimpl T for S { portable fn go(self) { via(self) } }\nportable fn via[A: T + Transfer](a: A) { a.go() }",
            "recursive calls",
        ),
        (
            "struct Padded { x: f32, wide: u64 }\nportable fn sample(p: Padded) -> f32 { return p.x }\nportable fn bad() -> f32 { let p = Padded { x: 1.0, wide: 0 }; let f = own |x: f32| sample(p) + x; return f(1.0) }",
            "portable callback captures must be owned Transfer",
        ),
    ] {
        rejection(source(CHECK, text), message);
    }
}

#[test]
fn compute_rejects_unportable_callbacks_even_when_never_invoked() {
    const CHECK: &[&str] = &["check", "main.vro", "--message-format", "json"];
    let base = r#"
import std.compute
portable fn add(a: f32, b: f32) -> f32 { return a + b }
fn ordinary(v: f32) -> f32 { return v }
fn host() {}
struct Resource { factor: f32 }
impl Drop for Resource { fn drop(mut self) {} }
fn main() -> ! compute.Error {
    let input = compute.Tensor.from_span([0.0f32; 0])?
    let resource = Resource { factor: 2.0 }
    OPERATION
}
"#;
    success(source(
        CHECK,
        &base.replace(
            "OPERATION",
            "let _ = compute.map_to_host(.Cpu, input, { own |v: f32| v })?",
        ),
    ));
    for (operation, message) in [
        (
            "let _ = compute.map_to_host(.Cpu, input, own |v| v.widen.[f64]().round_to.[f32]())?",
            "f64 requires",
        ),
        (
            "let _ = compute.map_to_host(.Cpu, input, { let _ = 1.0f64; own |v: f32| v })?",
            "f64 requires",
        ),
        (
            "let _ = compute.map_to_host(.Cpu, input, ordinary)?",
            "expected a portable fn value",
        ),
        (
            "let _ = compute.map_to_host(.Cpu, input, own |v| { host(); return v })?",
            "nontrapping portable operation",
        ),
        (
            "let _ = compute.map_to_host(.Cpu, input, { host(); own |v: f32| v })?",
            "nontrapping portable operation",
        ),
        (
            "let _ = compute.map_to_host(.Cpu, input, own |v| { borrow(resource); return v })?",
            "captures must be owned Transfer",
        ),
        (
            "let _ = compute.map_reduce(.Cpu, input, own |v| { borrow(resource); return v }, add, seed: 0.0, policy: .FixedTree)?",
            "captures must be owned Transfer",
        ),
        (
            "let _ = compute.map_reduce(.Cpu, input, own |v| v, add, seed: 0.0, policy: .WrappingSum)?",
            "WrappingSum requires a fixed-width integer accumulator",
        ),
    ] {
        // Resource has custom Drop, and using the complete value (rather
        // than its scalar field) forces capture of that actual owner.
        let text = format!(
            "{}\nfn borrow(r: Resource) {{}}",
            base.replace("OPERATION", operation)
        );
        rejection(source(CHECK, &text), message);
    }
    for expr in ["a ^ b", "a.wrapping_mul(b)", "a.wrapping_sub(b)"] {
        rejection(
            source(
                CHECK,
                &r#"
import std.compute
portable fn id(x: u8) -> u8 { return x }
portable fn combine(a: u8, b: u8) -> u8 { return EXPR }
fn main() -> ! compute.Error {
    let xs = compute.Tensor.from_span([1u8, 2u8])?
    let _ = compute.map_reduce(.Cpu, xs, id, combine, seed: 0, policy: .WrappingSum)?
}
"#
                .replace("EXPR", expr),
            ),
            "adds its two arguments with wrapping_add",
        );
    }
}

#[test]
fn fixed_tree_preserves_order_grouping_and_seed() {
    success(source(
        &["run", "main.vro"],
        r#"
import std.compute
portable fn id(x: f32) -> f32 { return x }
portable fn plus(a: f32, b: f32) -> f32 { return a + b }
portable fn difference(a: f32, b: f32) -> f32 { return a - b }
fn main() -> ! compute.Error {
    let four = compute.Tensor.from_span([1.0e20f32, 1.0, -1.0e20, 1.0])?
    assert(compute.map_reduce(.Cpu, four, id, plus, seed: 0.0, policy: .FixedTree)? == 0.0)
    let odd = compute.Tensor.from_span([1.0e20f32, 1.0, -1.0e20, 1.0, 3.0])?
    assert(compute.map_reduce(.Cpu, odd, id, plus, seed: 2.0, policy: .FixedTree)? == 5.0)
    let empty = compute.Tensor.from_span([0.0f32; 0])?
    assert(compute.map_reduce(.Cpu, empty, id, difference, seed: 10.0, policy: .FixedTree)? == 10.0)
    let one = compute.Tensor.from_span.[f32]([3.0])?
    assert(compute.map_reduce(.Cpu, one, id, difference, seed: 10.0, policy: .FixedTree)? == 7.0)
    let three = compute.Tensor.[f32].from_span([9.0, 2.0, 4.0])?
    assert(compute.map_reduce(.Cpu, three, id, difference, seed: 20.0, policy: .FixedTree)? == 17.0)
}
"#,
    ));
}

#[test]
fn wrapping_sum_and_histogram_run_natively() {
    success(source(
        &["run", "main.vro"],
        r#"
import std.compute
portable fn id(x: u8) -> u8 { return x }
portable fn wrap(a: u8, b: u8) -> u8 { return a.wrapping_add(b) }
fn sum(input: compute.Tensor[u8], policy: compute.ReducePolicy, seed: u8) -> u8 ! compute.Error {
    return compute.map_reduce(.Cpu, input, id, wrap, seed, policy)?
}
fn main() -> ! compute.Error {
    let input = compute.Tensor.from_span([250u8, 10u8, 255u8])?
    let empty = compute.Tensor.from_span([0u8; 0])?
    assert(sum(input, .WrappingSum, 2)? == 5)
    assert(sum(input, .FixedTree, 2)? == 5)
    assert(sum(empty, .WrappingSum, 23)? == 23)
    let zeros = compute.histogram_u8(.Cpu, [0u8; 0])?
    let bins = compute.histogram_u8(.Cpu, [255u8, 7u8, 0u8, 255u8, 128u8, 0u8, 255u8])?
    for i in 0..256 {
        assert(zeros[i] == 0)
        if i == 0 { assert(bins[i] == 2) }
        else if i == 255 { assert(bins[i] == 3) }
        else if i == 7 or i == 128 { assert(bins[i] == 1) }
        else { assert(bins[i] == 0) }
    }
}
"#,
    ));
}

#[test]
fn tensor_copy_and_mapping_keep_independent_owners_in_order() {
    success(source(
        &["run", "main.vro"],
        r#"
import std.compute
@derive(Copy)
struct Sample { x: f32, y: f32 }
portable fn keep(s: Sample) -> Sample { return s }
portable fn add(a: Sample, b: Sample) -> Sample {
    return Sample { x: a.x + b.x, y: a.y + b.y }
}
fn identity[T: Transfer + Copy](t: T) -> T ! compute.Error {
    let xs = compute.Tensor.from_span([t])?
    let mapped = compute.map_to_host(.Cpu, xs, own |x| x)?
    return mapped[0]
}
fn check(samples: [Sample]) {
    assert(samples.len() == 2)
    assert(samples[0].x == 2.0 and samples[0].y == 1.0)
    assert(samples[1].x == 4.0 and samples[1].y == 3.0)
}
fn main() -> ! compute.Error {
    var samples = [Sample { x: 1.0, y: 2.0 }, Sample { x: 3.0, y: 4.0 }]
    let input = compute.Tensor.from_span(samples)?
    samples[0].x = 0.0
    let result = compute.map_to_host(.Cpu, input, own |s| Sample { x: s.y, y: s.x })?
    let zero = Sample { x: 0.0, y: 0.0 }
    let reduced = compute.map_reduce(.Cpu, input, keep, add, seed: zero, policy: .FixedTree)?
    assert(reduced.x == 4.0 and reduced.y == 6.0)
    drop(take input)
    check(result)
    let empty = compute.Tensor.from_span([0.0f32; 0])?
    let mapped = compute.map_to_host(.Cpu, empty, own |x| x)?
    assert(mapped.is_empty())
    assert(identity(samples[1])?.y == 4.0)
}
"#,
    ));
}

#[test]
fn portable_methods_use_bounded_local_storage_and_simd_values() {
    success(source(
        &["run", "main.vro"],
        r#"
import std.simd.Simd
struct Padded { gain: f32, unused: u64 }
impl Padded {
    portable fn scale(self, x: f32) -> f32 { return x * self.gain }
}
portable fn total(x: f32) -> f32 {
    let gain = Padded { gain: 2.0, unused: 0 }
    var values = [0.0f32; 2]
    for i in 0..values.len() {
        values[i] = gain.scale(x)
    }
    return Simd.[f32, 4].splat(values[0]).reduce_sum()
}
fn main() { assert(total(2.0) == 16.0) }
"#,
    ));
}

#[test]
fn pure_portable_callbacks_cross_module_boundaries() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("src/ops")).unwrap();
    fs::write(
        root.join("vero.toml"),
        "[package]\nname = 'app'\nentry = 'src'\n",
    )
    .unwrap();
    fs::write(
        root.join("src/main.vro"),
        r#"
import std.compute
import .ops.{square, add}
fn main() -> ! compute.Error {
    let xs = [16u8, 3u8, 4u8]
    let input = compute.Tensor.from_span(xs[..])?
    assert(compute.reduce(xs[..], square, add, 240u8, chunk_size: 1) == 9)
    assert(compute.map_reduce(.Cpu, input, square, add, 240u8, .FixedTree)? == 9)
}
"#,
    )
    .unwrap();
    let ops = root.join("src/ops/lib.vro");
    let callbacks = r#"
pub pure portable fn square(x: u8) -> u8 { return x.wrapping_mul(x) }
pub pure portable fn add(a: u8, b: u8) -> u8 { return a.wrapping_add(b) }
"#;
    fs::write(&ops, callbacks).unwrap();
    success(cli(root, &["run", "--manifest", "vero.toml"]));

    let check = [
        "check",
        "--manifest",
        "vero.toml",
        "--message-format",
        "json",
    ];
    for (modifier, reason) in [
        ("pure", "expected a portable fn value"),
        (
            "portable",
            "a pure callback requires a function declared pure",
        ),
    ] {
        fs::write(&ops, callbacks.replacen("pure portable", modifier, 1)).unwrap();
        rejection(cli(root, &check), reason);
    }
}

#[test]
fn pure_portable_checks_both_contracts_and_modifier_order() {
    let check = ["check", "main.vro", "--message-format", "json"];
    for (helper, reason) in [
        (
            "pure",
            "call is not a checked nontrapping portable operation",
        ),
        (
            "portable",
            "does not satisfy the declared action restriction",
        ),
    ] {
        let program =
            format!("pub {helper} fn helper() {{}}\npure portable fn caller() {{ helper() }}");
        rejection(source(&check, &program), reason);
    }
    rejection(
        source(&check, "portable pure fn reversed() {}"),
        "expected `fn`",
    );
}

#[test]
fn inspect_exports_portable_functions_and_trait_requirements() {
    let stdout = success(source(
        &["inspect", "main.vro", "--api"],
        r#"
pub trait Transform { portable fn apply(self, x: f32) -> f32 }
@derive(Copy)
pub struct Gain { factor: f32 }
impl Gain { pub pure portable fn scale(self, x: f32) -> f32 { return x * self.factor } }
impl Transform for Gain { portable fn apply(self, x: f32) -> f32 { return self.scale(x) } }
pub portable fn use_transform[T: Transform + Transfer](t: T, x: f32) -> f32 { return t.apply(x) }
pub fn factory(factor: f32) -> opaque Transform + Copy + Transfer { return Gain { factor } }
"#,
    ));
    let json: serde_json::Value = serde_json::from_slice(&stdout).unwrap();
    let declarations = json["declarations"].as_array().unwrap();
    let find = |name| declarations.iter().find(|d| d["name"] == name).unwrap();
    assert_eq!(find("use_transform")["portable"], true);
    assert_eq!(find("use_transform")["may_suspend"], false);
    assert_eq!(find("use_transform")["pure"], false);
    assert_eq!(find("Gain.scale")["portable"], true);
    assert_eq!(find("Gain.scale")["pure"], true);
    assert!(
        find("Gain.scale")["signature"]
            .as_str()
            .unwrap()
            .starts_with("pub pure portable fn Gain.scale(")
    );
    assert_eq!(find("Transform")["methods"][0]["portable"], true);
    assert_eq!(json["impls"][0]["method_effects"][0]["portable"], true);
    assert_eq!(find("factory")["return_markers"]["transfer"], true);
}

#[test]
fn parallel_cpu_fill_for_each_chunk_and_fixed_tree_reduce() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let root = dir.path();
    fs::write(
        root.join("main.vro"),
        r#"
import std.compute
import std.simd.Simd
import std.time.{Duration, Instant}

struct Acc {
    sum: f32,
    count: int,
}

portable fn id_f32(x: f32) -> f32 { return x }
portable fn add_f32(a: f32, b: f32) -> f32 { return a + b }

fn make_non_assoc(n: int) -> List[f32] {
    var xs = List.[f32].new()
    var i = 0
    for i < n {
        let m = i % 4
        var v: f32 = 1.0f32
        if m == 0 {
            v = 1.0e20f32
        } else if m == 1 {
            v = -1.0e20f32
        } else if m == 2 {
            v = 1.5f32
        } else {
            v = 0.25f32 * ((i % 7) + 1).round_to.[f32]()
        }
        xs.push(v) catch _ => trap()
        i += 1
    }
    return take xs
}

fn check_reduce_len(n: int) -> ! compute.Error {
    let xs = make_non_assoc(n)
    let tensor = compute.Tensor.from_span(xs[..])?
    let seed = 0.125f32
    let expected = compute.map_reduce(.Cpu, tensor, id_f32, add_f32, seed, .FixedTree)?
    let r1 = compute.reduce(xs[..], |x| x, |a, b| a + b, seed, chunk_size: 1)
    let r4 = compute.reduce(xs[..], |x| x, |a, b| a + b, seed, chunk_size: 4)
    let r64 = compute.reduce(xs[..], |x| x, |a, b| a + b, seed, chunk_size: 64)
    assert(r1.to_bits() == expected.to_bits())
    assert(r4.to_bits() == expected.to_bits())
    assert(r64.to_bits() == expected.to_bits())
}

fn main() -> ! compute.Error {
    # 1. Parallel fill (including inside an already-cancelled outer scope).
    var filled: Array[int, 129] = [0; 129]
    let bias = 17
    compute.fill(mut filled[..], |i| i * 3 + bias, chunk_size: 8)
    for i in 0..129 {
        assert(filled[i] == i * 3 + bias)
    }

    var under_cancel: Array[int, 65] = [0; 65]
    scope req(deadline: Instant.now().after(Duration.ms(1))) {
        req.cancel()
        compute.fill(mut under_cancel[..], |i| i * 5 + 1, chunk_size: 4)
    }
    for i in 0..65 {
        assert(under_cancel[i] == i * 5 + 1)
    }

    # 2. Fixed logical chunk boundaries in for_each_chunk.
    var markers: Array[(int, int), 100] = [(0, 0); 100]
    compute.for_each_chunk(mut markers[..], 30, |base, mut chunk| {
        let len = chunk.len()
        for j in 0..len {
            chunk[j] = (base, len)
        }
    })
    for i in 0..100 {
        let expected_base = (i / 30) * 30
        var expected_len = 30
        if expected_base == 90 {
            expected_len = 10
        }
        assert(markers[i].0 == expected_base)
        assert(markers[i].1 == expected_len)
    }

    # 3. Explicit-output pure SIMD inside for_each_chunk with odd tail.
    var vec: Array[f32, 37] = [0.0f32; 37]
    for i in 0..37 {
        vec[i] = (i + 1).round_to.[f32]()
    }
    let scale = 2.5f32
    let visit = |_base: int, mut chunk: [f32]| {
        var i = 0
        let vscale = Simd.[f32, 4].splat(scale)
        for i + 4 <= chunk.len() {
            let v = Simd.[f32, 4].load(chunk, i)
            (v * vscale).store(mut chunk, i)
            i += 4
        }
        for i < chunk.len() {
            chunk[i] = chunk[i] * scale
            i += 1
        }
    }
    compute.for_each_chunk(mut vec[..], 12, visit)
    for i in 0..37 {
        assert(vec[i] == (i + 1).round_to.[f32]() * 2.5f32)
    }

    # Empty slice never invokes visitor.
    var empty: Array[int, 0] = []
    let mark: (pure (int, mut [int]) -> void) + Share = |_base, mut chunk| {
        chunk[0] = 1
    }
    compute.for_each_chunk(mut empty[..], 4, mark)

    # 4. FixedTree bit-for-bit equivalence with map_reduce(.FixedTree) across tricky lengths.
    let lengths: Array[int, 19] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 13, 15, 16, 17, 31, 33, 64, 100, 300]
    for idx in 0..lengths.len() {
        check_reduce_len(lengths[idx])?
    }

    # 5. Non-Copy Send + Storable accumulator in compute.reduce.
    let nums: Array[f32, 11] = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0]
    let acc = compute.reduce(
        nums[..],
        |x| Acc { sum: x, count: 1 },
        |a, b| Acc { sum: a.sum + b.sum, count: a.count + b.count },
        Acc { sum: 0.0, count: 0 },
        chunk_size: 2,
    )
    assert(acc.sum == 66.0f32)
    assert(acc.count == 11)
}
"#,
    )
    .unwrap();
    success(cli(root, &["build", "main.vro", "-o", "par_cpu"]));
    let bin = root.join("par_cpu");
    // Run under default workers, 1 worker, and forced spawn failure (serial fallback).
    for envs in [
        vec![],
        vec![("VERO_WORKERS", "1")],
        vec![("VERO_WORKERS", "4")],
        vec![("VERO_FAIL_SPAWN_AT", "0")],
        vec![("VERO_FAIL_SPAWN_AT", "2")],
    ] {
        let mut cmd = Command::new(&bin);
        for (k, v) in envs {
            cmd.env(k, v);
        }
        success(cmd.output().unwrap());
    }
}

#[test]
fn parallel_cpu_compute_rejects_impure_and_aliasing_callbacks() {
    const CHECK: &[&str] = &["check", "main.vro", "--message-format", "json"];
    for (text, needle) in [
        (
            r#"import std.compute
fn main() {
    var xs: Array[int, 4] = [0; 4]
    var hits = 0
    compute.fill(mut xs[..], |i| { hits += 1; return i })
}"#,
            "pure",
        ),
        (
            r#"import std.compute
fn main() {
    var xs: Array[int, 4] = [0; 4]
    let visit = |base: int, mut chunk: [int]| {
        print(base) catch _ => {}
        chunk[0] = base
    }
    compute.for_each_chunk(mut xs[..], 2, visit)
}"#,
            "pure contract",
        ),
        (
            r#"import std.compute
fn main() {
    var xs: Array[int, 4] = [0; 4]
    var hits = 0
    let visit = |base: int, mut chunk: [int]| { hits += 1; chunk[0] = base }
    compute.for_each_chunk(mut xs[..], 2, visit)
}"#,
            "does not implement Share",
        ),
        (
            r#"import std.compute
fn main() {
    var xs: Array[int, 4] = [0; 4]
    compute.for_each_chunk(mut xs[..], 2, |base, mut chunk| {
        print(base) catch _ => {}
        chunk[0] = base
    })
}"#,
            "pure contract",
        ),
        (
            r#"import std.compute
fn main() {
    var xs: Array[int, 4] = [1, 2, 3, 4]
    compute.fill(mut xs[..], |i| xs[i])
}"#,
            "conflicts with a live loan",
        ),
        (
            r#"import std.compute
import std.time.{Duration, sleep}
fn main() {
    let xs: Array[int, 4] = [1, 2, 3, 4]
    let d = Duration.ms(1)
    let _ = compute.reduce(xs[..], |x| { sleep(d) catch _ => {}; return x }, |a, b| a + b, 0)
}"#,
            "action restriction",
        ),
    ] {
        rejection(source(CHECK, text), needle);
    }
}
