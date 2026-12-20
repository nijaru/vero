# If we were starting Vero today

Research leading to [Design 11](next.md). The adopted reference takes precedence over these sketches.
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
then runs it as a service. These are variants of the [booking program](booking-review.md#sell-two-groups-of-tickets),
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

This direction challenges three parts of [Design 10](candidate.md#language-boundary):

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

## Decision trial: make the desk a service

Start with the command above. Extract request parsing and booking into a
library. Next let a caller retain work past the input loop, hand it to a
worker, then serve independent connections. This edit pulls together
three questions that look unrelated in a syntax comparison: what lives
past a call, who can run it and what it can do when it runs.

### A common result to check

For a desk with three seats, let the state be a history keyed by request ID.
Each entry records the requested count and the original decision. Define
remaining seats as three minus the sum of counts of **sold entries in the
history**, not the number of successful replies. The whole decision is:

```text
step(history, id, count):
    if id in history:
        if history[id].count != count: return history, Conflict
        return history, history[id].decision
    left = remaining(history)
    decision = Sold(left - count) if count <= left else Full
    return history extended by id -> (count, decision), decision
```

Only validated positive counts enter the model. The subtraction occurs
only on the successful branch. For an existing ID the state is unchanged.
For a new ID a refusal adds no sold seats; a sale adds at most the seats
remaining. By induction, remaining seats stay between zero and three, and
no existing decision changes. This is a paper argument for the model,
not a proof of a parser, concurrent implementation or executable.

The implementation can cache the remaining count, but must maintain its
equality to the expression above. Return the *original* remaining count
on a replay. Recomputing from the current desk would change a reply even
if it preserved every inventory invariant.

| Input, in order | Reply | Remaining now |
| --- | --- | ---: |
| a:2 | Sold(1) | 1 |
| b:2 | Full | 1 |
| c:1 | Sold(0) | 0 |
| a:2 | Sold(1) | 0 |
| a:1 | Conflict | 0 |
| b:2 | Full | 0 |

### What ran on today's compiler

I built disposable two-module packages at `aebf454` on Darwin arm64.
The library owned request IDs as `Text`, parsed counts with `int.parse`,
searched a list of earlier requests and cached the remaining seat count.
For easy process comparison the command read arguments and printed the
remaining count for a sale, −1 for full and −2 for conflict. These are
probe encodings, not proposed application types. Each variant used the
same library. The following excerpts show what changed at the caller.

```text
// Direct: decide while reading.
print(desk.book(take r))?

// Queue data: List[Request]. Decide after reading.
queue.push(take r)
for job in take queue { print(desk.book(take job))? }

// Queue behavior: List[Box[own once (mut Desk) -> int]].
queue.push(Box.new(own once |mut d: Desk| d.book(take r)))
for job in take queue { print(job(mut desk))? }

// Hand the data queue to one scoped worker. No per-request box.
scope workers {
    let result = workers.spawn(own once || {
        var desk = Desk.new()
        var replies = List[int].new()
        for job in take queue { replies.push(desk.book(take job)) }
        take replies
    })?
    let replies = (take result).join()
    for reply in take replies { print(reply)? }
}
```

All four produced the table's replies. For a separate check, enumerate
all sequences of length zero through three over `a:1 a:2 b:2 c:3` with
repetition. A Python oracle kept a dictionary of decisions and recomputed
the sum from sold IDs. All 85 histories matched in each of the four native
executables. This covers finite, valid inputs with one decision maker and
successful output. It does **not** establish equivalence on input failure,
partial output, cancellation or arbitrary schedules. The worker processes
the whole batch before printing; unlike direct execution, an output error
cannot stop it from deciding later requests. Moving the print is a policy
change even when the successful output is byte-identical.

| Edit | Observed result | Implication |
| --- | --- | --- |
| Keep a reference to the argument view inside the boxed job | V1006 at boxing: dependent view | Owning a closure doesn't detach borrowed input. |
| Invoke the boxed job twice | V1001 on the second call, pointing to the first move | At most once is checked. Dropping it without a call is still possible. |
| Send the boxed queue to the same worker | V1010 at the captured queue: requires `Send` | The erased interface lacks a transfer guarantee. The request queue passed. This isn't evidence that all owned closures are thread-local. |
| Print an audit line inside the boxed job and handle the write error there | Accepted; six extra lines with the same callable type | Neither exclusive desk access nor a single invocation promises absence of I/O. |

The data queue pays for the list and owned IDs. The boxed version also
requests an environment allocation per job and uses indirect dispatch
under the [callable contract](../spec/06-callables-and-erasure.md#closures-and-captures).
The worker variant retains a reply list. These are source-level cost
differences, not time or allocation measurements. A homogeneous queue
doesn't need erasure; a generic environment can avoid a box. The real
reason to erase would be unrelated job types supplied by callers at runtime.

### What changes under a different foundation?

Now keep the service running across requests. Two clients race for the
last seat. A client can disconnect after submitting but before receiving a
reply. Add a library operation that accepts a user-supplied pricing rule,
then allow the service to retain that rule. The rule can inspect a quote;
it must not modify the desk, block the owner on a socket or invoke an
arbitrary callback while the decision is half published. This is a design
comparison, not a claim that the native probes implemented a network server.

**Persistent values and isolated services.** The command folds `step` over
requests; the library returns the next state and decision. One actor owns
the current version. Each client sends a request and return address. The
owner computes the next history and publishes it before processing the
next message. A client may discard its return address, not the sale.
[Erlang process aliases](https://www.erlang.org/doc/system/ref_man_processes.html)
illustrate this distinction. A stored rule closing over immutable prices
can be retained as-is. The hard edit is capturing a mutable price feed:
freezing it and consulting it later mean different things. A language like
[Pony](https://tutorial.ponylang.io/reference-capabilities/passing-and-sharing.html)
can transfer a unique reference or share immutable data without requiring
all messages to copy. This is a serious alternative to managed snapshots,
but it brings authority distinctions back into the type system. An actor
must still define admission, mailbox bounds and reentrancy across waits.

**Exclusive resources and data messages.** The command calls `book`; the
library keeps one private desk; the service serializes requests to that
owner or locks one entire decision. Store a price table or an owned policy
value beside the desk. A static operation can borrow it for each decision.
A fixed set of policies can use an enum. The queue retains no reference to
the request reader or desk. Only the owner may publish decisions. A policy
provided by another package can still perform hidden I/O. Evaluate it on an
independent snapshot outside exclusive access and revalidate its version
before committing, or restrict the policy to a closed set of operations.
If the requirement is literally no I/O, moving an unrestricted call outside
the lock doesn't satisfy it. This is the limit of authority by convention.

**Effects and capabilities.** Keep the same queue but require the decision
and pricing operation to use only supplied local state. Grant the server
network authority, not the decision. At the abstraction boundary this
amounts to a different signature:

```text
price(quote, rule)       requires only the effects of rule
install(rule)            retains rule; later calls must not suspend or do I/O
serve(connection, desk)  may wait, send and receive
```

A higher-order library needn't hard-code the server's effects. But capturing
a socket, calling through an erased interface or dropping the last owner of
a blocking resource cannot silently satisfy the restriction. It must cover
implicit work and dynamic dispatch. Nor is absence of I/O a time bound: a
pure rule can loop. This option wins for an open ecosystem of supplied code
that must run under restrictions. It doesn't by itself solve storage or
replay. Today a closed policy value is a cheaper way to control *which*
code runs, not an equivalent formal proof of its effects.

**Verification first.** Use the same `step` as an executable mathematical
model. A history update carries evidence of the capacity and replay rules.
A stored rule provides a total price function on valid inputs, or a stated
failure. The implementation must show every committed request takes effect
at one point between admission and response, consistent with real-time
order. An unanswered request may already have committed. Two overlapping
requests needn't be ordered by arrival unless the service promises FIFO.
A lost reply and retry must be compatible with the same history. A proof
about just the return type, or about one invocation per queued job, misses
the second invocation made by a retry. The difficult obligation is the
connection between executions and the model, not encoding `Positive`.

All four need a different model for restart. Record the request identity,
contents and decision in the same durable transition as the inventory
change, or replay inventory from that record. Decide how to recover from
an indeterminate commit. The network and storage system aren't implicitly
one transaction. No choice of closure syntax eliminates this obligation.

## What is worth changing from here?

My recommendation changes when we ask what someone maintaining a whole
codebase should be able to do, rather than what this particular service
can get away without. **Support first-class owned functions and checked
effect restrictions together.** Use data for the booking queue because
requests have identity, can be inspected and can be replayed. Don't infer
from that choice that every stored operation should become a data model.
A library author should be able to add a delayed computation without
editing a central enum, defining a context record and teaching the host
how to dispatch it.

This would change [Design 10](candidate.md#storage-and-abstraction).
It is a candidate, not an adopted rule. The examples above show why
the distinction matters; they don't demonstrate the proposed inference,
diagnostics or verification.

### Design for the next edit

Imagine every candidate already has an excellent compiler. An author
opens the pricing library to implement a discount, a different author
moves it onto a worker, and a reviewer sees only the patch and imported
interfaces. The author may be an agent working with limited context.
The reviewer shouldn't have to reconstruct how the first author arrived
at the code. Here is the source experience I would aim for, in sketches:

```text
// Application: use a local choice immediately.
let best = offers.min_by(|offer| offer.price)

// Library: keep the order policy replaceable, but make a promise.
pub pure fn choose(offers: [Offer], score: pure (Offer) -> Cents) -> OfferId? {
    offers.min_by(score).map(|offer| offer.id)
}

// Application: retain a rule for later without retaining the reader.
let rates = Rates.parse(line)?
let rule = own |offer| rates.discounted(offer.price)
desk.install(take rule)
```

Here `Rates` is independent data and `discounted` uses only that data
and its input. The question for the author is whether to retain the
rates or consult a live feed. Capturing a mutable live feed is **not**
an equivalent implementation. It can change the answer between two
comparisons. A signature that only forbids I/O would still permit a read
of changing shared state. Even no suspension and no allocation together
wouldn't make the comparison repeatable.

I would design around the following defaults.

1. **Infer local mechanics, publish stable obligations.** Infer local
   types, capture sets, call multiplicity and effects. A closure used
   only for a call borrows by default. Moving a named owner into stored
   work is visible where the environment forms. No silent promotion of
   a borrowed buffer to a deep copy. A public guarantee such as purity
   is written at the declaration and checked at the definition. A private
   implementation improvement must not silently become a requirement
   that future versions of the library have to maintain.
2. **Make ordinary higher-order code transparent to its caller.**
   A traversal that does nothing effectful except invoke its argument
   should work in both a pure calculation and an output loop. Give it
   one public, checked promise: it adds no effects beyond the operations
   supplied by the caller, including any generic comparisons or drops.
   Infer the substitution at each call. Don't require a version of
   `map` per effect or handwritten effect variables on every lambda.
   A wrapper that starts logging breaks the wrapper's promise even if
   its current callers already print.
3. **Make purity useful for reasoning.** On the same logical inputs,
   normal results must agree and there must be no observable external
   actions. This excludes clocks, ambient randomness, mutable shared
   reads and hidden writes through callbacks or finalizers. Include
   captured immutable values in the inputs. Allow private mutation if
   it cannot be observed. Distinguish mathematical purity from totality,
   absence of traps and resource bounds. If allocation refusal is
   observable and changes the answer, either expose that input or keep
   that computation outside the pure function. A logical definition
   used in proofs needs stronger justification than a `pure` label.
4. **Keep storage, use count and worker eligibility independent.**
   Ownership doesn't imply transfer safety, and a consuming call doesn't
   imply somebody will invoke it. Infer the strongest justified facts
   for a concrete closure. A library taking heterogeneous work can
   require a transferable, single-use environment with a stated effect
   bound. Check those requirements when the work enters the queue,
   not inside an unrelated worker. Preserve them through erasure.
   Storing a concrete closure inline should not force boxing; choosing
   a common dynamic representation must expose any allocation and its
   failure policy.
5. **Let validated data carry facts.** Parse external data once into
   ordinary values such as a positive quantity or a checked extent.
   Preserve the relationship between a view and the extent it describes
   through calls. Prefer a compiler-proved bound when available and
   a defined check otherwise. If a caller requires absence of traps,
   that same unresolved check is an obligation, not permission to trap.
   Don't turn every index into a proof argument or let a solver timeout
   change which program a call denotes.

These choices replace two bad defaults: inspecting callees to discover
what a call can do, and spelling out every inferred property on every
function. An unrestricted function stays easy to write. Its caller
cannot rely on an unpromised restriction across a module boundary.
Explicit guarantees belong where the distinction matters. The editor
can offer to publish an inferred guarantee; it cannot silently do so.

### What feedback should buy the author

Suppose a patch adds `audit.write(offer.id)` in a helper of the scoring
rule. The author may have opened only that helper. A useful response
would be:

```text
choose promises a pure decision
  -> min_by calls score
  -> score calls discounted
  -> discounted writes to audit here

Record the selected offer after choose returns if the event is a sale.
```

This is an illustrative explanation, not today's output. If the helper
is itself declared pure, report the broken promise there. If it is an
unrestricted import, report the missing guarantee at the call, not a
claim about its private body. If the audit really means every attempted
comparison, moving it would change behavior. Don't auto-apply that edit,
remove the restriction, clone the input or add a lock just to make checking
pass. Those are decisions about the program.

For frequent agent-authored edits, return the same causal chain as stable
declaration references, source ranges, the required and available facts,
and affected public promises. A reviewer needs a short answer to “what
changed for callers?” A changed local variable name is irrelevant. A new
retained input, a lost purity guarantee or a newly required allocation is
not. A structured interface must distinguish **guaranteed**, **observed
in this build** and **unknown**. The source remains readable without it.

### Where stronger verification belongs

I would make machine-checkable correctness a language goal, not an
aftermarket annotation format. Give ordinary programs automatic safety,
defined failure behavior and useful deductions without a proof script.
Let a library explicitly promise stronger properties and make its build
fail if the evidence is missing. The consumer of a proven library should
not have to repeat the proof. For the desk, the strongest useful promise
is agreement with `step` under the stated storage and concurrency model,
not a long list of local assertions.

Keep the executable model usable in examples, tests and counterexample
reports. Permit a proof to abstract away implementation details, but
require a checked connection to that model. Reject a false claim, report
an unresolved obligation distinctly, and never present passing tests as
a proof. Check ordinary edits promptly and report deeper proof status
separately. A required proof must still gate acceptance; stale success
after an edit must never count. A small proof checker, dependent core
or verified backend is worth building if it delivers this experience.
The amount of engineering isn't an argument against any of them.

**What to formalize first.** Define the meaning of a call across a module
boundary, including implicit work. A complete rule needs to answer these
questions in order:

1. Which declaration and generic assumptions authorize the call? Check
   the body once. Instantiation or erasure may not invent a stronger bound,
   silently forget a retained dependency or change numerical policy.
2. What gets evaluated and acquired before entry? A later argument may
   fail. Record which owners have moved, which views are valid, what can
   be observed and which temporaries are released if entry never happens.
3. During execution, what operations are permitted on each footprint?
   Which actions can publish, suspend or invoke other code? A checked index
   applies to the particular live buffer and extent; a foreign callback or
   reallocation cannot reuse that evidence without justification.
4. On each exit, what is observed after cleanup? Include destruction,
   outstanding work, synchronization and possible noncompletion. An unsafe
   implementation must justify its advertised safe behavior. A native
   optimization must preserve those observations, not just the final value.

That's the proposed semantic boundary, not a requirement to expose a trace
or proof in every signature. It covers the points where the command,
library and worker differed. Give it precise rules **before** fixing an IR
format. Specify the source meaning independently of the compiler that
selects the calls. A later validator can check the supplied decisions;
an optimizer or proof generator shouldn't be the final judge of its own
output.

### How to build toward this language

Start with a precise source account of values, ownership and observable
actions, including divergence and implicit cleanup. Define a small typed
core and a correspondence from source constructs to that core. Keep
one authoritative elaboration; check the decisions it produces rather
than resolving a second program from source. The core is a semantic
contract, not a commitment to today's data structures.

Derive access, capture and effect facts from the same operations. Check
a generic definition against its bounds, validate each instantiation's
evidence and export only declared guarantees. Use the same facts for
diagnostics, interface changes and optimization. Make primitive and
foreign assumptions explicit. Then connect stronger behavioral claims
to those semantics with independently checked evidence. Carry claims
through lowering only as far as preservation has actually been established.

The argument against this design is **user-visible complexity**. If a
routine extraction requires understanding effect rows, if changing a
private price table causes unrelated proof failures, or if passing a
closure requires choosing among a dozen callable types, it fails even
with a perfect implementation. Conversely, an actor model or a dependent
language that hides those mechanics while preserving predictable costs
would be preferable. Judge the alternatives on the edits above, not the
size of the compiler diff.
