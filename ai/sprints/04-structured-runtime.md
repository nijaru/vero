# Sprint 04: Backend and foreign boundaries; concurrency later

Goal: preserve Kero ownership, effect, source, and ABI contracts through the
supported provider/backend boundary while keeping the general-program v0
single-threaded. Unsafe/C FFI and backend preservation can support the stable
CPU core; structured concurrency, channels, atomics, and async runtime work are
post-v0 unless a real workload reopens them.

The demo is a typed Kero program using one validated foreign/provider call and
one native lowering path with preserved origins and ownership facts.

### Task 1: Preserve Kero facts through the supported backend/provider
boundary

**Depends on:** Sprint 03

**Criteria:** Source locations, ownership, no-alias spans, allocation effects,
strict scalar numerics, and supported provider calls survive the selected
Mojo/MLIR boundary; emitted artifacts reject rather than guess unsupported
behavior.

**Technical Notes:** Run the shared backend conformance suite. An adapter must
reject an unpreserved Kero contract rather than approximate it silently.

### Task 2: Unsafe and C/provider FFI boundary

**Depends on:** Sprint 03

**Criteria:** Enumerated unsafe operations retain ordinary checking; one safe C
or provider wrapper proves span access/no-capture, initialization, no-unwind,
ownership, and ABI rules.

**Technical Notes:** Unsafe enables enumerated operations only. Use
`MaybeUninit` for out-pointers and a shim for foreign unwinding behavior.

### Task 3: Post-v0 structured runtime track

**Depends on:** Stable CPU core and a concrete async/service workload

**Criteria:** Cold tasks, `async let`, task groups, cancellation, channels,
`Send`/`Sync`, atomics, shared mutation, and async cleanup pass the existing
schedule and teardown gates without becoming stable-core prerequisites.

**Technical Notes:** Keep the design and fixtures available, but do not spend
critical-path implementation effort here until a real Kero workload justifies
it. Task legality must remain scheduler-independent and preserve ownership at
cancellation commit points.

