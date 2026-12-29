//! CUDA C++ entry ABI and NVRTC device primitives (no CUDA SDK headers).
pub(super) const PRELUDE: &str = r#"
using uchar = unsigned char;
using ushort = unsigned short;
using uint = unsigned int;
using ulong = unsigned long;
#define VERO_DEVICE
#define VERO_SHARED __shared__
#define VERO_SHARED_PTR
#define VERO_LOCAL
#define VERO_FN __device__ inline
#define VERO_SYNC() __syncthreads()
#define VERO_ATOMIC uint
VERO_FN void vero_clear(uint& bin) { bin = 0; }
VERO_FN void vero_inc(uint& bin) { atomicAdd(&bin, 1u); }
VERO_FN uint vero_count(uint& bin) { return bin; }
VERO_FN void vero_merge(ulong* bins, uint i, uint count) {
    atomicAdd(reinterpret_cast<unsigned long long*>(bins) + i, static_cast<unsigned long long>(count));
}
template<class D, class S> VERO_FN D as_type(S src) {
    static_assert(sizeof(D) == sizeof(S), "bitcast size");
    D dst;
    for (uint i = 0; i < sizeof(D); ++i)
        reinterpret_cast<uchar*>(&dst)[i] = reinterpret_cast<const uchar*>(&src)[i];
    return dst;
}
"#;

pub(super) const COORDINATES: &str = r#"
  uint3 g{blockIdx.x, blockIdx.y, blockIdx.z};
  uint3 l{threadIdx.x, threadIdx.y, threadIdx.z};
  uint3 n{gridDim.x, gridDim.y, gridDim.z};
"#;

#[cfg(test)]
mod tests {
    use super::super::{Entry, llvm, shader::Dialect};
    use crate::{checked, diag::SourceMap, hir, lower, pkg, util::TempDir};
    use std::{fs, path::Path, process::Command};

    const TRIPLE: &str = "x86_64-unknown-linux-gnu";
    const LAYOUT: &str =
        "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128";

    fn specialize_linux(path: &Path) -> (lower::NativeProgram, SourceMap) {
        let target = pkg::Target {
            os: "linux",
            arch: "x86_64",
            triple: TRIPLE,
        };
        let graph = pkg::load(
            path.parent().unwrap(),
            Some(path),
            None,
            target,
            pkg::Mode::Compile,
        )
        .unwrap();
        let mut sources = SourceMap::default();
        let hir = hir::build(&graph, &mut sources).unwrap();
        let program = checked::check_package(&hir, &graph).unwrap();
        (lower::specialize(&program).unwrap(), sources)
    }

    fn lower_linux(path: &Path) -> String {
        let (mono, sources) = specialize_linux(path);
        let entry = Entry::Executable(mono.checked.entry.unwrap());
        llvm::lower_native_to_llvm_ir(&mono, &sources, entry, TRIPLE, LAYOUT).unwrap()
    }

    fn artifacts(ir: &str) -> impl Iterator<Item = Vec<u8>> {
        // Exercise target selection and the actual byte constants passed to
        // the runtime, not a separate invocation of the shader emitter.
        ir.lines().filter_map(|line| {
            let (_, data) = line.strip_prefix("@.str.")?.split_once(" c\"")?;
            let (mut data, _) = data.split_once('"')?;
            let mut bytes = Vec::new();
            while !data.is_empty() {
                if let Some(hex) = data.strip_prefix('\\') {
                    bytes.push(u8::from_str_radix(&hex[..2], 16).unwrap());
                    data = &hex[2..];
                } else {
                    bytes.push(data.as_bytes()[0]);
                    data = &data[1..];
                }
            }
            Some(bytes)
        })
    }

    fn sources(ir: &str) -> Vec<String> {
        let shaders: Vec<_> = artifacts(ir)
            .filter_map(|bytes| String::from_utf8(bytes).ok())
            .filter(|source| source.contains("__global__ void vero_kernel"))
            .collect();
        let spirv = artifacts(ir)
            .filter(|bytes| bytes.starts_with(&[3, 2, 35, 7, 0, 3, 1, 0]))
            .count();
        assert_eq!(shaders.len(), spirv, "Linux must embed both artifacts");
        assert!(ir.contains("{ ptr, i64, ptr, i64 }"));
        shaders
    }

    fn syntax(dir: &Path, shaders: &[String]) {
        let Some(bin) = std::env::var_os("LLVM_BIN_DIR") else {
            return;
        };
        // Parse as CUDA device C++, with declarations for only the builtins
        // NVRTC supplies. This does not require CUDA headers or hardware.
        let builtins = dir.join("builtins.h");
        fs::write(
            &builtins,
            r#"
#define __global__ __attribute__((global))
#define __device__ __attribute__((device))
#define __shared__ __attribute__((shared))
struct uint3 { unsigned x, y, z; };
extern __device__ const uint3 blockIdx, blockDim, threadIdx, gridDim;
__device__ int __popc(unsigned);
__device__ int __popcll(unsigned long long);
__device__ unsigned atomicAdd(unsigned*, unsigned);
__device__ unsigned long long atomicAdd(unsigned long long*, unsigned long long);
"#,
        )
        .unwrap();
        for (i, shader) in shaders.iter().enumerate() {
            let path = dir.join(format!("case-{i}.cu"));
            fs::write(&path, shader).unwrap();
            let output = Command::new(Path::new(&bin).join("clang"))
                .args([
                    "-x",
                    "cuda",
                    "--cuda-device-only",
                    "--cuda-gpu-arch=sm_89",
                    "-nocudainc",
                    "-nocudalib",
                    "-std=c++17",
                    "-fsyntax-only",
                    "-include",
                ])
                .arg(&builtins)
                .arg(&path)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stderr),
                shader
            );
        }
    }

    #[test]
    fn cuda_direct_square_and_transpose() {
        assert!(Dialect::for_target(TRIPLE) == Some(Dialect::Cuda));
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let text = lower_linux(&root.join("tests/specimens/gpu-transpose/main.vro"));
        let shaders = sources(&text);
        assert_eq!(shaders.len(), 2);
        assert!(
            shaders.iter().any(|s| s.contains("vero_write(")
                && s.contains("step")
                && s.contains("float* a1"))
        );
        assert!(
            shaders
                .iter()
                .any(|s| s.contains("reinterpret_cast<VERO_SHARED_PTR float*>")
                    && s.contains("VERO_SYNC();"))
        );
        for s in &shaders {
            for part in [
                "blockIdx.x",
                "blockIdx.y",
                "threadIdx.x",
                "gridDim.y",
                "blockDim.x",
                "__shared__",
                "__syncthreads()",
                "DeviceView",
                "Lanes",
            ] {
                assert!(s.contains(part), "{part}: {s}");
            }
            assert!(!s.contains("[[buffer(") && !s.contains("metal_stdlib"));
        }
        syntax(
            TempDir::new(&std::env::temp_dir()).unwrap().path(),
            &shaders,
        );
    }

    #[test]
    fn compound_simd_assignments_use_typed_lanes() {
        use super::super::shader;
        use checked::BinaryOp::*;
        let dir = TempDir::new(&std::env::temp_dir()).unwrap();
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/device_control.vro");
        let mut shaders = sources(&lower_linux(&path));
        let synthetic = dir.path().join("main.vro");
        fs::write(
            &synthetic,
            fs::read_to_string(&path)
                .unwrap()
                .replace("i[0] == 4 and i[1] == -6", "i[0] == 32 and i[1] == 72"),
        )
        .unwrap();
        let (mut native, map) = specialize_linux(&synthetic);
        let p = &native.checked;
        let id = checked::FnId(p.functions.iter().position(|f| f.name == "square").unwrap());
        let f = &p.functions[id.0];
        let metal = shader::compute_source(
            p,
            &native.mir,
            Dialect::Metal,
            checked::ComputeOp::MapToHost { map: Some(id) },
            &f.params[0].ty,
            &f.return_ty,
            f.span,
        )
        .unwrap();
        for helper in [" = vero_fadd(", " = vero_fmul("] {
            assert!(
                metal
                    .lines()
                    .any(|l| l.contains(".data[") && l.contains(helper)),
                "{metal}"
            );
        }
        // Portable source rejects potentially trapping integer arithmetic.
        // Test the emitter directly with i32 inputs 2 and -3, both safe.
        let int_lanes = checked::FnId(
            p.functions
                .iter()
                .position(|f| f.name == "int_lanes")
                .unwrap(),
        );
        let mut changed = 0;
        for s in native
            .mir
            .functions
            .get_mut(&int_lanes)
            .unwrap()
            .0
            .semantics
            .stores
            .iter_mut()
        {
            s.op = Some(match s.op {
                Some(BitOr) => Add,
                Some(BitAnd) => Mul,
                _ => continue,
            });
            changed += 1;
        }
        assert_eq!(changed, 2);
        let f = &p.functions[int_lanes.0];
        shaders.push(
            shader::compute_source(
                p,
                &native.mir,
                Dialect::Cuda,
                checked::ComputeOp::MapToHost {
                    map: Some(int_lanes),
                },
                &f.params[0].ty,
                &f.return_ty,
                f.span,
            )
            .unwrap(),
        );
        syntax(dir.path(), &shaders);
        if std::env::var_os("VERO_TEST_VULKAN").is_some() {
            crate::backend::run_device_mir(&native, &map, dir.path(), "vulkan");
        } else if std::env::var("VERO_GPU_BACKEND").as_deref() == Ok("metal") {
            crate::backend::run_device_mir(&native, &map, dir.path(), "metal");
        }
    }

    #[test]
    fn sequential_matches_emit_one_continuation() {
        let dir = TempDir::new(&std::env::temp_dir()).unwrap();
        let path = dir.path().join("main.vro");
        let matches = "let _ = match opt { Some(i) => i | 0, None => -1 }\n".repeat(6);
        fs::write(
            &path,
            format!(
                r#"import std.compute
import std.simd.Simd
portable fn probe(x: i32) -> int {{
    let opt = (Simd.from([1i32, 2]) == x).first()
    {matches}
    return 1234567
}}
fn main() -> ! compute.Error {{
    let data = compute.Tensor.from_span([1i32])?
    if let Some(t) = compute.accelerator() {{ let _ = compute.map_to_host(t, data, probe)? }}
}}
"#
            ),
        )
        .unwrap();
        let shaders = sources(&lower_linux(&path));
        assert_eq!(shaders.len(), 1);
        assert_eq!(shaders[0].matches("1234567").count(), 1);
        assert_eq!(shaders[0].matches(".tag == 1u").count(), 6);
        syntax(dir.path(), &shaders);
    }

    #[test]
    fn cuda_integer_bits() {
        let dir = TempDir::new(&std::env::temp_dir()).unwrap();
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/integer_bits.vro");
        let shaders = sources(&lower_linux(&path));
        assert!(shaders.iter().any(|s| s.contains("__popc(")));
        assert!(shaders.iter().any(|s| s.contains("__popcll(")));
        syntax(dir.path(), &shaders);
    }

    #[test]
    fn shared_mask_and_wrapping_reductions() {
        let dir = TempDir::new(&std::env::temp_dir()).unwrap();
        let path = dir.path().join("main.vro");
        fs::write(&path, include_str!("../../tests/fixtures/simd_masks.vro")).unwrap();
        let (mono, _) = specialize_linux(&path);
        let program = &mono.checked;
        let (id, probe) = program
            .functions
            .iter()
            .enumerate()
            .find(|(_, f)| f.name == "probe")
            .unwrap();
        let mir = &mono.mir;
        for dialect in [Dialect::Cuda, Dialect::Metal] {
            let mut source = super::super::shader::compute_source(
                program,
                mir,
                dialect,
                checked::ComputeOp::MapToHost {
                    map: Some(checked::FnId(id)),
                },
                &probe.params[0].ty,
                &probe.return_ty,
                probe.span,
            )
            .unwrap();
            // Both the three-lane mask and normalized bool must pack, not bitcast.
            assert!(source.matches(" = mask_bits(").count() >= 2);
            for part in [
                "ulong(mask.data[i]) << i",
                "as_type<int>(uint(uint(",
                " & uint(",
                " | uint(",
                ".tag == 1u",
                ".index = long(",
                ".index;",
                "IndexOption{",
            ] {
                assert!(source.contains(part), "missing {part}: {source}");
            }
            if dialect == Dialect::Cuda {
                source.push_str(
                    r#"
VERO_FN void scalar_mask(DeviceView<int> v, bool active) {
    masked_store(v, 0L, active, masked_load(v, 0L, active, 0));
}
"#,
                );
                syntax(dir.path(), &[source]);
            }
        }
    }

    #[test]
    fn cuda_compute_and_generic_specializations() {
        let dir = TempDir::new(&std::env::temp_dir()).unwrap();
        let path = dir.path().join("main.vro");
        fs::write(&path, r#"
import std.compute
import std.compute.DeviceMutSpan
import std.gpu
portable fn plus(a: f32, b: f32) -> f32 { return a + b }
portable fn map[const N: int](a: f32) -> f32 { return a * N.round_to.[f32]() }
pub kernel[gpu] fn fill[T: Transfer + Copy, const N: int](grid: gpu.Grid[N, N], mut xs: DeviceMutSpan[T], value: T)
    requires N > 0
{
    for mut x in grid.partition(mut xs) { x = value }
}
fn compute_all(target: compute.Target) -> ! compute.Error {
    let data = compute.Tensor.from_span([1.0f32, 3.0])?
    let gain = 2.0f32
    let _ = compute.map_to_host(target, data, own |v| v * gain)?
    let _ = compute.map_reduce(target, data, map.[2], plus, seed: 0.0, policy: .FixedTree)?
    let _ = compute.histogram_u8(target, [1u8, 2, 3])?
}
fn main() -> ! gpu.Error {
    let d = gpu.open()?
    var a = d.allocate_zeroed.[u32](9)?
    var b = d.allocate_zeroed.[u64](4)?
    var x = mut a.span()
    var y = mut b.span()
    d.submit(fill, gpu.tiled.[3, 3]((1, 1)), mut x, 8u32)?.wait()?
    d.submit(fill.[u64, 2], gpu.tiled.[2, 2]((1, 1)), mut y, 7)?.wait()?
    if let Some(target) = compute.accelerator() { compute_all(target) catch _ => {} }
}
"#).unwrap();
        let shaders = sources(&lower_linux(&path));
        assert_eq!(shaders.len(), 5);
        for parts in [
            &["float* input", "float* output", "float cap0", "output[j]"][..],
            &[
                "float* previous",
                "long count",
                "uint stage",
                "ulong j = 2 * i",
                "seed, left",
            ],
            &[
                "uchar* input",
                "ulong* output",
                "VERO_SHARED VERO_ATOMIC bins[256]",
                "vero_merge(output",
            ],
            &["uint* a1", "uint a2"],
            &["ulong* a1", "ulong a2"],
        ] {
            assert!(
                shaders
                    .iter()
                    .any(|s| parts.iter().all(|part| s.contains(part))),
                "missing {parts:?}"
            );
        }
        syntax(dir.path(), &shaders);
    }
}
