# Sprint 03: Ownership and effects

> Historical planning artifact. `ai/PLAN.md` and the 2026-08-11 language-first
> resolution supersede the allocator-region, capability, and `errdefer` tasks
> below. General v0 uses runtime-backed allocation, explicit dependencies, and
> unconditional `defer`/`Drop`.

Goal: representative resource-managing programs compile safely without visible
lifetimes, while invalid moves, borrows, escapes, allocation, and cleanup paths
produce local diagnostics.

### Task 1: Places, moves, and initialization

**Depends on:** Sprint 02

**Criteria:** Affine locals, `consume`, partial initialization, field drop
order, `Copy`, `Drop`, and `MaybeUninit` satisfy roadmap gates 13 and 15.

**Technical Notes:** Model places and projections explicitly. Reverse
initialization order drives destruction; custom `Drop` and `Copy` cannot coexist.

### Task 2: Borrow anchors and disjoint views

**Depends on:** Task 1

**Criteria:** Default shared borrows, exclusive `mut`, returned-borrow anchors,
and compiler-created disjoint spans reject every documented escape/alias case.

**Technical Notes:** V0 returned borrows anchor to `self` or one input. Do not
invent visible lifetimes or generalized borrowed-field relationships.

### Task 3: Closures and callable modes

**Depends on:** Tasks 1 and 2

**Criteria:** Capture ownership, once/mutable/shared call modes, callable arity,
non-escaping inference, and explicit `Closure.new` storage are verified.

**Technical Notes:** Generic closures stay unboxed; allocation occurs only at
the explicit erased-storage boundary. Async callable storage remains deferred.

### Task 4: Effects, allocators, and regions

**Depends on:** Tasks 1 and 2

**Criteria:** Capability inputs, allocation summaries, `@no_alloc`, hidden
allocator provenance, region escape, and fallible allocation satisfy gates 4,
6, and 12.

**Technical Notes:** Track allocator provenance on result components and task
storage. Unknown foreign effects are conservative, never inferred away.

### Task 5: Cleanup elaboration

**Depends on:** Tasks 1 and 4

**Criteria:** `defer`, `errdefer`, `Drop`, propagation, and deterministic exit
order are represented explicitly and covered on every normal exit path.

**Technical Notes:** Structured async epilogues precede synchronous cleanup;
region release follows drops. Traps do not run `errdefer`.
