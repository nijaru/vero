use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;
#[path = "support/gpu.rs"]
mod gpu;
use gpu::{gpu_command, gpu_required};
use vero::util::TempDir;

fn cli(dir: &Path, args: &[&str]) -> Output {
    gpu_command(env!("CARGO_BIN_EXE_vero"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn ok(output: Output) -> Vec<u8> {
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn fixture(text: &str) -> TempDir {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    fs::write(dir.path().join("main.vro"), text).unwrap();
    dir
}

#[test]
fn physics_table_verifies_a_discovered_gpu_on_hardware() {
    if !gpu_required() {
        return;
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let path = root.join("tests/specimens/physics-table/main.vro");
    let source = fs::read_to_string(&path).unwrap();
    let witness = source.replace(
        "if let Some(target) = compute.accelerator() {",
        "let Some(target) = compute.accelerator() else { trap() }\n    {\n        assert(match target { .Gpu(_) => true\n _ => false })",
    );
    assert_ne!(witness, source);
    let dir = fixture(&witness);
    ok(cli(dir.path(), &["run", path.to_str().unwrap()]));
    ok(cli(dir.path(), &["run", "main.vro"]));
}

const COMPUTE: &str = r#"
import std.compute
portable fn id(x: f32) -> f32 { return x }
portable fn add(a: f32, b: f32) -> f32 { return a + b }
portable fn sub(a: f32, b: f32) -> f32 { return a - b }
portable fn id32(x: u32) -> u32 { return x }
portable fn id64(x: u64) -> u64 { return x }
portable fn wrap32(a: u32, b: u32) -> u32 { return a.wrapping_add(b) }
portable fn wrap64(a: u64, b: u64) -> u64 { return a.wrapping_add(b) }
portable fn boundaries(x: f32) -> (u32, u32, u32, u32) {
    let tiny = f32.from_bits(1u32)
    return ((x + tiny).to_bits(), (x * 0.5f32).to_bits(),
        (x / 3.0f32).to_bits(), x.mul_add(0.5f32, tiny).to_bits())
}

fn fixed(target: compute.Target, values: [f32]) -> ! compute.Error {
    let input = compute.Tensor.from_span(values)?
    let actual = compute.map_reduce(target, input, id, add, seed: -0.0f32, policy: .FixedTree)?
    let cpu = compute.map_reduce(.Cpu, input, id, add, seed: -0.0f32, policy: .FixedTree)?
    assert(actual.to_bits() == cpu.to_bits())
    let difference = compute.map_reduce(target, input, id, sub, seed: 11.0f32, policy: .FixedTree)?
    let cpu_difference = compute.map_reduce(.Cpu, input, id, sub, seed: 11.0f32, policy: .FixedTree)?
    assert(difference.to_bits() == cpu_difference.to_bits())
}

fn verify(target: compute.Target) -> ! compute.Error {
    fixed(target, [0.0f32; 0])?
    fixed(target, [3.0f32])?
    fixed(target, [1.0e20f32, 1.0, -1.0e20, 1.0, 3.0])?
    let tiny = f32.from_bits(1u32)
    fixed(target, [tiny, tiny, -tiny])?
    var floats = [0.0f32; 8195]
    for i in 0..floats.len() {
        floats[i] = (i % 29 - 14).round_to.[f32]() * 0.25
    }
    fixed(target, floats)?
    let samples = compute.Tensor.from_span(floats)?
    let gain = 0.25f32
    let bias = 0.5f32
    let map = own |v: f32| v * gain + bias
    let transformed = compute.map_to_host(target, samples, map)?
    let reference = compute.map_to_host(.Cpu, samples, map)?
    assert(transformed.len() == floats.len())
    for i in 0..transformed.len() {
        assert(transformed[i].to_bits() == reference[i].to_bits())
    }
    let factor = f32.from_bits(0x3f800001u32)
    let scale = f32.from_bits(0x3f7ffffeu32)
    let t = compute.Tensor.from_span([factor, factor])?
    let affine = own |x: f32| x * scale - 1.0
    let rounded = compute.map_reduce(target, t, affine, add, seed: 0.0f32, policy: .FixedTree)?
    assert(rounded.to_bits() == 0u32)
    let boundaries_input = compute.Tensor.from_span([
        0.0f32, -0.0f32, tiny, -tiny, f32.from_bits(3u32), f32.from_bits(0x007fffffu32),
        f32.from_bits(0x00800000u32), f32.from_bits(0x00800001u32),
        f32.from_bits(0x7f7fffffu32), f32.from_bits(0x7f800000u32), 1.25f32,
    ])?
    let device_bits = compute.map_to_host(target, boundaries_input, boundaries)?
    let host_bits = compute.map_to_host(.Cpu, boundaries_input, boundaries)?
    for i in 0..device_bits.len() {
        let (a, b, c, d) = device_bits[i]
        let (e, f, g, h) = host_bits[i]
        assert(a == e and b == f and c == g and d == h)
    }
    let adjust = 4.0f32
    let reduce = own |a: f32, b: f32| a - b + adjust
    let mapped = own |v: f32| v * 2.0
    let gpu = compute.map_reduce(target, t, mapped, reduce, seed: 2.0f32, policy: .FixedTree)?
    let cpu = compute.map_reduce(.Cpu, t, mapped, reduce, seed: 2.0f32, policy: .FixedTree)?
    assert(gpu.to_bits() == cpu.to_bits())
    let empty = compute.Tensor.from_span([0.0f32; 0])?
    assert(compute.map_to_host(target, empty, id)?.len() == 0)

    let t32 = compute.Tensor.from_span([0xffffffffu32; 1027])?
    let t64 = compute.Tensor.from_span([0xffffffffffffffffu64; 1027])?
    let s32 = compute.map_reduce(target, t32, id32, wrap32, seed: 100u32, policy: .WrappingSum)?
    let s64 = compute.map_reduce(target, t64, id64, wrap64, seed: 100u64, policy: .WrappingSum)?
    assert(s32 == compute.map_reduce(.Cpu, t32, id32, wrap32, seed: 100u32, policy: .WrappingSum)?)
    assert(s64 == compute.map_reduce(.Cpu, t64, id64, wrap64, seed: 100u64, policy: .WrappingSum)?)
    assert(s32 == 0xfffffc61u32 and s64 == 0xfffffffffffffc61u64)

    var bytes = [0u8; 32771]
    var byte = 0u8
    for i in 0..bytes.len() {
        bytes[i] = byte
        byte = byte.wrapping_add(37)
    }
    let actual = compute.histogram_u8(target, bytes)?
    let cpu_bins = compute.histogram_u8(.Cpu, bytes)?
    let empty_bins = compute.histogram_u8(target, [0u8; 0])?
    for i in 0..256 {
        assert(actual[i] == cpu_bins[i] and empty_bins[i] == 0)
    }
}

fn main() -> ! compute.Error {
    let Some(target) = compute.accelerator() else { trap() }
    verify(target)?
}
"#;

#[test]
fn vulkan_tracks_ieee_f64_and_transfers_aggregate_arguments() {
    let dir = fixture(include_str!("fixtures/vulkan_checked.vro"));
    ok(cli(dir.path(), &["check", "main.vro"]));
    // Float64 is an optional hardware feature. Opt in on devices that have it.
    if std::env::var_os("VERO_TEST_VULKAN_F64").is_some() {
        ok(gpu_command(env!("CARGO_BIN_EXE_vero"))
            .env("VERO_GPU_BACKEND", "vulkan")
            .current_dir(dir.path())
            .args(["run", "main.vro"])
            .output()
            .unwrap());
    }
}

#[test]
fn nested_matches_simd_updates_and_boolean_ordering_on_device() {
    let dir = fixture(include_str!("fixtures/device_control.vro"));
    ok(cli(dir.path(), &["check", "main.vro"]));
    if gpu_required() {
        ok(cli(dir.path(), &["run", "main.vro"]));
    }
}

#[test]
fn simd_mask_queries_and_signed_wrapping_match_on_device() {
    let dir = fixture(include_str!("fixtures/simd_masks.vro"));
    ok(cli(dir.path(), &["check", "main.vro"]));
    if gpu_required() {
        ok(cli(dir.path(), &["run", "main.vro"]));
    }
}

#[test]
fn compute_matches_cpu_on_hardware() {
    if !gpu_required() {
        return;
    }
    let dir = fixture(COMPUTE);
    ok(cli(dir.path(), &["run", "main.vro"]));
}

const GENERIC: &str = r#"
import std.gpu
import std.compute.{DeviceSpan, DeviceMutSpan}

pub kernel[gpu] fn fill[T: Transfer + Copy](grid: gpu.Grid[1, 1], mut xs: DeviceMutSpan[T], value: T)
    requires grid.groups().0 > 0
{
    for mut x in grid.partition(mut xs) { x = value }
}

trait Scale {
    portable fn scaled(self, factor: Self) -> Self
}
impl Scale for f32 {
    portable fn scaled(self, factor: f32) -> f32 { return self * factor }
}
kernel[gpu] fn scale[T: Scale + Transfer + Copy](grid: gpu.Grid[1, 1], mut xs: DeviceMutSpan[T], factor: T) {
    for mut x in grid.partition(mut xs) { x = x.scaled(factor) }
}

pub kernel[gpu] fn tile_copy[T: Transfer + Copy, const S: int](
    grid: gpu.Grid[S, S], src: DeviceSpan[T], mut dst: DeviceMutSpan[T], pad: T,
)
    requires grid.groups().0 == 1 and grid.groups().1 == 1 and S > 0 and dst.len() >= S * S
{
    let block = grid.block()
    let tile = block.tabulate(|r, c| {
        let i = r * S + c
        return if i < src.len() { src[i] } else { pad }
    })
    let (x, y) = block.lane()
    let value = tile[y][x]
    block.sync()
    let i = y * S + x
    dst[i] = value
}

fn tile_case[const S: int](src: [u32], mut host: [u32]) -> ! gpu.Error {
    let device = gpu.open()?
    let input = device.upload(src)?
    var output = device.allocate_zeroed.[u32](host.len())?
    var dst = mut output.span()
    device.submit(tile_copy, gpu.tiled.[S, S]((1, 1)), input.span(), mut dst, 99u32)?.wait()?
    device.download_async(output.span(), mut host)?.wait()?
}

fn main() -> ! gpu.Error {
    let d = gpu.open()?
    var buffer = d.allocate_zeroed.[u64](5)?
    var xs = mut buffer.span()
    d.submit(fill.[u64], gpu.linear(2), mut xs, 42)?.wait()?
    var out = [0u64; 5]
    d.download_async(buffer.span(), mut out)?.wait()?
    for x in out { assert(x == 42) }
    var floats = d.upload([2.0f32, 3.5, 4.0])?
    var samples = mut floats.span()
    d.submit(scale, gpu.linear(2), mut samples, 2.0f32)?.wait()?
    var scaled = [0.0f32; 3]
    d.download_async(floats.span(), mut scaled)?.wait()?
    assert(scaled[0] == 4.0 and scaled[1] == 7.0 and scaled[2] == 8.0)
    var small = [0u32; 4]
    tile_case.[2]([1u32, 2, 3], mut small)?
    assert(small[0] == 1 and small[1] == 2 and small[2] == 3 and small[3] == 99)
    var large = [0u32; 9]
    tile_case.[3]([1u32, 2, 3, 4, 5, 6, 7, 8, 9], mut large)?
    assert(large[8] == 9)

    let input = d.upload([7u8, 8, 9, 10])?
    var output = d.allocate_zeroed.[u8](4)?
    var dst = mut output.span()
    match d.submit(tile_copy.[u8, 3], gpu.tiled.[3, 3]((1, 1)), input.span(), mut dst, 0) {
        Ok(ticket) => { (take ticket).wait()?; assert(false) }
        Err(e) => assert(e == .Admission)
    }
    d.submit(tile_copy.[u8, 2], gpu.tiled.[2, 2]((1, 1)), input.span(), mut dst, 0)?.wait()?
    var result = [0u8; 4]
    d.download_async(output.span(), mut result)?.wait()?
    assert(result[3] == 10)
}
"#;

#[test]
fn generic_kernel_specializations_and_api() {
    let dir = fixture(GENERIC);
    ok(cli(dir.path(), &["check", "main.vro"]));
    let api: Value =
        serde_json::from_slice(&ok(cli(dir.path(), &["inspect", "main.vro", "--api"]))).unwrap();
    let api = api.to_string();
    assert!(
        api.contains("tile_copy[T: Transfer + Copy, const S: int]"),
        "{api}"
    );
    assert!(api.contains("\"shape\":[\"S\",\"S\"]"), "{api}");
    assert!(api.contains("\"kind\":\"const_param\""), "{api}");
    assert!(api.contains("\"bounds\":[\"Transfer\",\"Copy\"]"), "{api}");
    assert!(api.contains("\"const_type\":\"int\""), "{api}");
    if gpu_required() {
        ok(cli(dir.path(), &["run", "main.vro"]));
    }
}

#[test]
fn generic_kernel_proofs_reject_unused_invalid_definitions() {
    let definitions = GENERIC.split("fn tile_case").next().unwrap();
    let unchecked = definitions
        .replace("import std.gpu", "import std.gpu\nimport std.simd.SimdLane")
        .replace("T: Transfer + Copy", "T: Transfer + SimdLane")
        .replace("x = value", "x = value + value");
    let dir = fixture(&unchecked);
    let result = cli(dir.path(), &["check", "main.vro"]);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(
        !result.status.success() && stderr.contains("arithmetic trap"),
        "{stderr}"
    );
    for (old, new, needle) in [
        ("T: Transfer + Copy", "T: Copy", "Transfer"),
        ("T: Transfer + Copy", "T: Transfer", "move"),
        ("dst[i] = value", "dst[0] = value", "disjointness proof"),
        (
            "    block.sync()",
            "    if x == 0 { return }\n    block.sync()",
            "workgroup-uniform participation",
        ),
        (" and dst.len() >= S * S", "", "bounds proof"),
    ] {
        let dir = fixture(&definitions.replace(old, new));
        let result = cli(
            dir.path(),
            &["check", "main.vro", "--message-format", "json"],
        );
        assert!(!result.status.success(), "accepted {old:?} -> {new:?}");
        let detail: Value = serde_json::from_slice(&result.stderr).unwrap();
        assert_eq!(detail["class"], "invalid_source");
        let message = detail["message"].as_str().unwrap();
        assert!(message.contains(needle), "wanted {needle:?}: {detail}");
    }
}
