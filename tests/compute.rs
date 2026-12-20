use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use vero::util::TempDir;

const SPECIMEN: &str = include_str!("../docs/specimens/physics-table/main.vro");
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
        Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/specimens/physics-table/main.vro");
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
        "let velocities = rows.vx",
        "let velocities = rows.vx\n    particles.push(Particle { x: 0.0, vx: 0.0 })",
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

    let optional = SPECIMEN.replace(
        "for target in compute.accelerators() {\n        verify(target, velocities, twice)?\n    }",
        "var targets = compute.accelerators()\n    match targets.pop() {\n        Some(target) => verify(target, velocities, twice) catch e => fail e,\n        None => {},\n    }",
    );
    assert_ne!(optional, SPECIMEN);
    fs::write(root.join("main.vro"), optional).unwrap();
    success(cli(root, &["run", "--manifest", "vero.toml"]));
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
            "portable fn bad() { var xs = List[u8].new(); let _ = xs.push(1) }",
            "portable storage or cleanup",
        ),
        (
            "import std.time.{Duration, sleep}\nportable fn bad() { sleep(Duration.ms(1)) catch _ => {} }",
            "nontrapping portable operation",
        ),
        (
            "portable fn bad() -> f32 { unsafe { 1.0 } }",
            "unsafe blocks are not portable",
        ),
        (
            "import std.mem.Ptr\nportable fn bad(p: Ptr[u8]) {}",
            "portable storage or cleanup",
        ),
        (
            "portable fn bad(x: f32) -> f32 { bad(x) }",
            "recursive calls",
        ),
        (
            "portable fn first(x: f32) -> f32 { second(x) }\nportable fn second(x: f32) -> f32 { first(x) }",
            "recursive calls",
        ),
        (
            "portable fn bad() { while true {} }",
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
            "struct Padded { x: f32, wide: u64 }\nportable fn sample(p: Padded) -> f32 { p.x }\nportable fn bad() -> f32 { let p = Padded { x: 1.0, wide: 0 }; let f = own |x: f32| sample(p) + x; f(1.0) }",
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
portable fn add(a: f32, b: f32) -> f32 { a + b }
fn ordinary(v: f32) -> f32 { v }
fn host() {}
struct Resource { factor: f32 }
impl Drop for Resource { fn drop(mut self) {} }
fn main() -> ! compute.Error {
    let input = compute.Tensor.from_span([0.0f32; 0])?
    let resource = Resource { factor: 2.0 }
    OPERATION
}
"#;
    for (operation, message) in [
        (
            "let _ = compute.map_to_host(.Cpu, input, ordinary)?",
            "expected a portable fn value",
        ),
        (
            "let _ = compute.map_to_host(.Cpu, input, own |v| { host(); v })?",
            "nontrapping portable operation",
        ),
        (
            "let _ = compute.map_to_host(.Cpu, input, { host(); own |v: f32| v })?",
            "nontrapping portable operation",
        ),
        (
            "let _ = compute.map_to_host(.Cpu, input, own |v| { borrow(resource); v })?",
            "captures must be owned Transfer",
        ),
        (
            "let _ = compute.map_reduce(.Cpu, input, own |v| { borrow(resource); v }, add, seed: 0.0, policy: .FixedTree)?",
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
portable fn id(x: u8) -> u8 { x }
portable fn combine(a: u8, b: u8) -> u8 { EXPR }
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
portable fn id(x: f32) -> f32 { x }
portable fn plus(a: f32, b: f32) -> f32 { a + b }
portable fn difference(a: f32, b: f32) -> f32 { a - b }
fn main() -> ! compute.Error {
    let four = compute.Tensor.from_span([1.0e20f32, 1.0, -1.0e20, 1.0])?
    assert(compute.map_reduce(.Cpu, four, id, plus, seed: 0.0, policy: .FixedTree)? == 0.0)
    let odd = compute.Tensor.from_span([1.0e20f32, 1.0, -1.0e20, 1.0, 3.0])?
    assert(compute.map_reduce(.Cpu, odd, id, plus, seed: 2.0, policy: .FixedTree)? == 5.0)
    let empty = compute.Tensor.from_span([0.0f32; 0])?
    assert(compute.map_reduce(.Cpu, empty, id, difference, seed: 10.0, policy: .FixedTree)? == 10.0)
    let one = compute.Tensor.from_span[f32]([3.0])?
    assert(compute.map_reduce(.Cpu, one, id, difference, seed: 10.0, policy: .FixedTree)? == 7.0)
    let three = compute.Tensor[f32].from_span([9.0, 2.0, 4.0])?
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
portable fn id(x: u8) -> u8 { x }
portable fn wrap(a: u8, b: u8) -> u8 { a.wrapping_add(b) }
fn sum(input: compute.Tensor[u8], policy: compute.ReducePolicy, seed: u8) -> u8 ! compute.Error {
    compute.map_reduce(.Cpu, input, id, wrap, seed, policy)?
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
portable fn keep(s: Sample) -> Sample { s }
portable fn add(a: Sample, b: Sample) -> Sample {
    Sample { x: a.x + b.x, y: a.y + b.y }
}
fn identity[T: Transfer + Copy](t: T) -> T ! compute.Error {
    let xs = compute.Tensor.from_span([t])?
    let mapped = compute.map_to_host(.Cpu, xs, own |x| x)?
    mapped[0]
}
fn check(samples: Span[Sample]) {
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
    portable fn scale(self, x: f32) -> f32 { x * self.gain }
}
portable fn total(x: f32) -> f32 {
    let gain = Padded { gain: 2.0, unused: 0 }
    var values = [0.0f32; 2]
    for i in 0..values.len() {
        values[i] = gain.scale(x)
    }
    Simd[f32, 4].splat(values[0]).reduce_sum()
}
fn main() { assert(total(2.0) == 16.0) }
"#,
    ));
}

#[test]
fn inspect_exports_portable_functions_and_trait_requirements() {
    let stdout = success(source(
        &["inspect", "main.vro", "--api"],
        r#"
pub trait Transform { portable fn apply(self, x: f32) -> f32 }
@derive(Copy)
pub struct Gain { factor: f32 }
impl Gain { pub portable fn scale(self, x: f32) -> f32 { x * self.factor } }
impl Transform for Gain { portable fn apply(self, x: f32) -> f32 { self.scale(x) } }
pub portable fn use_transform[T: Transform + Transfer](t: T, x: f32) -> f32 { t.apply(x) }
pub fn factory(factor: f32) -> opaque Transform + Copy + Transfer { Gain { factor } }
"#,
    ));
    let json: serde_json::Value = serde_json::from_slice(&stdout).unwrap();
    let declarations = json["declarations"].as_array().unwrap();
    let find = |name| declarations.iter().find(|d| d["name"] == name).unwrap();
    assert_eq!(find("use_transform")["portable"], true);
    assert_eq!(find("use_transform")["may_suspend"], false);
    assert_eq!(find("Gain.scale")["portable"], true);
    assert_eq!(find("Transform")["methods"][0]["portable"], true);
    assert_eq!(json["impls"][0]["method_effects"][0]["portable"], true);
    assert_eq!(find("factory")["return_markers"]["transfer"], true);
}
