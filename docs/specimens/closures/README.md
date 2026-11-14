# Closure API witness

**Design-only; not runnable with the current compiler.** The program uses accepted
callable contracts, captures, opaque returns, tuples, arrays and explicit use headers. Its source has not
been frontend-checked or executed; it does not qualify closure lowering or native
allocation behavior. [Core design](../../core-design.md#7-callables-and-closure-environments)
owns the meaning; [design witnesses](../../design-witnesses.md#closures-and-opaque-adapters)
owns the failure controls and required interactions.

[main.vro](main.vro) combines the authoring groups with the nested/flat
resource-composition comparison in [scoped/lib.vro](scoped/lib.vro), and the separate
[factory library](factory/lib.vro)/[consumer](factory_calls/lib.vro).
Once implemented, the required outcome is exit zero with no stdout or stderr.

| Case | Source | Required observation |
|---|---|---|
| Local predicate | `local_predicate` | The omitted capture list borrows the array and threshold; index evaluation happens during invocation |
| Returned predicate | `above`, `returned_predicate` | Explicit `[limit]` snapshots the scalar, so the callback survives its factory's parameter slot |
| Trait factories | `factory/lib.vro`, `factory_calls/lib.vro` | Generic clients use anonymous outputs without Copy; inherited conjunction accepts only 4 and 5; repeated calls to one implementation share a type; explicit implementation Copy is visible without exposing private Copy |
| Stateful callback | `counter`, `twice`, `stateful_callbacks` | Borrowed forwarding preserves the owned counter's sequence 1, 2, 3; a caller-owned counter reaches 2 without transferring its storage |
| Place bindings | `place_bindings`, `apply_twice`, `relay_target`, `install_target` | Direct/named and pointer/generic calls keep reference inputs; the target reaches 5, a borrowed pattern updates 3 to 4, and initialized affine exchange returns 7 while installing 9 |
| Mixed capture construction | `capture_remainder` | Explicit initializer selects second.end before inferred address formation; later pointer rebinding changes first.end to 1 without retargeting the callback; its unused owned guard still drops once |
| Consuming completion | `consuming_cleanup`, `with_completion`, `finish`, `completion_ownership` | A consuming call destroys a read-only body's captured guard; failed completion destroys the produced guard, while success returns that actual guard for later disposal; each guard drops once |
| Admission/retry | `admitted`, `admission_retry` | Explicit self returns pending work intact rather than reconstructing captures |
| Flat callback composition | `scoped.nested`, `scoped.flat`, `scoped.check` | Both spellings return the actual receipt after writing AB and one flush; body refusal drops it and discards pending A; completion refusal drops it but returns the live failed buffer; unused affine consuming captures drop once; a mutating callback runs twice, and Copy evidence permits two consuming copies |
| Lending callback | `viewer`, `peek`, `labeled_viewer`, `peek_labeled`, `bounded_viewer`, `peek_bounded`, `lending_counter`, `tick`, `external_view`, `external_labeled`, `lending_callbacks` | Ordinary receiver-lending needs no explicit Env spelling; generic wrappers borrow the actual callback even with static labels; a named mixed-input relationship survives short-lived limits; external-data results survive destruction of callback metadata |

## Authoring and refactoring

The counter initializes fresh `[var count = start]` beside immutable `step`.
Its body establishes exclusive environment access; repeating a mut fn literal
prefix is unnecessary. Changing step remains an error, even in an exclusive or
consuming callback. The increment literal instead mutates only its explicit mut parameter, so its empty environment remains shared-callable. Its `mut slot` binding
names that target directly; the input remains mut int, with no argument autoborrowing.

external_view and external_labeled deliberately write ByteView annotations without
origin names. Their expected public bounds supply the fixed external-data origins;
adding/removing those annotations must not tie results to callback metadata.
bounded_viewer similarly states its mixed-input receiver relationship once in the
public return bound, not again on the implementation literal.

Capture initializers execute when the literal is constructed, not when invoked.
The driver checks their written order and enclosing-scope name resolution. Its
explicit for-binder callback constructs one ticket, then inspects two separately
scoped arrays; fresh invocation origins do not enter initializer scope.
A computed reference initializer `[mut value = expression]` likewise runs once, not
once per call: its backing descriptor lends the same caller-owned counter on both
invocations. The counter reaches 2 with one construction. This does not infer an
exclusive capture from body use.
A final `..` admits inferred shared captures alongside explicit entries. The
[iterator caller](../stdlib/iteration/lib.vro) explicitly borrows its mutable call counter
while inferring only settings.minimum, so an unrelated field remains writable.
Explicit names are already bound in the body and are not inferred again. Removing
all overrides leaves valid `fn[..]`, with the same shared inference as an omitted list.

capture_remainder constructs explicit entries first, then resolves the inferred
pointer.end address. Its initializer changes the pointer to second; rebinding it to
first afterward cannot retarget the callback. The guard is explicitly owned even
though unused in the body: environment cleanup must still destroy it once. No
inferred owned capture, initializer-scope alias or lifetime extension is involved.
Ownership, partial moves and actual cleanup remain ordinary; see the
[contract owner](../../core-design.md#contextual-closures-and-captures).

admitted returns Err(self) to preserve the whole pending callback for retry.
Only this case needs an owning receiver name. Finish infers owning invocation
from moving its captured guard. Consuming_cleanup explicitly uses consume fn
because its body only reads the guard: immediate destruction is the chosen policy,
not a stronger access demand.

## Trait factories

[Predicate](factory/lib.vro) has a reference-only interface and a default borrowed
factory. Its `fn[self]` copies the shared input descriptor, not Self or the local
parameter slot. Input well-formedness supplies Self:origin view. The returned
predicate retains that actual borrow; neither its Sized environment nor the
reference capture imposes Sized Self. The consumer disposes the first selector
before changing its threshold from 4 to 8, then observes the new threshold.

SelectorFactory's owning make method instead produces scalar snapshots. Its default
both[G] composes two anonymous outputs using only their public shared-call bounds;
no Copy proof is needed to borrow either captured callable. Threshold 4 combined
with interval [2,6) accepts exactly 4 and 5. The default is checked once, not by
examining either implementation's body. Its result family is indexed by G as well
as the selected implementation. This does not expose general named type-indexed
associated families.

The separate consumer selects either of two interval callbacks with different
runtime limits. Both calls use the same implementation and generic arguments, so
the branch has one applied opaque type: observations at 5 and 9 are `(true,true)`
or `(false,true)`. A threshold callback has a different identity despite the same
call signature. Threshold's implementation explicitly promises Copy; public_copy
uses it twice. Interval's private scalar captures do not expose opaque Copy, and
a generic SelectorFactory client cannot assume Threshold's stronger promise.
Implementation headers use [inherited method contracts](../../core-design.md#implementation-method-signatures):
Threshold keeps its explicit Copy return refinement while omitting the known self
type; Interval omits the result and inherits precisely the requirement's opaque
permissions/bounds, not every property its private closure happens to satisfy.
The consumer's Made[F] names the existing make result, and Saved retains that
actual predicate. Generic fork adds Made[F]:Copy and returns two owned copies;
Threshold can satisfy it, while Interval and an unconstrained SelectorFactory cannot.
combine_exact names both[G]'s existing result without wrapping it in another opaque
identity. A named associated output remains useful when it deserves an API name,
but no nominal callback environment is required merely for downstream naming.

The borrowed factory lists `origin view, Self`: a hidden reference depends on both
its origin and referent type, without owning Self. Its context identifies the family
but does not grant that dependency permission. Borrowed[origin a,F] applies the
method's declared origin. Live stores that selector and ends before source mutation. FieldView uses a signature selector
on an unbound method with an elided receiver/result relationship: its first ordinary
argument is ref[a] F. View instead fixes a callable's implicit environment receiver
as self:ref[a] Env. HeldView borrows the actual Bytes-owning viewer and must end
before destroying it. Neither form invents an implicit method argument slot or
reruns result elision against a function-item environment. The
[projection contract](../../core-design.md#public-invocation-results) keeps these
applications separate from evaluation, representation access and erasure.

These are specified outcomes and source-level relationships. No Vero frontend,
cleanup execution, native layout or allocation behavior has been qualified.

## Explicit flat callback boundaries

The [flat form](../../core-design.md#flat-callback-composition) replaces the two
nested closure/call braces in scoped.nested with two `use fn` headers.
Both callbacks infer owning invocation from moving the actual captured receipt;
capture acquisition and borrowed-place parameters remain visible; the repeated callback infers exclusive borrowing. The flat form omits
redundant local type annotations: the helpers and outer return interface supply the
same parameter/result contracts as the explicitly annotated nested form. One `_`
argument slot selects the receiving parameter; normal named/positional rules still
apply, and the slot need not be last. Creation
occurs at that argument's normal evaluation position, unlike input-first pipes.
The remaining source is the callback body, not outer-function continuation code.
Its return and try target that callback; the different WorkError/OutputError types make
an accidental outer return observably wrong. To continue in the caller afterward,
name the result of an explicitly nested block, as skipped/repeated do.

Both forms place-bind writer and scratch from their reference inputs. The inner
`[mut writer]` explicitly constructs a child borrow of the writer target; it does
not acquire the affine Buffered referent or borrow a hidden parameter-descriptor slot.
A plain `[writer]` would instead attempt referent acquisition and reject. This is a
real capture-construction change from forwarding the incoming descriptor, not merely
punctuation removal; its loans must end before outer completion can consume output.

The inner helper owns actual two-byte scratch storage. Its higher-ranked argument
cannot escape through fixed U/E. The outer memory-buffer helper owns output and
completion policy. The flat form changes neither: it introduces no allocation,
implicit owned capture, nonlocal return or successful-completion assumption. A
zero-invocation helper still destroys an acquired receipt capture. A mut fn can run
repeatedly; a consuming call takes one acquired instance, but twice_owned explicitly
requires Copy and therefore invokes two copies of the empty-capture consuming body. The named-callback alternative
remains useful where a function boundary should be visually separated.

Reject a missing/two/nonargument slot, a marker under lazy/control/deferred positions,
a consume callback passed to repeat, borrowing scratch in its returned value, or an
outer-loop break from the tail callback. A capture prepared before a later argument
can conflict with that argument just as an explicitly placed literal would. Do not
hoist it before the callable or all arguments, infer owned/exclusive captures from
body use, or preserve outer return/try by introducing nonlocal control flow.

The completion Boolean selects a modeled completion result, not actual I/O.
[The streaming pipeline](../streaming-pipeline/README.md) owns the writer/flush,
retained-result and refusal scenarios. Passing these smaller cases would not
qualify those combined resource paths, general callable adaptation, or a memory
model. No heap promotion should be needed to express the programs; their eventual
representation and costs still require native qualification.
