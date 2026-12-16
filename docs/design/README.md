# Designing Vero from programs

**Status: exploration.** The [constitution](../constitution.md) is the brief.
Everything below it, including the memory model and standard library, is open.
These are paper designs, not syntax accepted by the compiler. For runnable
code use the [guide](../guide/README.md). The [roadmap](../roadmap.md#current-priorities)
tracks progress.

Start by reading [small programs](everyday.md) and [the report edit](report.md)
as a programmer. Could you predict what happens? Which facts did you have
to look up? The sketches deliberately disagree where there is a choice to
make. No design wins by matching the current implementation.

## Work the language must support

Each row changes the problem, not just the number of lines. The right
column is a check on the proposed experience, not a feature request.

| Program | Change to make | Question the design must answer |
| --- | --- | --- |
| [Greeting](everyday.md#greeting) | Redirect output to a broken pipe | Who reports failure? |
| [Calculator](everyday.md#calculator) | Import the operation and pass an overflowing value | Can callers distinguish invalid input from arithmetic failure? |
| [Word count](everyday.md#word-count) | Include non-ASCII spacing and repeated separators | What are the units and what gets allocated? |
| [Report CLI](report.md) | Replace whole input with a refillable stream, then retain a match | Which data must survive a refill? What output survives a late error? |
| [Configuration parser](config.md) | Return a setting from an imported parser, then replace its input | Does a result own its text? Where must a copy happen? |
| [Generic collection](collection.md) | Wrap a map and update a projected entry through a callback | Can the wrapper preserve useful access without exposing its layout? |
| HTTP service | Add a deadline while clients hold all available connections | Who owns the connection and releases capacity on refusal? |
| Key-value store | Pipeline requests, then interrupt a write before acknowledgement | Which changes committed? Is retry safe? |
| Physics simulation | Change layout and parallelize a reduction | Which changes preserve overflow behavior and numerical order? |
| Tensor computation | Keep an intermediate on a device and abandon the consumer | Where are transfers, synchronization and safe storage reuse visible? |
| Embedded controller | Replace dynamic storage with a fixed budget and remove the host runtime | What still works, and how does exhaustion reach the caller? |

## From sketches to a language

1. **Write the application first.** Give inputs, expected output, a real
   edit across a boundary and a failing case. Keep a complete path from
   entry to result. Mark invented library operations and explain their cost.
2. **Compare alternatives on that path.** Change one decision at a time
   where possible. Include the best version without a new language feature.
   Distinguish knowledge needed by the caller from work done by the library.
3. **Derive rules.** Settle expressions and declarations together with
   values, access and lifetime. Then test types, calls, failure, generics,
   iteration and module boundaries against those choices. Extend the same
   account to storage, foreign code, concurrency, compute and tools. Revisit
   earlier rules if the combined language becomes harder to predict.
4. **Try to disprove the candidate.** Give someone the public interfaces
   and a change request without the proposed answer. Record their prediction,
   edit, mistakes and repairs. Compare against idiomatic alternatives under
   the same constraints, not translations of Vero syntax.

A candidate is ready for review when the same rules explain the entire
set, including rejected edits, without relying on private implementations.
The [current cross-module cases](../roadmap.md#language-design-review) are
useful counterexamples. Preserve the problems they expose, not necessarily
how today's language solves them.
