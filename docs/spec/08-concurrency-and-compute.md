# 8. Concurrency and Compute

Examples in this chapter use V2 specification syntax.

A placed operation needs four independent proofs.

1. **Ownership and access.** Storage is ready, and every read, write, transfer,
   and cleanup satisfies the place and loan rules in Chapters 2–4.
2. **Thread safety.** Cross-thread ownership and shared access satisfy `Send`
   and `Share` respectively.
3. **Memory space.** Each access is valid in the executing address space.
   Cross-space values and environments satisfy `Transfer`.
4. **Operational ceiling.** All executed operations fit the public target
   capabilities, including calls, captures, and cleanup.

**Quiescence invariant.** Any worker or external agent that can still access
storage must own it or hold access protected by a loan until quiescence is
proved. Admission establishes protection before any access can start.

## Thread safety and synchronization

`Send` allows ownership and destruction to pass to another thread. `Share`
allows concurrent shared access through `ref T`. The checker derives these
facts through fields, variants, and closure captures, using public bounds
for unknown types. Safe code cannot assert them manually. An opaque producer
publishes the markers its callers can rely on.

| Type | `Send` | `Share` |
|---|---|---|
| `ref T` | If `T: Share` | If `T: Share` |
| `mut T` | If `T: Send` | If `T: Share` |
| `Shared[T]`, `Weak[T]` | No | No |
| `Arc[T]`, `ArcWeak[T]` | If `T: Send + Share` | If `T: Send + Share` |
| `BorrowCell[T]` | If `T: Send` and no guard is live | No |
| `Mutex[T]` | If `T: Send` | If `T: Send` |
| `Atomic[T]` | Yes for supported scalars | Yes for supported scalars |

`Arc` uses atomic reference counts, requires `T: 'static`, and retains
another handle explicitly through `.share()`. `Mutex` grants exclusive
access through a thread-confined guard. Shared access to an exclusive
descriptor cannot grant exclusive access to its referent. `Atomic` provides
sequentially consistent baseline operations.

<a id="structured-concurrency-scope-and-spawn"></a>

## Structured concurrency

`scope s { ... }` introduces a lexical region with a thread-confined
registrar. `s.spawn(task)` acquires a `Send` consuming callable and
registers its captured owners and loans before launching. Borrowed
storage must outlive the scope drain. An observed cross-thread result requires `Send`.
Destroy an unobserved result that lacks `Send` on the worker before drain.

```vero
fn bump(count: mut u32) {
    count.* = count.*.wrapping_add(1)
}

fn bump_pair(xs: mut Slice[u32]) -> Result[void, SpawnError] {
    let (left, right) = xs.split_at_mut(1)
    scope s {
        s.spawn(consume fn[move left]() { bump(mut left[0]) })?
        s.spawn(consume fn[move right]() { bump(mut right[0]) })?
    }
    Ok(())
}
```

For a slice of length at least two, the split proves the two writes
disjoint. On fallthrough or any normal control exit crossing the scope,
including `return`, `break`, `continue`, and `?`, scope-local cleanup and defers run
with task loans still protected. The registrar then joins all admitted
tasks and finishes their cleanup before outer cleanup or reuse.
Dropping a join ticket abandons result observation. It leaves the drain
obligation with the scope. Detached spawn is a separate API requiring a
`Send` environment valid for `'static`.

Threads and stackful tasks run ordinary functions. Scoped execution and
device submission require no `async` or `await` function coloring.

## Memory spaces and transfer

`Space` identifies addressability in `Host`, `Device`, `Workgroup`, or
`Local` storage. An origin such as `'a` bounds validity. An access must
satisfy both. Device storage is accessible only from its admitted device
or through explicit host transfer operations. A host-side device handle
does not grant a host reference to the payload. Workgroup and lane-local
storage cannot escape their execution region.

`Transfer` is a checked structural marker for values that can cross memory
spaces while preserving their value, without retaining a source address,
loan, resource handle, or nontrivial cleanup obligation. The checker uses
stored fields, active payload types, and closure environments. Scalars and
inline aggregates of transferable components can satisfy it. Transfer can
change layout bytes. A target still needs a supported representation and
transfer path. Safe libraries may prove and forward the marker from public
facts, including through opaque results.

`Copy` governs duplication. `Send` governs ownership across threads.
Neither proves `Transfer`. A shared `ref T` is `Copy` and, when `T: Share`,
`Share`, yet cannot transfer a host address to a device. A placed helper
may borrow a captured value after it has been transferred into addressable
storage.

```vero
pub fn scaler(factor: u32) -> opaque (portable fn(u32) -> u32 + Transfer) {
    portable fn[factor](x: u32) { x.wrapping_mul(factor) }
}
```

Parallel writes require disjoint access or a checked synchronization
operation. A disjoint split preserves its proof through a public interface.
A workgroup collective also requires uniform participation in the same
collective sequence across participating lanes. A readiness token proves
data readiness only. A lane-varying branch or per-lane callback cannot
supply a uniform barrier call.

## Operational ceilings

`portable fn` excludes host I/O, dynamic allocation, blocking, recursion,
and potentially trapping operations. It requires bounded loops and local
storage. `kernel[profile] fn` supplies a launch interface and adds the
capabilities declared by the profile. A helper can publish the same
profile's ceiling with `portable[profile] fn`.

```vero
kernel[gpu.workgroup] fn fill[const N: int](
    b: gpu.Block[16, 16], dst: Tile[u32, 16, 16, Device, Write],
) {
    let value = comptime if N == 16 { 16u32 } else { 0u32 }
    b.write(dst, portable fn[value](r: Index[16], c: Index[16]) { value })
}
```

Checking is transitive over argument preparation, direct and indirect
calls, captures and their addressability, and all cleanup paths, even
when a callable goes unused. The portable baseline requires proven
trivial cleanup. Indirect calls require a public compatible bound and a
bounded callee set. Diagnose a statically unsupported placement and report
a typed refusal when support can only be determined at runtime. An explicit
placement cannot fall back to the host.

Strict scalar arithmetic applies by default. Relaxed numerics, fusion, and
recomputation require explicit permission in the operation or schedule
contract. The permission must account for rounding, evaluation, and effects.

<a id="owned-tile-submission-and-completion"></a>

## Admission and quiescence

A pre-admission refusal returns the unchanged owners when the operation
takes ownership. Once admission is possible, including ambiguous enqueue
outcomes, every backing owner or loan remains protected until a fence or
equivalent proof excludes further access. Ticket drop, cancellation, and
observation failure leave that obligation in force. Traps do not unwind.
A borrowing route that can outlive abnormal process termination requires
a runtime or driver guarantee such as a fence, reset, or page quarantine.

Dependent passes require visibility of earlier writes and completion of
earlier reads before conflicting writes. Workgroup barriers do not order
separate dispatches. Success requires valid completion of every pass and
quiescence for the entire job. A later enqueue failure after possible
admission still follows the admitted-job contract.

<a id="mapping-to-a-host-result"></a> <a id="count-byte-frequencies"></a> <a id="level-2-explicit-gpu-kernels-and-safe-async-submission"></a>

The standard library specifies
[host-result staging](../stdlib.md#mapping-to-a-host-result),
[byte histograms](../stdlib.md#byte-histogram), and
[tiled transpose](../stdlib.md#gpu-tiled-transpose).
