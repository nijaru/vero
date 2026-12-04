# Language constitution

Vero is a general-purpose language for humans and agents. Ordinary code should
read naturally, and demanding code should be able to control representation,
allocation, and execution within the same language.

The [language specification](spec/README.md) defines accepted semantics.
The [language reference](language.md) describes compiler support.
The [roadmap](roadmap.md) sequences delivery, and
[conformance](conformance.md) records verification requirements and evidence.

## Decision priorities

- Choose memory safety, type safety, and defined failure behavior first.
- Balance modular reasoning, ordinary composition, readable source and
  diagnostics, predictable runtime costs, and responsive checking.
- Judge changes on useful programs and realistic refactors. Account for source
  effort, reasoning burden, runtime cost, and implementation complexity.
- Treat compiler latency, memory, and disk use as product requirements.
- Preserve freestanding use without imposing freestanding ceremony on ordinary
  hosted code. Keep systems control available across application domains.

## Source and abstraction

Prefer one canonical spelling for each construct. Preserve evaluation, ownership,
and destruction timing across formatting edits that keep statement boundaries.

Support imperative mutation, expression-oriented control, higher-order functions,
and data-oriented compute within one model. Require visible operations when
owning, aliasing, or cost would otherwise be surprising. Infer locally determined
types and origins without introducing cloning, boxing, lifetime extension, error
conversion, or a different capture policy.

Affine ownership applies equally to locals, aggregate fields, captures, and
generic parameters. Proved structural Copy duplicates a value and preserves any
embedded loans. Retaining a managed owner or cloning an allocation is explicit.
An unconstrained generic value supports ordinary movement and disposal.

Binding writability, referent access, and validity are separate. Use the same
reference types in all positions. Concise access preserves the distinction between
using a referent, reborrowing it, and transferring or rebinding its descriptor.
Explicit origins name validity relationships. Checked projections and public
split contracts establish disjointness.

Check abstractions against published contracts. A caller's permissions follow
declared types, bounds, and checked guarantees. Private implementation choices
may improve optimization. Generic checking remains valid for every admitted
substitution. Public effects and structural facts survive helper extraction and
independent compilation.

Require bounded, polynomial static loan analysis. Track retained loans through
values and surviving storage. Expose useful bounded outcome and disjointness
guarantees to ordinary library authors through checked interfaces, including
wrappers. Keep routine code free of checker-specific proof scaffolding.

Libraries own collection, text, I/O, and application policy. Compiler-known
operations have explicit contracts that compose with ordinary functions and
wrappers. Standard library APIs use consistent names and document their costs.
See [standard library APIs and conventions](stdlib.md).

## Memory, failure, and cost

Recoverable failure is an ordinary typed outcome. Construction, propagation, and
recovery preserve resource identity and specify the state available for retry.
Completed assignments and external effects survive a later failure unless an
operation promises a specific unchanged-on-refusal state.

Normal control exits protect outgoing values, then perform deterministic lexical
cleanup. Late-use `defer` acts on the slots visible at registration and checks
access where it runs. Custom `Drop` cannot publish loans into surviving storage.
Last borrow use and owner destruction are distinct. Traps terminate without
unwinding.

Explicit completion establishes flush, close, commit, durability, or external
quiescence according to its contract. Dropping a handle or requesting
cancellation cannot authorize reuse while an external agent can still access
storage. Callers can distinguish completion failure from work already performed.

Hosted conveniences may allocate and terminate on allocation refusal. Offer
recoverable primitives that report refusal without allocating an error or
discarding an unaccepted owner. Keep allocator policy with the owner and make
allocation, duplication, dispatch, scanning, and completion costs predictable.

Shared ownership, interior mutation, and dynamic dispatch are explicit
abstractions. Each preserves the access, validity, and cleanup obligations of
values it stores or exposes.

## Numbers, representation, and trust

Distinguish native indices and counts from fixed-width data. Define evaluation
order, bounds, overflow, shifts, rounding, and conversions independently of build
mode. Relaxed numerical behavior requires an explicit contract.

Distinguish raw bytes from validated text. Expose the units of positions and
lengths. Keep validation, copying, and the costs of constructing views visible
in the relevant API contracts.

Keep portable value semantics separate from ABI and storage layout. Safe
references, raw addresses, foreign memory, uninitialized storage, interior
mutation, and MMIO each require a defined access contract. Derive optimization
assumptions from checked semantics, target representation, and trusted runtime
guarantees.

## Concurrency and compute

Preserve ordinary functions, structured data, generics, and helper composition
across CPUs and accelerators where their contracts permit. Target capabilities
include transitive calls, captures, and cleanup. Make specialized control
available while keeping launch geometry, transfers, and synchronization out of
routine code where a library policy can specify them.

Track thread access, memory spaces, representation eligibility, and asynchronous
completion separately. Ownership or a protected loan must cover every agent
that can still access storage. Placement preserves declared effects, numerics,
failure, and completion boundaries.

## Delivery and evidence

Use complete examples with ordinary use, recovery, and realistic refactors to
test language choices together. Check public interfaces, evaluation, ownership,
failure, cleanup, and exposed cost at the point where users rely on them.

Keep one authoritative checked program through lowering. Preserve its semantic
facts through internal representations. Do not recover meaning by rescanning
source or rechecking specialized bodies under favorable substitutions.

Use prototypes to test feasibility and benchmarks to substantiate costs. Use
adversarial controls, diagnostics review, and native execution to qualify the
routes actually exercised. Distinguish an invalid program, an implementation
gap, and a deliberately unsupported facility.

Delivery order bounds qualification. CPU-first delivery leaves the concurrency,
foreign-memory, and accelerator contracts accountable to their own concrete
evidence. Early workloads guide sequencing while the language remains general.

Revisit adopted decisions when evidence exposes a safety, composition,
readability, or cost problem. Correct the governing contract explicitly, then
migrate affected callers, implementation, and qualification evidence.
