# Error composition and owned recovery

**Design-only source. Not currently runnable.** [main.vro](main.vro) combines a
consuming reader, UTF-8 validation, decimal parsing, an application limit and
optional-input conversion. [diagnostics.vro](diagnostics.vro), in that same directory
module, extends recovery through partial diagnostic output and retained completion.
The [language reference](../../language.md#expressions-control-flow-and-errors)
owns current support. The [runnable `ok_or` control](../../../tests/fixtures/option_resources/ok-or.vro)
is the smaller eager-conversion case; it does not exercise the deferred callback
or the combined loader.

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
| `diagnostic_recovery(abandon: false)` | Diagnostic refusal accepts exactly `lo` and retains both the original parse failure/input and its write error. Repair produces 42. The report body runs once; completion fails twice, then returns the actual document and `OK` sink with 3 flush calls. Disposing the document drops its ticket once; diagnostic accepted=2 remains historical |
| `diagnostic_recovery(abandon: true)` | Same partial diagnostic and repaired document; report completion refuses before writing, retaining 2 pending bytes and the live document. Abandonment drops its ticket once and leaves report storage unchanged, without another body or flush attempt |
| `body_failure_retains_document` | `++` is accepted only into the buffer. Its attempted drain refuses before the later `OK` write accepts anything; Body carries the actual document plus accepted=0 for that later write. Buffer cleanup discards `++`; document disposal drops its ticket once |
| `early_binding_controls` | Failed owned heads drop their ticket before else; ignored successful payloads drop before the next statement; a borrowed binding mutates its actual optional slot; else sees the old outer name, not the unacquired successful binding |
| `contextual_defaults` | Contextual u8 and typed-byte inference remain u8; an untyped argument uses i64; an explicit scalar payload snapshots 7 while the qualified reference payload observes 8; a scalar default never converts a reference payload |
| `generic_owner_recovery` | An unknown affine T forwards through offer's i64 convenience default and lexical recovery, retains its actual ticket on refusal/retry, then destroys it once |
| `constructor_owner_recovery` | Box.new forwards an actual affine ticket with a borrowed counter; success and refusal both preserve it until one cleanup. Shared.new instead forwards self-contained affine Bytes; success extracts the buffer and refusal returns the actual buffer. Both shared paths retain the byte and permit editing it. Native refusal is not forced by this source |
| [Handler controls](handlers/lib.vro) | Failure checkpoint cleanup yields 2; successful borrowed inspection returns Ok(8) after expression cleanup; earlier arguments survive both paths; continue retries the enclosing loop; operand propagation bypasses the handler with 5; an empty success permits recovery to 7 |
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
Err payload they need, then repair/retry its actual owner. In finish,
[lexical handlers](../../core-design.md#lexical-result-recovery) replace only the
unchanged success arms. UTF-8 failure returns the rejected bytes, but decimal
parse failure returns the already validated `TextBuilder` and the caller's state.
A diagnostic can inspect validated text without scanning it again. A repair that
needs to change raw bytes explicitly calls `into_bytes`, edits the same buffer,
and revalidates it. A repair expressible as a text operation need not take that
route: `recover_without_revalidation` appends a validated literal to an empty
source and retries just decimal parsing and the limit check. That retry returns
`DocumentError`, which cannot report a read or UTF-8 failure. The full loader
wraps it as `.Document`; callers can handle the whole stage or match the exact
nested cause in one pattern. Append can fail independently on allocation; the
fixture requires its success. Validation acquires the actual `Bytes` without copying or
allocating managed metadata, and parsing does not require freezing it into `Text`. Managed Text would instead require fallible unique-backing recovery and
would not preserve this unconditional recovery contract. Neither branch captures
state before the outcome. An owning map_err callback would acquire
it even on success; a consuming match remains an equally valid, more explicit
spelling. Simple Read/Limit wrappers retain ordinary map_err.

[Early-exit declarations](../../core-design.md#early-exit-declarations) use the existing
control-head cleanup policy. Returning a view into an unnamed head-local owner still
rejects. A borrowed success retains its real container/descriptor-slot lease; ending
a head does not erase loans published by Drop. A possibly successful propagation in else is
not sufficient divergence. Success names are unavailable in else, and guards remain
match-only. Ignoring a selected payload and failing to select a pattern have separate,
specified disposal paths; the two counters exercise both.

[Contextual cases](../../core-design.md#contextual-enum-cases) also work through the
actual error wrappers and constructor function values, not just adjacent annotations:
`map_err(.Read)?` resolves through the public map_err and propagation constraints, `.Utf8 { ... }`
uses the already-applied function error type, and `.BadDigit(index)` tests cause's
enum. An isolated `.Case` with no determined nominal context rejects even if its name
is globally unique. For generic defaults, `.Item` selects a member of the already
applied Mark[u8] context; it does not reapply Mark's i64 default. A qualified
Mark.Item is a separate application: a typed byte infers u8 before fallback, while
an otherwise unconstrained integer uses i64. Its checked application must record
that default; a numeric value of one alone would not establish the selected width.
No later i64 annotation supplies that context in the driver.

A `Mark[i64]` annotation on the item passed to `keep` explicitly fixes the scalar
input, so ordinary Copy snapshots 7 and permits the subsequent write to number. `keep(.Item(number))`
without other nominal context rejects: generic fallback does not discover the enum. Replacing its
payload with ref number rejects: an owning i64 input is not a shared-view request.
In `keep(Mark.Item(ref number))`, the constructor independently supplies Mark's
identity; its reference payload infers before fallback and observes the updated 8.
The ref pattern leaf then exposes that reference's target for comparison. Defaults
cannot reopen its descriptor choice. Neither form invents an unresolved error/
element type or bypasses alias/bound/privacy checks.

round_trip forwards its rigid, unknown owned T through both calls to offer and their
path-local handlers without
underscores, Copy evidence or a static bound. The caller gets back the actual
refused ticket, still live before deliberate disposal. A default is not a trait
bound or permission to recheck the generic body with i64 substituted.

The optional-input comparison runs both branches of standard ok_or and local
require_with. Neither imposes Copy or static bounds on its input/error. The
local helper demonstrates body-only deferral, not a proposed standard lazy adapter:
its callback already owns a ticket even when it is never invoked. The build counter
measures construction effects; separate drop counters distinguish unused cleanup
from destruction of an input/error retained by the caller. Observe each held ticket
through its own reference, not through an inaccessible parent counter.

## Handler regions and control

[handlers/lib.vro](handlers/lib.vro) separates failure cleanup from successful
expression-local forwarding. error_head_cleanup uses publicly empty success
Result[never,void]: failed-operand cleanup increments cleaned before recovery, so
observe receives 1 and adds 1 (result 2). A known boolean or private always-error
body cannot eliminate an inhabited public success branch.

successful_view instead reads a borrowed 7 through catch within the initializer's
ordinary expression region. Its temporary Guard then increments cleaned, so the
following statement returns Ok(8). successful_arguments passes such a view to an
outer call while retaining that call's earlier Guard argument. Both are alive when
needed and clean once afterward. In nested_head, only the failed operand's inner
guard is destroyed before recovery; the earlier outer guard reaches accept intact.

Catch failure checkpoints clean before recovery; successful match/catch/? preserve the
same surrounding expression region; neither extends an owner beyond its existing
boundary. Binding a temporary-backed view for use in a later statement or returning
it out of the function still rejects. Retaining a successful Guard also preserves
its exclusive counter loan: the old attempt(fail)-then-observe example must now
reject on its possible success path, not silently read the counter early. Existing
slot leases and loans published by Drop remain real after failed-operand cleanup.

The handler's continue targets the enclosing loop and produces two attempts. In
propagated, ? inside the operand block returns Err(5) from the function before a
Result reaches catch; the fallback 9 is never selected. Catch is not a throwing
scope or callback. only_error uses public Result[never,i64], so no success edge
constrains its recovered i64 result; ordinary unknown T would not grant that fact.
Malformed unreachable handlers still diagnose, and ignoring an unresolved E does
not infer never. Forwarding/typed wrappers must preserve these boundaries.

## Diagnostics, recovery and retained completion

diagnose_load borrows a caller-owned writer and acquires the original LoadError.
Successful logging returns that actual error for recovery; logging refusal packages
both it and the actual write diagnostic. The lexical handler acquires it only on the
selected failure path. An owning map_err capture would acquire it on success too,
breaking this helper's return path. No error union, implicit conversion, copy of the
rejected input or special completion interface is needed.

The diagnostic is deliberately a fixed encoded byte string, not an effectful Debug
formatter or a whole-message retry receipt. A refused write can leave a prefix;
this caller explicitly abandons its unsent diagnostic suffix. Its write error has no
writer/input loan and survives subsequent repair and completion. Resuming that
message instead requires an encoded owner/cursor and the continuing logical writer,
as in the [text report](../text-records/README.md#resumable-text-delivery).

Only after repair does diagnostic_recovery pass the actual Document into retained.run.
The body returns it on success; write_loaded also returns it with a write error on
body failure. Body(E) preserves only E, while Incomplete preserves the successful
value and actual failed buffer. A Pending contains no reader or body to replay.
The two completion branches therefore retry only completion or explicitly abandon
its owners. No policy promises rollback, persistence or successful flush on Drop.

body_failure_retains_document separately exercises the boundary before Ok(U):
acceptance into a buffer is not external delivery, and a later call's accepted count
is not whole-body progress. It preserves the document in E but deliberately returns
no buffer for message retry. A policy preserving that buffer would need a different
survivor type, not another interpretation of this one.

These are complete source expectations, not Vero checking/native evidence. Allocation
refusal, platform release and actual diagnostics formatting retain their separate
qualification gaps. The [streaming pipeline](../streaming-pipeline/README.md) owns the
reused Writer/Buffered and retained-completion helpers; this guide owns the combined
loader's exact observations.

Reader closures model memory and refusal, not an operating-system read. A general
reader's E owns only what its API promises; `load` cannot fabricate lost input. The
fixture's ReadError promises to retain it. Input construction explicitly unwraps
ordinary typed Bytes.push results: deliberate fatal fixture caller policy, not an
allocation invariant, application recovery, OOM injection or allocation-free setup
guarantee. The separate constructor control has real refusal branches preserving
the actual borrowed affine owner, but no production failpoint and no claim that
those branches have executed. Native allocator injection remains qualification work.
The decimal parser is reused from the [numeric specimen](../numeric-report/README.md).

The expected future program result is exit 0 with no stdout/stderr. No execution
is claimed.
