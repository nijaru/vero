use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;
#[path = "support/gpu.rs"]
mod gpu;
use gpu::{gpu_command, gpu_required};
use vero::util::TempDir;

#[test]
fn gpu_pack_calls_and_unsafe_comptime_operands_are_rejected() {
    for (tail, call) in [
        ("", "visit()"),
        (", n: int", "visit(n: 0)"),
        ("", "visit(1, 2)"),
    ] {
        let src = format!(
            "import std.gpu\nfn visit[...T: Display](xs: ...T{tail}) {{}}\nkernel[gpu] fn bad(grid: gpu.Grid[1, 1]) {{ {call} }}\nfn main() {{}}\n"
        );
        Fixture::new(&src, "").reject("main.vro", call, "variadic packs");
    }
    for decl in [
        "pure fn bad() { comptime if unsafe { true } {} }",
        "portable fn bad() { comptime for i in 0..(unsafe { 2 }) {} }",
        "kernel[gpu] fn bad(grid: gpu.Grid[1, 1]) { comptime for i in (unsafe { 0 })..2 {} }",
    ] {
        Fixture::new(&format!("import std.gpu\n{decl}\nfn main() {{}}\n"), "")
            .reject("main.vro", "unsafe", "unsafe");
    }
}

const MAIN: &str = include_str!("specimens/gpu-transpose/main.vro");
const KERNELS: &str = include_str!("specimens/gpu-transpose/kernels/lib.vro");
const MANIFEST: &str = include_str!("specimens/gpu-transpose/vero.toml");
struct Fixture(TempDir);
impl Fixture {
    fn new(main: &str, kernels: &str) -> Self {
        let this = Self(TempDir::new(&std::env::temp_dir()).unwrap());
        this.write("vero.toml", MANIFEST);
        this.write("main.vro", main);
        this.write("kernels/lib.vro", kernels);
        this
    }
    fn write(&self, path: &str, text: &str) {
        let path = self.0.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    fn cli(&self, args: &[&str]) -> Output {
        cli(self.0.path(), args)
    }
    fn reject(&self, file: &str, site: &str, needle: &str) {
        let output = self.cli(&["check", "--message-format", "json"]);
        assert!(!output.status.success(), "accepted {file}: {site}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        let path = self.0.path().join(file).canonicalize().unwrap();
        let source = fs::read_to_string(&path).unwrap();
        assert!(
            stderr
                .lines()
                .map(|line| serde_json::from_str::<Value>(line).unwrap())
                .any(|d| {
                    let line = d["primary"]["line"].as_u64().unwrap_or(0);
                    d["class"] == "invalid_source"
                        && d["primary"]["file"].as_str() == path.to_str()
                        && line != 0
                        && source
                            .lines()
                            .nth(line as usize - 1)
                            .unwrap_or("")
                            .contains(site)
                        && d["message"].as_str().is_some_and(|m| m.contains(needle))
                }),
            "expected {needle:?} on {file}: {site}\n{stderr}"
        );
    }
}

fn cli(dir: &Path, args: &[&str]) -> Output {
    gpu_command(env!("CARGO_BIN_EXE_vero"))
        .current_dir(dir)
        .env("VERO_METAL_DIAGNOSTICS", "1")
        .args(args)
        .output()
        .unwrap()
}

fn ok(output: Output) -> Vec<u8> {
    assert!(
        output.status.success(),
        "{output:?}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn refused(output: Output, expected: &str) {
    assert!(!output.status.success(), "unexpected success: {output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(expected),
        "expected {expected:?} in {stderr}"
    );
}

#[test]
fn tile_row_join_preserves_lane_offsets() {
    let fixture = Fixture::new(include_str!("support/gpu_row_join.vro"), "");
    ok(fixture.cli(&[if gpu_required() { "run" } else { "check" }]));
}

#[test]
fn unchanged_specimen_qualifies_and_exports_admission() {
    let dir = TempDir::new(&std::env::temp_dir()).unwrap();
    let specimen = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/specimens/gpu-transpose");
    let manifest = specimen.join("vero.toml");
    let manifest = manifest.to_str().unwrap();
    ok(cli(dir.path(), &["check", "--manifest", manifest]));
    let kernels = specimen.join("kernels");
    let text = ok(cli(
        dir.path(),
        &[
            "inspect",
            "--manifest",
            manifest,
            kernels.to_str().unwrap(),
            "--api",
        ],
    ));
    let api: Value = serde_json::from_slice(&text).unwrap();
    let rendered = api.to_string();
    assert!(rendered.contains("kernel[gpu] fn transpose"), "{api}");
    assert!(rendered.contains("\"shape\":[2,2]"), "{api}");
    assert!(
        rendered.contains("\"requires\":{\"kind\":\"binary\""),
        "{api}"
    );
    if gpu_required() {
        // The original program asserts every cell, including [1, 36, 121]
        // and [25, 100, 225]. Run it both directly and as its built artifact.
        ok(cli(dir.path(), &["run", "--manifest", manifest]));
        ok(cli(
            dir.path(),
            &["build", "--manifest", manifest, "-o", "transpose"],
        ));
        ok(gpu_command(dir.path().join("transpose")).output().unwrap());
    }
}

#[cfg(target_os = "linux")]
#[test]
fn cuda_readback_retires_before_releasing_storage_on_driver_error() {
    use std::os::unix::process::ExitStatusExt;
    use std::process::Command;

    let f = Fixture::new(
        r#"import std.gpu
fn main() -> ! gpu.Error {
    let d = gpu.open()?
    let data = d.allocate_zeroed.[u8](1)?
    var host = [7u8]
    let ticket = d.download_async(data.span(), mut host)?
    let Err(e) = (take ticket).wait() else { assert(false); return }
    assert(e == .Execution and host[0] == 7)
    {
        let discarded = d.download_async(data.span(), mut host)?
        drop(take discarded)
    }
    assert(host[0] == 7)
    d.download_async(data.span(), mut host)?.wait()?
    assert(host[0] == 42)
}
"#,
        "",
    );
    ok(f.cli(&["build", "-o", "readback"]));
    let root = f.0.path();
    let clang = std::env::var_os("LLVM_BIN_DIR").map_or_else(
        || PathBuf::from("clang"),
        |dir| PathBuf::from(dir).join("clang"),
    );
    ok(Command::new(clang)
        .current_dir(root)
        .args(["-shared", "-fPIC", "-o", "libcuda.so.1"])
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cuda_readback.c"))
        .output()
        .unwrap());
    fs::hard_link(root.join("libcuda.so.1"), root.join("libnvrtc.so.13")).unwrap();
    let run = |fault: &str| {
        Command::new(root.join("readback"))
            .current_dir(root)
            .env("LD_LIBRARY_PATH", root)
            .env("VERO_GPU_BACKEND", "cuda")
            .env("VERO_TEST_CUDA_FAULT", fault)
            .output()
            .unwrap()
    };
    for fault in ["enter", "sync"] {
        assert_eq!(ok(run(fault)), b"retired\nretired\nretired\n");
    }
    let out = run("always");
    assert_eq!(out.status.signal(), Some(6), "{out:?}"); // SIGABRT, not early release
}

#[test]
fn deferred_gpu_readbacks_complete_on_return_and_accessor_exit() {
    let f = Fixture::new(include_str!("fixtures/deferred_gpu.vro"), "");
    ok(f.cli(&["run"]));
}

#[test]
fn readback_loans_survive_ticket_discard_until_lexical_retirement() {
    let main = MAIN.replace("    host[0] = 0.0\n", "");
    let fixture = Fixture::new(&main, KERNELS);
    for early in [
        "    host[0] = 0.0\n    (take downloaded).wait()?",
        "    drop(take downloaded)\n    host[0] = 0.0",
        "    host[0] = 0.0",
    ] {
        fixture.write(
            "main.vro",
            &main.replace("    (take downloaded).wait()?", early),
        );
        fixture.reject(
            "main.vro",
            "host[0] = 0.0",
            "GPU loan protected through completion",
        );
    }
    let early = MAIN.replace(
        "    (take squared).wait()?",
        "    drop(take squared)\n    let _ = mut source.span()",
    );
    fixture.write("main.vro", &early);
    fixture.reject(
        "main.vro",
        "let _ = mut source.span()",
        "GPU loan protected through completion",
    );

    let discard = main.replace(
        "    let downloaded = device.download_async(output.span(), mut host)?\n    (take downloaded).wait()?",
        "    {\n        let downloaded = device.download_async(output.span(), mut host)?\n        drop(take downloaded)\n    }",
    );
    for retired in [
        discard.clone(),
        discard.replace("        drop(take downloaded)\n", ""),
    ] {
        fixture.write("main.vro", &retired);
        ok(fixture.cli(&["check"]));
        if gpu_required() {
            ok(fixture.cli(&["run"]));
        }
    }
    let escaped = main.replace(
        "    let downloaded = device.download_async(output.span(), mut host)?\n    (take downloaded).wait()?",
        "    let downloaded = { device.download_async(output.span(), mut host)? }\n    (take downloaded).wait()?",
    );
    fixture.write("main.vro", &escaped);
    fixture.reject(
        "main.vro",
        "let downloaded = {",
        "cannot outlive its lexical admission scope",
    );
}

#[test]
fn shape_disjointness_sparse_coverage_and_admission_are_independent() {
    let fixture = Fixture::new(MAIN, KERNELS);
    let wrong = MAIN.replace("gpu.tiled.[2, 2](groups)", "gpu.tiled.[3, 3](groups)");
    fixture.write("main.vro", &wrong);
    fixture.reject(
        "main.vro",
        "gpu.tiled.[3, 3](groups)",
        "expected Launch[2, 2], found Launch[3, 3]",
    );
    fixture.write(
        "kernels/lib.vro",
        &KERNELS.replace("gpu.Grid[2, 2]", "gpu.Grid[3, 3]"),
    );
    fixture.reject(
        "kernels/lib.vro",
        "dst[index] = value",
        "GPU disjointness proof failed",
    );

    let bad = MAIN.replace("gpu.tiled.[2, 2](groups)", "gpu.tiled.[2, 2]((2, 2))");
    fixture.write("main.vro", &bad);
    fixture.write("kernels/lib.vro", KERNELS);
    ok(fixture.cli(&["check"]));
    if gpu_required() {
        refused(fixture.cli(&["run"]), "Admission");
    }

    fixture.write("main.vro", MAIN);
    fixture.write(
        "kernels/lib.vro",
        &KERNELS.replace("index < dst.len()", "index < dst.len() and index != 0"),
    );
    ok(fixture.cli(&["check"]));
    if gpu_required() {
        refused(fixture.cli(&["run"]), "assertion failed");
        let sparse = MAIN.replace(
            "    check(host)",
            "    assert(host[0] == 0.0)\n    host[0] = 1.0\n    check(host)",
        );
        fixture.write("main.vro", &sparse);
        ok(fixture.cli(&["run"]));
    }
}

#[test]
fn collectives_require_uniform_participation_across_calls() {
    let fixture = Fixture::new(MAIN, KERNELS);
    for site in ["let tile = block.tabulate", "block.sync()"] {
        fixture.write(
            "kernels/lib.vro",
            &KERNELS.replace(
                &format!("    {site}"),
                &format!("    if lx == 0 {{ return }}\n    {site}"),
            ),
        );
        fixture.reject("kernels/lib.vro", site, "workgroup-uniform participation");
    }
    fixture.write(
        "helpers/lib.vro",
        "import std.gpu\npub fn barrier(block: gpu.Block[2, 2]) { block.sync() }\n",
    );
    let imported = format!(
        "import ..helpers.barrier\n{}",
        KERNELS.replace("block.sync()", "barrier(block)")
    );
    fixture.write(
        "kernels/lib.vro",
        &imported.replace(
            "    barrier(block)",
            "    if lx == 0 { return }\n    barrier(block)",
        ),
    );
    fixture.reject(
        "helpers/lib.vro",
        "block.sync()",
        "workgroup-uniform participation",
    );
    let output = fixture.cli(&["check", "--message-format", "json"]);
    let diagnostic: Value = serde_json::from_slice(&output.stderr).unwrap();
    let branch = &diagnostic["related"][0];
    let caller = fixture
        .0
        .path()
        .join("kernels/lib.vro")
        .canonicalize()
        .unwrap();
    assert_eq!(branch["file"].as_str(), caller.to_str());
    let source = fs::read_to_string(caller).unwrap();
    assert_eq!(branch["byte_start"], source.find("if lx == 0").unwrap());
    let reconverged = imported.replace(
        "    barrier(block)",
        "    if lx == 0 { let _ = tile[lx][ly] }\n    barrier(block)",
    );
    fixture.write("kernels/lib.vro", &reconverged);
    ok(fixture.cli(&["check"]));
    if gpu_required() {
        ok(fixture.cli(&["run"]));
    }

    let tabulation = KERNELS
        .split_once("    let tile = ")
        .unwrap()
        .1
        .split_once("\n\n    #")
        .unwrap()
        .0;
    let helper = format!(
        "import std.gpu\nimport std.compute.{{DeviceSpan, Tile}}\npub fn tile_cells(block: gpu.Block[2, 2], src: DeviceSpan[f32], bx: int, by: int, width: int, height: int, side: int) -> Tile[f32, 2, 2] from block {{\n    return {tabulation}\n}}\n"
    );
    fixture.write("helpers/lib.vro", &helper);
    let crossed = format!(
        "import ..helpers.tile_cells\n{}",
        KERNELS.replace(
            tabulation,
            "tile_cells(block, src, bx, by, width, height, side)"
        )
    );
    fixture.write("kernels/lib.vro", &crossed);
    ok(fixture.cli(&["check"]));
    if gpu_required() {
        ok(fixture.cli(&["run"]));
    }
    fixture.write(
        "kernels/lib.vro",
        &crossed.replace(
            "    let tile =",
            "    if lx == 0 { return }\n    let tile =",
        ),
    );
    fixture.reject(
        "helpers/lib.vro",
        "block.tabulate",
        "workgroup-uniform participation",
    );

    fixture.write(
        "kernels/lib.vro",
        &KERNELS.replace("    block.sync()", "    let _ = 1 / lx\n    block.sync()"),
    );
    fixture.reject(
        "kernels/lib.vro",
        "1 / lx",
        "individual-lane arithmetic trap",
    );
    fixture.write(
        "kernels/lib.vro",
        &KERNELS.replace("tile[lx][ly]", "tile[0][ly]"),
    );
    fixture.reject("kernels/lib.vro", "tile[0][ly]", "expected Index");
}

#[test]
fn cross_lane_reads_race_even_through_an_imported_helper() {
    const RACE: &str = r#"
import std.gpu
import std.compute.DeviceMutSpan
kernel[gpu] fn swap(grid: gpu.Grid[1, 2], mut xs: DeviceMutSpan[f32])
    requires grid.groups().0 == 1 and grid.groups().1 == 1 and xs.len() >= 2
{
    let (i, _) = grid.block().lane()
    xs[i] = xs[1 - i]
}
"#;
    let f = Fixture::new(RACE, "");
    f.reject("main.vro", "xs[i] =", "unordered cross-lane");
    f.write("kernels/lib.vro", "import std.compute.DeviceMutSpan\npub portable fn load_cell(xs: DeviceMutSpan[f32], i: int) -> f32 { return xs[i] }\n");
    f.write(
        "main.vro",
        &format!(
            "import .kernels.load_cell\n{}",
            RACE.replace("xs[1 - i]", "load_cell(xs, 1 - i)")
        ),
    );
    f.reject("main.vro", "xs[i] =", "unordered cross-lane");
}

#[test]
fn device_views_are_not_host_addressable_and_zeroable_is_nominal() {
    let f = Fixture::new(
        r#"
import std.gpu
import std.compute.DeviceSpan
fn bad(xs: DeviceSpan[f32]) -> f32 { return xs[0] }
"#,
        "",
    );
    f.reject("main.vro", "xs[0]", "Host cannot address Device");
    f.write(
        "main.vro",
        r#"
import std.gpu
import .kernels.Cell
fn main() -> ! gpu.Error {
    let d = gpu.Device.open()?
    let output = d.allocate_zeroed.[Cell](1)?
    assert(output.len() == 1)
}
"#,
    );
    f.write("kernels/lib.vro", "pub struct Cell { v: u32 }\n");
    f.reject(
        "main.vro",
        "allocate_zeroed.[Cell]",
        "does not implement Zeroable",
    );
    f.write(
        "kernels/lib.vro",
        "@derive(Zeroable)\npub struct Cell { v: u32 }\n",
    );
    ok(f.cli(&["check"]));
    if gpu_required() {
        ok(f.cli(&["run"]));
    }
}

#[test]
fn refuses_before_launch_or_transfer_and_accepts_empty_partition() {
    let f = Fixture::new(
        r#"
import std.gpu
import std.compute.DeviceMutSpan

kernel[gpu] fn reject_overflow(grid: gpu.Grid[1, 1], mut xs: DeviceMutSpan[u8])
    requires grid.groups().0 * 9223372036854775807 + 1 > 0
{
    for mut x in grid.partition(mut xs) { x = x.wrapping_add(1) }
}

kernel[gpu] fn bump(grid: gpu.Grid[1, 1], mut xs: DeviceMutSpan[u8]) {
    for mut x in grid.partition(mut xs) {
        for step in 0..2 { x = x.wrapping_add(1) }
    }
}

fn main() -> ! gpu.Error {
    let d = gpu.open()?
    let other = gpu.open()?
    var data = d.allocate_filled.[u8](3, value: 9)?
    var empty = d.allocate_zeroed.[u8](0)?
    var xs = mut data.span()
    match d.submit(reject_overflow, gpu.linear(1), mut xs) {
        Ok(h) => { (take h).wait()?; assert(false) }
        Err(e) => assert(e == .Admission)
    }
    match d.submit(bump, gpu.linear(0), mut xs) {
        Ok(h) => { (take h).wait()?; assert(false) }
        Err(e) => assert(e == .Admission)
    }
    var none = mut empty.span()
    d.submit(bump, gpu.linear(0), mut none)?.wait()?
    d.submit(bump, gpu.linear(5), mut xs)?.wait()?
    var short = [4u8; 2]
    match d.download_async(data.span(), mut short) {
        Ok(h) => { (take h).wait()?; assert(false) }
        Err(e) => { assert(e == .Admission); short[0] = 7 }
    }
    assert(short[0] == 7 and short[1] == 4)
    var host = [0u8; 3]
    match other.download_async(data.span(), mut host) {
        Ok(h) => { (take h).wait()?; assert(false) }
        Err(e) => assert(e == .Admission)
    }
    d.download_async(data.span(), mut host)?.wait()?
    assert(host[0] == 11 and host[1] == 11 and host[2] == 11)
}
"#,
        "",
    );
    ok(f.cli(&["check"]));
    if gpu_required() {
        ok(f.cli(&["run"]));
    }
}

#[test]
fn direct_kernel_proves_each_portable_comptime_iteration() {
    let helper = r#"pub portable fn adjust[const N: int](x: f32) -> f32 {
    var y = x
    comptime for i in 1..N {
        if i == 2 { y *= 2.0 } else { y += 1.0 }
    }
    comptime for _ in 0..0 { y = 0.0 }
    return y
}
"#;
    let f = Fixture::new(
        r#"import std.gpu
import std.compute.DeviceMutSpan
import .kernels.adjust

kernel[gpu] fn apply(grid: gpu.Grid[1, 1], mut xs: DeviceMutSpan[f32]) {
    for mut x in grid.partition(mut xs) { x = adjust.[4](x) }
}
fn main() -> ! gpu.Error {
    let d = gpu.open()?
    var data = d.upload.[f32]([3.0])?
    var xs = mut data.span()
    d.submit(apply, gpu.linear(1), mut xs)?.wait()?
    var host = [0.0f32]
    d.download_async(data.span(), mut host)?.wait()?
    assert(host[0] == adjust.[4](3.0))
    print(host[0]) catch _ => trap()
}
"#,
        helper,
    );
    ok(f.cli(&["check"]));
    if gpu_required() {
        let run = || {
            let output = f.cli(&["run"]);
            let value = String::from_utf8_lossy(&output.stdout)
                .trim()
                .parse::<f32>();
            ok(output);
            value.unwrap()
        };
        assert_eq!(run(), 9.0);
        f.write("kernels/lib.vro", &helper.replace("y *= 2.0", "y *= 3.0"));
        assert_eq!(run(), 13.0);
    }
    f.write(
        "kernels/lib.vro",
        &helper.replace("if i == 2", "let _ = 1 / (i - 2)\n        if i == 2"),
    );
    f.reject(
        "kernels/lib.vro",
        "1 / (i - 2)",
        "individual-lane arithmetic trap",
    );
}

#[test]
fn checked_lane_bounds_survive_extraction_and_device_lowering() {
    let helpers = r#"import std.simd.Simd

pub portable fn scale[const N: int](x: Simd[u32, N]) -> Simd[u8, N] {
    let a = (x >> 16) & 255
    let b = x & 255
    let pair = a * 3 + b
    return ((pair + 2) / 4).exact.[u8]().or_trap()
}
"#;
    let main = r#"import std.compute.{DeviceSpan, DeviceMutSpan}
import std.gpu
import std.simd.Simd
import .kernels.scale

kernel[gpu] fn sample(grid: gpu.Grid[1, 4], src: DeviceSpan[u32], mut dst: DeviceMutSpan[u8])
    requires grid.groups().0 == 1 and grid.groups().1 == 1 and src.len() == 4 and dst.len() == 4
{
    let (i, _) = grid.block().lane()
    let pixel = src[i]
    let narrow = scale.[1](pixel)
    let lanes = scale(Simd.[u32, 4].splat(pixel))
    let total = narrow.widen.[u32]() + lanes.reduce_max().widen.[u32]()
    dst[i] = (total / 2).exact.[u8]().or_trap()
}

fn main() -> ! gpu.Error {
    let input = [0xffffffffu32, 0xff000000u32, 0x00ff0000u32, 0x000000ffu32]
    let d = gpu.open()?
    var a = d.upload.[u32](input)?
    var b = d.allocate_zeroed.[u8](4)?
    var dst = mut b.span()
    d.submit(sample, gpu.tiled.[1, 4]((1, 1)), a.span(), mut dst)?.wait()?
    var output = [0u8; 4]
    d.download_async(b.span(), mut output)?.wait()?
    let cpu = scale(Simd.from(input)).to_array()
    let expected = [255u8, 0, 191, 64]
    for i in 0..4 {
        assert(cpu[i] == expected[i] and output[i] == expected[i])
    }
}
"#;
    let f = Fixture::new(main, helpers);
    ok(f.cli(&["check"]));
    if gpu_required() {
        for opt in ["0", "2"] {
            ok(f.cli(&["run", "--opt", opt]));
        }
    }
    for (from, to, site, reason) in [
        (">> 16", ">> 32", "x >> 32", "below 32"),
        ("x & 255", "x", "a * 3 + b", "u32 addition"),
        ("* 3", "* 16843009", "a * 16843009 + b", "u32 addition"),
        ("* 3", "* 4", ".exact.[u8]", "0..=319"),
        ("/ 4", "/ x", "(pair + 2) / x", "divisor"),
    ] {
        f.write("kernels/lib.vro", &helpers.replace(from, to));
        let cached = f.cli(&["check", "--message-format", "json"]);
        let fresh = f.cli(&["check", "--message-format", "json", "--no-cache"]);
        assert_eq!(cached.stderr, fresh.stderr);
        f.reject("kernels/lib.vro", site, reason);
        f.write("kernels/lib.vro", helpers);
        ok(f.cli(&["check"]));
    }
}

#[test]
fn gpu_scalar_safety_depends_on_the_entire_operand_range() {
    let source = r#"
import std.gpu
import std.compute.DeviceMutSpan
kernel[gpu] fn change(grid: gpu.Grid[1, 4], mut data: DeviceMutSpan[int])
    requires grid.groups().0 == 1 and grid.groups().1 == 1 and data.len() == 4
{
    let (x, _) = grid.block().lane()
    let v = data[x]
    data[x] = (v / (x + 1)) >> x
}
fn main() -> ! gpu.Error {
    let d = gpu.open()?
    var data = d.upload.[int]([-13, -13, -13, -13])?
    var xs = mut data.span()
    d.submit(change, gpu.tiled.[1, 4]((1, 1)), mut xs)?.wait()?
    var result = [0; 4]
    d.download_async(data.span(), mut result)?.wait()?
    assert(result[0] == -13 and result[1] == -3 and result[2] == -1 and result[3] == -1)
}
"#;
    let f = Fixture::new(source, "");
    ok(f.cli(&["check"]));
    if gpu_required() {
        ok(f.cli(&["run"]));
    }
    for expr in ["v / x", "v / -1", "v % x", "v >> (x - 1)", "v << 1"] {
        f.write("main.vro", &source.replace("(v / (x + 1)) >> x", expr));
        f.reject("main.vro", expr, "arithmetic trap");
    }
}

#[test]
fn partial_tiles_keep_coordinate_bounds_and_check_scalar_divisors() {
    let source = r#"
import std.gpu
import std.compute.{DeviceSpan, DeviceMutSpan}

kernel[gpu] fn sample(grid: gpu.Grid[2, 2], src: DeviceSpan[u32], mut dst: DeviceMutSpan[u32])
    requires src.len() == 15 and dst.len() == 15
{
    let (bx, by) = grid.block().index()
    let (lx, ly) = grid.block().lane()
    let x = bx * 2 + lx
    let y = by * 2 + ly
    if x >= 5 or y >= 3 { return }
    let i = y * 5 + x
    var n = src[i] / 8
    if y > 0 and y < 2 {
        n = (src[i + 5] >> 3) + src[i - 5] % 8
    }
    dst[i] = n
}
fn main() -> ! gpu.Error {
    let d = gpu.open()?
    var a = d.allocate_filled.[u32](15, 4294967295u32)?
    var b = d.allocate_zeroed.[u32](15)?
    var dst = mut b.span()
    d.submit(sample, gpu.tiled.[2, 2]((3, 2)), a.span(), mut dst)?.wait()?
    var result = [0u32; 15]
    d.download_async(b.span(), mut result)?.wait()?
    for i in 0..15 {
        let expected = if i >= 5 and i < 10 { 536870918u32 } else { 536870911u32 }
        assert(result[i] == expected)
    }
}
"#;
    let f = Fixture::new(source, "");
    ok(f.cli(&["check"]));
    if gpu_required() {
        ok(f.cli(&["run"]));
    }
    // An excess column also aliases the next row's first destination.
    f.write("main.vro", &source.replace("x >= 5", "x > 5"));
    f.reject("main.vro", "dst[i]", "disjointness proof failed");
    for (from, to, site) in [
        ("y >= 3", "y > 3", "src[i]"),
        ("y < 2", "y <= 2", "src[i + 5]"),
        ("y > 0", "y >= 0", "src[i - 5]"),
        ("src.len() == 15", "src.len() == 14", "src[i]"),
    ] {
        f.write("main.vro", &source.replace(from, to));
        f.reject("main.vro", site, "bounds proof failed");
    }
    for (from, to) in [
        ("/ 8", "/ 0"),
        ("% 8", "% 0"),
        (">> 3", ">> 32"),
        ("/ 8", "+ 1"),
    ] {
        f.write("main.vro", &source.replace(from, to));
        f.reject("main.vro", to, "arithmetic trap");
    }
}

#[test]
fn scalar_masked_device_io_proves_only_active_accesses() {
    let source = r#"
import std.gpu
import std.compute.{DeviceSpan, DeviceMutSpan}
import std.simd.Mask

kernel[gpu] fn copy_one(grid: gpu.Grid[1, 1], src: DeviceSpan[f32], mut dst: DeviceMutSpan[f32])
    requires grid.groups().1 == 1
{
    let (i, _) = grid.block().index()
    let value = src.masked_load.[1](i, i < src.len(), -1.0f32)
    let active = Mask.from([i < dst.len()])
    dst.masked_store.[1](i, active, value)
}

fn main() -> ! gpu.Error {
    let d = gpu.open()?
    var input = d.upload.[f32]([7.0, 8.0])?
    var output = d.allocate_zeroed.[f32](3)?
    var dst = mut output.span()
    d.submit(copy_one, gpu.linear(4), input.span(), mut dst)?.wait()?
    var host = [0.0f32; 3]
    d.download_async(output.span(), mut host)?.wait()?
    assert(host[0] == 7.0 and host[1] == 8.0 and host[2] == -1.0)
}
"#;
    let f = Fixture::new(source, "");
    ok(f.cli(&["check"]));
    if gpu_required() {
        ok(f.cli(&["run"]));
    }
    for (guard, site) in [
        ("i < src.len()", "masked_load"),
        ("i < dst.len()", "masked_store"),
    ] {
        f.write("main.vro", &source.replace(guard, "true"));
        f.reject("main.vro", site, "bounds proof failed");
    }
}

#[test]
fn masked_device_io_and_partition_tails_execute_natively() {
    let f = Fixture::new(
        r#"
import std.gpu
import std.compute.{DeviceSpan, DeviceMutSpan}
import std.simd.{Simd, Mask}

kernel[gpu] fn copy_masked(grid: gpu.Grid[1, 1], src: DeviceSpan[f32], mut dst: DeviceMutSpan[f32])
    requires grid.groups().1 == 1
{
    let (bx, _) = grid.block().index()
    let base = bx * 4
    let mask = Mask.[4].from([
        base < src.len() and base < dst.len(),
        false,
        base + 2 < src.len() and base + 2 < dst.len(),
        false,
    ])
    let value = src.masked_load.[4](base, mask, Simd.[f32, 4].splat(0.0))
    dst.masked_store.[4](base, mask, value * Simd.[f32, 4].splat(2.0))
}

kernel[gpu] fn square(grid: gpu.Grid[1, 2], mut xs: DeviceMutSpan[f32]) {
    for mut x in grid.partition(mut xs) { x = x * x }
}

fn main() -> ! gpu.Error {
    let d = gpu.open()?
    var input = d.upload.[f32]([1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0])?
    var output = d.allocate_filled.[f32](7, -1.0)?
    var xs = mut input.span()
    assert(xs.len() == 7)
    assert(xs.span().len() == 7)
    # More elements than lanes: the final cyclic visits must not be omitted.
    d.submit(square, gpu.tiled.[1, 2]((3, 1)), mut xs)?.wait()?
    var dst = mut output.span()
    d.submit(copy_masked, gpu.linear(2), input.span(), mut dst)?.wait()?
    var host = [0.0f32; 7]
    d.download_async(output.span(), mut host)?.wait()?
    assert(host[0] == 2.0 and host[1] == -1.0 and host[2] == 18.0 and host[3] == -1.0)
    assert(host[4] == 50.0 and host[5] == -1.0 and host[6] == 98.0)
}
"#,
        "",
    );
    ok(f.cli(&["check"]));
    if gpu_required() {
        ok(f.cli(&["run"]));
    }
}

#[test]
fn ticket_carriers_and_same_site_retirement_are_discriminating() {
    // A live ticket protects its host buffer no matter which supported
    // carrier holds it (local, tuple element, view-struct field, array
    // element); waiting through the carrier releases protection. A
    // same-site overwrite orphans the earlier job: waiting the latest
    // ticket releases only its buffer. Loop-carried tickets are confined
    // to their admission scope; per-iteration admit+wait runs.
    fn gpu_main(body: &str, extra: &str) -> String {
        format!(
            "import std.gpu\nimport .kernels.{{width, height}}\n\nconst cells: int = width * height\n{extra}\nfn main() -> ! gpu.Error {{\n    let device = gpu.open()?\n    var output = device.allocate_zeroed.[f32](cells)?\n    var host: Array[f32, cells] = [0.0; cells]\n    var host2: Array[f32, cells] = [0.0; cells]\n{body}}}\n"
        )
    }
    const VIEW: &str = "\nview struct Holder2 {\n    ticket: gpu.Completion[void],\n}\n";
    const OWNING: &str = "\nstruct OwnHolder {\n    ticket: gpu.Completion[void],\n}\n";

    let cases: Vec<(String, bool, &str, &str)> = vec![
        // (main, valid, reject site, needle)
        (
            gpu_main(
                "    var downloaded = device.download_async(output.span(), mut host)?\n    var pair = (downloaded, 0)\n    host[0] = 1.0\n",
                "",
            ),
            false,
            "host[0] = 1.0",
            "GPU loan protected through completion",
        ),
        (
            gpu_main(
                "    var downloaded = device.download_async(output.span(), mut host)?\n    var pair = (downloaded, 0)\n    (take pair.0).wait()?\n    host[0] = 1.0\n",
                "",
            ),
            true,
            "",
            "",
        ),
        (
            gpu_main(
                "    var downloaded = device.download_async(output.span(), mut host)?\n    var holder = Holder2 { ticket: downloaded }\n    host[0] = 1.0\n",
                VIEW,
            ),
            false,
            "host[0] = 1.0",
            "GPU loan protected through completion",
        ),
        (
            gpu_main(
                "    var downloaded = device.download_async(output.span(), mut host)?\n    var holder = Holder2 { ticket: downloaded }\n    (take holder.ticket).wait()?\n    host[0] = 1.0\n",
                VIEW,
            ),
            true,
            "",
            "",
        ),
        (
            gpu_main(
                "    var downloaded = device.download_async(output.span(), mut host)?\n    var box: Array[gpu.Completion[void], 1] = [downloaded]\n    host[0] = 1.0\n",
                "",
            ),
            false,
            "host[0] = 1.0",
            "GPU loan protected through completion",
        ),
        (
            gpu_main(
                "    var downloaded = device.download_async(output.span(), mut host)?\n    var holder = OwnHolder { ticket: downloaded }\n    (take holder.ticket).wait()?\n    host[0] = 1.0\n",
                OWNING,
            ),
            false,
            "ticket: gpu.Completion[void],",
            "owning struct cannot store a dependent view",
        ),
        (
            gpu_main(
                "    var ticket = device.download_async(output.span(), mut host)?\n    ticket = device.download_async(output.span(), mut host2)?\n    (take ticket).wait()?\n    host[0] = 1.0\n",
                "",
            ),
            false,
            "host[0] = 1.0",
            "GPU loan protected through completion",
        ),
        (
            gpu_main(
                "    var ticket = device.download_async(output.span(), mut host)?\n    ticket = device.download_async(output.span(), mut host2)?\n    (take ticket).wait()?\n    host2[0] = 1.0\n",
                "",
            ),
            true,
            "",
            "",
        ),
        (
            gpu_main(
                "    var i = 0\n    for i < 2 {\n        let t = device.download_async(output.span(), mut host)?\n        (take t).wait()?\n        i += 1\n    }\n    host[0] = 1.0\n",
                "",
            ),
            true,
            "",
            "",
        ),
        (
            gpu_main(
                "    var ticket = device.download_async(output.span(), mut host)?\n    var i = 0\n    for i < 2 {\n        (take ticket).wait()?\n        ticket = device.download_async(output.span(), mut host2)?\n        i += 1\n    }\n    (take ticket).wait()?\n    host[0] = 1.0\n",
                "",
            ),
            false,
            "for i < 2",
            "cannot outlive its lexical admission scope",
        ),
    ];
    for (main, valid, site, needle) in cases {
        let fixture = Fixture::new(&main, KERNELS);
        if valid {
            ok(fixture.cli(&["check"]));
            if gpu_required() {
                ok(fixture.cli(&["run"]));
            }
        } else {
            fixture.reject("main.vro", site, needle);
        }
    }
}
