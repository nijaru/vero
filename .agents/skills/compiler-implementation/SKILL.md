---
name: compiler-implementation
description: Use when implementing or qualifying accepted Vero behavior in the compiler, runtime, standard library, CLI, or editor tools. Not for choosing semantics or documentation-only changes.
---

# Implement and qualify Vero behavior

1. Check the [current priorities](../../../docs/roadmap.md#current-priorities) and
   [test map](../../../docs/roadmap.md#implementation-and-qualification).
   Read the affected [spec](../../../docs/spec/README.md), [standard APIs](../../../docs/stdlib.md)
   and relevant [witnesses](../../../docs/design-witnesses.md). A witness is an
   expectation, not proof of support. Use [language-contracts](../language-contracts/SKILL.md)
   for an unsettled rule.
2. Pick a complete caller and an edit with an observable difference. Name
   the success, rejection, recovery and cleanup behavior that matters. Trace
   the required path through the frontend, checker, lowering and runtime.
   Fix missing facts where they originate. No blanket copying, hidden clones,
   erased loans, private-body privileges or alternative execution paths.
3. Keep one checked program. Check generics once under declared bounds;
   specialize checked facts, not source. Preserve argument order, backing
   and writeback dependencies, protected outgoing values, drops and task or
   device completion. Test changes to the shared path outside the motivating case.
4. Exercise the [real CLI or editor entry point](../../../docs/spec/09-representation-and-tooling.md#project-and-target-selection)
   and [affected suites](../../../tests/README.md). Use a separate module when
   the caller relies on an interface. Run intended rejections through the
   checker only; verify the rule and causal span. Never execute unsafe probes.
   Test defined traps separately from invalid source. Start with
   `python3 scripts/verify.py --quick`. For changes to lowering or formatting,
   run `--suite differential_prop` to compare native profiles before and after
   formatting. For ownership, runtime or FFI changes, run `--sanitizers` and
   `--linux --sanitizers` to include Linux leak detection. For GPU runtime
   changes, [require the affected backend](../../../tests/README.md#verify-a-checkout)
   in both GPU suites. Sanitizers do not instrument the Rust runtime archive.
5. For performance work, verify the output and timed region before comparing
   optimized builds. Record workload, target, variability and safety settings.
   Inspect optimized code or measure phases before attributing a gap to lowering.
   Measure check/build latency when the change affects the edit loop.
6. Reconcile affected [roadmap](../../../docs/roadmap.md) and [comparison](../../../docs/comparisons.md#compare-by-workload)
   claims with the routes actually run. Distinguish compiler support from
   hardware qualification. Report unrun targets explicitly.
