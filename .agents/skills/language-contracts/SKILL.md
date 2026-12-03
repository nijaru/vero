---
name: language-contracts
description: Use when developing, revising, or independently reviewing intended Vero syntax, semantics, standard API contracts, or language-design trade-offs; not for implementing a settled contract or looking up current compiler support.
---

# Develop and review language contracts

## Choose the scale of the review

Read the [constitution](../../../docs/constitution.md). For a broad design
review, start from what an idiomatic project gains by choosing each reference
language: what it can express, build, optimize and guarantee, what it delegates,
and which constraints enable or limit those gains. Compare coherent language
models before narrowing to particular mechanisms. Let their strengths challenge
Vero's defaults and abstractions. Project examples are evidence, not a list of
requirements; don't start by porting a Vero specimen or holding its API fixed.

For a specific contract, select
existing [complete programs](../../../docs/README.md#contract-topics-and-combined-programs).
State the user-visible behavior, permitted costs and abstraction boundaries to
preserve. Include a realistic change to the program: extracting a helper, storing a
callback, choosing behavior at runtime, retaining a result or adding recovery.
Write or adapt the task as a complete program in candidate Vero syntax before
settling the mechanism. Where styles compete, compare the same task and refactor
in both. Keep alternatives distinct from accepted specimens. Do not start from a
favorite feature or make the present API the requirement.

Then read the [accepted baseline](../../../docs/spec/README.md#semantic-invariants)
and full affected contracts, including interacting acquisition, inference, origins,
control and cleanup. Use the [roadmap](../../../docs/roadmap.md) for review dependencies
and unresolved alternatives, not as a second specification.

- Distinguish a language rule, library policy, checker limitation and missing evidence.
  Unsupported syntax is not an ownership counterexample; a design-only example is
  not execution evidence.
- Treat the baseline as revisable. Ordinary composition failure or material authoring
  burden can justify a correction without an unsafety counterexample. Migration
  effort is not a reason to retain a worse contract; long-term semantic, authoring,
  runtime and compiler costs still matter.
- Follow the [baseline review](../../../docs/roadmap.md#language-design-review).
  Derive what is required in the core, expressible as library policy, deferred
  but constraining, or excluded. Specify source-visible behavior independently
  of the compiler. Use sketches, semantic models and disposable prototypes when
  they help decide a question about the internal model or its feasibility.
- Make ordinary design judgments directly. Seek subjective input only when
  concrete alternatives imply a consequential difference in what Vero should
  prioritize and the constitution and example programs do not resolve it.

## Test alternatives on comparable programs

Use the [reference map](../../../comparisons/README.md#select-reference-models)
and [comparative evidence](../../../comparisons/contracts.md). Select relevant models
with different trade-offs, not just the nearest borrowing languages or the latest
languages named in conversation. Reuse valid research; neither every language nor a
new executable port is required for every decision.

- Consult primary contracts or source for material claims. Pin the release/revision
  and distinguish historical rationale, a proposal, adopted policy and shipped behavior.
  A tutorial or roadmap is not proof that a facility has the claimed current semantics.
  At a milestone decision, verify that reused observations still cover the
  workload, refactor and release in question. Refresh changed or material
  claims from primary sources; run the matched case when it could change the
  decision. Keep source review, executed evidence and measurements separate.
- When testing a specific choice, use comparable tasks and include a growth or
  refactor case where it distinguishes the alternatives. Use each model's idioms.
  Account for success, failure/recovery, actual owners and retained state, ordered
  effects and cleanup. Include indirect calls or separately authored modules when
  abstraction is the question. Avoid comparing an idealized alternative to only the
  baseline's worst spelling.
- Compare writing and reading effort, composition, semantic complexity and actual
  costs. Name guarantees gained or lost. Different APIs may deliberately preserve
  different retry state; verify the promised state before calling that a contradiction.
  Repeated scaffolding and requiring checker internals are authoring costs, not
  obligations the user must accept.
- Separate source review, checking, native execution, bounded semantic models and
  measurement. Check what a model assumes: a transition model supplied resolved types
  and loans cannot validate source inference. Do not turn example success into a
  soundness, usability or performance claim.

## Review a fixed input, then resolve findings

Give independent reviewers the goals, full relevant source and the same actual
reviewed contents. HEAD alone does not pin a dirty checkout: use content hashes or
an immutable temporary read set, and reconcile later changes before adopting a
finding. Keep review manifests and raw reports out of the maintained specification.
Do not preload another reviewer's conclusions as established defects.

Require a finding to identify the rule, concrete program/change and consequence.
Verify it against the complete interacting contracts and actual survivor types.
Distinguish a contradiction, an intentional trade-off, a better supported alternative
and an implementation gap. Reconcile evidence rather than count votes; an intentional
policy can still be inferior, but being different does not itself make it inconsistent.

For an adopted correction, update the semantic owner, affected programs and expected
outcomes together. Specify syntax, type/input selection, acquisition, evaluation,
origins, cleanup and failure where relevant; a signature alone is not a contract.
Remove superseded alternatives and stale callers instead of layering exceptions.
Keep external evidence and unchosen alternatives at their existing owners by link.

## Close a decision without pretending it is proved

A settled decision has one selected contract, its required program outcomes, explicit
trade-offs/exclusions and identifiable qualification gaps. Leave a genuinely unchosen
alternative at the roadmap's existing owner with a discriminating program or missing
evidence. Do not create a parallel decision log or repeat the selected rule there.

Reopen for a concrete conflict, material authoring cost, stronger coherent alternative
or newly relevant interaction—not another unscoped request to find flaws. Reuse prior
valid evidence and explain what changed. A coherent baseline is revisable, not a
promise that further design mistakes are impossible.

For implementation work, use
[compiler-implementation](../compiler-implementation/SKILL.md). Design adoption alone
does not change compiler support or qualification.
