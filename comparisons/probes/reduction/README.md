# Same residuals, different reduction trees

The calibration workload reports a scaled residual total and checks whether
it lies in `[-0.5, 0.5]`. Clean-Slate exposes grouping through the documented
[reduction policy](../../../docs/stdlib.md#mapping-to-a-host-result).
For `f32` input `[2^26, 1, -2^26, 1, 0.25]` with gain 1, the choice of
reduction changes the decision:

| Reduction | How it groups the first four samples | Total | Within limit |
|---|---|---:|---|
| Adjacent pairs, then odd tail | `(a + b) + (c + d)` | `0.25` | Yes |
| Serial fold from positive zero | `(((0 + a) + b) + c) + d` | `1.25` | No |
| Split-half SIMD prefix, then odd tail | `(a + c) + (b + d)` | `2.25` | No |

The exact mathematical total is `2.25`. A fixed tree makes the decision
reproducible; it does not make this sum exact or validate a calibration method.

[Mojo 1.2.0](pairwise.mojo) runs an explicit scalar tree, a serial fold, and
Mojo's four-lane `reduce_add` with an explicit tail addition. In the
[tagged source](https://github.com/modular/modular/blob/527d069ee11a41ac5320af1f9402db0a66b2b868/Mojo/stdlib/std/simd.mojo#L3135-L3175),
`reduce` splits the vector into halves at each step. That is how this
version groups the lanes; this is not a claim about arbitrary Mojo bulk
reductions. Build `2016d0cd` on macOS arm64 produced the totals above, passed
the corresponding `f64` contrast at `2^55`, and preserved signed zero and
gradual underflow. Its two-element contraction case returned `+0` after
rounding the products separately.

[Swift/Metal 6.4.2](pairwise.swift) uses a map kernel followed by explicit
adjacent-pair dispatches. On an Apple M3 Max, nine cases passed at requested
threadgroup widths of 7 and 64 (including a host-only empty case, 513
samples, odd tails, signed zeros, a separate-product case, overflow and NaN).
In the separate-product case an explicitly fused multiply-add would leave a
nonzero residual. In two further cases both subnormal results were zero even
with [`MTLMathMode.safe`](https://developer.apple.com/documentation/metal/mtlmathmode/safe):
adding two smallest subnormals should give bits `0x00000002`, and multiplying
the smallest normal by `0.5` should give bits `0x00400000`.
This direct path does not qualify for Vero's strict policy. The probe does not
rule out other Metal implementations or characterize other devices. Neither
control tests a Vero compiler, capability diagnostic, or failure path.

```sh
mojo run comparisons/probes/reduction/pairwise.mojo
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
xcrun swiftc -warnings-as-errors -O comparisons/probes/reduction/pairwise.swift -o "$work/pairwise"
"$work/pairwise"
```
