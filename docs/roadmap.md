# Vero V2 roadmap

Vero is in a design-first phase. Finalize the [V2 language specification](spec/README.md),
[standard library contracts](stdlib.md), and
[complete specimens](README.md#contract-topics-and-combined-programs)
before resuming compiler implementation. The V1 prototype is paused while V2
design finalizes. Its [reference](language.md) and
[conformance record](conformance.md) describe the existing implementation and
its verified routes.

## Language design review

Start with an end-to-end synchronous CLI that reads bounded input, parses and
indexes records, and reports results. Include malformed input, allocation
refusal, and interrupted output. Follow one input through ownership,
abstraction, and cleanup in ordinary code and then after extracting a helper
across a module boundary.

For each contract, check that the specimen uses the selected spellings and
public bounds. Compare it with the closest standard API at the call site and
on refusal. Reduce ambiguous behavior to a [design witness](design-witnesses.md)
with a clear acceptance, rejection, or trace. Reconcile decisions at their
[document owner](README.md#document-owners). Use disposable runnable reductions
when implementation feasibility is itself the design question.

Finalize the design when the contracts agree across chapters and the standard
library, the complete programs have been reviewed against those contracts,
and remaining evaluations have an explicit disposition for the baseline.
Review accepted and rejected programs together, including diagnostics and
effects callers can observe.

## Open design evaluations

These alternatives remain unchosen. Compare them on a whole workload before
proposing changes to the baseline.

| Evaluation | Discriminating workload and decision |
|---|---|
| Parametric mutability | Extract a shared and an exclusive lookup from a record store across a module boundary. Compare paired `get` / `get_mut` APIs, an explicit abstraction, and a mutability parameter. Test whether callers can still see acquisition, clamping, origin variance, and exclusivity without multiplying API variants. |
| Overloads | Compare named constructors with overloads in a numeric converter and a typed input API. Include unsuffixed literals, contextual enum cases, imported candidates, and taking a function value. Require a stable callable identity and useful ambiguity reports. |
| Rich format specifications | Extend the [aligned tag report](../comparisons/probes/fields/README.md) to variable-length labels, Unicode columns, and a refusing writer. Compare typed formatting helpers with a format grammar. Measure traversal and allocation while preserving field evaluation order and exact output effects. |
| Bounded-stack tail calls | Write a streaming parser with an affine accumulator as a loop and as direct and mutually recursive state steps. Compare optional optimization with a guaranteed tail transfer. Check pending defers, destruction order, and references into the caller frame. |
| Stackless async | Compare scoped threads or stackful tasks with stackless tasks for many slow I/O connections under backpressure. Force cancellation at suspension, borrowed-buffer reuse, and partial output. Track suspended loans, abandonment order, memory per task, and quiescence. |

Use the [comparison map](../comparisons/README.md#select-reference-models)
for candidate countermodels and the
[comparative findings](../comparisons/contracts.md) for evidence and its limits.
A compiler gap leaves the selected contract in force.

## Future V2 implementation and qualification

Each slice includes the source behavior, checked representation, lowering, and
evidence needed to exercise it end to end. Keep one authoritative checked
program through native lowering. Establish the small hosted CPU route first,
then qualify other targets against their own admission and completion contracts.

### 1. Core ownership, origins, and lexical cleanup

Deliver uniform Copy-or-Move acquisition, first-class `ref` and `mut`,
`p.*`, known-input reborrowing, and call preparation. Carry explicit `'a`
origins through signatures and enforce output elision and regional access.
Implement lexical `defer`, non-publishing `Drop`, and outgoing-value
protection for fallthrough, propagation, return, and loop exits.

Qualify a bounded parser and a fixed-buffer page reader. Exercise wrong
descriptor-layer access, a retained child, a borrowed output with an unrelated
static input, and cleanup after early exit. Confirm execution order in the
actual native route.

### 2. Bounded checker and public guarantees

Finish finite place and loan tracking, definite readiness, and bounded
single-discriminant refinement. Carry checked `ensures` summaries for
outcomes and disjoint splits across imported interfaces. Exercise faulted
collection growth, exact write progress, and stage-reserve-commit batch
admission so that continuing state and returned owners remain observable.

Qualify moved errors, discarded and overwritten carriers, loop back edges,
and third-party wrapper parity. Measure checker work for growing counts of
independent results and repeating loops. Include conservative rejection
when precise proof is lost.

### 3. Generics, opacity, and erased dispatch

Complete rigid checking and proof forwarding for generic algorithms,
associated origin families, and inline `some` binders. Deliver
`opaque[..]` dependency checking and the simplified `dyn` interface,
including origin-indexed equations and erased destruction.

Qualify generic lending and ordinary iteration across cursor teardown, a
report adapter returning an opaque callback, and an erased handler whose
refusal can outlive both another dispatch and handler disposal. Check the
public result separately from the implementation body.

### 4. Compile-time control and placed execution

Implement check-once `comptime if` and `comptime for`, including symbolic
refinements, loop-carried readiness, and expansion limits. Deliver the
operational ceilings, address-space checks, and published `Transfer` proofs
needed for ordinary helper extraction on CPU and GPU.

Qualify scoped drain and deferred cleanup. Establish a CPU result and trace
for portable map, strict pairwise reduction, and byte histograms. Then
qualify each admitted GPU path, comparing results, staged copies, layout,
and refusal. Include tiled transpose, dependent dispatches, and uncertain
enqueue outcomes. Test completion and storage reclamation on the route
that actually submitted the work.

### 5. Tooling and incremental builds

Expose checked public facts through inspection and diagnostics. Include
anonymous binders, opaque dependencies, access plans, and the reason a
move, loan, or origin fails. Carry the same checked interfaces into stable
dependency artifacts. Add incremental checking and builds with declared
inputs and deterministic invalidation.

Compare clean and incremental results after changes to private bodies,
public types, and published guarantees. Track wall time, checker work,
memory, artifact size, and cache behavior on representative edit loops.
Keep reproducible measurements with their source and platform boundaries.

## Qualification paths through existing programs

Use the [V2 specimen map](README.md#contract-topics-and-combined-programs) to
select source and mutations for each slice. The [V1 examples](../examples/README.md)
can supply runnable baselines and input/output comparisons. Record qualified
V2 routes with their checker and backend revision, commands, tested targets,
and actual outcomes. Advance support claims only when the relevant route runs.
