# Error composition and owned recovery

**Design-only source. Not currently runnable.** [main.vro](main.vro) combines a
consuming reader, UTF-8 validation, decimal parsing, an application limit and
optional-input conversion. It uses accepted closures, constructor function values,
Option.ok_or and plain-returning infallible `?` extraction that the compiler does
not yet support. This is not frontend/native,
OS-I/O, allocation-refusal or performance qualification.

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
| `optional_adapter` | Some retains the actual input until disposal; None returns the actual missing-error ticket. Eager conversion constructs the error on both paths; the deferred helper constructs it only on None. Both destroy the unused error/captured ticket on Some |

Each recovery retains the same affine state and completed progress through failure
and retry, then explicitly disposes the document before observing the caller's
drop count of one.
`read_infallible` exposes a plain Input return from a generic callback whose public
error type is Never. The generic `load` instead explicitly wraps its arbitrary E
with `map_err(LoadError.Read)`; choosing Never at a call does not recheck that body.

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
