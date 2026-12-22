# Active design studies

The [specification](../spec/README.md) and [standard library](../stdlib.md)
define Vero's current adopted semantics. This directory holds **only active
open proposals and audits**—historical pre-adoption studies live in git
history.

| Study | Scope |
| --- | --- |
| [Semantic audit & friction ledger](semantic-audit.md) | Cross-language friction tracking and settled verdicts. |
| [SIMD follow-up](simd.md) | Remaining SIMD design items: proven-length `chunks`/`chunks_mut`, `preferred_width`, permutations, and internal vector ABI. |
| [API audit](api-audit.md) | Open standard-library design questions (sequence destination transforms, map entry insertion). |

Evaluate proposals against the [constitution](../constitution.md),
[cross-language comparisons](../comparisons.md), and the
[four review gates](../roadmap.md#language-design-review). Keep unsettled code
sketches in `text` fences until adopted.
