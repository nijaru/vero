# Everyday report application

**Design-only source, not runnable or compiler-qualified.** This application uses
the accepted [language specification](../../../spec/README.md); [current support](../../../language.md#accepted-core-work-not-yet-implemented)
separately records implementation gaps.

[main.vro](main.vro) constructs a policy, loads [records.txt](records.txt) once,
computes and writes its report to stdout. Success prints exactly
`count: 2\nsum: 42\n`. Runtime paths use the process working
directory; this fixture assumes that directory is this one. The runnable
[UTF-8 records project](../../../../examples/text-records/README.md) runs the
bounded stdout report on the same input. Its renderer uses exact byte and
decimal writes and retains the writer's error with a stage; it does not use
`print_to`. Separate tests exercise continuing policy and `Write` refusal.
The runnable project also tests exact suffix retry and separate completion on
an in-memory writer. The generic owner and acquiring policy adapter remain
design-only.

## Loop and fold over the same report

[summary.vro](summary.vro) spells the scan both as a loop and as a fold. Both
use the same extracted step to parse first, call the policy only for a valid
number, then commit count and sum together. The fold keeps the actual cursor
on failure; the report deliberately discards it, matching the loop rather than
quietly adding a resume promise. Neither snapshots the policy or allocates
a collection of rows.

| Input and policy | Required result in both forms |
|---|---|
| `a=10\nb=25\n`, keep values at least 20 | Count 1, sum 25; two policy visits |
| `a=25\nb=x\nc=40\n`, keep all | Number error at row 2, count 1, sum 25; one policy visit |
| `a=18446744073709551615\nb=1\n`, keep all | Sum overflow at row 2, count 1, sum u64.max; two policy visits |

Keep the policy behind a borrowed callable when it is stored by the caller:
the helper must update the original policy, not a snapshot. If a refactor
adds a requirement to resume from the next row, expose that different API
explicitly; the cursor does not recover the already-consumed failed row.

Checking and lowering must preserve the same row, prefix and failure edge
through the generic callback. The adapter's borrowed capture ends before the
fold error is repackaged; no captured policy claim escapes in that error.
The document stays caller-owned in both forms. These are source-level
expectations, not evidence that generated calls are inlined or equally fast.

## Pass a predicate or lend a continuing policy

Use the same `summarize_with` call when the policy changes from a threshold to a
continuing budget:

```vero
let selected = summarize_with(document, fn[minimum](value: u64) -> bool {
    value >= minimum
})?

let keep = fn[minimum](value: u64) -> bool { value >= minimum }
let first = summarize_with(document, ref keep)?
let second = summarize_with(later, ref keep)?

var plan = policy.Plan.from_config([policy.Rule.Budget(2)])?
let budgeted = summarize_with(document, mut plan)?
```

The first call acquires a fresh environment. The next two lend the same
read-only environment; no writable local is needed. In the last call, `mut`
says the plan can change and remains with the caller. `ref plan` cannot invoke
a plan that requires exclusive access. Shared invocation constrains access to
the environment, not every effect the callback may have.

A helper taking `keep: mut P` can pass bare `keep` to a known `mut P` input,
but not twice to a generic value input: the first value call would move the
descriptor. [The predecoded batch](batches.vro) reuses one descriptor
by passing `mut continuing.*` on both calls. Row-two overflow keeps the
slot spent and leaves the other plan untouched; the next primary batch is
rejected by the original exhausted plan. The same policy does not have to be
returned in both result arms. [Rust, Mojo, and Gleam controls](../../../../comparisons/probes/policies/README.md#interleaved-batches-after-sum-refusal)
show a similar mutable forwarding route, mutation through a captured borrow,
and explicit immutable state respectively.

## Loading, computation and output are separate operations

- [load.vro](load.vro): load_document returns the actual Document. InputError
  distinguishes bounded filesystem failure from rejected records, whose error
  owns the actual input bytes. The 1 MiB limit uses Core's
  [filesystem contract](../../../stdlib.md#files-and-standard-streams), not
  an assumed runtime implementation. load_summary remains a small threshold-only
  convenience; it drops the document on success and returns it on summary failure.
- [summary.vro](summary.vro): summarize borrows the document, parses in encounter
  order, invokes its policy and commits count/sum only after both arithmetic checks
  succeed. `summarize_with` acquires either the callable itself or a reference
  to an existing one. An owned callable is cleaned up even on failure; a borrowed
  callable remains with its caller. Failure retains the partial Summary and row;
  earlier policy effects are not rolled back.
- [output.vro](output.vro): write_summary borrows the already-computed Summary;
  its caller keeps the owner on either result. OutputFailure carries Count/Sum
  stage and the writer's actual error. It requires only Write, not Output, and neither
  reloads input, invokes policy nor flushes.
  report is the threshold-only load/write wrapper, not an operation for reporting
  some previously computed policy result.
- report_document borrows Document, policy and writer, leaving all three with
  its caller. It returns the newly computed Summary on success, or retains that
  owner in ReportFailure.Output if writing fails. Summary failure preserves the
  partial result and reaches no output operation. No document transport wrapper
  is needed merely to inspect caller-owned data.
- `main` names configuration, input, and reporting failures. Its application
  error owns the actual Document and the reporting failure. The ordinary
  stdout route needs only `Write`: there is no exit-time flush that can retry
  a failed write or add a second completion error. The separate buffered
  caller below chooses explicit completion on its real continuing output.

These are explicit survivor policies, not transaction or replay promises. Count/Sum
identify where formatting refused; they are not whole-report byte offsets. An
accepted prefix may end inside the reported stage, so even resubmitting just
that stage is not safe. `Write.Error` need not expose progress; even when it
does, that progress can be relative to a single fragment emitted by `print_to`,
not the whole line. For exact resumption, an API needs to retain the unaccepted
encoded bytes or a continuation with equivalent state. Returning `Summary`
preserves the work for inspection or writing to a fresh sink, not for appending
to a partial report. Flush is not a durability certificate.

Use the simpler `Write` interface when the caller needs a diagnostic or a
new output attempt. [Resumable delivery](#resume-the-same-encoded-report)
uses a separate progress-bearing interface and never replays formatting.

[workflow.vro](workflow.vro) joins these boundaries using an adapter from the
existing memory Writer to standard io.Write/io.Output. The adapter preserves each
write/flush error rather than pretending that the two writer interfaces are identical.
The controls return Ok(true) under their specified fixtures and produce no process
stdout. write_only_output also forwards through a separately generic helper to a
sink that implements Write but deliberately has no Output/flush implementation.
`print_to` borrows the explicit writer, preserving that sink's exact WriteOnlyError rather
than imposing stdout or IoError:

| Control | Required observations |
|---|---|
| write_only_output | The caller retains Summary `(1,25)` while a Write-only sink receives exactly `count: 1\nsum: 25\n` (17 bytes), through forward_summary and write_summary. No invented flush implementation, allocation or extra error channel is needed |
| configured_output | Input 10,25; Budget1 then Minimum20 spends its only visit on 10, so output is exactly `count: 0\nsum: 0\n`, not the count 1/sum 25 from a fresh threshold-only computation. Document still answers b=25. First flush refuses; second succeeds, with two flush calls and unchanged accepted bytes. The same plan rejects a later 30 |
| failed_summary_retains_work | Input u64-max,1 under Budget2 fails Sum at row 2, retaining count 1/sum u64-max and the actual document. Both policy visits occurred; later 30 is rejected. No bytes or flush calls occur |
| failed_output_retains_work | Minimum20 then Budget1 computes count 1/sum 25. Output accepts exactly `count: 1\nsu`, then refuses inside Sum. The case does not depend on which formatting fragment carried the refusal. The caller still owns Document; the error owns Summary. No flush occurs. The continuing exhausted plan rejects a later 30 |

The fixture-copy helper is itself fallible; construction failures propagate rather
than becoming unwrap traps. These source controls do not force allocator refusal
or establish runtime allocation behavior.

## Resume the same encoded report

The [runnable delivery test](../../../../examples/text-records/tests/delivery/main.vro)
qualifies the suffix loop and explicit completion on the actual buffered
writer. It reserves bounded `Bytes` before rendering and pairs the result
with a concrete writer. Its downstream port can accept a prefix before
refusing or stalling a flush; a retryable drain resumes at the saved offset.
A sticky refusal returns the original error without another downstream offer.
Abandonment, including before the first flush, leaves downstream unchanged.
The generic owner and inline encoding below remain design-only.

[delivery.vro](delivery.vro) uses the ordinary application's `write_summary`
to encode exactly `count: 1\nsum: 25\n`, once, into bounded inline storage.
It then pairs the encoded owner, cursor, and actual live writer. Fallible
encoding happens **before** this pairing, so an encoding refusal doesn't
acquire or dispose of the writer. Sending needs only
[`io.ProgressWrite`](../../../stdlib.md#exact-write-progress),
not a flush method. The ordinary `main` still uses the simpler write interface.

| Control | Required observation |
|---|---|
| `resume_report(11)` | First offer accepts `count: 1\nsu` and reports refusal *in the same call*. Cursor is 11. Retry on the continuing writer offers exactly `m: 25\n`, not the Sum line again. |
| `resume_report(17)` | The first error accepts all bytes. The original error is still visible; an explicit send retry has an empty suffix and makes no writer call. |
| Either case after acceptance | Extract the actual writer and try flush. The fixture accepts two flush attempts, the first refused; no report bytes are offered again. Final bytes match the ordinary formatter. |
| `stalled_report` | Zero-success on a nonempty offer is `.NoProgress`, with one attempt and no flush. |

The policy already spent its one visit on 25 and still rejects a later 30:
recovery neither computes nor renders the report again. The receipt tracks
acceptance, not delivery, so the writer's own completion step may still
transfer pending data. This fixture's error permits completion retry; other
writers may refuse permanently. The [Go probe](../../../../comparisons/probes/policies/README.md#exact-delivery-and-flush-retry)
contrasts a retryable wrapper and a sticky downstream flush error.

The [earlier numeric report](../output/lib.vro) remains a standalone cursor
control using the specimen-local streaming writer and a different format.
It does not define the standard progress trait.

## Stored policy composition

[policy/lib.vro](policy/lib.vro) separates Copy configuration Rule values from
private mutable Step state. The application owns the vocabulary: Minimum, Budget,
EveryNth. Runtime length, order and repetition do not require arbitrary environment
erasure. Adding a provider changes application assembly; a nominal provider can
keep its fields private even when an application enum stores it.

Plan.from_config first validates every stride, returning InvalidStride with the
zero-based occurrence before allocation. It then calls `try_reserve` for the complete entry count.
Allocation refusal returns a typed error with the borrowed configuration unchanged;
no partial plan is published. A successful reservation covers the subsequent plain
`push` calls, which cannot grow the backing. It does not cover separate payload allocations. This is a non-resumable construction policy, not a progressed-prefix
retry protocol. reconfigure builds a replacement before assigning it to the
continuing plan: refusal preserves its existing state; success installs fresh state.

Invocation visits entries left-to-right and stops at the first false. Budget spends
one visit before accepting; EveryNth advances only when reached, accepts the
stride-th visit and resets. Earlier state changes survive later rejection. Positive
stride and cursor < stride make cursor increment representable even at u64-max.
Each occurrence gets independent state; borrowing the plan across calls keeps it,
while passing the plain affine owner transfers it.

For batches [10,25], [30,40], [50], each with a fresh Summary, the controls in
[policy_calls.vro](policy_calls.vro) require:

| Plan | First | Second | Last |
|---|---|---|---|
| Minimum20, Budget2 | (1,25) | (1,30) | (0,0) |
| Budget2, Minimum20 | (1,25) | (0,0) | (0,0) |
| Two Budget2 occurrences | (2,35) | (0,0) | not invoked |
| Empty | (2,35) | not invoked | not invoked |
| Minimum20, EveryNth2, Budget2 | (0,0) | (1,30) | (1,50) |
| Two EveryNth2 occurrences | (0,0) | (1,40) | (0,0) |

stored_policy_batches returns Ok(true), including rejection of zero stride at
occurrence 1 through reconfigure and continued use of the exhausted old plan.
Successful reconfiguration then installs Budget1 and selects the final 50. policy_snapshot
returns Ok(true): its explicit [minimum] capture retains 20 after the outer variable
becomes 30, selecting 25. Omitting that capture would borrow the variable and reject
the intervening assignment, not silently change the snapshot.

The [comparison](../../../../comparisons/contracts.md#stored-runtime-policy-composition)
retains common-state and owned-target alternatives, including executed Rust/Go
kernels. The report plan needs only the closed rule set. The separate cache below exercises
[accepted erased callables](../../../spec/06-callables-and-erasure.md#dynamic-dispatch-dyn-trait-and-erased-callables)
where the provider set is open.

## Exact text on an ordinary writer

The [image report](image_report.vro) replaces the grayscale CLI's interleaved
byte and integer writes with one `print_to` call. The write-only sink gets the
same bytes: `3x2\nmin 10\nmax 121\nhighlights 3\nmode 10\n`. The fixture computes
its mode from the sample histogram, reading each frequency once by bin index.
The small `Dimensions`
formatter makes `3x2` reusable; a report without a shared dimensions type could
pass `width, "x", height` directly. `sep: ""` respects the punctuation and the
default `end` supplies the final LF. No owned text is needed just to write it.

An explicit options record would also disambiguate the last text argument but
would burden simple callers and the existing pack-forwarding helper. Named
options after the pack leave all positional values as data. For inline streaming
interpolation, the harder question is whether a successful first fragment is
written before later field expressions run, and whether refusal skips those
expressions. This program needs neither a second interpolation syntax nor
interleaved evaluation and writing. Owned `f"..."` is still useful when the text
itself must be retained.

[Workflow controls](workflow.vro) distinguish formatting from recovery:

| Control | Required observation |
|---|---|
| `image_report` | Write-only sink receives the exact report; borrowed image remains usable. |
| `render_refusal_follows_argument_preparation` | Both values and the two named options prepare in written order (`1234`, even with `end` written before `sep`). The first fragment refuses after `si`; no later fragments or flush occur. The returned count `2` belongs to that fragment, not a promised report resume cursor. |
| `show_twice("left", "right", sep: "/")` in [calls.vro](calls.vro) | Both spreads preserve the elements and emit `left/right\nleft/right\n` to stdout; the suffix does not become a third element. |
| `empty_pack` | Empty `end` makes no call; nonempty `end` attempts one write and returns the sink's refusal. |

These are source-level expectations under the [presentation contract](../../../stdlib.md#printing), not compiler or native evidence. The [runnable text-to-byte control](../../../../comparisons/probes/text-write/README.md)
uses one nominal port to exercise the boundary: its write refusal leaves `[` and
only the first byte of `é`, without extending the label's loan. It does not
implement `print_to`. Use the existing encoded-report variant when an accepted
prefix must be resumable.

## Additional abstraction controls

These files are not called by ordinary report main. The affine label/cache fixtures
construct labels using hosted `Text.from_view`, before invoking their callbacks.
Plain predicates have no hidden allocation error channel. By-value opaque predicates
need no heap merely for opacity; erased storage uses explicit boxes.

These additional controls cover:

- [paths.vro](paths.vro): one effectful application PathSource projection before
  `io.read_file`; embedded NUL gives InvalidPath before host I/O, and the error
  survives local path/backing destruction.
- [calls.vro](calls.vro): ordinary helper extraction, explicit policy forwarding,
  borrowed Text presentation, Option propagation, typed packs and canonical defaults.
  `messages` maps refusal from `Text.try_from_view` and `text.try_build` to
  MessageError.Allocation and output errors to MessageError.Output. `count_message`
  contrasts hosted, abort-on-OOM `f"..."` with the recoverable builder. `print_count`
  renders the same count line directly into stdout without building an owned Text;
  its returned error is only the sink error, which can follow a partial write.
  [api.vro](api.vro) re-exports canonical identities.
- [interfaces.vro](interfaces.vro): full-arity universal counter contracts at scalar
  and affine record inputs. An empty traversal still destroys its acquired threshold.
  A supplied predicate constructs no unused minimum; its two visits leave
  minimum_drops at two. Each array row drops once after its actual owner ends.
- [results.vro](results.vro): fixed-T forwarding and storage carry the selected
  callable as an ordinary F parameter. Duplication requires public F: Copy, not
  producer Copy. `make_selector` exposes guarded Copy; `hidden_selector` does not.
  SnapshotMaker captures the actual minimum and a scalar adjustment. Invocation
  reads each rank once and subtracts only when the candidate rank is at least the
  minimum's rank. A minimum of u64.max accepts u64.max with adjustment 0, but
  rejects it with adjustment 1 without overflowing. A saved predicate keeps its
  affine minimum live after its local maker ends, until the predicate is disposed.
- [cache.vro](cache.vro): PolicyCache stores an optional boxed `dyn fn` and a
  boxed `dyn mut fn` installation hook. One slot can hold unrelated providers
  with the same callable contract. Hosted `install` boxes the actual candidate;
  `try_install` returns that candidate and the allocation error if boxing refuses.
  Refusal leaves the old selection untouched and does not run the hook. On success
  the hook runs before replacement destroys the old selection. Boxing and erasure
  are separate operations; erasure itself adds no allocation.
- [defaults.vro](defaults.vro) exercises exact-item transport, concrete nominal
  invocation and named wrappers for fallible preparation.
- [lending.vro](lending.vro) uses a `while let` loop over the public lending protocol.

## Canonical defaults and full-arity projections

In [defaults.vro](defaults.vro), `default_transport` and `prepared_call_order`
require true; `default_factory_effects` requires Ok(true). They are not invoked by
report main and produce no stdout.

| Caller | Required observations |
|---|---|
| default_transport | Stored/identity-returned default_echo yields (7u8,2) and explicitly applied (9u64,2); the full-arity helper yields (8u64,9), pointer (5u8,6). Concrete `counter()` supplies the constant step and yields 1; the named state-dependent `advance()` yields 3; borrowed forwarding yields 7; opaque full-arity counter yields 3 |
| default_factory_effects | Refusing preparation records 125. Preparation and two visits record 123445 on success and sum failure; failure preserves the actual partial summary. The supplied-policy route does no preparation and records 344 with two visits |
| prepared_call_order | The wrapper acquires the written owner (1) before preparation (2). On refusal cleanup adds 5: 125. On success the later preparation, body and cleanup add 3,4,5: 12345, result 16. The full-arity entry point evaluates written operands in source order 1,6,7, then body and cleanup give 16745, result 24 |

Omit scale inside echo_full, step inside counter_full, a pointer argument, or
hidden's step: each rejects under its full-arity contract. Exact-item omission
supplies the constant scale, not a type argument or executable preparation. To
choose a policy at runtime, select wrappers of the same complete signature after
each wrapper has chosen its policy; a common signature does not recover omission.

These cases apply the
[generic and default-argument rules](../../../spec/05-generics-and-traits.md#check-once-generics-inference-and-defaults).

## Factory and cache observations

`make_selector` captures all declaration binders with `opaque[..]`.
`SnapshotMaker.call` uses `opaque[T]` so the stored selector can outlive
the maker's receiver borrow.

If `cache_shapes()` succeeds, the scalar cache installs two unrelated callable
types and its hook runs twice. The affine cache also installs twice on the
success path and produces this diagnostic trace:

```text
drop: old threshold
drop: new threshold
drop: actual row
```

The first selection accepts 30; the replacement rejects it. Replacement destroys
the old selection. Destroying the cache disposes of the current selection before
its hook, and the caller disposes of the row afterward. The three entry counters
are each 1 and the hook counter is 2. The fallible install API preserves actual
owners on refusal, but this fixture does not force allocator refusal. The
diagnostics deliberately use `print_or_exit`; Drop cannot return I/O failure.

A [reduced native cache](../../../../tests/fixtures/text/static_backing.vro) checks
a narrower storage choice: a fixed label can enter the same owning Text slot
as a runtime label without copying the fixed label into a heap buffer. A slot
typed as a static view would suffice for fixed labels only. The reduced cache
does not exercise erased callbacks or recoverable installation.

The module is this directory, not each file. Imports are file-local. The existing
[document module](../../text-records/document/lib.vro) and
[decimal module](../decimal/lib.vro) remain the sole parser implementations; this
application does not copy them. The original [numeric controls](../README.md)
retain their distinct overflow, recovery, partial-write and cleanup obligations.

These sources specify expected behavior and refactors. They do not establish the
guarded checker, pack expansion, standard-output shutdown, allocation cost or native
execution of the new APIs. Qualification belongs to conformance, not this README.
