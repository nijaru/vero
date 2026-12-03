# Owned text, borrowed queries, and report edits

**Design-only source, not runnable or compiler-qualified.** Read [main.vro](main.vro),
[document/lib.vro](document/lib.vro) and [index/lib.vro](index/lib.vro) with the
[chosen text contract](../../spec/07-numerics-and-text.md#bytes-and-validated-utf-8-text).
This is a separate UTF-8 workload, not a change to the runnable records example or
the comparison corpus's ASCII protocol.

## Document and caller

Document owns a private affine TextBuilder plus a List of numeric line offsets.
Its public API exposes only borrowed validated text and stores no self-derived
views. Loading transfers actual Bytes into TextBuilder after strict validation;
UTF-8, syntax or offset-list allocation failure returns those actual input bytes
in Rejected. The document does not freeze its backing into managed Text: direct
buffer recovery is part of its controlled-owner contract. Rejected's cause contains
no input borrowing or allocated diagnostic message.
Successful lookup scans keys in input order and returns a document-backed value,
not the query key. The free lookup wrapper preserves those two independent origins
when materialized as a function value. A temporary owned key can therefore end at
the call's statement while its found value remains usable.

The grammar permits empty input. Each nonempty row requires a nonempty ASCII
alphanumeric/underscore key, the first `=`, a UTF-8 value and terminating LF. Values
may be empty or contain `=`/NUL; CR is rejected anywhere in a row. No trimming,
normalization or replacement decoding occurs. Grammar tests use fixed-u8
[scalar byte literals](../../spec/07-numerics-and-text.md#defined-numerics) for ASCII letters,
digits, `_`, `=`, LF and CR. They do not interpret non-ASCII characters as single
bytes; ordinary offsets, limits and counts remain numbers. Duplicate keys keep
input order; lookup returns the first. ASCII separators cannot fall inside a UTF-8 sequence.

Validation of the whole input precedes grammar parsing, so a later invalid UTF-8
sequence beats an earlier syntax error. During the single grammar pass, key/CR
errors are reported when encountered; EOF before LF is MissingNewline, and LF
without a separator is MissingSeparator. Each completed row is inserted immediately:
allocation refusal may precede a later syntax error. Global syntax-before-allocation
precedence would need a different algorithm, such as a validation/count pass before
reservation. That extra pass is not silently part of this interface.

## Expected outcomes

These are review obligations, not recorded Vero execution. Typed setup refusal
fails the driver unless a case explicitly recovers; hosted allocation aborts on OOM.
Main returns 0 only when all cases pass.

| Case | Expected | Distinct risk |
|---|---|---|
| `report_and_temporary_key` | Temporary key ends before value use; first `name` is UTF-8 `é`, 2 bytes/1 scalar; decomposed other value has 2 scalars; two observed prefixes have `(6 bytes, 5 scalars)` and `(13, 11)`; both report callers produce `one=é\ntwo=é\n`, 14 bytes/12 scalars, usable after Document disposal | Independent query origins, continuing validated builder inspection, nonretaining higher-ranked observer, copied output with no document loan |
| `recover_utf8` | Invalid byte at 5 returns actual Bytes; hold pure Utf8Error while replacing that byte; reload finds `a` | No replacement decoding, hidden owner reconstruction or error-to-input loan |
| `text_constructor_recovery` | Text.from_bytes forwards actual invalid Bytes through a helper; repair to `a`, then either publish valid Text or recover the same `a` bytes on metadata refusal and edit them to `b` | Distinct UTF-8/allocation causes, actual mutable owner in both errors; the native refusal branch is not forced |
| `recover_syntax` | Missing LF at 7 returns actual Bytes after successful UTF-8 validation; append LF and reload `ok` | Source-owner recovery after the offset parser fails |
| `reload_with_copied_cache` | Two fallible Text copies retain `old` and `keep` (7 payload bytes). Failed reload returns actual `a=broken` bytes with MissingNewline(8), leaving current/cache values unchanged. Repairing and resubmitting those bytes installs `Broken`/`fresh`; the old 8192-byte input is recovered, mutated and disposed before both caches are read. Disposing the first cache leaves the second and current document usable | Parse before publication, actual refused-owner recovery, independent copies rather than retained document views, separate cache lifetimes; no physical-memory measurement |
| `utf8_precedes_grammar` | InvalidSequence(15), not the earlier invalid key at 3; bytes unchanged | Explicit whole-input validation/application error precedence |
| `text_boundaries` | Empty slice at 1 and end at 1 fail Boundary(1); reversed/outside ranges fail Bounds; empty slice at end succeeds | Byte indexes, bounds-before-boundaries, empty ranges do not bypass validation |
| `range_failures` | Interior empty slice fails; its error survives fallible append; outside/negative slices fail Bounds; empty boundary and empty append succeed; explicit independent Text copy then append produces `éxéx` | Nonborrowing errors across continuing growth, ordinary overlap exclusion, visible temporary/copy cost when a range really is output-derived |
| `generated_output_reuse` | The formatter changes `é&` into `é&amp;` directly in output and runs once; saved bytes [4,11) produce exact `one=é&amp;|two=é&amp;` | Output-derived reuse without source replay, temporary substring or overlapping view |
| `within_failures` | Invalid empty/start/end boundaries and negative/reversed/outside ranges leave `éé` unchanged; Bounds wins over an invalid start boundary, and start wins over end; pure retained Boundary(1) survives append; valid end-empty and range duplication produce `ééé` | Entry-range validation, error independence, no partial insertion |
| `within_spare_capacity` | Reserve capacity on the existing builder; duplicate the combining mark plus NUL, yielding bytes `65 CC 81 00 CC 81 00` | Scalar versus grapheme boundaries, embedded NUL, existing capacity; no measured allocator-call claim |
| `fallible_preview` | First preview accepts 6 bytes; second accepts 5 before refusal, total 11; historical error permits a raw `|` readiness control, no flush | Per-callback error coordinates are not a render cursor; partial external bytes survive local Text cleanup |
| `observer_ownership` | First callback emits the actual watched error; observer guard drops once while error remains live; missing name invokes no callback and drops both captured owners | Protected generic E, initialized capture detachment, cleanup on invoked and never-invoked paths |
| `resumable_report` | After Document cleanup, first send accepts 12 report bytes while sink emitted 11 and buffer retains `C3`; Text slicing at cursor 12 fails Boundary; move report and resume byte suffix `A9 LF`; downstream flush fails after all 14 bytes; retry completion, yielding exact report once and two flush calls | Valid owned Text with an interior-scalar delivery cursor, retained old-buffer bytes, historical error, no rerendering or prefix replay |
| `indexed_query_keys` | Retain two rows across next/iterator cleanup; literal, borrowed and temporary-owner view keys all return first `a=first`; copied rows remain usable after key/index destruction; absent `b` stays absent | Document data versus iterator/index slots and query-key origins; stability preserves duplicate-first policy |
| `affine_ordering` | Three affine watched owners become key/serial `(1,1),(1,2),(2,0)`; generic lookup retains the array, not its temporary scalar key; no element Drop during sorting, all parent counters 1 after array cleanup | Generic comparison without Copy, disjoint initialized exchange, actual cleanup rather than inferred supplier identity |
| `partial_ordering` | `[3,1,NaN]` fails after becoming `[1,3,NaN]`; exact NaN bits preserved; singleton NaN succeeds without comparison | Failure is not rollback; only observed incomparability rejects, not global validation |
| `index_limit` | Ninth row returns TooMany; selected pure error survives Document cleanup | Bounded indexing policy rejects excess instead of silently indexing a prefix |

The input-copy helpers use recoverable growth. Temporary-key fixtures use hosted
`Text.from_view`; the key owner exists to test origins, not allocation recovery.
`Index.new` and the document parser use `try_push` for typed refusal. The render
path uses a static key, `TextBuilder.try_append` and `try_freeze`. Its private
`freeze` helper deliberately
discards the returned builder on refusal and reports the allocation cause; it does
not promise partial-report recovery. Native allocator failure injection and
execution of the full driver remain unqualified.

## Document reload and retained copies

`reload(mut current, bytes)` is convenient when the caller can give exclusive
access at entry. The caller can also prepare the replacement independently with
`Document.from_bytes`, keep reading a borrowed old value during preparation, and
then `replace` after the last old read. The driver uses that split on retry. This
is ordinary ownership: validation does not need access to the active document,
and a live view prohibits publication through either spelling.

reload_with_copied_cache anchors the [storage comparison](../../../comparisons/contracts.md#persistent-data-and-document-reload)
in the same Document API. It copies selected views into separate TextBuilders and
uses freeze to obtain independent immutable Text values. Freezing may allocate
metadata but does not revalidate or need a second byte copy. Each replacement is
parsed before publication; only a successful replacement consumes the old Document.
The caches survive mutation and disposal of its recovered input. They are managed
values with independent selected backing, not TextView descriptor copies or ranges
retaining the old document. Discard transfers and releases each named cache.
The malformed input owner is separately recovered and mutated.

Seven selected bytes versus an 8192-byte old input describe logical payloads, not
capacities, allocator calls or resident memory. The cached Text values use managed
backing, but no claim retains the old 8192-byte input. A shared range of that input
would not meet the immediate recovery requirement. A separate
[native reload fixture](../../../tests/fixtures/text/owning_ranges.vro) shows when
a range is useful: the cache survives replacement without a copy, and recovery
can wait until the caches are released. The [parsed single-cache reduction](../../../tests/fixtures/text/parsed_reload/main.vro)
qualifies preparation, refusal, retry and immediate buffer recovery with the
current compiler and uses indexed lookup. A separate
[inherent cursor caller](../../../tests/fixtures/text/parsed_reload/row_cursor.vro)
qualifies `Rows.next` on that module. Inline calls and an extracted helper both
keep two rows after the cursor ends, with replacement blocked while either row
is still needed. The fixture does not use traits or loop syntax. The full
specimen remains design-only; the Rust/Swift controls in the comparison have
their own recorded native routes.

## Preview matches without retaining the query in each row

[The preview caller](preview.vro) passes a filtered document iterator to a
helper that pulls two rows. It keeps `info` and `warn` without scanning the
remaining match or collecting all rows. The factory borrows `level` from an
editable query buffer. Its opaque return lists **both** origins, but `Item`
is `RowView[origin doc]`: the rows borrow the document, not the query or the
iterator's local state. The factory checks independent origins; it cannot
substitute query text into a row that promises the document's origin.

After the preview block ends, the caller can append to the query even while
both rows remain live. Extracting the two pulls leaves that behavior intact.
Moving the append before the second pull of a borrowed preview would conflict
with the retained query. The `matching_snapshot` alternative copies just the
key when it builds the filter, so callers can edit the query and still step
that preview using the original key. Its opaque result excludes the query
origin, and allocating the copy can fail. There is no implicit copy.

Recovering the document's bytes is different: it must wait until the last use
of each row. Copying one value lets the caller edit the recovered bytes while
keeping the original value. Disposing of the iterator does not revoke the
row's loan. If the query and a yielded row actually use the same backing, naming
separate origins does not make a conflicting write safe.

For a first result only, use `find`; a returned adapter earns its lifetime
contract when traversal continues in another caller. A view into reusable
scratch **owned by the adapter** would instead be a lending item; it would
prevent stepping again while needed. See the [Rust and Go preview controls](../../../comparisons/contracts.md#lazy-selection-and-retained-rows).
These Vero callers are design-only, not evidence of lazy adapter support.

## Stable metadata index

Document.rows returns an ordinary iterator whose Copy items contain document-backed
key/value views, not an invocation borrow into Rows. The standard Iterator-to-
IntoIterator blanket makes it usable in for without a per-iterator conversion impl.
Index collects at most eight descriptors, stably sorts keys by unsigned-byte lexical
order, then performs a heterogeneous lower-bound search. Its private storage and
fixed sort/search policies preserve that ordering; callers cannot mutate the list
behind the invariant. Equal keys retain input order, so first duplicate still wins.
This does not define a standard Text ordering or normalize text. Payload bytes are
not copied or revalidated; metadata-list growth can allocate/refuse. A ninth row
rejects, but earlier allocation refusal may precede reaching it. Document's grammar
has no eight-row limit.

The shared [slice algorithms](../stdlib/README.md) own the complete insertion-sort
and lower-bound implementations, their comparator ownership/error contracts, and
the indexed initialized-swap API. This index's eight-row bound limits insertion sort to at
most 28 comparisons/exchanges, excluding comparator work. Large values can make
moves expensive; this is not a large-index sorting recommendation. The driver also
uses those same APIs with affine watched owners and a fallible float comparator.
An unordered pair reports failure only when actually compared; singleton NaN is
not rejected by a whole-domain validation pass.

Generic lookup obtains the lower-bound position from the shared algorithm, then
checks equality at that position. It returns a reference into metadata storage,
independent of the query key/context. Slice.get borrows the sequence referent,
not the local reference slot. The final checked lookup therefore returns its actual
candidate without manual bounds scaffolding. Direct indexing and shared/exclusive
getters preserve their incoming referent dependencies; access through continuing
stored exclusive references still retains that actual storage lease. Copying a
selected RowView inside Index.find removes the metadata-element loan, not the
document loan. Retaining the generic `ref RowView` itself would require the index
to remain alive. Index.find accepts a Copy TextView just as Document.find does;
literal queries need no owned Text solely to satisfy lookup. Its generic comparator
borrows the local view descriptor without retaining that slot or the query data.
The driver separately retains results past a borrowed key owner's block and a
temporary owner's ordinary call, then destroys the index before using those results.
The index's eight-row construction limit remains an explicit policy difference;
changing the lookup strategy is not equivalent for unrestricted documents.

## Whole report alternatives

| Library/caller | Benefit | Cost or limitation |
|---|---|---|
| Original document view plus TextBuilder.try_append and try_freeze | Recoverable growth and freezing, valid UTF-8 between edits, constant-time borrowed prefix views; no temporary substring or final validation | The independent source must remain available; scalar counting still scans explicitly |
| TextBuilder.try_append plus Text.try_from_view of its own substring and try_freeze | Valid UTF-8 throughout; works when only the output range is available | Temporary substring owner and two copies; every allocating step returns typed refusal |
| Private Bytes plus validation | Ordinary byte construction is useful for one-shot publication | Every TextView publication validates; observing growing prefixes repeats scans and finish validates again |

Use the first route here. The second value is still available from Document; deriving
it from output introduced an unnecessary self-range problem. Standard TextBuilder
maintains validated UTF-8 between edits, then freezes into immutable Text. This does
not itself justify a self-range append API or a trusted application text constructor;
the generated-output change below supplies a different requirement.
Prefix previews need no rescans. Freeze may allocate managed metadata and reports
that refusal without another validation pass.

render_with passes borrowed completed prefixes `one=é` and `one=é\ntwo=é` to its
observer, then appends further text. The driver retains only the totals: two calls, 19 bytes
and 16 scalars. A fresh higher-ranked prefix origin prevents the callback's fixed
state or error E from retaining those views, including in delayed cleanup.
Invocation cleanup ends before the next edit. render supplies a no-op observer for
the ordinary complete-report path; no formatting framework or streaming state machine
is introduced.

A later allocation refusal preserves earlier observer effects. A callback failure
returns its actual E in RenderError.Observe before local output and remaining observer
cleanup. E may own transferred captures, but neither the local builder nor the remaining
callback environment is returned. This is explicit application policy, not a
transaction or completion guarantee. Traps retain the separate no-unwind contract.

For a genuinely output-derived range, range_failures uses an explicit independent
TextBuilder.new()/try_append copy before destination append. This route is fallible
too, but still pays for the temporary and two copies; that temporary needs no freeze
because it is used only as an independent borrowed source. Its source view ends
before the exclusive destination call. Copy descriptors or scalar offsets do not grant an
aliasing exception, owner identity, grapheme boundary or normalization.

## Generated output reuse

The original renderer can append the document view twice. That does not solve
render_generated: append_amp_escaped transforms the field directly into output,
recording its invocation in the caller's counter. This formatter replaces only
ampersands; it is not a general HTML sanitizer. It scans for the ASCII ampersand byte
and slices only at those scalar boundaries or the final end. Bytes inside a multibyte
scalar are never published as TextView fragments.

The renderer records offsets around that single formatting call, writes the separator,
then uses TextBuilder.try_append_within to duplicate the selected generated bytes.
Reusing the original input would omit the transformation. Repeating the formatter
would repeat its effects. A separate builder would preserve effects but require
another owner and two selected-byte copies. The checked within operation instead
uses its own current backing and preserves the existing no-overlapping-view rule.
No borrowed output descriptor survives growth; offsets are ordinary ints, not
owner-identity tokens, snapshots or permissions for later destructive edits.

The [standard API contract](../../spec/07-numerics-and-text.md#bytes-and-validated-utf-8-text) owns validation,
reservation, refusal and complexity. within_failures keeps a pure error across later
editing and tests bounds before scalar boundaries, including empty ranges.
within_spare_capacity reserves additional bytes on the initialized TextBuilder
before appending its own range. It does not infer an allocator count
from bytes alone. [Conformance](../../conformance.md#coverage-and-evidence-navigation)
records separate runtime and native tests of the implemented operation, including
growth and allocation refusal. The full design source remains non-runnable and
makes no speedup claim.

Append atomicity is not whole-render atomicity: a later failure leaves the invocation
counter changed. This helper discards its local output on error; it returns no retry
builder. A caller retaining its own builder can retry just the failed append, without
replaying formatting or separator writes. Existing independent-copy alternatives in
range_failures/render_existing remain explicit cost comparisons, not required routes
for genuinely output-derived reuse.

## Fallible observers and cleanup

render_with accepts `Result[void, E]` callbacks rather than requiring failures to be
hidden in external flags. The no-op/counting clients explicitly choose never;
`RenderError[E = never]` keeps their ordinary render result spelling. That default
rules out only Observe's payload, not Missing or Allocation. Ordinary constraints
select a fallible callback's E before defaults; no error union or implicit conversion
is inferred. Neither never nor void promises purity, allocation freedom or termination.

fallible_preview writes two complete prefix snapshots, not incremental report chunks.
The second call submits 13 bytes and accepts 5 before refusal, after the first call's
6: its error still says 5 while the sink has 11. The final newline is never appended.
The raw output ends inside a scalar; the later `|` merely checks writer availability,
not UTF-8 repair, completion or retry. Restarting the renderer would replay effects;
there is no retained encoded owner/cursor with which to resume it.

observer_ownership detaches a preconstructed Watched from its owned Option capture
with `replace(mut saved, None)`. The actual error remains live while the separate
captured guard drops; discarding that error later increments its own counter once. On missing name,
construction still acquired both captures, so both drop without invocation. Mutable
invocation borrows the environment; helper exit destroys its remaining owned state.
This uses ordinary detachment/result/cleanup rules, not a private-body permission.
An error may retain independent captured loans, but not borrow the fresh prefix or
callback-owned storage that the renderer is about to destroy.

## Resumable text delivery

The private TextReport in [main.vro](main.vro) consumes render's actual owned Text
and stores only that owner and a byte cursor, never a self-derived view. Rendering
reuses the document view through fallible validated TextBuilder appends and freezes
once before publication. Passing the resulting Text to TextReport transfers its
existing claim. Sending
starts after Document cleanup; no lookup, copy or formatting is repeated on retry.
The [numeric report](../numeric-report/README.md#output-and-resident-sizes) uses the
same delivery rule with inline ASCII storage rather than owned Text.

The first send stops inside the second `é` of `one=é\ntwo=é\n`. The two-byte buffer
has accepted through `C3` at index 11, but emitted only through `=` at index 10.
Cursor 12 is therefore not a Text boundary: Text.try_slice returns Boundary(12).
TextReport.send slices the byte view instead, submitting `A9 LF`. That suffix is not
independently valid UTF-8; the complete unchanged Text owner remains valid. Rounding
back duplicates `C3`, rounding forward loses `A9`, and decoding with replacement
changes the report. No text-slicing or borrowing exception is needed.

Resumption requires the same continuing logical output, including its pending bytes.
The send API accepts a writer argument; its type does not enforce writer identity.
Replacing the failed buffer would lose the accepted `C3`. After suffix acceptance,
the sink has 13 bytes and the buffer retains LF. Completion drains it, then the first
downstream flush fails. The returned buffer is still live with zero pending bytes;
sending the now-complete report neither writes again nor retries flush. Only explicit
completion retry performs the second flush. Neither stage promises durability.

This is a resumable application encoding, not std.fmt.Debug or a new Display/format
protocol. Diagnostic errors need not carry whole-format progress, and retrying a
formatter may replay effects and accepted output. Keeping an immutable encoded owner
and cursor solves this report's retry requirement without defining a generic
formatting state machine. It does not establish writer identity or that a standard
self-range Text operation would be unnecessary for other workloads.

See [mutations](mutations.md) and the bounded native evidence in
[comparison findings](../../../comparisons/README.md). No source above adds compiler
support, unchecked text access, hidden copying, or an execution fallback.
