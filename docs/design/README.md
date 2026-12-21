# Vero language design

[Design 11](next.md) is the adopted target. Start with the
[readings command](next.md#start-with-a-file), then change its
[stored policy](next.md#retain-the-scoring-rule). The
[module rules](next.md#rules-at-module-boundaries) and
[call semantics](next.md#call-semantics) say what a caller can rely on.

For code you can run today, use the [guide](../guide/README.md),
[specification](../spec/README.md) and [standard library](../stdlib.md).
The [roadmap](../roadmap.md#active-sprint--days) records implementation
gaps and the next decision. A design example is not a passing test.

## Review a choice

Use the [constitution](../constitution.md) to judge alternatives.
The following studies supply examples and counterexamples, not additional
requirements. Check [what was actually run](../comparisons.md#find-a-decision).

| Question | Studies |
| --- | --- |
| What should change next vs. peer languages? | [Semantic audit and friction ledger](semantic-audit.md) |
| Can a caller predict what a private edit changes? | [Foundations](foundations.md), [callback edits](callback-edits.md), [correctness experiments](correctness.md) |
| What stays alive after a call? | [Removing returned views](without-views.md), [retention](retention.md), [storage](storage.md) |
| What happens on the next read or insertion? | [Iteration](iteration.md), [reader recovery](reader.md), [collections](collections.md), [API audit](api-audit.md) |
| What survives a failed operation? | [Construction](construction.md), [failure](failure.md), [propagation](propagation.md), [resource owners](owners.md) |
| When can work overlap or storage be reused? | [Tasks](tasks.md), [completion](completion.md), [compute](compute.md), [SIMD](simd.md) |

## Earlier designs

The [booking review](booking-review.md) follows one application from
a command to a service. The [Design 10 reference](candidate.md) preserves
the old rules alongside its examples. Use the [change summary](next.md#changes-from-design-10)
to interpret differences, not the earlier drafts as a second specification.
