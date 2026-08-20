---
updated: 2026-07-21
summary: Borrow inference, ownership models, and Kero's middle-path memory design
status: active
---

# Ownership and Borrow Inference

## Findings

### Morphic's borrow inference algorithm (OOPSLA 2026)

Brandon, Driscoll, Dai, Ragan-Kelley, Milano, Aiken — MIT/Stanford/Princeton.
DOI: 10.1145/3798221

Fully-automatic inference of borrows with lifetimes for pure functional programs. No user annotations. If inference can't type the program with borrows alone, it inserts the minimum refcount operations needed.

**3-phase algorithm:**

1. **Lift** — annotate source program with "resource variables" tracking ownership at every variable occurrence
2. **Solve** (iterated fixed point):
   - Approximate lifetimes (conservative escape analysis)
   - Mode inference (`•` owned vs `&` borrowed) based on escape constraints
   - Precise lifetimes given mode assignment
3. **Reify** — convert to linear target: owned non-final → `dup`, owned final → `move`, borrowed → free

Lifetimes are **trees** (not intervals), allowing non-lexical lifetimes that end mid-basic-block. Solver is Datalog over a finite lattice — guaranteed to terminate.

**Benchmark results vs. Perceus baseline:**

| Benchmark | Dups eliminated | Speedup |
|-----------|----------------|---------|
| calc (parser) | 100% | 2.67× |
| parse_json | 100% | 3.01× |
| text_stats | 100% | 1.91× |
| words_trie | 100% | 1.29× |
| deriv | 98.4% | 2.52× |
| nqueens_iterative | 92.2% | 1.03× |
| rbtree | 84.2% | 1.56× |
| lisp (interpreter) | 85.1% | 1.41× |
| cfold | 75.6% | 1.15× |
| nqueens_functional | 0% | 1.00× |
| primes_sieve | 0% | 1.02× |

Geomean: 1.48× speedup. Parser/JSON see 2.5–3× (60%+ of time was refcount ops).

**Key techniques:**
- **Mode specialization** — generate multiple function versions for different caller modes (borrow vs owned). Prevents one forced-ownership call site from degrading all others.
- **Lambda Set Specialization (LSS)** — defunctionalize higher-order code before inference. Avoids "poisoning problem" where one bad call site ruins inference globally.
- **Storage vs. access modes** for nested rc types — separate tracking of "where can I store a borrow" vs "where can I borrow from"

### Limitations

1. **Shared borrows only.** Paper: "The problem of inference is ill-posed in a context where the target language has exclusive borrows, but the source language does not." Kero has `mut` (exclusive).
2. **Pure functional setting.** No mutation, no side effects. Kero is impure.
3. **Only RCs arrays and recursive types.** Everything else is stack-allocated. Kero's ownership applies to all resource types.
4. **No proof of completeness.** They don't prove inference always finds a dup-free solution if one exists.

### Mojo's ownership model

- `borrowed` is the default parameter convention (implicit)
- `owned` and `inout` (`mut`) are explicit
- No lifetime annotations in user syntax — tracked internally via MLIR
- Call sites are annotation-free
- See [mojo.md](mojo.md) for full details

### Perceus (PLDI 2021) — baseline algorithm

Reinking, Xie, de Moura, Leijen (Microsoft Research). Garbage-free reference counting. No borrowing — all modes owned. Elides refcounts only at move points (last syntactic occurrence). Reuse optimization pairs destructor + constructor for in-place update when refcount=1.

### Pure Borrow (PLDI 2026)

Matsushita, Ishii (Kyoto University). Rust-style borrowing as a *library* in Linear Haskell. Parallel state mutation with affine mutable references inside pure computation. Shows borrowing can be layered on linear types without compiler changes.

### Frame-limited reuse (Lorenzen/Leijen, MSR 2022)

Extended Perceus: peak memory is at most `C × stack_depth` higher than garbage-free. Drop-guided reuse is simpler/more robust than previous reuse analysis. Implemented in Koka.

## Historical applied path before general-v0

### Design decision: borrow by default, infer locals, explicit mut/owned

Kero's parameter conventions should mirror Mojo's ergonomics:

```
fn dot(a: Vec[F32], b: Vec[F32]) -> F32:
    # a and b are borrowed by default
    ...

fn push(mut self, item: T):
    # mut is explicit — rare and semantically important
    ...

fn consume(owned data: Buffer):
    # owned is explicit — rarest convention
    ...
```

**Why:**
- `borrowed` is the most common convention (~80% of parameters). Making it the default eliminates most annotations.
- `mut` and `owned` are rare and semantically load-bearing. Explicit markers are worth the cost.
- Zero performance cost — this is purely syntactic sugar.
- Matches Mojo's model, which is validated by real-world usage.

### Local variable inference

Within function bodies, the compiler should infer borrow vs owned for local variables:

```
fn process(data: Vec[F32]):
    let x = data[0]       # inferred: x borrows data[0], no copy
    let y = data[1]       # same
    let result = x + y    # no refcount ops
```

**Fallback strategy:** If inference can't prove a borrow is safe, emit a diagnostic asking for explicit annotation. Do NOT fall back to refcount (Morphic-style). This keeps performance deterministic.

### What Kero doesn't need from Morphic

- **Refcount fallback.** Kero has explicit annotations as the escape hatch. No need for silent refcount insertion.
- **Full parameter inference.** Kero's explicit `mut`/`owned` at function boundaries is better for API clarity.
- **Pure functional setting.** Kero is impure. The inference algorithm needs adaptation for mutation points.

### What Kero can use from Morphic

- **Mode specialization.** Generate specialized function versions when callers use different modes.
- **Lifetime-as-tree representation.** More expressive than lexical regions for non-lexical lifetimes.
- **The fixed-point solver architecture.** Approximate lifetimes → modes → precise lifetimes is a clean pipeline.

## Current general-v0 resolution (2026-08-11)

The language-first pass keeps the useful ownership core: parameters share-borrow
by default; `mut`, ownership-taking parameters, and `consume` make exclusive
access and transfer visible; local lifetimes remain compiler-inferred; and
stored fields and enum payloads own by default while rejecting `borrow`, `mut`,
and redundant `owned`. `Drop` and unconditional `defer` provide the one cleanup
model.

The July research below remains evidence for later profiles, not the current
source contract. General-v0 has runtime-backed allocation, verified
`@no_alloc`, and ordinary typed dependencies. It has no user-visible regions,
allocator/capability providers, injected lexical cancellation, async/task
ownership, `Shared`/`Weak`, or source `errdefer`. Richer borrowed iteration,
region design, and ownership extensions remain workload-gated future research.

## Open Questions

1. Can the Morphic algorithm be extended to handle exclusive borrows (`mut`)? One approach: treat `mut` as "borrow that must be the only borrow" — adds exclusivity constraint to mode solver.
2. How should a later region profile interact with borrow inference while keeping region escape and destruction explicit?
3. Should Kero do mode specialization? Increases code size and compilation time. Worth it if it eliminates significant refcount overhead.
4. Is "never infer `mut`" the right long-term call, or should local `mut` be inferred within function bodies?

## Sources

- https://theory.stanford.edu/~aiken/publications/papers/oopsla26.pdf (Morphic paper, 27 pages)
- https://morphic-lang.org/
- https://pldi26.sigplan.org/details/pldi-2026-papers/16/ (Pure Borrow)
- https://www.microsoft.com/en-us/research/publication/perceus-garbage-free-reference-counting-with-reuse/
- https://antonlorenzen.de/master_thesis_perceus_borrowing.pdf
- https://www.microsoft.com/en-us/research/wp-content/uploads/2021/11/flreuse-tr.pdf

## 2026-07-21 comparison addendum

The broader design pass confirms that Kero should accept a complex semantic
core while keeping one canonical everyday path. Mojo validates borrow-by-
default calls and explicit `mut`/owned boundaries, but its advanced origin
parameters are exactly the kind of lifetime surface Kero should keep behind
compiler facts in v0. Swift's borrowing/consuming and explicit `copy` support
the Kero choice to make performance-significant transfers visible. Austral's
restricted borrowing is a useful warning that a simpler checker may be more
valuable than maximum borrowed-expression generality. Vale supports lexical
regions as a clear bulk-lifetime boundary; Pony shows that a full capability
lattice is sound but hard to learn; Zig and Odin show why allocator and
safety-profile choices must be explicit; Gleam shows the ergonomic benefit of
immutable data and structured actors; Koka's effect rows are powerful but too
large a v0 commitment; Move's `copy`/`drop`/`store`/`key` abilities support
explicit resource authority without requiring a general ability lattice; and
Fil-C is a useful runtime-hardening reference, not a replacement for static
ownership.

The July comparison addendum remains historical evidence. The current
resolution retains last-use local borrows with explicit hard boundaries, owned
use of `Copy` values versus `consume` for affine values, borrowed arithmetic,
explicit consuming/in-place methods, and no lifetime syntax. It supersedes the
addendum's lexical provider captures and injected `Cancellation` with ordinary
typed dependencies. General multi-source borrowed iteration and richer
provenance remain evidence-gated rather than being solved by syntax copied from
Mojo or Rust.

Additional sources:

- https://mojolang.org/docs/manual/values/ownership/
- https://mojolang.org/docs/manual/values/lifetimes/
- https://docs.swift.org/swift-book/documentation/the-swift-programming-language/declarations/
- https://austral-lang.org/spec/spec.html
- https://vale.dev/guide/regions
- https://www.ponylang.io/learn/reference-capabilities/
- https://ziglang.org/documentation/0.10.0/
- https://gleam.run/
- https://koka-lang.github.io/koka/doc/book.html
- https://move-language.github.io/move/abilities.html
- https://fil-c.org/
