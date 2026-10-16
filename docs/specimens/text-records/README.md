# Owned text, borrowed queries, and report edits

**Design-only source, not runnable or compiler-qualified.** Read [main.vro](main.vro),
[document.vro](document.vro), and [builder.vro](builder.vro) with the
[chosen text contract](../../core-design.md#10-bytes-and-validated-text).
This is a separate UTF-8 workload, not a change to the runnable records example or
the comparison corpus's ASCII protocol.

## Document and caller

Document owns Text plus a List of numeric line offsets. It stores no views into its
own text. Loading transfers actual Bytes into Text after strict validation; UTF-8,
syntax, or offset-list allocation failure returns those actual input bytes in
Rejected. Its cause contains no input borrowing or allocated diagnostic message.
Successful lookup scans keys in input order and returns a document-backed value,
not the query key. The free lookup wrapper preserves those two independent origins
when materialized as a function value. A temporary owned key can therefore end at
the call's statement while its found value remains usable.

The grammar permits empty input. Each nonempty row requires a nonempty ASCII
alphanumeric/underscore key, the first `=`, a UTF-8 value and terminating LF. Values
may be empty or contain `=`/NUL; CR is rejected anywhere in a row. No trimming,
normalization or replacement decoding occurs. Duplicate keys keep input order;
lookup returns the first. ASCII separators cannot fall inside a UTF-8 sequence.

Validation of the whole input precedes grammar parsing, so a later invalid UTF-8
sequence beats an earlier syntax error. During the single grammar pass, key/CR
errors are reported when encountered; EOF before LF is MissingNewline, and LF
without a separator is MissingSeparator. Each completed row is inserted immediately:
allocation refusal may precede a later syntax error. Global syntax-before-allocation
precedence would need a different algorithm, such as a validation/count pass before
reservation. That extra pass is not silently part of this interface.

## Expected outcomes

These are review obligations, not recorded Vero execution. Unexpected allocation
refusal in a success fixture returns false; main returns 0 only when all cases pass.

| Case | Expected | Distinct risk |
|---|---|---|
| `report_and_temporary_key` | Temporary key ends before value use; first `name` is UTF-8 `é`, 2 bytes/1 scalar; decomposed other value has 2 scalars; both report callers produce `one=é\ntwo=é\n`, 14 bytes/12 scalars, usable after Document disposal | Independent query origins through a function value; exact encoding; copied output has no document loan |
| `recover_utf8` | Invalid byte at 5 returns actual Bytes; hold pure Utf8Error while replacing that byte; reload finds `a` | No replacement decoding, hidden owner reconstruction or error-to-input loan |
| `recover_syntax` | Missing LF at 7 returns actual Bytes after successful UTF-8 validation; append LF and reload `ok` | Source-owner recovery after the offset parser fails |
| `utf8_precedes_grammar` | InvalidSequence(15), not the earlier invalid key at 3; bytes unchanged | Explicit whole-input validation/application error precedence |
| `text_boundaries` | Empty slice at 1 and end at 1 fail Boundary(1); reversed/outside ranges fail Bounds; empty slice at end succeeds | Byte indexes, bounds-before-boundaries, empty ranges do not bypass validation |
| `range_failures` | Interior empty range fails without mutation; its error survives another append; outside range fails Bounds; empty boundary succeeds; whole old range duplicates once to `éxéx` | Nonborrowing errors, fixed old endpoint, no live source view across growth |

Input-copy helpers in the driver are explicit fixture setup. Temporary-key creation
uses the fatal Text.from_view convenience; it is not credited with recoverable OOM.
The render path uses a static key and the builder's fallible growth. Native allocator
failure injection and all Vero execution remain unqualified.

## Whole report alternatives

| Library/caller | Benefit | Cost or limitation |
|---|---|---|
| Existing Text.append plus explicit Text.from_view of its own substring | Simple valid Text throughout, no final validation scan | Temporary substring owner and two copies of its bytes; provided growth/copy conveniences are fatal on refusal |
| New Text.try_append_range plus fallible ingress | Can avoid the temporary and final scan | Adds standard operations/contracts; range append alone does not make ingress recoverable |
| Application Builder over private Bytes | Existing ownership/reservation/validation rules; no temporary substring owner; fallible method growth | One explicit final validation scan; source maintains its between-call invariant |

Choose the third for this one-shot report. It does not establish universal superiority
or justify a new standard range-append operation yet. Initial ingress copies validated
segments; duplicate checks bounds, start boundary, then end boundary. Each method
reserves its full addition before mutation. Subsequent U8 pushes neither allocate nor
invoke user Drop/callbacks. Each old byte is copied into a scalar before push; there
is no source view held across mutation, and the loop uses the saved old endpoint.

The private buffer can temporarily end in an incomplete sequence while copying `é`.
It is Bytes, not an exposed Text value. No recoverable exit or observing callback
occurs in that interval. Normal public returns preserve UTF-8; a trap does not unwind
or promise rollback. finish still performs real Text.from_bytes validation, returning
actual rejected output on failure, rather than forging an unchecked Text.

Span contains Copy Usize coordinates, not a borrow, owner identity, Unicode proof or
address. Append-only growth preserves old prefix bytes, not addresses. Foreign/stale
coordinates are checked against the current buffer; valid coordinates may select
unintended bytes. Scalar boundaries do not promise grapheme boundaries or normalization.

A builder method's normal error preserves its receiver. render's propagated errors
do **not** return that local builder: ordinary cleanup destroys its accumulated output.
Only a successful report or final InvalidText owns output bytes after that function.
This is explicit application policy, not transaction semantics.

See [mutations](mutations.md) and the bounded native evidence in
[comparison findings](../../../comparisons/README.md). No source above adds compiler
support, unchecked text access, hidden copying, or an execution fallback.
