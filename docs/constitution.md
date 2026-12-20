# Language constitution

**The complexity a programmer encounters should be proportional to the
complexity of the problem they are solving.**

Vero is a general-purpose language. Someone writing a file filter should
not have to choose a scheduler or learn how a buffer lends its storage.
Someone keeping part of that buffer after the next read must be able to
understand what keeps the data alive and what a copy costs. Both should be
writing the same language.

This is the design brief for [the redesign](design/README.md). It does not
prescribe a grammar, ownership system, runtime or compiler. The
[current model](current-model.md) and [specification](spec/README.md)
describe the language available today.

## Product strategy

Over the next several years, give developers a reason to choose Vero for
software that starts small and grows operational constraints. Start with
people building native tools, reusable libraries and network services.
They should be able to turn a useful script into a bounded, concurrent
program without rewriting it in a second language or giving up the ability
to explain a failure. A maintainer or coding agent should be able to change
one module using the published contracts of the others.

Design for software that agents may write and people must be able to
direct, review and change. Either may be the author of the next patch.
Use one language and one checked account of what it means. A machine
interface should expose the facts behind a diagnostic; the source and
human rendering should make the consequential choice understandable
without consulting a tool trace. Neither audience should have to infer
a public guarantee from private implementation details.

The test is a decision to keep using Vero as the work changes. Compare the
first useful program, a later cross-module edit and recovery from a real
failure against strong alternatives. Look for where people get stuck, what
they must learn, how long feedback takes and what the finished program
costs to run. A faster kernel alone cannot answer that question. Extend
these tests to systems and compute workloads before generalizing the claim.
The [engineering roadmap](roadmap.md#current-priorities) orders that work.

## What a programmer should be able to do

- **Start small.** Run a useful single file. Add modules, explicit storage
  or concurrency when the problem calls for them. An advanced feature must
  justify every obligation it places on people who do not use it. Show the
  ordinary call before adding a budget or tuning it. A test workload's
  numbers are not required arguments or hidden limits.
- **Reason from an interface.** A caller should know what can change, what
  survives, how failure is reported and when work is complete. Changing a
  private representation must not silently change those answers.
- **Rely on safety.** Safe code must preserve memory and type safety and
  exclude data races. Reject an invalid operation or define a safe runtime
  outcome. Name any trust boundary and the obligations on each side.
- **Control consequential costs.** Make copying, allocation, sharing,
  blocking and device transfers predictable from the operation and its
  contract. Do not require an optimizer to rescue an inherently expensive
  abstraction. Allow applications to control storage and execution where
  their environment demands it.
- **Change a working program.** Extract a helper, substitute an input,
  introduce a recoverable failure or move work to another processor.
  Keep the rules consistent. If the edit loses a guarantee, tell the
  programmer where, why and how to recover it.
- **Get prompt, dependable feedback.** People and coding agents should be
  able to predict unfamiliar code, inspect the same public facts and get a
  useful diagnostic at the edit. Measure the time and memory that takes.

## Judge the whole edit

- **Write:** Start from the requested behavior. What declarations, policy
  decisions and failure cases must the author supply? Include the library
  code needed to make the first call easy.
- **Read:** From the patch and published interface, identify what changes,
  what survives failure and what work can still happen. Separate checked
  facts, documented promises and measurements.
- **Change:** Exercise a plausible wrong edit as well as the intended one.
  Compare the human diagnostic with the structured answer. Recheck the
  repaired program's observable behavior, not just whether it builds.

A shorter patch can change the wrong behavior. A longer interface can
still omit the one fact needed to change a caller. Use [the report and
ledger edits](design/edit.md) as examples, not a fixed scoring formula.

## How to choose between designs

Choose the language we would want to use every day if every candidate
were already implemented equally well. Don't count compiler engineering,
migration effort or existing implementation coverage in that choice.
Do count what authors and reviewers must learn, the context needed to
edit unfamiliar code, feedback latency, reliability and the resources
programs consume. Once the design is clear, work out how to build it.

Prefer an expressive default and a direct way to control its cost. A
caller should be able to add a budget without switching APIs, or reuse
storage without changing the result. Don't demand ownership when a
temporary loan does the same work.

Design the caller's experience first. If a coherent interface is awkward
to implement, reconsider the implementation before changing the language.
A real safety or resource constraint can rule out a design. Convenience
for the compiler alone cannot.

A shorter spelling does not justify weaker safety or a hidden change in
behavior. Compare designs on the same inputs, outputs, failure paths and
resource limits. First rule out incorrect results and unsound access. Then
prefer the design that requires fewer independent concepts in ordinary code
while still expressing the demanding case. Count what moved into library
code, runtime work and diagnostics as well as what disappeared at the call.

Before adding a mechanism, show a program that needs it, the best solution
without it, and an edit that separates the two. Ask whether a library can
provide it and what other mechanism it could replace. Record the strongest
counterexample and the evidence that would reverse the decision.

A sketch can show how code reads. It cannot establish compilation speed,
runtime cost, learnability or soundness. Keep those claims separate.
