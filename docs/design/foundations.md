# If we were starting Vero today

Design review, not an amendment to [Design 10](candidate.md#language-boundary).
The [earlier experiments](correctness.md#follow-up-experiments) compared
implementations within Vero. They couldn't tell us whether to choose a
different language. This review starts from the [product goals](../constitution.md)
and treats even the ownership model, proof boundary and bootstrap as choices.

**I would design the language for formal reasoning from the start. I would
not make proving programs the default way to write them.** The biggest
change from today's project would be to specify a small language of values,
resources and observable actions, and make the compiler explain how it
implemented that language. This is a proposal to change which decisions
need justification before we settle the language, not a claim that Vero
already has a formal semantics.

There are two independent bets here. A language can let programmers prove
complex theorems while trusting a large compiler. A compiler can prove
it preserved precisely the wrong algorithm. We should be ambitious about
both, without selling one as the other.

## What a programmer should get without asking

Suppose someone writes a command to sell seats, extracts a library and
then runs it as a service. These are variants of the [booking program](README.md#sell-two-groups-of-tickets),
not new syntax proposals. The first complete command could look like this:

```text
fn main() {
    var desk = Desk(seats: 3)
    for line? in stdin().lines() {
        let request = Request.parse(line)?
        let decision = desk.book(request)?
        print(decision)?
    }
}
```

The request contains an ID and a positive count. Repeating an identical
request should return the original decision. Reusing its ID with different
contents is a conflict. A refusal is a decision too. Now import the desk
into two handlers. The last available seat must not be sold twice. One
handler loses its connection after the decision. A retry may arrive while
the other handler is still writing. Later, require retries to survive a
process restart.

A command shouldn't expose a lock, allocation strategy, proof or scheduler.
But the following changes to the library have very different consequences:

| Change | What a good default can do | What it cannot infer from that change |
| --- | --- | --- |
| Replace raw counts with validated positive values. | Make invalid requests unconstructible through the public API. Check untrusted bytes once. | Whether zero should mean cancellation rather than an error. |
| Return a closed choice of sold, full or conflict. | Force a reader to account for alternatives with an exhaustive match. | Whether the branch actually selected was the right one. |
| Move the desk to one owner or guard a complete decision. | Prevent unsynchronized access and borrowing a reply across invalidation. | Whether two individually safe calls form one indivisible decision. |
| Save decisions before sending replies. | Distinguish a committed decision from a transport failure. | Whether the log and seat update survive a crash together. |
| Add an unbounded history of IDs. | Make ownership of the history and possible growth visible. | Whether retention is affordable or when it is legitimate to forget an ID. |

The history is a particularly useful test. If we silently evict a key to
meet a memory budget, a valid late retry can make a second sale. No type
system can give both arbitrary retry duration and bounded local history
for arbitrary IDs without another assumption. The interface needs a retry
window, an external authority or a refusal policy. Correctness starts with
making that conflict visible, not choosing a more powerful prover.

## Four languages we could actually choose

The designs below each have a reason to exist **as a whole**. The
pseudocode shows where the same service puts authority. None of the
alternatives has been implemented or timed here.

### 1. Persistent values and isolated services

```text
(decision, next) = decide(current, request)
publish(next)
reply(decision)
```

Make immutable values, first-class closures and pattern matching ordinary.
Use a managed heap for data, isolated owners for external resources and
messages for concurrency. The desk processes one request at a time. A
library user can hold yesterday's snapshot while constructing tomorrow's.
There are no user-visible loans for ordinary data. A compiler written in
this language could share syntax and environments across editor revisions
without manually managing lifetimes. This is probably the strongest
alternative for making everyday Vero simpler.

This needn't mean copying every update. [Lean's runtime](https://lean-lang.org/doc/reference/latest/Run-Time-Code/Reference-Counting/)
can reuse storage when the last reference goes away. The decisive edit is
keeping an old snapshot in a second module: uniqueness may now disappear
without the update expression changing. Persistent collections can bound
that cost differently, but foreign buffers, a network queue and a device
allocation still need explicit ownership. Isolation also doesn't decide
whether to admit another request while awaiting storage. Serializing an
entire network write behind the owner preserves safety at the cost of
blocking independent users.

**Choose this** if storing closures, histories and shared trees dominates,
and ordinary native work can tolerate a managed representation. It would
replace a substantial part of today's borrowing and closure design. Don't
reject it on the assumption that managed programs are slow. Reject it as
the sole foundation if predictable reuse depends on whole-program alias
knowledge or an equally large second language for unmanaged resources.

### 2. Values at the interface, exclusive resources underneath

```text
let plan = decide(desk.available(), request)
let decision = desk.commit(plan)?
reply(decision)?
```

Keep deterministic ownership of buffers and handles. Treat an exclusive
update to ordinary data as a transformation of its logical value wherever
identity cannot be observed. Use borrowed projections for short-lived
inspection and explicit ownership for storage. A pure decision can be
reviewed without a heap model. A parser can validate a buffer and lend a
view without allocating a replacement. A native compiler can use uniquely
owned arenas for one compilation and shared immutable results for the editor.

The sketch contains a bug if another handler can change the desk between
planning and commitment. A noncopyable plan is still a **stale** plan.
Make the public operation one exclusive decision, including replay lookup,
capacity check and publication. Alternatively validate a version at commit
and make conflict explicit. A serial owner or a lock can implement the
first interface. Neither has to keep the socket while deciding.

[Cogent](https://arxiv.org/abs/1601.05520) is important evidence that this
is more than an informal analogy. Its restricted linear functional language
relates in-place updates to a value semantics and generates evidence
connecting programs to C. Its focus on limited sharing is a real restriction.
Vero has borrowed results, shared state, cancellation, observable destruction
and foreign aliases. A value model alone cannot describe these. An update
may be reasoned about as replacement only when its observers, including
cleanup and concurrent readers, cannot distinguish the two executions.

**Choose this** when predictable storage and direct native interaction are
central. It is my preferred default. Its biggest liability is that the
user can end up learning a growing catalogue of lifetime exceptions. If we
can't explain an operation in terms of who owns, observes and may change
which value for how long, simplify the operation or ownership system before
adding another annotation.

### 3. Capabilities and effects organize the whole language

```text
decide(state, request)            // no external authority
serve(request) using Decisions    // submit one indivisible operation
send(decision) using Connection
```

Require authority for state, I/O, time, allocation and suspension. Infer
local requirements and abstract over effects in higher-order code. A
library can promise that choosing the winner never accesses the network,
that a comparator can't suspend inside a critical section, or that a kernel
cannot allocate. A compiler can separate deterministic elaboration from
finding files and populating caches. This is a bigger change than adding
an error list to function types.

[Koka](https://arxiv.org/abs/1406.2061) gives a semantic interpretation to
inferred effect rows. [Effekt](https://effekt-lang.org/docs/concepts/effect-polymorphism)
shows a different route: a higher-order operation needn't enumerate every
effect supplied by a caller's block. For Vero, the important question is
what a wrapper can promise about **itself** versus the whole call. An
allocation-free traversal can invoke an allocating callback. A nonblocking
body can destroy a value whose destructor waits. A callback can reenter a
service before it publishes its decision. Tracking only visible calls gives
the wrong answer in all three cases.

**Choose this** if enforcing restrictions across generic callbacks and
implicit work is central enough to replace today's separate rules. It
improves on simply passing a handle when authority can also arrive through
a captured function, shared object or ambient library call. It still needs
a storage model. Effects permitting two writes don't require them to be
atomic, or even require the second write. I'd investigate a small set of
checked restrictions before adopting general handlers or resumable control:
resuming a continuation twice must not duplicate an owned socket.

### 4. Verification is the foundation, not an additional tool

```text
step : (s : State) -> (r : Request) -> Transition(s, r)
Transition(s, r) carries a decision, next state and evidence of the rules.
serve refines a sequence of steps, including retries and interruptions.
```

Make specifications, executable definitions and proofs share types and
module boundaries. Keep a total fragment for computation used in logic;
allow ordinary recursive and effectful programs without treating them as
logical evidence. Erase proofs from runtime data when they have no
computational role. A library can provide the proof once; its clients
should just call the operation. The language could replace ad hoc special
cases for sizes, valid indices and protocol phases with indexed types.
[Idris vectors](https://docs.idris-lang.org/en/latest/tutorial/typesfuns.html)
show the idea. [Lean's handling of partial definitions](https://lean-lang.org/doc/reference/latest/Definitions/Recursive-Definitions/)
shows why sharing a language doesn't require reducing every program in
the logic.

For the desk, prove an inductive invariant about **distinct** sales and a
simulation from the concurrent implementation to ordered decisions. A
proof that remaining seats are nonnegative is inadequate: returning two
successful replies for the same last seat while decrementing only once
also satisfies it. Conversely a proof that every successful sale is valid
permits a service that always refuses. The model must specify positive
behavior too. Persistence requires a crash model and assumptions about the
store; a proof over memory does not acquire durability by calling `sync`.

There are two routes. An integrated dependent language lets programs
manipulate their own specifications. A Rattle-like design can instead keep
a conventional source language and generate checked derivations about a
formally defined intermediate program. [Rattle's derivation generator](https://github.com/anthropics/rattle/blob/main/rattle/compiler/proving/derivation/README.md)
uses the borrow checker's answer without making the generator itself the
final authority. Its [MIR semantics](https://github.com/anthropics/rattle/blob/main/rattle/logic/semantics/README.md)
are what the proof is about. Neither route requires every command author
to write proof terms. The cost moves into libraries, automation, trusted
definitions, diagnostics and proof maintenance.

**Choose this** if independent assurance is a defining product requirement
and ordinary programs remain easy to edit. This is the strongest alternative
to my recommendation, not a distant optional feature. Retrofitting it is
hard if existing primitives have ambiguous semantics or library interfaces
hide necessary assumptions. But universal dependent equality also makes
termination, definitional equality and abstraction part of routine language
design. We need evidence that it eliminates more complexity than it adds.

## The design I would start with

I'd choose the second data model, with a **formal distinction between
computing a value and exercising authority**. That distinction should
replace rules, not become a fifth annotation on functions. It is a
proposal, not something today's read parameters imply.

- **Ordinary code:** values, closed alternatives, exhaustive decisions,
  named constructors that can validate input, explicit recoverable results,
  ordinary loops and local mutation. Invalid external input is a normal
  outcome. Keep deterministic, defined arithmetic and bounds behavior.
  A checked trap prevents an invalid access; it isn't proof of success.
- **Resources:** one owner of a unique resource, temporary access to a
  stated part of it, explicit sharing or transfer. Preserve a distinction
  between keeping storage alive and authorizing access to it. Let a
  module hide the layout, not silently change either obligation. Make
  acquisition, release and publication observable when they can matter.
- **Reasoning:** let a mathematical description reuse ordinary data and
  pure definitions where justified. Local mutation of private scratch
  space needn't invalidate reasoning about the returned value. Allocation
  failure, traps and divergence still matter. Don't infer a logical
  function merely from the absence of a writable parameter.
- **Concurrency:** model observable actions and permissible orderings,
  not a single deterministic execution. State which operation publishes
  work, how long access lasts, and what completion means. Derive safe
  parallelism from disjoint authority or synchronization, not from a
  promise that a callback looks pure. Keep scheduling policy out of a
  sequential command.

The organizing principle is **one operational meaning, several justified
ways to reason about it**. For example, a function that sorts an exclusively
owned array can be described by a relation on sequences. Its caller may
also require no allocation, stable ties and no callbacks after return.
Sequence equality alone proves none of those. A proof of functional
behavior should forget irrelevant addresses; a proof of bounded storage
must not. These are projections of the same execution, not two definitions
of the language.

This direction challenges three parts of [the adopted model](candidate.md#language-boundary):

1. **Closures.** Don't make users manually turn every stored computation
   into a record solely because scoped callbacks are easier to check.
   Compare an owned closure with inferred captures against that record.
   A stored job must own or explicitly share its environment; retaining a
   reader's next-refill view must still fail. Keep the restriction only if
   implicit retention, allocation or invocation multiplicity can't be made
   predictable. This is where the persistent alternative could win outright.
2. **Effects.** A scoped callback says when it may run, not what it may do.
   Compare enforcing a restriction such as no suspension across a generic
   call with an API that hands out no blocking capabilities. Include the
   callback and cleanup. Don't add a general effect calculus just to spell
   the same restriction twice.
3. **Generic and numeric reasoning.** A fixed-size array already carries a
   fact in its type. Ask whether a validated dynamic extent can carry the
   same fact through a library or kernel without exposing an arbitrary
   theorem to every caller. A fact about length must expire when its backing
   changes. For reductions, distinguish exact integer arithmetic, checked
   intermediate overflow and floating-point grouping. Proving a mathematical
   sum doesn't justify reassociation on a processor.

I would **not** start with multiple ownership dialects, a second syntax for
routine specifications, proof-dependent overload resolution, an implicit
change of arithmetic under optimization, or a mandatory proof search on
the edit path. Each creates a new way for the same ordinary code to mean
something different. This doesn't exclude a separate small proof checker.

## What the compiler should have to establish

A formal core isn't a new tree of compiler structs. It is a definition
precise enough that someone can say what an implementation got wrong.
Start with the observations a program can make: result or typed failure,
trap, possible nontermination, ordered external actions, resource state
and concurrent visibility. Model target widths and permitted numerical
variation explicitly. Decide when allocation or environmental failure is
allowed. If every call may fail for any reason, a preservation theorem can
be true of an executable that never does useful work.

| Claim | Evidence worth pursuing | What remains outside it |
| --- | --- | --- |
| The source means what the user read. | Specify evaluation and binding at the source boundary; relate elaboration to those rules. Include defaults, captures, implicit destruction and early exits. | A proof beginning at resolved code cannot detect a wrong source binding. |
| Safe code cannot perform invalid access. | A soundness argument for the core, with explicit obligations for unsafe library implementations. Independently check ownership derivations if feasible. | A valid derivation doesn't prove business intent or liveness. |
| A library implements its advertised behavior. | A model of visible values or events, with checked assumptions at imports. Prove against abstract interfaces, not optimized bodies. | A false premise, incomplete model or unverified foreign dependency travels with the claim. |
| The executable preserves those observations. | Prove a transformation once or independently validate a particular translation. State which steps, targets and artifacts are covered. | A correct CPU translation says nothing about a different device backend, driver or environment. |

[RustBelt](https://plv.mpi-sws.org/rustbelt/popl18/) makes a particularly
important distinction: its machine-checked argument covers a Rust subset
and gives unsafe libraries obligations for extending it safely. That is a
better target for Vero collections, shared ownership and synchronization
than a vague assertion that the standard library is trusted. Even [Rust's
reference](https://doc.rust-lang.org/reference/behavior-considered-undefined.html)
notes unsettled details of aliasing. Before a native optimizer relies on
an exclusive grant, specify its exact footprint, duration, permitted
reborrows and interaction with foreign code. This is expensive to fix after
libraries depend on an optimization accident.

### One checked program doesn't mean one trusted implementation

Today the [checked program](../spec/09-representation-and-tooling.md#one-authoritative-checked-program)
records resolved operations, acquisitions, dependencies and cleanup for
inspection and lowering. That is useful infrastructure, **not evidence that
those decisions are correct**. Keep one answer to which operation was
selected. Separate the machinery that finds an answer from the rules for
accepting it. An independent checker could validate a supplied derivation
without repeating inference, rescanning source or rechecking each generic
instantiation. If it merely asks the existing checker whether it agrees,
nothing has been removed from the trusted base.

The strongest objection is cost: specifying and validating the entire
current representation could fossilize implementation details, duplicate
complex logic and slow every edit. Instead specify the few concepts that
cross boundaries. A generic body must justify its uses from declared
assumptions. Instantiation must preserve those assumptions. A primitive
must state its behavior, including exceptional cases. If a small account
can't cover an operation without consulting a backend or a privileged
library name, consider changing the operation before enlarging the core.
Do not introduce a parallel program representation merely to host proofs.

### Self-hosting changes who we trust, not what is true

A Vero compiler written in Vero still starts from an existing executable.
Rebuilding it twice tests reproducibility. Two generations can reproduce
the same mistake. [CakeML](https://cakeml.org/) goes considerably further:
it bootstraps inside HOL and obtains a theorem about a compiler binary.
[Rattle's bootstrap](https://github.com/anthropics/rattle/blob/main/rattle/bootstrap/README.md)
illustrates a different division between reference compilation, checked
backend proofs and remaining assumptions. These are more useful comparisons
than the fraction of the compiler written in its own language.

I would keep the native optimizing path and leave room for a simpler,
independently justified path. A reference interpreter can expose disagreement
but isn't a proof. A verified reference compiler doesn't certify an optimized
binary produced elsewhere. A proof about one binary doesn't authenticate a
cached replacement. Claims must follow the delivered artifact, its imports,
models and assumptions. Keep any proof tooling outside ordinary deployment
unless a concrete guarantee requires it there. The long-term Vero bootstrap
shouldn't depend on trusting a permanent Rust implementation of the language.

## What is worth changing from here?

**Before consolidation:** settle the observable semantics of mutation,
aliasing, implicit work and concurrency, and which of these facts are part
of a public interface. Treat source elaboration and unsafe library contracts
as first-class assurance boundaries. Compare the three challenged defaults
above as connected language designs: the same stored callback can retain a
view, allocate and suspend. A local answer to just one question may make
the other two impossible to explain.

**Keep reversible:** how much to automate with refinements, whether to
expose dependent types, use an external prover or check proof terms, and
which native path to verify. Don't adopt a solver, freeze the checked tree
as a proof format or rewrite the compiler based on this review. Conversely,
don't let an undocumented semantics become permanent just because the
current backend implements it.

**What would reverse the recommendation?** Prefer the persistent design if
it removes most lifetime reasoning while still giving dependable resource
bounds on a streaming tool, a shared editor and a native service. Prefer an
effect-oriented language if it eliminates special rules for callbacks,
cleanup and device code rather than adding another layer. Prefer a
verification-first language if a single total fragment and checked
derivations can replace today's special cases without making a small
command or a private library change depend on proof engineering. The
strongest reason to make that last bet early is that later proof work
could force a second redesign. The strongest reason not to is that we'd
be designing the whole language around a guarantee we haven't yet shown
we can deliver for its intended programs.

The [application experiments](correctness.md) establish none of those
comparative cost or usability claims. They are controls. The decision to
pursue a precise, checkable semantics needn't wait for a decision about
how much proof language a programmer should ever see.
