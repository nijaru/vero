# Focused language kernels

These small projects compare specific parts of the [shared pipeline](../README.md),
not the complete records/pipeline CLI. They are excluded from the 45-case runner.
Each project's README owns its exact compiler revision, executable route, intended
rejections and remaining implementation gaps. Typed-AST acceptance, native execution
and a documented compiler failure are different evidence.

The stored-policy comparison below uses the everyday report's batch workflow;
its guide owns that different task. The common selection kernel for the other
projects uses messages `(kind,value)` equal to `(0,3)`, `(1,10)`
and `(1,20)`. Select kind 1 at a configurable minimum. With minimum 10, the expected
accepted count/sum/checksum/accounting calls are `2/30/32/4`; with minimum 20 they are
`1/20/21/2`. The checksum reads both payload fields after accounting. Resource,
refusal, error-progress and helper-extraction controls extend that kernel where the
project actually implements them; they are not implied by the numeric outcomes.

| Project | Qualified scope |
|---|---|
| [Synchronous callbacks](callbacks/README.md) | Native Rust enum and owned-erased registrations exercise actual-owner refusal, removal and cleanup. [Refill controls](callbacks/README.md#refill-a-callers-scratch-buffer) compare borrowed errors and input reuse with a narrower current Vero pointer and the Go stdlib scanner. No allocator-refusal or performance claim. |
| [Stored policies](policies/README.md) | Native Rust/Go closed and open plans; [matching interleaved batches](policies/README.md#interleaved-batches-after-sum-refusal) in Rust, Go, Gleam and Elixir distinguish mutable lending from explicit continuing state. Rust/Go also exercise normal/skipped cleanup; [Go exact delivery](policies/README.md#exact-delivery-and-flush-retry) contrasts partial acceptance and two flush policies. No native Vero batch, typed allocator refusal or performance comparison. |
| [Hylo](hylo/README.md) | Native generic-selector/scoped-projection kernel in two optimization modes; conflicting parent access rejects. Generic owned refusal is frontend-only and a copied-scalar helper return remains unqualified. |
| [Austral](austral/README.md) | Native linear-owner kernel, generic constrained refusal, memory-index recovery and progress/retry assertions; broader named-owner and region-recursive routes preserve compiler failures. |
| [Valen](valen/README.md) | Native owned-record/refusal and scalar-writer kernel; no full CLI, reused borrowed scratch or generic held-success cleanup; array/string/owner-reinitialization/borrowed-guard gaps recorded separately. |
| [Two-pass stencil](stencil/README.md) | Current Vero CPU and Swift/Metal on M3 Max; ordered compute passes over private buffers and no intermediate readback. No Vero GPU or failure-injection evidence. |
| [P5 image boundary](pgm/README.md) | Pinned Wuffs Netpbm decoder at every split in a P5 fixture and every truncated prefix; current Vero uses one complete file; incremental Vero is design-only. |
| [Bend 2](bend/README.md) | Interpreter-checked affine `Type`/`Data` kernel with the shared selection outcomes, actual-owner refusal/retry and explicit kind-quantity generics; no reference type, destructor, traits or view/lease drivers, so the full CLI has no Bend form. |
| [Lean](lean/README.md) | Native selection/refusal kernel through generated C at `-O0`/`-O2`; ordinary reusable values, actual-cell refusal/retry, accepted alias reuse and array snapshots, not affine ownership or borrowed resources. |
| [Granule](granule/README.md) | Interpreted linear/graded kernel with the shared selection outcomes, linear list elements, graded scalar reuse and actual-owner refusal/retry; no borrow type, destructor hook or trait/family model. |
| [Linear Haskell](linear-haskell/README.md) | GHC linear-arrow kernel with the shared selection outcomes, a linear `Slot` list, `%'Many` payload reuse and actual-owner refusal/retry; no borrow type, view invalidation or destructor ordering. |

[Vale](https://vale.dev/) itself is archived and remains a design reference, not
an executed project here. Its experimental successor Valen has the separate kernel
and limitations above.

Source-only model notes are separate: [Clean](clean/README.md) records uniqueness
and destructive update but was not compiled (no native macOS ARM distribution;
Docker was not run). Idris 2 repeats the linearity axis already covered by Linear
Haskell and Granule, so no kernel is included for it.

Run the project-specific commands rather than counting these as full CLI ports.
A compiler or library limitation bounds that implementation's evidence; it does not
establish that a language design forbids the program. No source-only draft is an
execution result, and no external kernel establishes Vero compiler support, a
soundness proof, allocation bounds or comparative performance.
