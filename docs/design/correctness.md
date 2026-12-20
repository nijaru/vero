# What should a Vero caller be able to rely on?

Design review, not a language change. The [specification](../spec/README.md)
remains authoritative. The examples below distinguish observations on Vero
at `1de5f9c` from proposed guarantees. Comparisons are based on the linked
projects' accounts, not head-to-head measurements.

**Recommendation: keep ordinary safety independent of proof search. Make
it possible to state and check what changes on each exit.** Investigate
that second part before freezing mutation, generic interfaces or the
compiler's representation of control flow. Don't commit to a contract
syntax, solver or verified backend yet.

The distinction matters even for a small command. After a failure, can it
retry the same request? Here are three different answers from existing code.

## Retry a batch, not a stream

The [store caller](../../examples/ledger/src/store/store_test.vro) starts
with 100 cents. A deposit of 50 succeeds before a malformed posting fails.
It retries with a corrected batch and expects 125, not 175. The caller
shouldn't need to know whether the store stages entries or rolls them back.

[Ledger](../../examples/ledger/src/store/lib.vro) takes exclusive access
and distinguishes input from posting errors. Neither fact establishes the
property the caller needs. A useful model of the book is its **ordered
sequence of label and cents pairs, plus the observable balance**. A candidate
contract in mathematical shorthand is:

```text
success: entries' = entries ++ parsed postings in visit order
         balance' = checked left fold of their cents from balance
failure: entries' = entries and balance' = balance
```

This describes returned outcomes. It doesn't rewind a reader, restore
capacity, promise that allocation can't trap or guarantee that a producer
finishes. Even the success line needs care: summing in mathematical integers
and checking only the final result accepts a credit that overflows before
a later debit. And a function that always fails satisfies the two implications
unless we also specify **when** success is required. Include the empty batch,
first failing visit and successful exhaustion in the specification tests.

Today `post_batch` saves length and balance, appends and restores both on
failure via `defer`. In a temporary copy I changed the restore to
`self.balance = self.balance`. `vero check --no-cache` accepted it. The
original six tests passed; the mutation tripped assertions in both the
store and [command tests](../../examples/ledger/src/main/main_test.vro).
The typed error still reached the caller.

A harder edit: let `post` coalesce adjacent matching labels by modifying
the last entry. Restoring length and balance no longer restores the prefix.
A proof that merely establishes the final length, or even that balance
equals the sum, is too weak. A modular proof needs `post` to preserve the
old prefix, not access to its body. If coalescing becomes a requirement,
change the public model deliberately or stage a replacement. Don't quietly
weaken equality because the implementation changed.

**Best solution without new language features:** keep writes private,
parse and accumulate a pending batch before publication, then commit with
no remaining typed failure. This removes the rollback path but needs
storage for the pending entries and a plan for destination growth. The
current append-only implementation avoids a second list. Neither approach
makes an arbitrary input source replayable. For this application the
existing implementation plus a documented prefix rule and tests is a
serious baseline, not a straw man.

## Preserve the right value, not just a live value

[Session.evaluate](../../examples/interpreter/src/lib.vro) parses and runs
before replacing an occupied slot or inserting a new name. An error in
`twice = fn(x) missing + x` must leave the old `twice` callable. This is
simpler than undoing a publication. But even perfectly atomic replacement
can publish the wrong function.

In the [parser](../../examples/interpreter/src/parser/lib.vro), `load`
resolves an argument, an existing free name or a new free name. The
evaluator consumes numbered slots. These are results from disposable
copies of the package using `vero test --no-cache` and `vero run`:

| Change to `load` | Interpreter package tests | Observation |
| --- | --- | --- |
| Original | 7 passed | The program below returns 15. |
| Emit `Capture(slot - slot)` for a newly discovered free name | 6 passed, 1 assertion trapped | The existing lexical capture test catches the wrong first use. |
| Emit `Capture(0)` instead of `Capture(i)` on a repeated free name | 7 passed | The same program returns 23. |

```text
a = 10
b = 2
f = fn(x) a + b + b + x
f(1)
```

In the last case the second `b` reads `a`. Every index is in bounds. The
[existing tests](../../examples/interpreter/src/lib_test.vro) cover
shadowing, lifetime and failed replacement, but the seven passing tests
didn't establish name resolution. This is a deliberately constructed bug,
not a defect found in the unmodified parser or a measurement of test quality.

A private slot type prevents confusing an instruction offset with a slot.
An index refined by the capture count also excludes out-of-range access.
Neither excludes this edit. The missing relationship is:

```text
for each resolved free use of name n at lexical depth d:
    the emitted slot denotes the binding selected by lexical lookup(n, d)
    the saved value is that binding's value when the closure was created
```

The parser must associate each use with a binder; constructing the closure
must preserve that association through stack order; later calls must use
the saved environment. Comparing only spellings breaks shadowing. Comparing
only current values misses swapped slots when values happen to coincide.
A private representation change that reverses both slot layout and loads
should still work. Exposing slot numbers as a public promise would forbid it.

**Best solution without new language features:** encapsulate interning and
return the slot from lookup or creation, rather than separately searching
and emitting. Compare small nested programs against a direct evaluator
using lexical environments, including repeated names, distinct values,
shadowing and rebinding. This gives an independent oracle only if it doesn't
reuse the same resolver. Tests can sample this relation cheaply; proving it
for arbitrary programs takes more than automatically inferred bounds.

## Drain is not rollback

The [regional task tests](../../tests/scope_gate3.rs) exercise a particularly
useful contrast. In `refusal_cancels_before_local_cleanup_and_drains_before_outer_cleanup`
a first task is admitted and a second refused. Propagation requests
cancellation. Local cleanup publishes 1; the admitted task's cleanup sees it,
charges the ledger and publishes 12; outer cleanup sees that charge and
publishes 123. The refused task did not run. **A failure with a visible
write is the correct outcome.** This is an existing test, not a proof over
all schedules. Its watchdog is not a progress guarantee.

The [scope rules](../spec/08-concurrency-and-compute.md) let a helper
update a disjoint region. Moving a conflicting write into an imported
helper, dropping a handle or refusing a later spawn must not make the
first region reusable early. A normal return from drain publishes admitted
work, including descendants. A child that never cooperates can prevent that
return. Race freedom, order of cleanup, exactly-once external delivery and
termination are four different claims.

**Best solution without new language features:** keep exclusion and drain
in the language. If a service needs all-or-nothing publication, collect
proposals and commit after successful completion. That changes storage and
latency and cannot retract bytes already sent. The same distinction applies
to [yielded map updates and device completion](../design-witnesses.md):
`?` need not undo a write, and submitting work isn't evidence of quiescence.
A generic rule that restores every `mut` argument on error would break
valid programs, not merely cost more.

## Which foundation makes these edits easier?

These are competing designs, not a list of features to combine. The costs
below are predictions unless a study is explicitly cited.

### Change the data model instead of specifying mutations

Take [Hylo's mutable value semantics](https://github.com/hylo-lang/hylo)
as a starting point. Make an update conceptually compute a new book from
an old value. A caller installs the result only on success. Lexical
environments become values too. If the old value is genuinely independent,
the caller gets rollback by construction, with no proof annotations.

The hard case is an owning book with a large unique buffer. Consuming the
old book and returning it on failure guarantees ownership, **not** that
its contents are unchanged. Keeping both versions needs copying, structural
sharing, an undo log or a proof that in-place reuse is observationally
identical. Handles to sockets and tasks aren't independent snapshots.
An all-value redesign deserves another look if ordinary applications can
use it without implicit large copies or a second resource language. First
try value-like publication behind today's module boundary. It already
works for the interpreter and doesn't solve wrong capture identity.

### Make effects and capabilities the organizing principle

[Koka's effect system](https://arxiv.org/abs/1406.2061) shows how inferred,
polymorphic effects can support semantic claims such as absence of unhandled
exceptions. An alternative Vero could separate a pure posting decision
from an effectful input driver and restrict which code can publish. A
callback's effects would have to flow through the generic traversal; hiding
an output operation behind a helper must not make it pure.

This would make external interactions easier to audit. It would not tell
us whether a permitted book write restored the old balance. Even a pure
resolver can choose the wrong binder. Start with explicit authority at
module boundaries. Reconsider pervasive effect polymorphism if ordinary
generic callers can't express a needed restriction without passing through
irrelevant capabilities or inspecting callback bodies. Count cleanup,
destructors and suspension, not just visible calls, in that comparison.

### Infer common facts; publish stronger relations explicitly

[Flux](https://pldi23.sigplan.org/details/pldi-2023-pldi/64/Flux-Liquid-Types-for-Rust)
uses ownership to relate mutable locations to immutable logical values and
infer loop facts. Its favorable comparison with Prusti concerns selected
lightweight properties, not arbitrary functional specifications. In Vero,
exclusive access could support local reasoning about a list length or a
checked arithmetic branch. The hard boundary is a borrowed subregion:
updating one cell must preserve the rest, including across cleanup. A lost
coordinate cannot become proof that the untouched region is disjoint.

The stronger alternative is a published relation between old and new
abstract values for each outcome. For Ledger the loop invariant is that
the original sequence is a prefix and the added suffix is exactly the
successfully parsed visits so far. Rollback uses the prefix fact. Success
uses the suffix fact. A caller should see neither the loop nor the saved
length. An implementation of a generic operation must discharge the
promise using only its bounds; every implementation must meet the same
promise. A callback that can change the modeled state invalidates the
argument unless its own contract accounts for that change.

This is the most promising extension to test. Its weakness is the work of
choosing and maintaining models. Even a perfect proof of the prefix rule
would miss wrong labels in the suffix. [Dafny's guidance](https://dafny.org/latest/VerificationOptimization/VerificationOptimization)
explains why apparently unrelated edits can destabilize automated proofs.
Keep inferred facts local. A timeout is neither a counterexample nor a
reason to quietly omit a required check. A useful diagnostic would point
to the return through cleanup, show the old and possible new balance, and
distinguish a concrete failing input from a missing promise on `post`.

### Start with a verification-first core

A more radical option is to define ordinary programs in a small typed core
with state transitions, effects and proof terms. [F*](https://fstar-lang.org/tutorial/book/part4/part4_pure.html)
illustrates how to derive obligations from desired postconditions.
[Verus](https://arxiv.org/abs/2303.05491) uses linear ghost resources to
reason about permissions without storing proof state at runtime. A task
could transfer a logical right to a region, recovered only after drain.
A closure compiler could prove correspondence to a lexical interpreter,
not just the validity of its indices.

This is the strongest alternative if the goal is independently checked
assurance. It can move complexity out of a trusted checker and into
checkable derivations. But a dependent result type doesn't supply the
right specification or an induction over nested functions. The [Verus
systems study](https://www.microsoft.com/en-us/research/publication/verus-a-practical-foundation-for-systems-verification/)
reports 31K lines of proof for 6.1K lines of implementation across its
case studies. That's evidence of feasibility and potentially substantial
work, not an estimate for Vero. A proof-first core wins if it can replace
existing special rules while keeping ordinary code, diagnostics and edit
latency competitive. Adding a second semantics alongside the checker
would lose the main advantage.

### What Rattle changes about the comparison

[Rattle's backend theorem](https://github.com/anthropics/rattle/blob/main/rattle/compiler/backend/refinement/README.md)
connects contracts over MIR to an executable running on a model of x86-64
and Linux. Its [threat model](https://github.com/anthropics/rattle/blob/main/rattle/docs/THREAT_MODEL.md)
puts the borrow checker and proof generator outside the trusted base:
AnTT checks their output. Source elaboration into MIR, the interpretation
of contracts, proof infrastructure, build and machine assumptions still
matter. A library build alone needn't establish every contract. Resource
exhaustion is allowed; even stack overflow at a call can prevent progress.
The [unproved build](https://github.com/anthropics/rattle/blob/main/rattle/README.md)
provides no such safety guarantee. Its timing cannot establish the cost
or speed of verified code, let alone a comparison with Vero.

The [verified expression compiler](https://github.com/anthropics/rattle/blob/main/rattle/examples/exprc/README.md)
is more informative here than a kernel benchmark. The compiler and
interpreter are connected through mathematical counterparts in AnTT.
The correspondence is proved, not assumed. The result still depends on
launch and output assumptions. For Vero, a proof that the evaluator obeys
its bytecode would leave the repeated-name bug intact. Start the statement
at lexical lookup, before the faulty translation. Equally, proving two
implementations agree doesn't establish that either implements user intent.
Keep independent input/output examples even with a proof.

## Where a Vero guarantee could be lost

Follow the failed batch from source to a caller observing the restored
balance. This is a map of obligations, **not** a claim that the following
translations have been verified.

| Boundary today | What stronger assurance would require |
| --- | --- |
| [Resolution](../../src/hir.rs) and [checking](../../src/checked/mod.rs) select the operation and type of each `?`. | Connect the public statement to the resolved method, error conversion and actual evaluation order. A proof starting after a wrong resolution certifies the wrong call. |
| [Ownership flow](../../src/checked/ownership/flow.rs) computes ordered cleanup. | Observe the returned state **after** deferred restoration. Preserve distinctions among a typed exit, trap, cancellation and divergence. An entry/exit pair alone cannot describe the task trace. |
| [Specialization](../../src/lower/mod.rs) instantiates the checked program. | Preserve the generic traversal's assumptions, chosen implementation, substitutions and exit destinations. Don't recheck a specialized body or infer new public facts from it. |
| [MLIR flow emission](../../src/backend/mlir/flow.rs) lowers cleanup and transfers. CPU optimization and linking follow. | Show that truncation and restoration run once before the caller observes failure, including through nested transfers. LLVM-level validation alone starts too late to catch an omitted defer in MLIR. |
| [Cache](../../src/cache.rs), runtime and external code supply artifacts and effects. | Bind any evidence to the actual statement, imported assumptions, implementation, target semantics and checker versions. A cached successful check is not a proof certificate. Unverified foreign behavior must remain an explicit assumption. |

For a private change, re-establish the provider's promise. A client proof
using only the unchanged promise could be reused; a linked artifact still
needs the right provider. Weakening the promise invalidates clients that
used it. Recursive dependencies cannot certify each other by assumption.
Self-hosted rebuild agreement is useful evidence, not a proof that either
compiler implements the language. Device code needs its own numerical,
memory and completion model; nothing about a CPU proof supplies one.

Two credible routes beyond source checking:

- **Validate a translation for each build.** Compare the actual input and
  output of a pass. This can accommodate a changing optimizer. [Alive2](https://users.cs.utah.edu/~regehr/alive2-pldi21.pdf)
  illustrates the trade: bounded loop reasoning can miss bugs, and its
  [scope](https://github.com/AliveToolkit/alive2) excludes interprocedural
  transformations. A skipped pass or unsupported operation is a gap. Start
  nearer Vero's cleanup transfers if that is the property under review.
- **Prove preservation for a compiler.** Pay for formal semantics and a
  proof per transformation, then maintain them as the compiler evolves.
  [CompCert](https://compcert.org/man/manual001.html) identifies the exact
  verified phases, including CompCert C AST to assembly AST, separately
  from assembly and linking. Rattle takes a different endpoint. Neither
  result transfers to Vero by sharing a target or a compilation strategy.

The expensive decision now is **where meaning lives**, not which prover
runs. Preserve [one authoritative checked program](../spec/09-representation-and-tooling.md#one-authoritative-checked-program).
It already gives multiple consumers the same resolved decisions. That is
not yet an independently specified operational semantics. Before designing
a certificate format, see whether a small independent consumer can explain
both the rollback and drain traces from those decisions without consulting
source or duplicating the checker. If it can't, identify the missing fact
before redesigning the IR.

## Decision and evidence still needed

[SPARK's adoption guidance](https://www.adacore.com/press/new-spark-adoption-guidance-published)
separates data flow, absence of runtime errors and selected functional
properties. Keep that distinction without making users select a language
level. Ordinary checking should remain predictable. Runtime checks can
prevent an invalid access without proving a program never traps. Bounded
exploration can find counterexamples; [Kani's unwinding example](https://model-checking.github.io/kani/tutorial-loop-unwinding.html)
shows why establishing sufficient bounds is a separate obligation.

**Keep now:** typed recovery, explicit authority, scoped exclusion and
ordered cleanup. Don't infer rollback from failure, purity from a read-only
parameter, or totality from a successful check. Keep public promises
independent of private inference. Don't erase runtime checks on the strength
of optional, incomplete analysis.

**Resolve before consolidation:** compare the existing language, value-like
publication and explicit outcome relations on these same edits. Require a
correct representation change to keep the caller working and a wrong edit
to produce either a concrete counterexample or a precise unmet obligation.
Try changing the generic input to fail after one visit, reversing capture
layout consistently, and admitting a descendant before refusal. Include
an unrelated rename and a clean versus incremental rebuild. Record the
caller and provider text, any proof-only code, diagnostics, build and edit
time, allocations and runtime. No comparative timing or proof-maintenance
measurements are established by this review.

If ordinary encapsulation removes the dangerous choices at comparable cost,
prefer it. If it leaves recurring invisible promises but modular relations
catch the errors without leaking implementation, pursue those relations.
If reasoning repeatedly needs a second reconstruction of control flow or
special axioms for common operations, reopen the core semantics instead.
A solver, proof language and machine backend can wait for that evidence.
