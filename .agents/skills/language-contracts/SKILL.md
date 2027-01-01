---
name: language-contracts
description: Use when designing or auditing Vero syntax, semantics, or standard APIs, or deciding what to change after a comparison. For a settled contract use compiler-implementation.
---

# Evaluate a language change

Read the affected [spec](../../../docs/spec/README.md) or
[API](../../../docs/stdlib/README.md). Compiler acceptance isn't the contract.
In `~/github/nijaru/knowledge/projects/vero/`, use `constraints.md` and
`design/constitution.md` for adopted principles. Follow `design/README.md`
to the relevant decision and alternatives. State what choice the evidence
could change. Reopen a decision only for a new requirement, a counterexample
or evidence meeting its reconsideration condition.

1. Start with a concrete application edit. Write the desired caller before
   consulting current solutions. Compare the same edit
   without the disputed mechanism. Use [existing specimens](../../../tests/specimens/README.md)
   as counterexamples, not assignments. Show what must still fail and why.
2. Compare idiomatic solutions using `~/github/nijaru/knowledge/projects/vero/research/comparisons.md`.
   For a broad review, start from the strengths of each model rather than
   translating Vero syntax. Check consequential claims against pinned primary
   sources or executable controls. Separate unsupported syntax, static
   rejection, runtime enforcement, and untested proposals.
3. Identify the source of friction: language rule, standard API, compiler,
   tooling, or missing evidence. Compare as if all candidates were equally well
   implemented. Count what callers must repeat and what readers must know after
   extraction. Compare equivalent work, including allocation and cleanup, and
   measure runtime or compiler latency when a cost claim affects the choice.
4. Trace both outcomes through public signatures: acquisition and evaluation
   order, retained backing and writes, the actual owner after refusal, retry
   state, and exactly-once cleanup. Check indirect calls when relevant. Require
   an interface-level reason for each right granted to another module.

For independent review, give reviewers the same pinned program and contracts,
including uncommitted changes. Verify findings against the actual survivor
types and execution paths. A review vote or a passing example is not proof.

## Close the review

Identify who can fix each material problem: the language, compiler, standard
library, tools or caller. Give the deciding example and one disposition:

- **Adopt** a rule or reaffirm the existing one. State what must work and
  which nearby mistake must still fail.
- **Reject** an alternative. Name the guarantee it loses or the unnecessary
  cost, and what would justify reopening it.
- **Redesign** an inadequate contract. Name the smallest caller edit that
  must improve, the behavior to preserve and an observable acceptance test.
- **Defer** a choice. State the missing evidence and the trigger to revisit.
  Don't schedule another study unless its outcome could change the decision.

For read-only reviews, report recommendations without editing files. When
authorized to record them, keep evidence in `research/`, consequential choices
in `decisions/`, design contracts in `design/` and active work only in
`roadmap.md`. Label paper programs with `text` fences and predicted costs as
estimates. Don't present a proposed mechanism as accepted or shipped.

When implementing an accepted change, migrate callers, the public contract,
examples and tests together. Mark [intentional rejections](../../../tests/README.md#executable-documentation)
with `vero,reject`. Use [compiler-implementation](../compiler-implementation/SKILL.md)
to qualify the selected behavior.
