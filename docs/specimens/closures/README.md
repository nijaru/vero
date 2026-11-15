# Closure API witness

**Design-only; not runnable with the current compiler.** The program uses accepted
callable contracts, value captures, opaque returns, tuples, arrays and explicit
callback boundaries. Its source has not been frontend-checked or executed; it does
not qualify closure lowering or native allocation behavior.
[Core design](../../core-design.md#7-callables-and-closure-environments) owns the
meaning; [design witnesses](../../design-witnesses.md#closures-and-opaque-adapters)
own the failure controls and required interactions.

[main.vro](main.vro) combines the authoring groups with the nested resource
composition in [scoped/lib.vro](scoped/lib.vro), and the separate
[factory library](factory/lib.vro)/[consumer](factory_calls/lib.vro).
Once implemented, the required outcome is exit zero with no stdout or stderr.

| Case | Source | Required observation |
|---|---|---|
| Local predicate | `local_predicate` | Inference snapshots the Copy array and threshold; changing the caller's array does not change the captured data, while indexing happens during invocation |
| Returned predicate | `above`, `returned_predicate` | An owned scalar snapshot survives its factory; explicit `[limit]` and default capture use the same acquisition policy |
| Trait factories | `factory/lib.vro`, `factory_calls/lib.vro` | Generic clients borrow anonymous outputs without Copy; inherited conjunction accepts only 4 and 5; repeated calls to one implementation share a type; only published opaque Copy is visible |
| Stateful callback | `counter`, `twice`, `stateful_callbacks` | Borrowed forwarding preserves sequence 1, 2, 3; explicit mut capture updates the caller's counter twice |
| Place bindings | `place_bindings`, `apply_twice`, `relay_target`, `install_target` | Direct/named and pointer/generic calls keep reference inputs; the target reaches 5, a borrowed pattern updates 3 to 4, and affine exchange returns 7 while installing 9 |
| Mixed capture construction | `capture_remainder` | Explicit initialization retargets the outer shared descriptor to second; inferred value capture then duplicates that descriptor; subsequent outer rebinding does not retarget it; the unused guard drops once |
| Consuming completion | `consuming_cleanup`, `with_completion`, `finish`, `completion_ownership` | A consuming call destroys a read-only body's affine captured guard; failed completion destroys produced U, success returns actual U; every guard drops once |
| Admission/retry | `admitted`, `admission_retry` | Explicit self returns pending work intact rather than reconstructing captures |
| Callback scope and cleanup | `scoped.nested`, `scoped.check` | Success returns the actual receipt after AB and one flush; body refusal drops it and discards pending A; completion refusal drops it but returns the failed buffer; skipped captures clean up; mutable invocation repeats; Copy permits consuming copies |
| Lending callback | `viewer`, `peek`, `labeled_viewer`, `peek_labeled`, `bounded_viewer`, `peek_bounded`, `lending_counter`, `tick`, `external_view`, `external_labeled`, `lending_callbacks` | Receiver-lending borrows actual environments; static labels do not erase loans; a stated mixed-input relation survives short-lived limits; external-data results can outlive callback metadata |

## Authoring and refactoring

The counter initializes private writable `[var count = start]` beside immutable
step. Repeating a mut fn literal prefix is unnecessary: body uses establish
invocation access, not a different capture policy. Changing step still rejects.
The increment literal mutates only its explicit mut parameter, so its empty
environment remains shared-callable. A target binder names the target; the input
remains mut int, with no argument autoborrowing.

Captured values are acquired at construction: Copy snapshots or affine transfers.
An inferred array capture stops before indexing and acquires the array, not the
particular runtime element. Explicit ref/mut captures instead retain their actual
borrows; inference never selects borrowing because a move would fail. Inferred
owned slots are immutable. Use explicit var for private writable state, independently
of whether invocation borrows or consumes the environment.

Capture initializers run once in written order in the enclosing scope. The driver
requires sequence 12, values (1,12), and name-resolution values (1,7): a later
initializer reads the enclosing first, not a new capture alias. An explicit generic
literal constructs one ticket before calls on two independently scoped inputs.
A computed mut capture initializer likewise constructs one descriptor and updates
the same caller counter twice. Final `..` admits ordinary value-captured remainder
in first-use order; it does not mean shared borrowing.

capture_remainder uses that ordering to duplicate a shared descriptor pointing to
second after explicit initialization. It then rebinds and moves away the outer
descriptor before changing first.end to 1. The callback still observes second.end=7.
This does not borrow the old descriptor slot or snapshot the referent. An affine
exclusive descriptor would transfer instead, preventing continued outer use.
Its unused Guard remains owned and drops once at environment cleanup.

admitted returns Err(self) to preserve the entire pending callback for retry.
Only this case needs an owning receiver name. finish infers owning invocation from
moving its guard. consuming_cleanup explicitly forces consuming invocation even
though its body only reads; construction already transferred the affine guard.

external_view and external_labeled write ByteView without origin names inside the
literal. Expected public bounds preserve their fixed external-data relationships;
annotations must not tie results to metadata. bounded_viewer similarly states the
receiver/result relation once despite its unrelated Limits input.

## Trait factories

Predicate's borrowed factory duplicates its shared input descriptor, not Self or
the parameter slot. Its output lists `origin view, Self`, retaining the actual
borrow without imposing Sized Self. The consumer ends the first selector before
changing threshold from 4 to 8, then observes the new threshold.

SelectorFactory's owning make returns scalar snapshots. Its default both[G] borrows
the two captured predicates under their public shared-call bounds; no Copy proof is
needed. Threshold 4 with interval [2,6) accepts 4 and 5. The generic default is
checked once, not against favorable implementations. Its existing result family
includes G; anonymous environments need no nominal wrapper or erasure.

Two Interval calls share an applied opaque identity despite runtime limits. Their
branch observations at 5 and 9 are (true,true) or (false,true). Threshold is another
family with the same call signature. Its implementation explicitly publishes Copy,
which public_copy and fork use. Interval's private scalar captures do not publish
Copy, and unknown SelectorFactory code cannot assume Threshold's stronger promise.
Implementation headers inherit omitted contracts; explicit stronger bounds remain
visible only through the selected public implementation.

Made[F], Saved and combine_exact name and retain existing outputs without creating
new opaque identities. Borrowed[origin a,F] applies a method's declared origin;
FieldView instead applies a signature to an unbound method with an elided input/
result relation. View fixes a callable environment receiver. HeldView must end
before its Bytes-owning viewer. That viewer receives actual storage from an affine
TextBuilder, not an assumed infallible extraction from managed Text.

## Explicit callback boundaries

[Callback scope](../../core-design.md#callback-scope) is ordinary function scope.
The scratch and buffered-output helpers use explicit nested literals; there is no
flat use-fn tail surface. A callback's return and ? target that callback. WorkError
is then wrapped into the outer OutputError by the ordinary helper; no nonlocal
return is inferred to remove braces. Name the helper's result when caller code
must continue afterward.

Both inputs use borrowed-place binders. Inner `[mut writer]` explicitly reborrows
the writer target, rather than acquiring the affine Buffered value or borrowing a
hidden parameter-descriptor slot. Its loan ends before output completion. Scratch
is helper-owned; its higher-ranked borrow cannot escape through fixed U/E.

A skipped consuming callback still destroys its acquired receipt exactly once.
The mutable callback returns snapshots 1 and 2. twice_owned requires Copy and invokes
two acquired copies of an empty consuming environment; the caller's original
remains available until `(move body)()` consumes it. Reusing body afterward rejects.
An affine receipt environment cannot satisfy that Copy requirement. Captures clean
up in construction order, including when the body is never invoked.

Reject moving an affine capture before a later argument needs it, moving an
exclusive descriptor when a reborrow was intended, writing an inferred immutable
capture, escaping scratch, or breaking to an outer loop from a callback. Ordinary
lexical Result recovery does not add a callback boundary or remove these rules.

The [streaming pipeline](../streaming-pipeline/README.md) owns the broader writer,
retained-completion and refusal scenarios. These specified smaller outcomes are
not executed cleanup, a memory-model proof, or measured allocation behavior.
