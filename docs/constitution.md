# Language constitution

Vero aims to be a state-of-the-art general-purpose programming language for
humans and agents: expressive, high-performance, correct, and safe. Ordinary
code should read naturally, and demanding abstractions should remain expressible
without fighting the language. Systems control is a capability, not a target
market. A project should be able to use high-level abstractions and take control
of representation and execution where it matters, in the same language.

A hosted runtime or managed library must not be mandatory for freestanding code,
and low-level control must not make ordinary code needlessly ceremonial. CPU-first
delivery bounds qualification, not design. Example projects test design choices;
they neither define Vero's audience nor prescribe the language.

[Language specification](spec/README.md) (indexed via [core-design.md](core-design.md))
owns the accepted language contracts.
[Language reference](language.md) owns implemented behavior, which still differs
from those contracts. [Roadmap](roadmap.md) owns migration and delivery order;
[verification](conformance.md) owns source-specific qualification. Research and
old commits are evidence, not competing specifications.

## Decision priorities

Choose memory/type safety and defined failure behavior first. Within those
constraints, balance modular reasoning, ordinary safe composition, readable source
and diagnostics, predictable runtime cost, and compiler responsiveness. No single
measure—brevity, explicitness, feature count, or benchmark throughput—stands in for
a useful language. Debugging and bounded compiler memory/disk use are product
requirements, not costs excused by static safety. Measure ordinary edit/check/run
workflows as well as optimized execution.

Judge coherence, elegance, consistency and expressiveness by whether they help
people read, write, understand and refactor useful programs, not as independent
boxes to check. Complexity needs a concrete benefit in those programs. Compare
coherent alternatives, including their source ceremony, reasoning burden, runtime
behavior, and implementation cost; moving the burden from one layer to another
does not remove it. Prefer common mechanisms where they compose well, but do not
preserve an inadequate abstraction merely to avoid a
justified change. Familiarity and concise syntax help when their meaning remains
predictable, not when they hide consequential ownership changes.

The accepted direction is an affine value language. Ordinary place acquisition
duplicates when Copy is proved and otherwise transfers ownership; fresh values
flow without another acquisition. Copy is structural; retaining a second managed
owner is explicit. Shared and exclusive access use explicit borrowed
types. Local binding writability is separate from referent access. Nominal Copy is
a positive checked promise; affinity does not imply a destructor, compulsory
completion, or a must-use obligation.

Ordinary function acceptance depends on the declared interface and the caller's
local state, not stronger permission inferred from a private body. Type-derived
public properties such as variance and conditional Copy are part of the checked
interface. Acquisition requires the access a value promises, whether in local code
or an abstraction. Reusability follows actual retained loans and checked transfers,
not a private harmless-body summary or routine recovery annotation. Optimization may
exploit implementation knowledge without changing source acceptance.

The former default-read/mut/take parameter modes, caller-dependent nonowning
read protocol, private-body call privileges, default-read match, negative
no-copy opt-out, callable-only opacity, separate `ref x: T`/`mut x: T`
place-binding leaf spellings, fallible-everywhere hosted allocation, applied
invocation-result reflection (`type[...].Output`), type/const-indexed producer
families, custom-`Drop` loan publication into surviving storage, and
u64-for-all-addressable-sizes plan are superseded. They are not compatibility
commitments. Their presence in the current compiler or older specimens is
migration work, not a reason to preserve them.

## Source and abstraction

Source must remain writable and understandable in a plain editor. Keep braces,
ordinary functions and methods, let/var bindings, records and variants, explicit
references, exhaustive matching, loops, and expression results. Use one canonical
surface for a construct rather than accumulating aliases. Whitespace and
line-wrapping edits that preserve statement boundaries cannot change evaluation,
ownership, or destruction timing.

Support imperative loops and local mutation, expression-oriented composition,
higher-order functions and pipelines, records and trait methods, and data-oriented
compute. These are ways to organize programs, not separate ownership or failure
languages. Libraries may offer different useful abstractions without requiring
one preferred style everywhere. A cohesive core does not require every programmer
to structure an application alike; adding synonymous syntax alone does not supply
that flexibility.

Let context carry what it can; put the rest in the name. Public APIs should
use the caller’s vocabulary and make comparable operations predictable in both
spelling and behavior. Put guarantees in the contract, not in the name alone.
See [naming and API conventions](api-style.md).

Ordinary code should be understandable through a small, consistent model of values,
access, validity, and cleanup, without learning checker-internal proof protocols.
Explicit operations should reveal consequential behavior or cost, not obscure the
happy path with routine scaffolding. Agents' ability to generate boilerplate is not
an excuse for source that humans struggle to review. Investigate repeated authoring
friction early; correct the API/checker or revise a contradicted contract before
stabilizing it. Necessary advanced relationships remain explicit, not silently erased.
Judge shorthand by where it applies, what behavior it can change, and how much context
is needed to understand it. Explicitness is not an end in itself: infer routine,
locally determined details while keeping consequential ownership and cost predictable.
Prefer target-oriented inspection and mutation without repeated reference plumbing,
while keeping reference values compositional. Brevity is useful when ordinary reads,
snapshots, retained aliases, descriptor transfer and rebinding have clear contracts.
Specify those rules together across bindings, calls, operators, captures and generic
helpers; do not let a destination or failed access check guess the intended operation.
Transparency must preserve actual dependencies and expose consequential ownership
and cost, not merely replace explicit dereference words with hidden conversions.
Use one canonical first-class reference syntax (`x: ref T` and `x: mut T`) across
parameters, locals, structs, closures, and generics. Known shared inputs borrow
without repeated markers; independently known exclusive call inputs implicitly
reborrow existing `mut T` descriptor places while `move p` explicitly transfers.
Borrowing owned storage exclusively still requires a visible `mut` request outside
method receivers. Fields, built-in indexing, and borrowed method receivers project
through safe references automatically. Pairwise-disjoint named `region`s on structs
support partial-self borrowing without exposing private fields. This
[bounded borrowing contract](spec/02-ownership-and-borrowing.md#borrowing-at-call-sites-and-implicit-exclusive-reborrowing)
is not permission to infer target snapshots, deep cloning, or a more permissive
interpretation after an access error.
Convenient APIs may allocate, scan, or choose a documented failure policy; predictable
contracts matter more than spelling every internal step at each call. Evaluate those
choices on complete tasks and realistic refactors, not isolated syntax examples.

Infer locally determined types and origins, including information supplied by
later uses and expected anonymous-function contracts. A binding has one type;
inference cannot introduce cloning, allocation, lifetime extension, a different
capture policy, or implicit error conversion. Named interface shapes are determined
by declarations, including fixed defaults and selected requirements, not inferred
from bodies or callers. Unknown attribute syntax must diagnose rather than disappear as a comment.

Generic resource ownership is foundational. Unknown owned T must be usable in
ordinary chooser, container, return, and destruction code without Copy, static,
or borrow-free workarounds. Associated types, bounded origin/type/const-indexed families,
closures, and opaque returns must share that model. Useful borrowed iteration
and lending are qualification requirements, not syntax-only features.

Design across CPUs, GPUs, TPU-class tensor accelerators and other compute targets,
not a CPU language with incompatible device dialects added afterward. Preserve
ordinary functions, structured data, generics and helper composition without making
launch geometry, manual transfers or synchronization routine authoring requirements.
Keep specialized control available when useful. Shared source semantics do not
require identical execution models, every operation on every target, or a
lowest-common-denominator library. Cross-target reuse is a means to useful programs,
not a requirement to make every function portable. Prefer ordinary library operations
with optional execution policies over another mandatory language or universal runtime.
Automatic placement is useful when its supported operations, storage costs, failure
and completion boundaries remain understandable; it cannot silently change ordinary
effects or numerics. Reject extra generality whose authoring benefit does not justify
its semantic, diagnostic and runtime complexity.

Memory spaces, layout and tensor shapes, target operations, parallel access,
synchronization, numerical behavior and actual asynchronous completion shape the
core contract now ([Chapter 8](spec/08-concurrency-and-compute.md)). Target
requirements (`portable fn`, `kernel[profile] fn`) account for indirect calls,
captures and cleanup as well as visible arithmetic. Structural `Send`/`Share`,
explicit memory spaces (`Host`, `Device`, `Workgroup`, `Local`), and lexical
`scope`/`spawn` are separate from `Copy` and `origin`. Transfers and scheduling
preserve ownership and stated costs; dropping a submission handle never authorizes
reuse of storage still in flight. CPU-first bounds delivery and qualification, not
the core design.

Libraries own collection, text, I/O, serialization, and application policy.
Compiler-known primitives must have explicit checked contracts and ordinary
compositional wrappers. Do not extend builtin-only exceptions to conceal a
missing generic capability. Fixed operators and control syntax elaborate into
the same ownership model; they are not a second overload or execution system.

## Memory, failure, and cost

Owned storage, borrowed access, referent validity, and external completion are
different facts. Track embedded borrowing through fields, variants, generics,
closures, calls, replacement, and destruction. A descriptor copy does not copy
its referent or erase its loans. Origins describe validity, not addresses or
proof of disjointness. Mutable referent types protect continuing storage.

Normal exits run deterministic cleanup of initialized owners exactly once.
Returning or transferring ownership precedes cleanup. Destruction is a possible
use, including through unknown generic code. Borrow last use is not destruction.
Custom `Drop` is **non-publishing**: cleanup cannot install or retarget a
loan-bearing value into storage that survives destruction. Returning resources
to a pool uses explicit `release()` or scoped helpers (reinforced by `@must_use`)
rather than `Drop` loan publication. Traps and process termination have a separate
no-unwind contract. A safe API must not pretend that a destructor or a callback
it cannot control establishes an external completion guarantee.

Recoverable failure is Result-first: ordinary typed outcomes with explicit
success/error construction, concise propagation and lexical recovery. There is no
second throwing-function model. Sequential and higher-order code use the same
contracts; storing an outcome does not require converting a control channel.
Ordinary hosted allocation conveniences (`List.push`, `Box.new`, `Text.from_view`,
`f"..."`, `Clone`) abort on OOM without unwinding, while explicit recoverable
primitives (`try_push`, `try_reserve`, `Box.try_new`, `Text.try_from_view`,
`text.try_build`, `TryClone`) return typed refusal without allocating the error,
preserving the actual uninserted owner and unchanged capacity on failure.
Allocation-free constructors remain plain values. Error paths preserve actual
resource ownership and specified progress, not a reconstructed placeholder. A
returned resource is retryable only when the API promises an appropriate live state.

Flush, finish, close, commit, and durability are explicit operations. Dropping
a handle does not certify any of them. Cancellation does not prove that a
foreign thread or device has stopped using memory. Shared ownership (`Shared`,
`Arc`), interior mutation (`BorrowCell`, `Mutex`, `Atomic`), and dynamic dispatch
(`dyn Trait` and erased callables) are explicit first-class abstractions; none is
an implicit repair for rejected code.

Predictable cost does not mean every operation is constant-time or allocation-
free. It means allocation, duplication, dispatch, scanning, and completion have
stated contracts. Hosted defaults should be convenient. Allocator policy and
matching deallocation belong to the owner, not an allocator parameter in every
unrelated function. Performance claims require representative measurements.

## Numbers, representation, and trust

Fixed-width data and native arithmetic are distinct. Signed int serves ordinary
collection lengths, capacities, positions and differences; uint serves explicitly
unsigned native quantities. Fixed-width integers serve portable data and aggregates.
Collection counts and object byte extents are bounded by int.max, including the
logical count of zero-sized elements. This deliberately sacrifices the upper half
of an unsigned native count domain for one ordinary index/difference type. Invalid
indices still fail. Recoverable `try_*` growth beyond count/layout limits reports
`.CapacityOverflow` without first overflowing and preserves the actual uninserted
owner; hosted conveniences trap deterministically after preflight, and negative
capacity requests violate a precondition. Conversions are explicit and checked
according to the selected policy. Define
integer overflow, shifts, evaluation order, floating rounding, and conversions
independently of build mode. Relaxed numerical behavior must be explicit.

Bytes are not validated text. A byte offset is not a character index. Keep
constant-time views, explicit validation/copying, and defined slicing failures.

Portable values do not inherit an ABI from Rust objects or backend tags. Safe
references, raw pointers, uninitialized storage, interior mutation, foreign
memory, and MMIO need distinct contracts. Do not attach optimizer aliasing,
readonly, or arithmetic assumptions merely from source spelling. The checked
contract, target representation, and trusted runtime must justify them together.

## Delivery and evidence

Let a coherent, bounded language definition guide compiler delivery; design and
implementation can inform each other without a formal phase change.
Use complete example programs in candidate Vero syntax to connect the goals above
to the constructs that earn a place in the baseline. Include ordinary use, recovery,
and a realistic refactor. Ownership, abstraction, mutation, cleanup, and failure
must form one model across programs, not separate rules designed for each example.

Before delivery, settle source syntax and lookup, public types and inference,
acquisition and validity, evaluation and cleanup, recoverable failure, and exposed
numeric, layout and cost guarantees. Separate language rules from library policy
and say which future boundaries constrain the core without being part of it.
The [design review](roadmap.md#language-design-review) defines how to tell when a
bounded baseline is ready; it does not require a complete compiler or every future API.

Use implementation and prototypes to learn whether checking is feasible at scale,
diagnostics help users recover, source edits read naturally in practice, and
lowering delivers the promised behavior and expected cost. Checker representation,
lowering strategy and optimizations are implementation decisions unless exposed to
programs. If evidence makes a source contract untenable, revise it explicitly;
unsupported or convenient compiler behavior does not define the language.

Retain one authoritative checked program and the Rust frontend with MLIR/LLVM
native lowering unless concrete evidence supports replacement. Multiple internal
IR stages are allowed; reparsing source to recover semantic facts, rechecking
generic source under favorable substitutions, and partial execution fallbacks
are not. Runtime objects remain opaque across the current internal boundary.

CPU-first is a delivery order. The owned-data records parser/query is the first
workload, with small generic, lending, and resource-completion witnesses. Later
foreign, freestanding, concurrency, and accelerator probes must precede claims
or stabilization of their affected boundaries, not every ordinary CPU feature.
Sibling projects provide workload evidence, not a union of first-release demands.
Package infrastructure, self-hosting, universal effects/proofs, and a complete
hardware framework are not prerequisites.

No paper comparison, amount of prose, finite model, or passing test suite proves
that the whole language is optimal or sound. Use independent expected behavior,
small semantic models, adversarial composition, native execution, diagnostic
review, and human/agent editing tasks. Distinguish an invalid program, an
implementation limit, and a deliberately unsupported facility. A limitation
needs a concrete safety, cost, or readability argument; old tests and existing
code are not that argument.

Accepted decisions are the baseline for implementation, not immune to evidence.
Failure to meet ordinary composition or usability goals is evidence of a design
problem even without a memory-safety counterexample. Evaluate better syntax and
contracts when that evidence appears; implementation dependencies determine delivery
and qualification order, not permission to adopt a well-supported design correction.
Correct a contradicted contract at its owner and migrate affected callers and
qualification together. Do not reopen settled choices from preference alone or
freeze unsupported relationships by calling them permanent language laws.
