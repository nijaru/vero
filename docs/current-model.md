# Current language model

This is the rationale for the current specification, not a constraint on
[the redesign](design/README.md).

Vero is a general-purpose systems language for people and coding agents.
Ordinary code should be easy to read and change. Performance-sensitive code
should control data layout and execution in the same language. The goal is
one programming model for CPUs, GPUs and TPUs. The [roadmap](roadmap.md#implementation-and-qualification)
records which targets have been tested.

Vero is built on **Mutable Value Semantics and Dependent Views**. A value
can be read, changed in place through exclusive access, or transferred to
a new owner. A dependent view can lend access to part of a value while
the compiler keeps its backing storage valid. Both use ordinary field and
element syntax.

The [language specification](spec/README.md) defines program meaning.
The [standard library](stdlib.md) defines API behavior and cost.

## Decision priorities

- Require memory safety, type safety, and defined failure behavior in safe code.
- Prefer rules that users can apply from the source and published interfaces.
- Judge designs on complete programs, including changes that extract helpers,
  recover from refusal, or move work across a module or execution boundary.
- Keep checking responsive and diagnostics specific enough to guide a repair.
- Give hosted programs useful defaults and freestanding programs control of
  the runtime, memory, and facilities they bring.

## Source and abstraction

A parameter reads by default. Mark in-place mutation and ownership transfer
where they change what the caller may do. A call acquires arguments in written
order. Routine reading never clones data, increments a reference count, or
changes its owner.

The compiler tracks view dependencies. Safe access needs neither named
lifetime parameters nor explicit dereferencing. A signature can name the
input that backs a returned view. Callers can use that signature
without inspecting the implementation, and a view stays within the scope its
backing storage can support.

Use one scoped protocol for iteration over owners, views, and cursors. A
yielded mutable projection gives the caller direct access to the element
for a bounded body. Scoped closures may borrow their surroundings. Owned
closures carry the values they need to survive independently.

Infer facts that follow from local code and public contracts. Preserve
evaluation order, ownership, and cleanup across formatting changes and
helper extraction. Keep the checker polynomial in the size of the checked
program and its interface summaries.

## Memory, failure, and cost

Vero has no garbage collector or hidden reference counting.
Ownership gives storage and resources a deterministic cleanup path.
Sharing, synchronization, allocation, and cloning are explicit operations.
Keep allocator policy with the owner. Scoped arenas provide bulk storage
reclamation, and tables give named fields a contiguous column layout.

Recoverable failure is a typed value. A caller can inspect, propagate,
or handle it locally. Completed effects survive a later failure. A
refusal that promises to preserve an owner returns that same value so the
caller can retry, retain, or drop it. Preparing a task for `spawn` acquires
its captures, including moves. On refusal, `spawn` destroys owned
captures and reports `SpawnError`. Use `spawn_with` to recover an
explicit input on refusal. Other owned captures are still destroyed.

On ordinary exits, protect the outgoing value, then perform lexical cleanup
in reverse registration order. Late-use `defer` runs with the access proved
at the exit. `Drop` cannot fail, suspend, or publish a loan from the dying
value. Traps terminate without unwinding.

Closing, flushing, and committing are explicit fallible operations.
Their contracts establish completion. Reuse of externally accessed
storage requires proof that the external agent has stopped accessing it.

## Numbers, representation, and trust

Define bounds, overflow, rounding, and conversions independently of build
mode. State the units of text and numeric indices. Require an explicit
contract for relaxed numerical behavior.

An exclusive loan rules out competing access. Safe code cannot use a
stored pointer to bypass that restriction. Disjoint fields,
regions, and columns give MLIR and LLVM the facts needed for valid
`noalias` assumptions, scalar replacement, and vectorization. Apply these
facts within the access and representation guarantees that justify them.

Keep the trust boundary small. Use explicit `unsafe` where hardware access
or foreign memory requires obligations beyond static checking, and
`extern "C"` where a C ABI is required. Document the obligations at the
boundary and preserve them in safe interfaces.

## Concurrency and compute

Ordinary functions compose across placement targets when their operations
fit the target. A CPU helper and a GPU or TPU kernel use the same rules for
ownership, mutation, typed errors, and cleanup. Placement checks also
account for thread safety, address spaces, and device capabilities.

Hosted programs can run ordinary functions as lightweight tasks without
`async` or `await`. Freestanding programs supply any execution facilities
they use. A task or device operation owns its storage or holds protected
access until it has stopped accessing it. Scope exit must establish that
completion before dependent storage is reused or destroyed.

## Design and evidence

Settle the language and library contracts and exercise them in complete
programs before implementing them. Include successful execution,
recoverable failures, and examples the checker must reject. Keep the
public contract readable on its own.

Carry one authoritative checked program through lowering. Preserve its
types, access proofs, evaluation order, and cleanup decisions through
every representation. Check generic bodies against their declared
contracts.

Qualify supported routes with execution and diagnostics. Use measurements
for performance claims. When evidence exposes a safety, composition,
readability, or cost problem, revise the governing contract and bring the
implementation and qualification evidence into alignment.
