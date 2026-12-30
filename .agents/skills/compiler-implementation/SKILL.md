---
name: compiler-implementation
description: Use when debugging, reviewing, implementing or qualifying accepted Vero behavior in the compiler, runtime, standard library, CLI, or editor tools. Not for choosing semantics or documentation-only changes.
---

# Implement and qualify Vero behavior

1. Read the affected [spec](../../../docs/spec/README.md) or
   [API](../../../docs/stdlib/README.md) and its tests. If the contract
   doesn't settle the behavior, use [language-contracts](../language-contracts/SKILL.md).
   Consult private `qualification.md` for target or regression history and
   `design/witnesses.md` for earlier counterexamples only when relevant.
2. Pick a complete caller and an edit with an observable difference. Name
   the success, rejection, recovery, and cleanup behavior that matters. Trace
   the required path through the frontend, checker, lowering, and runtime.
   For a review, reproduce the failure on the named revision and check a
   nearby valid control. Separate confirmed defects from missing coverage.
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
5. For performance work, use the `performance` skill. Verify output and the
   timed region. Record workload, target, variability and safety settings.
   Inspect optimized code or measure phases before attributing a gap to
   lowering. Measure check/build latency when the change affects the edit loop.
6. Update private `qualification.md` when support claims change. Include
   revision, target and checks run. Separate software Vulkan from hardware
   results and earlier runs from final-tree checks. Update `roadmap.md` only
   when the next decision or remaining work changes.
