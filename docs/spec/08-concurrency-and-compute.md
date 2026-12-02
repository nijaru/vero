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

High-level bulk operations (`compute.map`, `parallel_for`, `map_reduce`, `scan`, and tensor operations) describe logical data-parallel work separately from target placement (`compute.Target`: `.Cpu`, `.Gpu(g)`, `.Tensor(t)`) and optional scheduling/tiling policies:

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

- Strict arithmetic remains the default: a strict parallel reduction specifies a deterministic logical tree; built-in `.WrappingSum` may regroup modulo width; relaxed floating-point policies (reassociation, flush-to-zero) must be explicitly opted into at the operation/schedule boundary.
- TPU/tensor targets lower admitted bulk and tensor operations to their native operation set without requiring GPU warp primitives. Explicit target selection never silently falls back to CPU.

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
