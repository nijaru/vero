---
name: language-contracts
description: Use when developing, revising, or independently reviewing intended Vero syntax, semantics, standard API contracts, or language-design trade-offs; not for implementing a settled contract or looking up current compiler support.
---

# Develop and review language contracts

## Establish the question

Read the [priorities](../../../docs/constitution.md#decision-priorities), the
[accepted baseline](../../../docs/core-design.md#0-semantic-invariants-and-design-choices)
and the full affected contracts, including interacting acquisition, inference,
origin, control and cleanup rules. Select existing complete
[specimens and witnesses](../../../docs/README.md#contract-topics-and-combined-programs).
Use the [roadmap](../../../docs/roadmap.md#open-design-evaluations) for unresolved
evaluations, not as a second semantic specification.

- Distinguish a language rule, a library API choice and a current checker limitation.
  Compiler acceptance is not a gate for evaluating intended semantics; unsupported
  syntax is not an ownership counterexample.
- Treat the baseline as revisable, not presumptively optimal. A concrete authoring
  cost or ordinary composition failure can justify reconsideration without an
  unsafety counterexample. Do not turn a general preference into a blanket ban.
- Preserve the stated goals while comparing coherent alternatives. Do not infer
  source constraints from current checker representation or backend convenience.
  Establish actual dependencies before narrowing the language.

## Compare complete alternatives

Use the [reference map](../../../comparisons/README.md#select-reference-models)
and [contract evidence](../../../comparisons/contracts.md). Select strong relevant
countermodels across the corpus, not only the latest named languages. Consult the
underlying source or primary contract for material claims; reuse valid evidence
without rerunning every port or adding one merely to grow the list.

- Specify the behavior to preserve in a complete program and a realistic refactor:
  success, relevant failure/recovery, actual owners and retained results, observable
  cleanup and permitted costs. Include direct and indirect use when the distinction
  matters. Repeated scaffolding and needing checker internals are UX signals, not
  normal authoring requirements.
- Compare readability, writing effort, composition, semantic complexity, runtime
  costs and compiler costs. A permitted alternative is not evidence of its benefit;
  shorter notation alone does not establish simplicity or speed.
- Keep source review, checker acceptance, native execution, idealized models and
  measurement distinct. Disclose changed guarantees and unresolved costs. Do not
  claim universal optimality, soundness or performance from examples.

## Review and reconcile

Give independent reviewers the same pinned revision, goals, scope and source map.
Do not preload another reviewer's conclusions as established defects. Require
findings to identify the affected contract, a concrete program/refactor and its
consequence, with alternatives and uncertainty where material. Verify findings
against the complete interacting rules; reconcile evidence rather than count votes.

For an authorized design change, update the semantic owner and affected specimens,
witness expectations and comparative rationale together. Make syntax, input/type
selection, acquisition, evaluation/control, origins, cleanup and failure concrete
where relevant; a signature alone is not a complete contract. Do not claim compiler
support from a design edit.

Leave an unchosen question at the roadmap's existing owner with its baseline,
competing models and a concrete discriminating program or missing evidence.
Research and proposals remain evidence, not adopted decisions. Once the affected
contract is settled, use [compiler-implementation](../compiler-implementation/SKILL.md)
for delivery; other accepted work need not wait.
