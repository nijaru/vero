# Two-pass resident stencil

[Swift/Metal](stencil.swift) computes a three-neighbor sum with two
device-private, hazard-tracked buffers. Vero’s
[dependent-pass contract](../../../docs/stdlib.md#owned-submission-and-dependent-passes)
defines the intended ownership and completion rules for such a sequence.

The small fixture maps `[1, 2, 4, 8]` through `[3, 7, 14, 12]` to
`[10, 24, 33, 26]`, with zero outside the row at **each** pass.
The Metal program records an upload and scratch initialization, two ordered
compute encoders (`A → B`, `B → A`), then one readback in one command buffer.
The host waits
once and checks the command status before inspecting the result. `B` is not
mapped or copied out between passes. This is explicit GPU-private storage on
Apple Silicon, not evidence about physical bus transfers on a discrete GPU.

From the repository root with Xcode installed:

```bash
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
xcrun swiftc -warnings-as-errors -O comparisons/probes/stencil/stencil.swift -o "$work/metal"
"$work/metal"
```

Swift 6.4.2 / macOS SDK 27.2 ran the Metal version on an Apple M3 Max:
all five cases (4,239 elements) matched an independent two-pass Swift scalar
loop. Cases include a singleton, wraparound and lengths that are not multiples
of the workgroup width. This was not timed, did not inject device failures,
and did not run Vero on a GPU. The harness uses the original `MTLCommandQueue` and tracked
resources, not a Metal 4 command-submission requirement.
