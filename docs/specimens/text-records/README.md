# Owned text, borrowed queries, and report edits

**Design-only source, not runnable or compiler-qualified.** Read [main.vro](main.vro),
[document.vro](document.vro), [builder.vro](builder.vro), and [index.vro](index.vro) with the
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

These are review obligations, not recorded Vero execution. Unexpected setup refusal
fails the driver; main returns 0 only when all cases pass.

| Case | Expected | Distinct risk |
|---|---|---|
| `report_and_temporary_key` | Temporary key ends before value use; first `name` is UTF-8 `é`, 2 bytes/1 scalar; decomposed other value has 2 scalars; both report callers produce `one=é\ntwo=é\n`, 14 bytes/12 scalars, usable after Document disposal | Independent query origins through a function value; exact encoding; copied output has no document loan |
| `recover_utf8` | Invalid byte at 5 returns actual Bytes; hold pure Utf8Error while replacing that byte; reload finds `a` | No replacement decoding, hidden owner reconstruction or error-to-input loan |
| `recover_syntax` | Missing LF at 7 returns actual Bytes after successful UTF-8 validation; append LF and reload `ok` | Source-owner recovery after the offset parser fails |
| `utf8_precedes_grammar` | InvalidSequence(15), not the earlier invalid key at 3; bytes unchanged | Explicit whole-input validation/application error precedence |
| `text_boundaries` | Empty slice at 1 and end at 1 fail Boundary(1); reversed/outside ranges fail Bounds; empty slice at end succeeds | Byte indexes, bounds-before-boundaries, empty ranges do not bypass validation |
| `range_failures` | Interior empty range fails without mutation; its error survives another append; outside range fails Bounds; empty boundary succeeds; whole old range duplicates once to `éxéx` | Nonborrowing errors, fixed old endpoint, no live source view across growth |
| `indexed_query_keys` | Retain two rows across next/iterator cleanup; literal, borrowed and temporary-owner view keys all return first `a=first`; copied rows remain usable after key/index destruction; absent `b` stays absent | Document data versus iterator/index slots and query-key origins; stability preserves duplicate-first policy |
| `affine_ordering` | Three affine watched owners become key/serial `(1,1),(1,2),(2,0)`; generic lookup retains the array, not its temporary scalar key; no element Drop during sorting, all parent counters 1 after array cleanup | Generic comparison without Copy, disjoint initialized exchange, actual cleanup rather than inferred supplier identity |
| `partial_ordering` | `[3,1,NaN]` fails after becoming `[1,3,NaN]`; exact NaN bits preserved; singleton NaN succeeds without comparison | Failure is not rollback; only observed incomparability rejects, not global validation |
| `index_limit` | Ninth row returns TooMany; selected pure error survives Document cleanup | Bounded indexing policy rejects excess instead of silently indexing a prefix |

Input-copy helpers in the driver are explicit fixture setup. Temporary-key creation
uses the fatal Text.from_view convenience; it is not credited with recoverable OOM.
The render path uses a static key and the builder's fallible growth. Native allocator
failure injection and all Vero execution remain unqualified.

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

Generic try_sort compares borrowed T and swaps only initialized owners. A consuming
split of a short reborrow establishes separate left/right regions for adjacent
swap; two unequal dynamic indexes alone do not. The descriptor binding is var for
that exclusive receiver borrow, independently of its element permissions. No T:Copy,
indexed hole, alternate
transport permission or new swap_at primitive is required. The small insertion-sort
algorithm performs at most 28 comparisons/swaps for eight rows, excluding comparator
work; large values can make moves expensive. This is not a general performance
recommendation for large indexes.

Sort/search take the comparator by ordinary value. A Copy named function passes
directly; a stateful caller passes &mut compare to preserve its environment/state,
or transfers an affine callback deliberately. Only directly invoked owned slots need
var; sort's adapter instead owns [var compare] in a mutable environment and passes
that adapter by value. Elided &T callback inputs remain independently fresh, not
correlated by removing written origin names. Named watched comparators explicitly
bind their retained counter origins; the function-value interface can fix those
origins while keeping each operand borrow fresh.

A comparator error returns the actual E and leaves the current permutation, possibly
with earlier swaps, not a restored input. The Ordering-returning wrapper adapts through
Result[Ordering,Never] and explicit `?` extraction in the Unit-returning wrapper;
the error type is uninhabited, so no error destination is needed. It does not
manufacture an impossible error or add a total-order trait. Both use the same loop.
That signature excludes recoverable comparison errors, not traps, side effects or
inconsistent answers. Sortedness,
stability and meaningful binary search require consistent ordering and compatible
comparison policies. The algorithm retains checked access and a permutation for
returning inconsistent answers; callback effects are not rolled back. PartialOrder's
unordered result must not be collapsed into equality just because `<` is false.
A fallible float callback reports only incomparable pairs actually observed.

Generic lookup returns a reference into metadata storage, independent of the query
key/context. Shared Slice.get takes its Copy descriptor by value and returns a
data-origin reference; it does not borrow the local descriptor slot. The final
checked lookup therefore returns its actual candidate without manual bounds
scaffolding. Direct indexing has the same data-origin relationship, while borrowed
SliceMut getters retain their continuing exclusive-descriptor lease. Copying a
selected RowView inside Index.find removes the metadata-element loan, not the
document loan. Retaining the generic `&RowView` itself would require the index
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
| Existing Text.append plus explicit Text.from_view of its own substring | Simple valid Text throughout, no final validation scan | Temporary substring owner and two copies of its bytes; provided growth/copy conveniences are fatal on refusal |
| New Text.try_append_range plus fallible ingress | Can avoid the temporary and final scan | Adds standard operations/contracts; range append alone does not make ingress recoverable |
| Application Builder over private Bytes | Existing ownership/reservation/validation rules; no temporary substring owner; fallible method growth | One explicit final validation scan; source maintains its between-call invariant |

Choose the third for this one-shot report. It does not establish universal superiority
or justify a new standard range-append operation yet. Initial ingress copies validated
segments through Bytes.try_extend_from_slice, which preflights the complete addition
and copies without callbacks or further allocation. Driver fixture ingress uses the
same API. This is a standard reservation-and-Copy loop, not new borrowing permission.
Self-range duplicate remains different: check bounds, start boundary, then end boundary;
reserve before mutation, copy each old byte into a scalar before push, and use the
saved old endpoint. There is no destination-backed view held across those pushes.
The bulk API does not remove that algorithm or fixed-buffer output loops.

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
