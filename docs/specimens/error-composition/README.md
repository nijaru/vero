# Error composition and owned recovery

**Design-only source. Not currently runnable.** [main.vro](main.vro) combines a
consuming reader, UTF-8 validation, decimal parsing, an application limit and
optional-input conversion. It depends on accepted closures, constructor function
values and Option.ok_or that the compiler does not yet support. Contextual enum
expressions/patterns, early-exit declarations and named-function infallible `try`
extraction have support in the [current reference](../../language.md#expressions-control-flow-and-errors);
that constituent support does not qualify this combined callback program. This is
not frontend/native, OS-I/O, allocation-refusal or performance qualification.

The [core error contract](../../core-design.md#11-errors-hosted-entry-and-io) owns
meaning; [design witnesses](../../design-witnesses.md#error-composition-and-infallible-extraction)
own the rejection and refactoring controls.

| Case | Required observation |
|---|---|
| `success` | The generic reader path produces decimal 42 with its original retained state; explicit disposal destroys the ticket once |
| `recover_read` | The modeled refusal returns code 7 and its actual input; retry through the memory reader produces 8 |
| `recover_utf8` | Invalid byte 255 returns its owner; replacing it with ASCII 1 permits retry |
| `recover_parse` | `4x` reports the digit error at byte 1 and returns its owner; replacing x with 2 permits retry to 42 |
| `recover_limit` | 99 exceeds limit 42 and returns the already parsed document; policy retry at limit 100 succeeds without rereading or reparsing |
| `early_binding_controls` | Failed owned heads drop their ticket before else; ignored successful payloads drop before the next statement; a borrowed binding mutates its actual optional slot; else sees the old outer name, not the unacquired successful binding |
| `contextual_defaults` | A contextual Mark[u8] fixes both value and constructor-pointer cases; the independently qualified Mark.Item application still selects its i64 default |
| `optional_adapter` | Some retains the actual input until disposal; None returns the actual missing-error ticket. Eager conversion constructs the error on both paths; the deferred helper constructs it only on None. Both destroy the unused error/captured ticket on Some |

Each recovery retains the same affine state and completed progress through failure
and retry, then explicitly disposes the document before observing the caller's
drop count of one.
`read_infallible` exposes a plain Input return from a generic callback whose public
error type is never. The generic `load` instead explicitly wraps its arbitrary E
with `map_err(.Read)`; the enclosing error type determines LoadError[T,E], rather
than the case name choosing an enum. Choosing never at a call does not recheck that body.

## Flat extraction without losing recovery

The previous success spelling was an initializer match with an Ok forwarding arm
and an Err arm returning false. `let Ok(document) = load(...) else { return false }`
keeps the acquired document in the following scope and destroys an unexpected error
before else. This is deliberate disposal, not automatic propagation or a rule that
affine errors cannot be dropped. The recovery drivers instead select the particular
Err payload they need, then repair/retry its actual owner. `finish` keeps its consuming
matches: its failure branches need the rejected input while its success path keeps
state. No failure binder, hidden owning capture or reconstructed input is necessary.

[Early-exit declarations](../../core-design.md#early-exit-declarations) use the existing
control-head cleanup policy. Returning a view into an unnamed head-local owner still
rejects. A borrowed success retains its real container/descriptor-slot lease; ending
a head does not erase loans published by Drop. A possibly successful try in else is
not sufficient divergence. Success names are unavailable in else, and guards remain
match-only. Ignoring a selected payload and failing to select a pattern have separate,
specified disposal paths; the two counters exercise both.

[Contextual cases](../../core-design.md#contextual-enum-cases) also work through the
actual error wrappers and constructor function values, not just adjacent annotations:
`try map_err(.Read)` resolves through the public map_err/try constraints, `.Utf8 { ... }`
uses the already-applied function error type, and `.BadDigit(index)` tests cause's
enum. An isolated `.Case` with no determined nominal context rejects even if its name
is globally unique. For generic defaults, `.Item` selects a member of the already
applied Mark[u8] context; it does not reapply Mark's i64 default. A bare qualified
Mark.Item is a separate application and keeps the ordinary default rule. Neither
form invents an unresolved error/element type or bypasses alias/bound/privacy checks.

The optional-input comparison runs both branches of standard ok_or and local
require_with. Neither imposes Copy or static bounds on its input/error. The
local helper demonstrates body-only deferral, not a proposed standard lazy adapter:
its callback already owns a ticket even when it is never invoked. The build counter
measures construction effects; separate drop counters distinguish unused cleanup
from destruction of an input/error retained by the caller. Observe each held ticket
through its own reference, not through an inaccessible parent counter.

Reader closures model memory and refusal, not an operating-system read. A general
reader's E owns only what its API promises; `load` cannot fabricate lost input. The
fixture's ReadError promises to retain it. Input construction uses fatal-growth
Bytes conveniences, not an OOM injection or allocation-free setup guarantee.
The decimal parser is reused from the [numeric specimen](../numeric-report/README.md).

The expected future program result is exit 0 with no stdout/stderr. No execution
is claimed. The [streaming pipeline](../streaming-pipeline/README.md) separately
owns partial I/O and fallible completion scenarios.
