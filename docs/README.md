# Documentation

The accepted language has been redesigned; the current compiler has not yet completed
that migration. Choose the owner for the question rather than treating every example
as currently executable. Research and old commits do not override these owners.

| Question | Owner | Status |
|---|---|---|
| What should Vero optimize for? | [Constitution](constitution.md) | Accepted priorities and constraints |
| What does the intended language mean? | [Core design](core-design.md) | Accepted breaking value/reference contract |
| Which interactions must that design support? | [Design witnesses](design-witnesses.md) | Expected behavior, not execution evidence |
| What works in the compiler today? | [Language reference](language.md) | Implemented pre-migration subset and gaps |
| What should be implemented next? | [Roadmap](roadmap.md) | Semantic dependencies and migration sequence |
| How does the current compiler work? | [Compiler architecture](compiler-semantics.md) | Existing checker/IR implementation, not future language requirements |
| How is native code built? | [Backend](backend.md) | Existing tooling, internal ABI, runtime/target limits |
| What has actually been verified? | [Conformance](conformance.md) | Required commands, exact source/route checkpoints, gaps |
| How do I run the CPU workload? | [Records example](../examples/README.md) | Current runnable source, output/error behavior |

The old default-read/mut/take source modes and implementation-specific authority
machinery are still described where they exist in code. They are not accepted future
contracts or compatibility obligations. Core-design examples use the new language;
README/records and implemented-reference examples use the current compiler.

A migration slice updates source checking, complete native lowering, diagnostics,
callers, and the implemented reference together. Passing an earlier subset or reading
an accepted witness does not establish new support. Conformance alone owns platform
claims. Changes to an accepted contract need explicit reconciliation, not an alternative
private specification or an appended contradictory plan.
