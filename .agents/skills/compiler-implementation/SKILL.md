---
name: compiler-implementation
description: Use when implementing or qualifying accepted Vero behavior in the compiler, runtime, standard library, CLI, or editor tools. Not for choosing semantics or documentation-only changes.
---

# Implement and qualify Vero behavior

1. Check the affected [spec](../../../docs/spec/README.md),
   [standard APIs](../../../docs/stdlib/README.md),
   [specimens](../../../tests/specimens/README.md), and private qualification
   and witness records in `~/github/nijaru/knowledge/projects/vero/`
   (`constraints.md`, `qualification.md`, `design/witnesses.md`). A witness is
   an expectation, not proof of support. Use [language-contracts](../language-contracts/SKILL.md)
   for an unsettled rule.
2. Pick a complete caller and an edit with an observable difference. Name
   the success, rejection, recovery, and cleanup behavior that matters. Trace
   the required path through the frontend, checker, lowering, and runtime.
   Fix missing facts where they originate. No blanket copying, hidden clones,
   erased loans, private-body privileges, or alternative execution paths.
3. Keep one checked program. Check generics once under declared bounds;
   specialize checked facts, not source. Preserve argument order, backing
   and writeback dependencies, protected outgoing values, drops, and task or
   device completion. Test changes to the shared path outside the motivating
   case.
4. Exercise the [real CLI or editor entry point](../../../docs/spec/09-representation-and-tooling.md#project-and-target-selection)
   and [affected suites](../../../tests/README.md). Use a separate module when
   the caller relies on an interface. Run intended rejections through the
   checker only; verify the rule and causal span. Pair each rejection with a
   repair. Compare warm and `--no-cache` results after dependency edits.
   Test defined traps separately from invalid source. Select checks by
   [change type](../../../tests/README.md#verify-a-checkout). For GPU changes,
   [require the intended backend](../../../tests/README.md#gpu-qualification)
   in both suites; a Linux container run only exercises software Vulkan.
5. For performance work, verify the output and timed region before comparing
   optimized builds. Record workload, target, variability, and safety settings.
   Inspect optimized code or measure phases before attributing a gap to
   lowering. Measure check/build latency when the change affects the edit loop.
6. Record changed qualification claims in `qualification.md` with the exact
   revision, target and checks run. Separate software Vulkan from hardware
   results and earlier runs from final-tree checks. Update `roadmap.md` only
   when the next decision or remaining work changes.
