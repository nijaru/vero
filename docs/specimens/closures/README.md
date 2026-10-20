# Closure API witness

**Design-only; not runnable with the current compiler.** The program uses accepted
callable contracts, captures, opaque returns, tuples and arrays. Its source has not
been frontend-checked or executed; it does not qualify closure lowering or native
allocation behavior. [Core design](../../core-design.md#7-callables-and-closure-environments)
owns the meaning; [design witnesses](../../design-witnesses.md#closures-and-opaque-adapters)
owns the failure controls and required interactions.

[main.vro](main.vro) combines the five authoring cases in one standalone program.
Once implemented, the required outcome is exit zero with no stdout or stderr.

| Case | Source | Required observation |
|---|---|---|
| Local predicate | `local_predicate` | The omitted capture list borrows the array and threshold; index evaluation happens during invocation |
| Returned predicate | `above`, `returned_predicate` | Explicit `[limit]` snapshots the scalar, so the callback survives its factory's parameter slot |
| Stateful callback | `counter`, `twice`, `stateful_callbacks` | Borrowed forwarding preserves the owned counter's sequence 1, 2, 3; a caller-owned counter reaches 2 without transferring its storage |
| Consuming completion | `consuming_cleanup`, `with_completion`, `finish`, `completion_ownership` | A consuming call destroys a read-only body's captured guard; failed completion destroys the produced guard, while success returns that actual guard for later disposal; each guard drops once |
| Lending callback | `viewer`, `peek`, `labeled_viewer`, `peek_labeled`, `bounded_viewer`, `peek_bounded`, `lending_counter`, `tick`, `external_view`, `lending_callbacks` | Ordinary receiver-lending needs no explicit Env spelling; generic wrappers borrow the actual callback even with static labels; a named mixed-input relationship survives short-lived limits; external-data results survive destruction of callback metadata |

The completion Boolean selects a modeled completion result, not actual I/O.
[The streaming pipeline](../streaming-pipeline/README.md) owns the writer/flush,
retained-result and refusal scenarios. Passing these smaller cases would not
qualify those combined resource paths, general callable adaptation, or a memory
model. No heap promotion should be needed to express the programs; their eventual
representation and costs still require native qualification.
