# Closure API witness

**Design-only; not runnable with the current compiler.** The program uses accepted
callable contracts, value captures, opaque returns, tuples, arrays and explicit
callback boundaries. Its source has not been frontend-checked or executed; it does
not qualify closure lowering or native allocation behavior.
[Core design](../../spec/06-callables-and-erasure.md) owns the
meaning; [design witnesses](../../design-witnesses.md#closures-and-opaque-adapters)
own the failure controls and required interactions.

[main.vro](main.vro) combines the authoring groups with the nested resource
composition in [scoped/lib.vro](scoped/lib.vro), and the separate
[factory library](factory/lib.vro)/[consumer](factory_calls/lib.vro).
Once implemented, the required outcome is exit zero with no stdout or stderr.

| Case | Source | Required observation |
|---|---|---|
| Local predicate | `local_predicate` | Explicit `[..]` snapshots the Copy array and threshold; changing the caller's array does not change the captured data, while indexing happens during invocation |
| Returned predicate | `above`, `returned_predicate` | An owned scalar snapshot survives its factory; explicit `[limit]` or `[..]` retains the snapshot; omission borrows and cannot escape the dying parameter |
| Trait factories | `factory/lib.vro`, `factory_calls/lib.vro` | Generic clients borrow anonymous outputs without Copy; inherited conjunction accepts only 4 and 5; repeated calls to one implementation share a type; only published opaque Copy is visible |
| Stateful callback | `counter`, `twice`, `stateful_callbacks` | Borrowed forwarding preserves sequence 1, 2, 3; explicit mut capture updates the caller's counter twice |
| Immutable descriptor capture | `borrowed_descriptor_callback` | One inferred capture permits sequential target mutation and metadata inspection; total reaches 3, calls reaches 2, and the uncaptured sibling remains writable at 7 |
| Construction preparation | `construction_preparation` | Literal fields and explicit borrowed captures can prepare an exclusive view before reading the source length; final values are [2,3], with length 2 |
| Frozen target, replaceable metadata | `frozen_reference_target` | The literal consumes the original descriptor into a slice view and changes 4 to 5; the writable source slot is reinitialized to the separate [9] |
| Assignment source context | `assignment_reference_view` | The RHS consumes the original descriptor into a slice view of [4] before destination-index evaluation reinitializes parent to [9]; installation does not retarget it |
| Place bindings | `place_bindings`, `apply_twice`, `relay_target`, `install_target` | Direct/named and pointer/generic calls keep reference inputs; the target reaches 5, a borrowed pattern updates 3 to 4, and affine exchange returns 7 while installing 9 |
| Mixed capture construction | `capture_remainder` | Explicit initialization retargets the outer shared descriptor to second; inferred value capture then duplicates that descriptor; subsequent outer rebinding does not retarget it; the unused guard drops once |
| Consuming completion | `consuming_cleanup`, `with_completion`, `finish`, `completion_ownership` | A consuming call destroys a read-only body's affine captured guard; failed completion destroys produced U, success returns actual U; every guard drops once |
| Admission/retry | `admitted`, `admission_retry` | Budget 0 returns the original two-byte job and its work callback intact. Retry at budget 2 returns 2 and drops the captured guard once |
| Callback scope and cleanup | `scoped.nested`, `scoped.check` | Success returns the actual receipt after AB and one flush; body refusal drops it and discards pending A; completion refusal drops it but returns the failed buffer; a skipped borrowing callback leaves the receipt live, then a skipped owning callback drops it once; mutable invocation repeats; Copy permits consuming copies |
| Lending callback | `viewer`, `peek`, `labeled_viewer`, `peek_labeled`, `bounded_viewer`, `peek_bounded`, `lending_counter`, `tick`, `external_view`, `external_labeled`, `lending_callbacks` | Receiver-lending borrows actual environments; static labels do not erase loans; a stated mixed-input relation survives short-lived limits; external-data results can outlive callback metadata |

## Authoring and refactoring

The counter initializes private writable `[var count = start]` beside immutable
step. Repeating a mut fn literal prefix is unnecessary: body uses establish
invocation access, not a different capture policy. Changing step still rejects.
The increment literal mutates only its explicit mut parameter, so its empty
environment remains shared-callable. A target binder names the target; the input
remains mut int, with no argument autoborrowing.

Without a capture list, checked operations infer shared borrowing, exclusive borrowing
or actual affine ownership demand. Inspection no longer takes ownership merely because
a helper needs a larger record. Indexing still selects the base path rather than an
effectful runtime element; bounds/index work remains at invocation. Explicit `[value]`
and final `..` select value acquisition (Copy snapshots or affine transfers). Escape
failure never retries as ownership; returned readers need explicit value capture.
In `scoped.skipped`, consuming invocation alone does not transfer a borrowed
receipt. Changing the body from inspecting its field to consuming the receipt
transfers it at construction, even though `skip` never invokes it. A use of the
receipt after the second call must diagnose that move, pointing to the consuming
use in the body. An explicit `[receipt]` can pin that handoff. Owned slots are not
made writable by inferred invocation access: use explicit var
for private writable state. The immutable-descriptor caller exercises
[unique-immutable inferred capture](../../spec/06-callables-and-erasure.md#closures-and-captures),
not a writable metadata slot or an ordinary shared reference with extra authority.
Its explicit mut deref parent child request joins target mutation and temporary
metadata inspection while preserving the actual source-storage lease.

frozen_reference_target and assignment_reference_view consume the old descriptor
into the projected slice, then reinitialize its writable slot to the separate [9].
Their [4] view is never retargeted. No metadata freeze or invented slot lease is
needed; an immutable or unreinitialized source slot could not support the later
parent use. Existing loans through continuing borrowed storage remain real.

Capture initializers run once in written order in the enclosing scope. The driver
requires sequence 12, values (1,12), and name-resolution values (1,7): a later
initializer reads the enclosing first, not a new capture alias. An explicit generic
literal constructs one ticket before calls on two independently scoped inputs.
A computed mut capture initializer likewise constructs one descriptor and updates
the same caller counter twice. Final `..` admits ordinary value-captured remainder
in stable declaration/path order; it does not mean borrowed inference.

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
changing threshold from 4 to 8, then observes rejection at 7 and acceptance at 8.

SelectorFactory's owning make returns scalar snapshots. Its default both[G] borrows
the two captured predicates under their public shared-call bounds; no Copy proof is
needed. Threshold 4 with interval [2,6) accepts 4 and 5. The generic default is
checked once, not against favorable implementations. Its existing result family
includes G; anonymous environments need no nominal wrapper or erasure.

Two Interval calls share an applied opaque identity despite runtime limits. Their
branch observations at 5 and 9 are (true,true) or (false,true). A Threshold at 4 tested at 3/4 and an Interval
of [4,8) tested at 3/7 both yield (false,true), but they belong to distinct opaque
families with the same call signature. Threshold's implementation explicitly
publishes Copy, which public_copy and fork use to produce two owned copies. Interval's private scalar captures do not publish
Copy, and unknown SelectorFactory code cannot assume Threshold's stronger promise.
Implementation headers inherit omitted contracts; explicit stronger bounds remain
visible only through the selected public implementation.

Made[F], Saved and combine_exact name and retain existing outputs without creating
new opaque identities. These queries fully apply declaration type/const binders;
G in combine_exact is a rigid outer argument, not an unresolved invocation binder.
Generated opaque method families remain available alongside named associated families.
Borrowed[origin a,F] applies a method's declared origin;
FieldView instead applies a signature to an unbound method with an elided input/
result relation. View fixes a callable environment receiver. HeldView must end
before its Bytes-owning viewer. That viewer receives actual storage from an affine
TextBuilder, not an assumed infallible extraction from managed Text.

## Explicit callback boundaries

[Callback scope](../../spec/06-callables-and-erasure.md#closures-and-captures) is ordinary function scope.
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
up in reverse construction order, including when the body is never invoked.

Reject moving an affine capture before a later argument needs it, reusing an
exclusive descriptor after ordinary owning transfer, writing an inferred immutable
capture, escaping scratch, or breaking to an outer loop from a callback. Ordinary
lexical Result recovery does not add a callback boundary or remove these rules.

The [streaming pipeline](../streaming-pipeline/README.md) owns the broader writer,
retained-completion and refusal scenarios. These specified smaller outcomes are
not executed cleanup, a memory-model proof, or measured allocation behavior.
