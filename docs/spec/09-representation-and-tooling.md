# 9. Checked Representation, Optimization, and Tooling

## One authoritative checked program

The frontend produces **one authoritative checked program** containing:
- Resolved declaration identities, symbolic types, bounds, and published structural properties (`Copy`, `Send`, `Share`, variance, `Uninhabited`, `Drop`).
- Fixed call plans: prepared argument types, bounded shared-input views, call-site exclusive reborrows, reservations, `dyn` coercions, and filled constant defaults.
- Place initialization state, region/field loans, origin proofs, closure captures, and deterministic cleanup schedules.
- Resolved numeric intrinsics, operational ceilings (`portable`/`kernel`), and memory spaces.

Lowering (MLIR/LLVM or accelerator backends) may introduce internal IR stages, **never** reparse source, recheck generic bodies under concrete substitutions, or invent a second semantic model. Origins erase after checking. Build mode (`debug`/`release`), caching, and optimization flags never change source acceptance, checked arithmetic, evaluation order, or observable cleanup.

## Operational aliasing and optimization boundaries

- Source reference spelling alone does not authorize arbitrary LLVM `noalias`/`readonly` metadata (especially across reservations, `BorrowCell`/`Atomic`, or FFI). Optimizer attributes must be jointly justified by the checked contract, representation, and runtime.
- **Effects and speculation:** Read-only access, `Copy`, and empty error types do not prove purity or safe speculation. Checked arithmetic can trap; `(MAX + 1) - 1` cannot be rewritten to `MAX`. Fusion, recomputation, and parallelization require explicit semantic permission (such as `portable fn` with a recomputation-permitting schedule).
- **Hosted storage optimization:** The compiler may elide, stack-place, or combine hosted heap allocations (`List`, `Box`, `Text`) only while preserving value semantics, source-valid borrowing, deterministic `Drop` ordering, and preflight/reservation contracts. Contingent OOM outcomes on remaining allocations may change, but deterministic capacity-overflow refusals and negative-input traps never change, and a covered `try_reserve` insertion must never become newly fallible.
- **Future FFI / raw memory:** Safe references, raw pointers, uninitialized storage, foreign memory, and MMIO keep separate contracts; portable Vero types never inherit an implicit C or Rust ABI.

## Diagnostics contract

Diagnostics distinguish four failure classes clearly:
1. **Invalid source** (syntax, type, ownership, region/loan conflict, ceiling violation).
2. **Unsupported feature** (unimplemented accepted contract).
3. **Implementation limit** (e.g., const-eval work budget or type-normalization depth).
4. **Toolchain / target failure** (missing linker, backend, or device capability).

Ownership and borrow diagnostics identify the originating move/borrow/reservation, the affected place or `region`, and the conflicting use or destructor with related source spans. Diagnostics never silently suggest cloning, boxing, or unsafe escapes as an unacknowledged semantic repair.

## Checked-interface inspection (`vero inspect`)

`vero inspect SOURCE` exposes the exact checked program for humans, editors, and coding agents without running native lowering or requiring `main`:

- **Default:** Prints the target module's public declarations, `pub region`s, exported aliases, and published structural properties (`Copy`, `Send`, `Share`, variance, operational ceilings).
- **`--decl NAME`** (or `Type.method`): Inspects a declaration in the target module (including private declarations in the current root; public-only across dependency roots).
- **`--at LINE:COLUMN`:** Inspects the innermost checked AST node, showing inferred types, selected method/trait/constructor, call-site borrow/reborrow/reservation plan, closure capture list and order, and any `dyn` coercion.
- **`--json`:** Emits machine-readable structured facts from the exact same semantic projection.
- **`--api`:** Emits a deterministic, span-free, versioned JSON **public-interface artifact** suitable for API diffing, separate compilation, and incremental build invalidation (mutually exclusive with `--decl`/`--at`/`--json`).

`vero inspect` reports checked symbolic facts—never favorable concrete instantiations, private body internals, or solver-internal IDs.
