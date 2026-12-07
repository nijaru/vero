# Language research review · 7 December 2026

The most useful new comparison for Vero is a **borrowing iterator that returns a chunk**. Swift now ships one. On the compiler tested here, moving the first chunk's last use earlier was *not* enough to borrow the iterator again; putting it in a shorter scope was. That distinction matters when deciding whether returning a view actually makes a refillable reader easier to use than Vero's scoped visit.

This is a targeted review of 2025–26 work, not a census of new languages. Searches covered POPL, PLDI, OOPSLA, ICFP and ESOP, author preprints, language releases and implementer posts. Inclusion required a primary source and a concrete consequence for a Vero program. Dates below are publication or release dates; undated design manuals describe a design, not a dated release. Only the two controls below were compiled for this survey. Paper proofs, vendor benchmarks and earlier [Vero qualification](../docs/roadmap.md) are different kinds of evidence.

## Two compiler controls

| Control | Result on macOS arm64 | What it tells us |
|---|---|---|
| [Swift borrowing chunks](swift/controls/BorrowedChunks.swift), Apple Swift 6.4.2, Swift 6 mode, emitted SIL | Explicit `do` scope: accepted. `-D LAST_USE` (same scope, only an `Int` used after advancing): rejected. `-D OVERLAP` (read the first chunk after advancing): rejected. Both diagnostics identified overlapping accesses to the iterator. | [SE-0516](https://github.com/swiftlang/swift-evolution/blob/main/proposals/0516-borrowing-sequence.md) ties `nextSpan` to exclusive access to the iterator. Distinguish the language contract from the compiler's precision on this generic helper. This was a compile-only availability-guarded test, not execution of the macOS 27 API. |
| [Mojo origin forwarding](mojo/controls/forward_origins.mojo), Mojo 1.2.0 (`2016d0cd`) | A helper forwarded a selection with `ref[a, b]`; mutating the result printed `left right!`. Narrowing **only the forwarder's** result to `ref[a]` failed at the call: incompatible `origin_of(a, b)` versus `origin_of(a)`. | [Mojo's origin union](https://mojolang.org/docs/manual/values/lifetimes/#origin-unions) preserves both possible backings through the interface. With one immutable input and one mutable input, assigning through the selected reference was also rejected, even when the caller passed `False` to select the mutable input. No unsafe origins were involved. |

Reproduce from the repository root (use a temporary output directory):

```sh
tmp=$(mktemp -d)
swiftc -swift-version 6 -parse-as-library -emit-sil comparisons/swift/controls/BorrowedChunks.swift -o /dev/null
# Repeat with -D LAST_USE and -D OVERLAP; each must fail on exclusivity.
mojo build comparisons/mojo/controls/forward_origins.mojo -o "$tmp/pick" && "$tmp/pick"
# In a temporary copy, change only forward's return origin from [a, b] to [a].
# Build the copy; require the incompatible-origin diagnostic. Do not run it.
# For the mixed control, call forward(False, a, b) from a helper taking
# (a: String, mut b: String) and try `selected += "!"` through its ref result.
rm -rf "$tmp"
```

### Follow-up: one binary page, two access modes

The subsequent [Vero page test](../tests/span_reborrow.rs) separates validation
from the authority to edit. A single shared validator computes an end offset;
the two public projections return `Span` and `MutSpan`, respectively. The
caller can edit after its last read without a new lexical block. A forwarded
shared result keeps both possible backings protected without gaining write
permission. The conversion removes an explicit `.as_span()` at a known
read parameter, not the two projection signatures. The cost is a loan less
visible at the call site; the parameter type still tells the caller exactly
what access is granted.

In the [matched Mojo control](mojo/controls/page_projection.mojo), one
`payload[o: Origin]` returns `Span[UInt8, o]`. Mojo 1.2.0 compiled and
ran both modes (`65 67`: the initial byte, then the edited byte). Writing
through the same result inside `inspect`, whose input is read-only, failed
to compile. That is a real advantage over two Vero entry points. In this
parser, however, the mode-specific code is one slice per entry point;
parsing, refusal and offset computation are shared. A new mode parameter
would also need rules for generic bounds, callable signatures and which
operations a body may use *before* specialization. Keep that cost off every
interface until a second caller needs to share more than construction of
the final view.

## Ownership, representation and checking generics once

- **Move, OOPSLA 2026:** [Tracking Borrows with Regular Expressions](https://2026.splashcon.org/details/oopsla-2026/147/Tracking-Borrows-with-Regular-Expressions) represents access paths as regular languages. Derivatives describe reborrows, star summarizes chains, and emptiness decides overlap. The authors report use in Sui's bytecode verifier and a mechanized model. Move restricts where references can live. Before borrowing the algorithm, try a branch that rejoins two field projections and a loop that repeatedly reborrows one; retain a negative case for an overlapping write. A proof about Move does not cover Vero's stored dependent views.
- **Rust, paper and implementer report:** [Place Capability Graphs (OOPSLA 2025)](https://doi.org/10.1145/3763122) obtains a model of permissions from rustc's checked results. It is a better analogue for explaining an existing loan at a source location than for replacing the checker. The [August 2026 Polonius Alpha post](https://blog.rust-lang.org/2026/08/04/enabling-polonius-alpha-on-nightly/) distinguishes flow-sensitive conditional returns from still-problematic patterns and reports compile-time regressions on some workloads. That post documents a nightly rollout, not stable acceptance of every lending loop. Measure both precision and check time on the same extracted helper.
- **A counterexample to “infer all lifetimes for free”:** [Fully-Automatic Type Inference for Borrows with Lifetimes (OOPSLA 2026)](https://2026.splashcon.org/details/oopsla-2026/22/Fully-Automatic-Type-Inference-for-Borrows-with-Lifetimes) uses a pure functional language and can insert reference-count operations when inference otherwise fails. For Vero, compare the accepted source *and* the allocation/retention operations. Quietly adding an owner would change the contract.
- **Hylo, OxCaml and arenas:** [Racordon's 2025 list paper](https://doi.org/10.4230/OASIcs.Programming.2025.25) asks who owns graph contents and studies representations without first-class references. Compare unlink/reinsert with Vero's `Pool` IDs before introducing stored back-pointers. [OxCaml's experimental modes](https://oxcaml.org/documentation/modes/intro/) distinguish locality, uniqueness, linearity and portability rather than treating all four as ownership. [When Lifetimes Liberate (OOPSLA 2026)](https://doi.org/10.1145/3798254) studies higher-order reachability for arenas. A useful discriminating case for both is a closure that captures an arena-backed view, gets wrapped in another value, and is offered to an outer scope. Test the escape, not just direct return of the view.
- **Carbon and Valen:** Carbon's [checked versus template parameters](https://docs.carbon-lang.dev/docs/design/generics/terminology.html) are an explicit *design* distinction: an overload that depends on the concrete instantiation is a problem for early checking. Add an otherwise applicable overload behind a module boundary and check that previously checked dispatch does not change. The Valen author's [October 2026 Rust interop report](https://verdagon.dev/blog/boundary-memory-safety) demonstrates a different bet: integrate with Rust's compiler and carry borrow information across that boundary. The author calls the prototype incomplete. That demonstration does not establish safety for arbitrary C callbacks or a stable Vero ABI.

## Cancellation, cleanup and parallel compute

- **Cancellation is not rollback.** [Cancelling async Rust](https://sunshowers.io/posts/cancelling-async-rust/) (RustConf 2025) distinguishes safely destroying a future from preserving the application's obligation to deliver an item. [Swift 6.4](https://www.swift.org/blog/swift-6.4-released/) ships async work in `defer` and cancellation shields; [OpenJDK JEP 543](https://openjdk.org/jeps/543) separates interruption of children from waiting for actual termination. In Vero, race cancellation against a blocked send; check the identity of the unaccepted owner and that cleanup has finished before scope exit. A timeout by itself proves neither. Do not make `Drop` suspending on the strength of a `defer` example.
- **Destruction order is observable.** [Linear Effects, Exceptions, and Resource Safety (ESOP 2026)](https://arxiv.org/abs/2510.23517) treats default destruction as an effect and moving as a way to change release order. [Dynamic Wind for Effect Handlers (OOPSLA 2025)](https://doi.org/10.1145/3763155) shows how bracketing can work even with multiple resumptions in an effect-handler language. Neither is a reason to add handlers to Vero. Move one of two resources out across a typed failure; require the remaining resource to close once, and the moved one to stay live with its recipient.
- **GPU ownership, bounds and numerics are three different obligations.** [cuTile Rust, June 2026](https://research.nvidia.com/publication/2026-06_fearless-concurrency-gpu) proves a race-freedom result for its safe surface under Tile IR. Some bounds still need checks, sometimes hoisted to launch. [TensorRace, 2 December 2026 preprint](https://arxiv.org/abs/2612.03145), verifies happens-before relationships under five well-formedness conditions; a checker result is not a device run. [NVIDIA's CCCL 3.1 implementation note](https://developer.nvidia.com/blog/controlling-floating-point-determinism-in-nvidia-cccl/) distinguishes run-to-run and GPU-to-GPU reproducibility. For Vero, use an odd final tile, overlapping writable partitions as a checker-only rejection, and bitwise comparison with the CPU reduction tree. Identify the backend actually executed. No new device execution is claimed here.

## Wire formats, tooling and the next experiments

1. **Try an ordinary inventory codec before a derive.** [MoonBit's August 2025 update](https://www.moonbitlang.com/updates/2025/08/11/index) explains why it removed advanced derive layout controls; the [current manual](https://docs.moonbitlang.com/en/latest/language/derive.html) recommends handwritten traits for precise layouts. [ProtoJSON](https://protobuf.dev/programming-guides/json/#duplicate-keys) is a useful opposing policy: prefer last-wins where order is recoverable and reject where necessary. That is not Vero's strict config policy. Compare a plain `{name, size}` record with the existing invariant-bearing route codec. Count the repeated *mechanical* work separately from validation a derive would still have to call. Test escaped-equivalent keys and an out-of-range size.
2. **Measure editing, not only cold builds.** [ty 1.0 (December 2026)](https://astral.sh/blog/ty-1.0) reports editor-update latency separately from checking a project from scratch. The [rust-analyzer architecture guide](https://rust-analyzer.github.io/book/contributing/guide.html#salsa) gives a specific mechanism: a position-independent item tree can prevent a body edit from invalidating name resolution. Vero also exports inferred facts such as suspension; a body edit that changes one *must* invalidate affected callers. The [KV editing experiment](../docs/roadmap.md#editing-a-dependency) compares whitespace, body-only and inferred-effect edits and records which checks reran. It caught the new caller obligation without needing a second semantic model for the editor.
3. **Give parametric mutability one real caller.** Extract a projection from a parser or table into a separately checked helper. Compare the shared and mutable overloads with one mode-parameterized helper, using the Swift and Mojo controls above. Keep the design open unless the helper gets simpler *and* still rejects a retained view across refill and mutation through a mixed-origin result.

Not covered exhaustively: unpublished work, every 2026 venue or language, allocator implementations, IDE UI behavior, and differences between hardware drivers. Nothing here qualifies a new Vero language feature. The [language contracts](../docs/spec/README.md) and their executable tests remain the authority.
