# Two-pass resident stencil

[Current Vero](current.vro) uses two CPU arrays and a checked slice helper.
[Swift/Metal](stencil.swift) uses the same three-neighbor sum with two device-private,
hazard-tracked buffers. Neither program uses Vero GPU code. The
[design specimen](../../../docs/specimens/parallel-compute/README.md#two-resident-stencil-passes)
asks which owners a paired job carries through admission and completion.

The small fixture maps `[1, 2, 4, 8]` through `[3, 7, 14, 12]` to
`[10, 24, 33, 26]`, with zero outside the row at **each** pass. The current
Vero program also checks wrapping accumulation on `[u32.max, 1, u32.max, 2]`.
Replacing the first step's output with an exclusive view of its own input
rejects with B002. The Metal program records an upload and scratch initialization,
two ordered compute encoders
(`A → B`, `B → A`), then one readback, all in one command buffer. The host waits
once and checks the command status before inspecting the result. `B` is not
mapped or copied out between passes. This is explicit GPU-private storage on
Apple Silicon, not evidence about physical bus transfers on a discrete GPU.

From the repository root, with [Vero's native toolchain](../../../README.md#install-and-run)
and Xcode installed:

```bash
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cargo run --locked -- build comparisons/probes/stencil/current.vro -o "$work/cpu"
"$work/cpu"
xcrun swiftc -warnings-as-errors -O comparisons/probes/stencil/stencil.swift -o "$work/metal"
"$work/metal"
```

Current Vero passed with compiler source `c18e3b5` and LLVM 23.1.6 on macOS
arm64. Swift 6.4.2 / macOS SDK 27.2 ran the Metal version on an Apple M3 Max:
all five cases (4,239 elements) matched an independent two-pass Swift scalar
loop. Cases include a singleton, wraparound and lengths that are not multiples
of the workgroup width. This was not timed, did not inject device failures,
and did not run Vero on a GPU. The harness uses the original `MTLCommandQueue` and tracked
resources, not a Metal 4 command-submission requirement.
