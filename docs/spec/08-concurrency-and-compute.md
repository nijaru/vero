# 8. Concurrency and Unified CPU/GPU/TPU Compute

Execution placement is a checked interface property, **not a second language**. CPU threads, GPU workgroups, and tensor accelerators share the same affine values, references, generics, closures, and `Result` contracts, governed by four orthogonal proofs:

1. **Ownership & access:** Ready storage and non-conflicting loans (chapters 2–4).
2. **Thread transfer & sharing (`Send` / `Share`):** Cross-thread safety (below).
3. **Memory space (`Space`):** Address accessibility (`Host`, `Device`, `Workgroup`, `Local`), strictly distinct from `origin`.
4. **Operational ceiling (`portable` / `kernel[profile]`):** Transitive legality of calls, captures, numerics, and cleanup on the target.

**Universal quiescence invariant:** Across threads, DMA, FFI, and accelerators, whoever can still access storage must either own it or hold a loan statically protected until proven quiescence.

## Thread safety: `Send`, `Share`, and synchronization

- **`Send`:** Safe to transfer ownership (and destruction responsibility) to another thread.
- **`Share`:** Safe to access concurrently through `ref T` from multiple threads.
- Both are **structurally derived** through fields, variants, generic bounds, and closure captures, and published on `opaque` types. Neither implies the other, `Copy`, `origin static`, or device eligibility. Safe code cannot assert `Send` or `Share` manually.

| Type | `Send` | `Share` | Notes |
|---|---|---|---|
| `ref T` | If `T: Share` | If `T: Share` | Copyable descriptor never implies `Send` |
| `mut T` | If `T: Send` | If `T: Share` | Shared access clamps exclusive referent |
| `Shared[T]`, `Weak[T]` | No | No | Non-atomic single-thread refcounts |
| `Arc[T]`, `ArcWeak[T]` | If `T: Send + Share` | If `T: Send + Share` | Affine atomic RC (`T: origin static`); explicit `.share()` |
| `BorrowCell[T]` | If `T: Send` | No | Single-thread runtime borrow checks |
| `Mutex[T]` | If `T: Send` | If `T: Send` | Lock grants exclusive guard; guard is thread-confined |
| `Atomic[T]` | Yes (supported scalars) | Yes | Sequentially consistent baseline ops |

## Structured concurrency (`scope` and `spawn`)

`scope s { ... }` introduces a lexical concurrency region with an unforgeable, thread-confined registrar `s`:

- `s.spawn(task)` acquires a `consume fn() -> R` closure requiring `Send` and registers its environment and loans **before** launching. If the caller observes `R` across threads (via a join ticket), `R` must also satisfy `Send`; unobserved `!Send` return values (or `void`) must finish disposal on the worker thread before scope drain. Ticket lifetimes and result disposal are tracked independently of capture cleanup.
- **Borrowed stack data:** A spawned closure may borrow any caller storage whose lifetime strictly outlives the `scope` block (including disjoint slice halves or disjoint struct `region`s, checked against each region's published `Send`/`Share` properties). Borrowing a scope-local variable that dies before the scope drain rejects.
- **Guaranteed drain on normal/control exits vs. traps:** Fallthrough, `return`, `?`, and `break` crossing `scope s` join all admitted tasks and finish their capture cleanup before releasing protected outer storage. Dropping a join ticket abandons result observation—never the scope's join obligation. Cancellation requests are never proofs of completion. Because traps abort without unwinding, borrowed external/DMA device submissions are admitted only when the driver/runtime guarantees hardware fence/reset or page quarantine on abnormal process termination; otherwise use owned device buffers.
- Detached spawning is a separate explicit API requiring `Send` and `origin static`.

```vero
fn bump(xs: mut Slice[u32]) {
    for i in 0..xs.len() {
        xs[i] = xs[i].wrapping_add(1)
    }
}

fn bump_halves(xs: mut Slice[u32], mid: int) -> Result[void, SpawnError] {
    let (left, right) = xs.split_at_mut(mid)
    scope s {
        s.spawn(consume fn[move left]() { bump(left) })?
        s.spawn(consume fn[move right]() { bump(right) })?
    }
    Ok(())
}
```

**Why no core `async`/`await` coloring:** OS threads and stackful tasks run ordinary Vero functions with zero function coloring and zero self-referential coroutine-frame pinning. Stackless suspension remains a deferred extension, never a prerequisite for concurrency or device submission.

## Portable compute and capability ceilings

Vero uses two explicit, check-once operational ceilings: **`portable fn`** and **`kernel[profile] fn`**.

- **`portable fn` (baseline ceiling):** Publicly promises no host I/O, no dynamic heap allocation, no blocking, no recursion, no potentially trapping operations, bounded local/register storage, and bounded scalar loops. Total operations (`wrapping_*`, `saturating_*`, `mul_add`, checked bounds/types, or typed `Result` values) replace traps.
- **`kernel[profile] fn`:** Extends `portable` with a launch ABI and named target profile capabilities (e.g., `kernel[gpu.workgroup]`, `portable[gpu.workgroup]` for shared workgroup helpers). Profiles that admit bounded collective synchronization (such as workgroup barriers) require **workgroup-uniform control-flow participation** across lanes separately from data-readiness tokens.
- **Transitive check-once composition and capture space check:** Checking covers argument preparation, body calls, generic bounds (`F: portable fn(u32) -> u32`), closures (`portable fn[factor](x: u32) { ... }`), **capture memory-space addressability** (rejecting host-stack `ref`/`mut` captures inside device-placed closures unless explicitly staged/transferred), and **cleanup** (baseline admits only compiler-proved trivial cleanup inside the ceiling, including unused closures on empty inputs). Indirect calls require a published `portable` bound and bounded callee set; arbitrary host `fnptr` or `dyn Trait` is excluded. Missing target capability diagnoses at the placement boundary—never via silent host fallback.

## Memory spaces, bulk compute, and explicit kernels

**Address space is not `origin`.**
- `Buffer[T, Space]` owns contiguous storage in `Host` or `Device` (tagged with device identity).
- `Tensor[T, Rank, Space]` owns shaped, validated-layout storage.
- `Span` / `Tile[T, R, C, Space, Access]` carry origin, memory space, access mode (`Read`/`Write`), and validated layout. Workgroup (`Workgroup`) and lane-private (`Local`) storage cannot escape their execution region. A host-side `Buffer[T, Device]` handle is never directly dereferenceable as a host reference.

### Level 1: Portable algorithm + explicit target/schedule

High-level bulk operations describe logical data-parallel work separately from
execution placement (`compute.Target`: `.Cpu`, `.Gpu(g)`, `.Tensor(t)`) and
optional scheduling or tiling. Placement does not determine result storage.
For example, this `map_reduce` reads a host slice and returns a host scalar:

```vero
portable fn square_scaled(x: u32, factor: u32) -> u32 {
    let y = x.wrapping_mul(factor)
    y.wrapping_mul(y)
}

fn energy(xs: ref Slice[u32], factor: u32, on: compute.Target)
    -> Result[u32, ComputeError] {
    compute.map_reduce(
        on, xs,
        portable fn[factor](x: u32) { square_scaled(x, factor) },
        .WrappingSum,
    )
}
```

- Strict arithmetic remains the default. A strict parallel reduction's policy fixes its logical tree, not its launch geometry. Built-in `.WrappingSum` may regroup modulo width. Reassociation and flush-to-zero require an explicit relaxed floating-point policy at the operation/schedule boundary.
- TPU/tensor targets lower admitted bulk and tensor operations to their native operation set without requiring GPU warp primitives. Explicit target selection never silently falls back to CPU.

### Pairwise floating-point sum

`compute.map_reduce(on, input, transform, .PairwiseSum)` returns a host
`Result[F, ComputeError]` for a shared `portable fn(T) -> F` and a borrowed host
`ref Slice[T]`, where `T: Copy` and `F` is `f32` or `f64`. Its leaves are the
mapped values in slice-relative index order, regardless of the starting offset
in the backing storage. At each level, add
adjacent pairs `(0, 1), (2, 3), …`, using the lower index as the left operand,
and carry an unpaired last node unchanged to the next level. Repeat until one
node remains. There is no padding: an empty input yields positive zero without
invoking the transform, and a singleton yields its mapped value without any
addition.

Each addition uses strict scalar floating-point semantics, rounded to nearest
with ties to even in `F`. Addends are already `F` values; fusion cannot remove
rounding required by the transform or at any node. Signed zero and gradual
underflow still matter; there is no extra NaN payload guarantee beyond the
scalar operations. The policy fixes the rounding order, not the error versus
an exact sum. It is neither a serial fold nor an operation on arbitrary
chunk totals. A backend may allocate scratch space but need not issue one
dispatch per level or materialize a host list of leaves. It can compute
independent subtrees wherever it can preserve the specified result.

The [host-input transfer, staging and completion rules](#mapping-to-a-host-result)
apply: success returns a completed scalar, and failure does not publish a partial
total. A target path that cannot meet the strict operation contract must
reject at placement when known, otherwise return a typed refusal, even on
empty input. In particular, a tree shape alone does not make a path that
flushes subnormals eligible. This does not require launching work or probing
device health for an otherwise eligible empty input. The
[calibration caller](../specimens/parallel-compute/calibration.vro) uses the
same policy at either placement and keeps refusal distinct from its numerical
decision.

### Mapping to a host result

`compute.map_to_host(on, input, transform)` borrows a host `ref Slice[T]` and
returns `Result[List[U], ComputeError]`. The name says where the result is
available; `on` says where the work runs. The input is unchanged. On success
the result is independently owned, contains exactly one `U` per input element,
and preserves input order: the value at index `i` comes from `transform(input[i])`.
This describes the value at each index, not a serial invocation order or an `Equal` bound.
Mapping uses a shared `portable fn(T) -> U` callable with no observable
cross-element effects. `T` must be `Copy`: the map supplies a value per element
without taking ownership from the borrowed input. The completed `U` values
transfer into the result; `U` need not be `Copy` merely to be returned. Strict
numeric rules apply inside each operation.

- **Transfer eligibility.** Elements, results and by-value captures must have
  checked value representations that the path can transfer without retaining
  addresses, loans, resource handles or nontrivial cleanup. `Copy` alone is
  insufficient: a shared reference is `Copy` but cannot cross this boundary,
  including inside a record. Transfer preserves values, not necessarily
  host layout bytes. The shared source uses these constraints even with
  `.Cpu`. Checking the ceiling and the callable's dependencies is transitive;
  an unknown generic argument needs public evidence, not a look into a
  specialization or an assumption from `Copy` or a plain callable bound.
- **Allocation and completion.** The call may allocate the output and, on an
  accelerator, stage the input, dispatch work, and transfer the result back.
  It returns `Ok` only after the result is complete and no worker or transfer
  can still access the returned list. For this host-borrowing route the
  accelerator and its transfers access only storage owned by the backend
  until completion, including any host staging and copied environment.
  Admission must secure those owners before access can start; no DMA may
  borrow caller storage. A failed observation can therefore return `Err`
  without extending the caller's borrow, but cannot allow early reuse of
  possibly in-flight staging. No error publishes a partial list. The same
  staging and observation rules apply to the host-input reduction above.
- **Unsupported and empty inputs.** Inadmissible source dependencies are
  rejected. If the selected target cannot support the operation, diagnose
  at placement when statically known and otherwise return a typed refusal.
  Never execute on CPU instead. An eligible empty slice yields an empty list
  without element calls; it is not a way to bypass eligibility checks, a
  promise of device submission or a check of device health.

The [tone adjustment](../specimens/parallel-compute/tone.vro) composes two
pointwise steps in one callback, without asking a compiler to fuse two
submissions. A [palette adjustment](../specimens/parallel-compute/palette.vro)
captures an inline table by value. A helper may borrow the transferred table
from target-accessible storage during invocation; that is different from
capturing a reference to the original host table. A statically proved
in-range array index is not a potentially trapping operation. In this case a
losslessly widened `u8` is in range for a 256-entry array. A shorter table
needs a proof or an explicit checked lookup, not a silent clamp or fallback.

An opaque `portable fn` contract alone does not establish transfer eligibility
of its hidden environment. A named host helper can keep the representation
private while forming a checked capture where its type is known. A pipeline
that needs to retain buffers across independently placed stages is not expressed
by repeated host-result calls; use explicit residency where available. This
contract does not select a resident bulk composition API or generic bound syntax
for transfer eligibility.

### Count byte frequencies

`compute.histogram_u8(on, input)` borrows a host `ByteView` and returns
`Result[Array[int, 256], ComputeError]`. Bin `k` counts exactly the occurrences
of byte `k` in the supplied view. The caller passes no shared accumulator
or callback.

Counts are nonnegative and sum to `input.len()`, so each count fits `int`,
including when every sample selects one bin. The implementation may merge
private histograms or use atomic updates in any order. It must not wrap or
saturate counts or expose intermediate bins. A backend with narrower counters
can use `input.len()` as the worst-case bin bound, or prove smaller bounds for
partial histograms and merge them into wider totals. If it cannot establish
that its counters suffice, it may refuse before dispatch even when the actual
distribution would fit. Backend scratch allocation is allowed.

The [host-result admission and completion rules](#mapping-to-a-host-result)
apply. Accelerator staging copies only the bytes in the supplied view, not the
view descriptor or its backing outside that range. The operation retains no
caller loan on success or failure. An eligible empty slice yields 256 zeros
without requiring a launch; it does not make an unsupported target legal.
No partial histogram is returned on preparation, execution, or observation
failure.

For a value-only mapping of bytes to bytes, the host can redistribute each
input count to its mapped bin and add counts that collide. This is equivalent
to mapping every sample and counting, but processes only 256 input bins. The
[PGM exposure example](../specimens/parallel-compute/README.md#inspect-exposure-with-a-histogram)
uses that property; it does not need a callback at the placement boundary.
This operation does not define custom scatter reducers or a device-resident
histogram API.

### Level 2: Explicit GPU kernels and safe async submission

When low-level hardware control matters, the same language expresses tiled GPU kernels with checked layouts and convergent barriers:

```vero
kernel[gpu.workgroup] fn transpose_tile(
    b: gpu.Block[16, 16],
    src: Tile[u32, 16, 16, Device, Read],
    dst: Tile[u32, 16, 16, Device, Write],
) {
    let pending = b.stage[17](portable fn[src](r: Index[16], c: Index[16]) {
        src[r, c]
    })
    let tile = b.barrier(pending)
    b.write(dst, portable fn[tile](r: Index[16], c: Index[16]) {
        tile[c, r]
    })
}

fn transpose(g: ref Gpu, x: Buffer[u32, Host], rows: int, cols: int)
    -> Result[Buffer[u32, Host], ComputeError] {
    let grid = gpu.TileGrid[16, 16].transpose(rows, cols, x.len())?
    let src = g.upload_async(x)?.wait()?
    let dst = g.alloc_filled[u32](grid.element_count(), 0)?
    let submitted = g.submit_tiles_async(grid, transpose_tile, src, dst)
    let job = submitted.map_err(fn(refusal) { refusal.error })?
    let out = job.wait()?
    g.download_async(out)?.wait()
}
```

- **Linear readiness + uniform barrier convergence:** `b.stage[17]` produces a `PendingTile` that cannot be read until `b.barrier(pending)` establishes workgroup visibility; workgroup-uniform participation in the barrier is checked separately from the linear token. Per-lane callbacks cannot invoke workgroup barriers.
- **Validated extents and disjoint writes:** `TileGrid.transpose` validates nonnegative
  extents, their representable product, and exact `16×16` tiling (no partial tails).
  The source is row-major `rows × cols`; the destination is row-major `cols × rows`.
  Source tile `(tr, tc)` uses destination tile `(tc, tr)`, including for rectangular
  grids. Inside the tile, input `(i, j)` goes to output `(j, i)`. Row strides come
  from the respective layouts, not the tile width. Tile count is not element count.
  Submission checks both device identities, buffer lengths, layouts and disjoint
  destination tile writes before admission.

### Owned tile submission and completion

`submit_tiles_async` takes ownership of both buffers. For the same-element-type
route above, a refusal carries the actual handles:

```vero
pub struct RefusedTiles[T] {
    pub src: Buffer[T, Device],
    pub dst: Buffer[T, Device],
    pub error: ComputeError,
}
```

Refusal means no operation from this call was admitted and no retained access
from it can occur. The buffers are returned unchanged. The cause determines
whether resubmission makes sense; returning a handle does not promise that a
failed device is healthy. Once submission might have been admitted, return an
observation ticket, not the buffers. This includes ambiguous enqueue outcomes.
The queue holds the actual owners before external access can start.

`job.wait()` consumes the ticket and waits for its job, not unrelated work.
Success requires both quiescence and a valid complete result. Only then does
this route return `dst`; it does not return `src`. `ComputeError` distinguishes
execution failure from failure to observe completion. Neither returns a result or
a buffer for immediate reuse. Dropping the ticket simply abandons observation;
it does not wait, cancel work, or remove the queue's obligation to protect the
storage. The queue may reclaim either buffer only after a fence or equivalent
proof excludes further access. A target that cannot establish that proof must
keep the storage protected, including across device loss; it cannot admit a
route that would release it unsafely.

A [device-resident caller](../specimens/parallel-compute/main.vro) can preserve
submission refusal for recovery. The host convenience deliberately discards
refused owners with ordinary cleanup. Other APIs can offer a different quiescent
recovery policy; that requires its own contract. Borrowed async submission
instead uses the lexical `scope` drain rule: a normal exit, including `?`, cannot
return while the device can still access caller storage.

### Dependent passes in one owned job

One owned submission can contain dependent passes. Internal dispatch order
must establish visibility of the preceding writes and exclude earlier reads
before a later pass overwrites their source; a workgroup barrier is not a
dependency between dispatches. Success requires valid completion of **every**
pass and quiescence for the entire job. A fence or final-pass status alone
does not establish success of its predecessors. A backend may start dependent
work before the host has observed predecessor success only if the dependency
and access proofs hold even on failure. In particular, later passes cannot
rely on a predecessor's successful result for memory safety unless its success
has been established.

Refusal returns unchanged owners only when *no pass* could have been admitted.
If a later enqueue fails after possible admission, the operation still owes
an observation ticket, not an immediate return of either buffer. The normal
error, abandonment and quiescence rules apply to the entire job. The
[two-pass stencil](../specimens/parallel-compute/README.md#two-resident-stencil-passes)
uses this boundary without selecting a general queue-chaining or graph API.
