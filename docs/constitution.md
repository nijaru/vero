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

[Core design](core-design.md) owns the accepted language contracts.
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
no-copy opt-out, callable-only opacity, and u64-for-all-addressable-sizes plan
are superseded. They are not compatibility commitments. Their presence in the
current compiler is migration work, not a reason to preserve them.

## Source and abstraction

Source must remain writable and understandable in a plain editor. Keep braces,
ordinary functions and methods, let/var bindings, records and variants, explicit
references, exhaustive matching, loops, and expression results. Use one canonical
surface for a construct rather than accumulating aliases. Formatting cannot
change evaluation, ownership, statement boundaries, or destruction timing.

Support imperative loops and local mutation, expression-oriented composition,
higher-order functions and pipelines, records and trait methods, and data-oriented
compute. These are ways to organize programs, not separate ownership or failure
languages. Libraries may offer different useful abstractions without requiring
one preferred style everywhere. A cohesive core does not require every programmer
to structure an application alike; adding synonymous syntax alone does not supply
that flexibility.

Name things for the scope in which they are read. A loop-local `index` can be
clear from its use; a public `slot` needs a contract that says whether it is a
position or a durable identity. Name public operations for what they do to the
caller’s state. Use a familiar protocol name when the contract matches; do not add a fallibility prefix merely
to repeat a `Result` in the signature. When two operations differ in a way that
matters, use names that make the distinction visible. Name failures for the
condition the caller can act on: a buffer that is unavailable is not a buffer
that is too small. Document what remains usable or unchanged after failure;
a name alone cannot promise that retry will succeed.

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
Use borrowed target bindings for routine inspection and mutation while preserving
reference values in ordinary binding, capture and generic forwarding. Known shared
inputs can borrow without repeated markers. Borrowing owned storage exclusively
needs a visible request, including a child of an existing exclusive descriptor.
A plain descriptor copies under declaration-visible Copy evidence or otherwise moves;
an independently known exclusive input does not silently reborrow. Borrowed method
receivers retain ergonomic adjustment. This [bounded adjustment](core-design.md#reference-inspection) is not
permission to infer target snapshots, deep cloning or a more permissive interpretation
after an access error.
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
synchronization, numerical behavior and actual asynchronous completion constrain
core choices now. Target requirements must account for indirect calls, captures
and cleanup as well as visible arithmetic. A shared reference, Copy value or empty
error type proves neither device eligibility nor absence of allocation or host IO.
Transfers and scheduling must preserve ownership and stated costs; dropping a
submission handle cannot authorize reuse of storage still in use. CPU-first bounds
delivery, not this design review. This is a design goal, not implemented portability
or a selected capability syntax, scheduler or accelerator backend.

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
Destruction may transfer a ready borrowed resource to a surviving owner, as a lease
returns a buffer to its pool. The loan follows that transfer; ending a carrier is not
ending its borrowing. Independent children likewise keep their loans. Cleanup cannot
reinstall a suspended value or erase its dependencies. Traps and process termination
have a separate no-unwind contract. A safe API
must not pretend that a fallible destructor or a callback it cannot control
establishes an external completion guarantee.

Recoverable failure is Result-first: ordinary typed outcomes with explicit
success/error construction, concise propagation and lexical recovery. There is no
second throwing-function model. Sequential and higher-order code use the same
contracts; storing an outcome does not require converting a control channel.
Ordinary allocating APIs return typed refusal by default, using the host default
allocator without ambient return-type modes or allocator parameters in unrelated
signatures. Allocation-free constructors remain plain values. Refusal must be
reportable inline without another successful allocation; allocating constructors
return actual uninserted owners, and reservation preflights all promised storage.
Error paths preserve actual resource ownership and specified progress, not a reconstructed placeholder. A returned resource is
retryable only when the API promises an appropriate live state.

Flush, finish, close, commit, and durability are explicit operations. Dropping
a handle does not certify any of them. Cancellation does not prove that a
foreign thread or device has stopped using memory. Shared ownership, interior
mutation, dynamic dispatch, and pinning may be useful explicit abstractions;
none is an implicit repair for rejected code.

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
indices still fail. Positive growth beyond count/layout limits must report refusal
without first overflowing, preserving the actual uninserted owner; negative capacity
requests violate a precondition. Conversions are explicit and checked according to
the selected policy. Define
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
