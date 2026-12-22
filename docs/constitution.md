# Language constitution

**The complexity a programmer encounters should be proportional to the
complexity of the problem they are solving.**

Vero is a general-purpose native language for tools, libraries, concurrent
services, and data-parallel compute. Someone writing a file filter should not
have to choose a scheduler or learn lifetime parameter syntax. Someone keeping
part of a buffer across reads must be able to see what keeps the storage alive
and what a copy costs. Both should be writing the same language.

## Core thesis

1. **Start small, scale without rewriting.** Run a single file; add modules,
   explicit storage, concurrency, or SIMD/GPU compute when the problem calls
   for them. An advanced feature must justify every obligation it places on
   ordinary code.
2. **Reason from the interface.** A reader—human or coding agent—must be able
   to predict mutation, view retention, failure, and cleanup from public
   signatures alone. Changing a private body must never silently break callers.
3. **Rely on safety.** Safe code preserves memory safety, type safety, and
   data-race freedom. Reject invalid operations statically or define a safe
   runtime outcome. Mark trust boundaries explicitly (`unsafe`, `extern "C"`).
4. **Make consequential costs legible.** Copying, allocation, sharing,
   blocking, narrowing/rounding, and device transfers are visible at the
   operation. Do not rely on an optimizer to rescue an inherently expensive
   abstraction.
5. **One checked account of meaning.** Check generics once under declared
   bounds; never rescan source for semantics or recheck specialized bodies.
   Diagnostics and machine inspection (`vero inspect --api`, `vero lsp`) expose
   the exact same checked facts.
6. **Prompt, dependable feedback.** Measure compile time, edit latency,
   memory, and runtime on complete applications—not isolated microbenchmarks.

## How to choose between designs

- **Judge the whole edit.** Evaluate writing, reading, and changing across
  module boundaries, including a plausible wrong edit and its diagnostic.
- **Evaluate as if equally implemented.** Ignore implementation effort,
  migration cost, and sunk work when selecting semantics. Count what users
  must learn, read, change, and maintain, plus safety and runtime cost.
- **One composable rule over paired convenience twins.** Prefer orthogonal
  primitives (`widen`/`exact`/`round_to`, `.or_trap()`, `Mut[T]`) over
  combinatorial method families (`from`/`try_from`/`from_trunc`/`read_u*_le`).
- **Explicitness by predictability, not annotation count.** Infer facts
  already settled by syntax and public rules; keep consequential changes of
  authority, retention, failure, or precision visible.
- **Keep proposals separate from contracts.** Put unsettled designs in
  [docs/design/](design/README.md); update [docs/spec/](spec/README.md) and
  [docs/stdlib.md](stdlib.md) once adopted.
