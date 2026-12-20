# Vero documentation

Vero is experimental and unreleased. [Install and run](../README.md#install-and-run),
then follow the [language guide](guide/README.md) or explore the
[examples](../examples/README.md). The [specimens](specimens/README.md)
include larger programs and edits the compiler should reject.

## Use Vero

| Question | Reference |
| --- | --- |
| How do I check, run, test or inspect a package? | [CLI and project layout](spec/09-representation-and-tooling.md#project-and-target-selection) · [Editor setup](../editors/README.md) |
| What does a program mean? | [Language specification](spec/README.md) · [Current model](current-model.md) |
| What does an operation cost and what happens on failure? | [Standard library by module](stdlib.md) |
| Which targets and features have been tested? | [Implementation and qualification](roadmap.md#implementation-and-qualification) · [Compatibility](roadmap.md#compatibility) |

## Review or change the language

The [constitution](constitution.md) sets the goals. [Design 11](design/next.md)
is the adopted target, not a description of today's compiler. The
[design studies](design/README.md#review-a-choice) compare alternatives.
The [roadmap](roadmap.md#active-sprint--days) owns priorities and open work.

Check a change against the [cross-module cases](roadmap.md#language-design-review),
[acceptance and rejection examples](design-witnesses.md), [application results](qualification.md)
and [other languages](comparisons.md#find-a-decision). Keep proposals in
`design/`. Update the owning `spec/` or `stdlib/` page when a rule changes,
then [verify the implementation and examples](../tests/README.md#verify-a-checkout).
