# Design direction

Status: accepted direction, not a completed systems-language specification.
[core-design.md](core-design.md) owns the concrete next-core contract;
[language.md](language.md) describes the implemented CPU subset, with its
checked boundary in [compiler-semantics.md](compiler-semantics.md). Design and
implementation status must not be conflated. Current implementation choices
and removed prototype fixtures are not requirements to preserve.

## Purpose

Build a readable, statically typed, expression-oriented systems language that
combines useful high-level composition with predictable resource use and a
credible path to expert hardware control. Source must be understandable and
writable in a plain editor, without an AI service.

Performance and correctness are both central. A smaller supported language is
preferable to a large surface whose ownership, failures, or runtime costs are
only approximately understood. Unsupported programs must be rejected rather
than repaired by hidden copying, reference counting, allocation, or host
fallbacks.

## Source and composition

Braces delimit blocks; indentation is formatting, not semantics. Use ordinary
functions and calls, methods, immutable and mutable bindings, loops,
expression-valued branching, records, variants, and exhaustive matching.
Functions can return a final expression or exit early.

Pipelines complement calls and methods; they are not a new execution model.
The proposed rule for `x |> f(a, b)` is first-argument application, with
`x` evaluated once before the other arguments. A pipe must preserve ownership,
errors, and cleanup and must not imply allocation or parallel execution.
Resolve the exact grammar and newline rules before implementing this surface;
it is not part of the next-core contract.

Local inference should reduce noise without hiding interface relationships.
Generic abstraction, callbacks, borrowing, and collection access must follow
one core model, not acquire independent builtin-only exceptions. Design that
model and its source contracts before implementing the corresponding features.
Use ordinary patterns from existing languages to anticipate needs; workloads
challenge those predictions rather than establish arbitrary prerequisites.
Serialization and application-specific protocols belong in libraries, not a
growing set of language keywords.

## Memory, failure, and cost form one design

Design these rules together before implementing the corresponding operations:

- Separate ownership, binding writability, and referent access. Read, exclusive
  mutation, taking ownership, and taking writable ownership compose with the
  same value rules. Plain matching inspects; consuming matching is explicit.
- Borrowed dependencies belong to types and loan state, not only return
  annotations or byte-view expressions. Preserve them through fields, generic
  storage, captures, calls, and destruction. Shared descriptors may copy;
  exclusive authority cannot freely duplicate. Infer local relationships and
  expose necessary origin contracts at interfaces. Do not promise unrestricted
  references with no expressible validity relationship.
- Bytes are not text. Byte offsets, checked slices, validated text views, and
  owning buffers need distinct, coherent contracts.
- Normal exits, including typed-error returns, run deterministic cleanup.
  Cleanup order is observable; borrow end points are not destruction points.
  Traps and process termination have a separately defined contract.
- Recoverable errors are ordinary typed results with explicit success/error
  construction and local propagation. Do not combine implicit success lifting
  with explicit `Result` values. Exact names and shorthand can wait.
- Fallible finalization stays explicit. Dropping a handle does not prove a
  flush, commit, remote revocation, or device completion succeeded.
- Allocation and dynamic dispatch must not appear solely to repair a rejected
  program. Ordinary hosted programs may use a default allocator; do not require
  allocator or capability plumbing in every signature.

Static memory/type safety is the goal for checked code; passing the current
compiler tests is not a complete soundness proof. Explicit origin parameters
are justified when ordinary stored borrowing requires them; a universal region,
effects, capability, or proof framework is not a prerequisite. Add restrictions
such as no-allocation only when their propagation through calls and cleanup can
actually be checked.

## Numeric and representation constraints

Establish fixed-width integers, overflow, conversions, indexing, evaluation
order, and floating-point behavior before native execution relies on them.
Checked, wrapping, saturating, and relaxed numerical operations must be
distinguishable. Optimization must not silently change these contracts.

Keep nominal domain types and explicit representation/layout possible.
Portable values must not acquire a permanent ABI from the host compiler's
objects or a backend's value tags. Do not freeze a general tensor, shape,
address-space, or scheduling language before a real implementation needs it.

## Boundaries that matter before later platform work

These distinctions prevent predictable foundational mistakes without requiring
platform features now:

| Distinction | Consequence for the core |
|---|---|
| Language meaning vs execution target | Check semantics before target lowering; reject unsupported operations |
| Owned storage vs borrowed view | Preserve owner identity and access rights through checking |
| Local lifetime vs external completion | Permit explicit retention/finalization; never assume cancellation ends access |
| Ordinary memory vs foreign/device/MMIO access | Leave a narrow explicit trust boundary; do not model all access as ordinary references |
| Portable values vs ABI layout | Choose layout at the appropriate target boundary |
| Resource dependencies vs ambient runtime | Do not make an OS, scheduler, device runtime, or global allocator part of every value |
| Safe checking vs optional proof tools | Ordinary validity does not depend on solver success |
| Source safety vs build security | Checking must not require executing arbitrary package code |

Future hardware work can extend these boundaries. They are not a guarantee that
every pure function is device-callable, or that no redesign will ever be needed.

## Implementation posture

Use one checked semantic program as the executable authority. Preserve source
locations and required type, ownership, control-flow, cleanup, and numeric facts
until lowering consumes them. The exact KIR schema, serialization format,
compiler host, and number of lowering representations are implementation
choices, not language identity.

The frontend is Rust; MLIR supplies native lowering infrastructure, with LLVM
for native code generation. This is independent of
Mojo's language, compiler-private interfaces, and runtime. Change that direction
only for a concrete integration or semantic reason, not sunk cost.

The native route lowers the complete checked subset through MLIR/LLVM and an
explicit internal runtime ABI. Deliberate semantic changes migrate the checker,
lowering, diagnostics, and affected callers together; do not preserve an
unreleased accident or create a second partial language. Keep the runnable
workload as qualification evidence. The compiler host, backend, and internal IR
remain implementation choices rather than ecosystem commitments.

A later interoperability boundary should start with a small explicit ABI
rather than native-language import promises. Async, hardware, freestanding
execution, self-hosting, broad targets, and advanced tooling remain
workload-gated in the [roadmap](roadmap.md).
