# Fixed-buffer page parser

**Design-only source, not compiler-qualified.** [The parser](main.vro) reads a
one-byte tag and a big-endian u16 payload length, then lends exactly that payload
from a caller-owned page. A page can have trailing padding. The parser uses no
heap storage or host I/O; its design driver returns 0 on success.

[Header decoding](header/lib.vro) is a separate module. It returns a scalar, so
the caller does not keep its borrow alive merely by retaining the length. This
split preserves failure priority: missing header before bad tag, bad tag before
missing payload. It keeps the result tied to the page, not the decoder
or a local descriptor.

`decode` is the ordinary interface: return the borrowed bytes and a scalar
padding count together. `payload` and `decode` take one borrowed input, so their
result types need [no repeated origin](../../spec/02-ownership-and-borrowing.md#origins-elision-and-variance).

`reuse_case` separately exercises `inspect`, an adapter with two borrowed inputs.
Here the signature names the origin: the result borrows the page, not the padding slot.
The view must outlive the local decoded record, and the caller reads the padding
slot before its last use of that view. A short payload leaves the slot unchanged.

For a refactor control, use the first payload view after the page write. That
must reject, while a retained header length alone does not block the write.
Returning a payload from a function-local page also rejects. A checked view
borrows the original bytes; the language does not need a packed-record cast,
native-endian load, or separate allocation-free parser syntax.

At the checked-program boundary, preserve the selected lifetime across the
module call and into the successful result. The header length check precedes
indexing; the payload length is compared against the remaining bytes before the
end offset is added. A lowering may remove redundant bounds checks only if it
preserves those conditions and the specified refusal paths. This specifies the
required behavior, not emitted code or a performance measurement.

## Searching a page image

`find_page` reuses `decode` over consecutive six-byte pages. The caller supplies
which pages match; the driver looks for a leading byte, so empty payloads do not
match there. Return the first matching decoded page, `None` on clean exhaustion,
or the first encountered failure with its byte offset. An incomplete final page
is distinct from a malformed full page. The same input succeeds when the match
precedes a bad page and fails when the search has to reach that page. This is a
short-circuiting search, not validation of the entire image.

The predicate can update caller state without owning the page. It is called once
per successfully decoded page through the first match, never on a malformed page.
The search takes `select: mut F` rather than consuming F. The caller writes
`mut select` for its owned callback; its `select(page)` call borrows the decoded
page for the known shared input. Earlier matches remain live across later searches. Each `FoundPage`
returns the page and the unscanned suffix, so the caller can continue without
knowing the page width or visiting any page twice. Both views borrow `image`,
not the predicate or the temporary page slot passed to it. Failure offsets are
relative to the supplied view: the bad tag at offset 18 in the full image is at
offset zero after the second match. The suffix is not a promise that the
remaining pages are valid. Selection needs neither erased dispatch nor an
allocated closure.

`try_find_page` also lets the predicate refuse, for example when a caller's
search budget runs out. The refusal carries the predicate's actual typed cause
and the offset of the page it was asked to inspect. It is neither a miss nor a
malformed page. The ordinary `find_page` adapts a Boolean predicate explicitly
with `Ok`; `ScanError[never]` still permits malformed input but cannot contain a
selection failure. Both entry points share one traversal implementation, and
neither rewinds predicate state on error. On budget refusal, the caller keeps
its input and resumes at the reported offset with an unrestricted predicate.
The new predicate visits just the refused page. The error carries an offset, not
a view: it can be kept independently of the image when the predicate's own error
can. Resuming requires the original, unchanged input view; an offset alone is not
a continuation for a source that has consumed its input.

The return is one ordinary `Result[Option[FoundPage], ScanError]`: neither absence nor
an invalid page is hidden in a sentinel. `map_err` captures the current scalar
offset via an inferred shared capture for the immediate call. `?` carries the
successful borrowed page unchanged. The driver uses the returned suffix and
later destructures the first page. The result
must borrow the image, not the local sliced descriptor or error mapper. The
remaining-length check bounds the end offset before addition; no intermediate
collection, payload copy, or heap allocation is required by the design.

## Rendering a bad tag

The [diagnostic](diagnostic.vro) discovers a bad tag at byte 12, repairs the
page, then reports the original `0x0a`. The header error carries the actual byte;
rendering doesn't rescan the input or keep its buffer borrowed. The same
`Display` works in a direct write and in an owned message:

```vero
print_to(mut output, diagnostic)?
let message = f"scan failed: {diagnostic}"
```

The first call writes `invalid page at byte 12: expected 0x50, found 0x0a\n`.
The diagnostic emits no newline itself, so interpolation uses it inline; that
second form assembles owned text and can allocate. The typed `fmt.hex` adapter
pads one-digit values to two digits without truncating a longer value. The
`0x` prefix is part of this message, not part of the number's default display.

If the output accepts everything up to and including the `0` in `0x0a` and
then refuses, retain that prefix and report the actual writer error. Don't
retry or flush as part of display. The [formatting controls](../../../comparisons/contracts.md#padded-hex-and-deferred-formatting)
compare this contract with format-string syntax and deferred templates.
This variant remains design-only. The [runnable diagnostic](../../../examples/fixed-page/diagnostic.vro)
uses the same `Display` for its stdout adapter and `TextBuilder`, with a
hexadecimal offset and explicit calls in place of the planned `print_to`
and interpolation. The [aligned report](../../../examples/fixed-page/aligned_tags.vro)
shows why padding digits does not right-align a field when its prefix or
annotation changes. It renders each field once into a fixed printable-ASCII
buffer before sending the complete field to the writer.

## Checking the parser contract

Use an input with both a bad tag and a length larger than the available payload.
A decoder that validates length first still rejects, so a law about successful
payloads alone cannot distinguish it. The error must be the bad tag. Conversely,
with a valid tag and trailing padding, a success law must name the exact byte
range, not just its length. Even byte-for-byte equality would accept a copy; the
output-elision example above is separately necessary.

Compare a pure specification over a logical byte sequence with a verified
implementation that reads the caller's page. The model can state the priority
and range without owning a buffer. Checking the implementation also needs the
bounds and machine arithmetic facts at each read and addition. Moving decoding
behind the existing module boundary must preserve all three pieces: the scalar
result's meaning, the absence of retained loans from that helper, and any
published restriction on operational work. None can substitute for another.

## External handoff

Use the same page for an external read that may outlast submission. Compare
transferring an owned page into the pending operation with lending a caller-owned
page for a scope. No queue, foreign interface, or device API is selected here.

| Event | Transferred page | Scoped borrowed page |
|---|---|---|
| Submission refuses before external access | Return the actual page | The caller still owns the page; no external loan escapes |
| Cancellation is requested while a read may continue | Pending operation keeps the page even if the ticket is discarded | A conflicting page write remains unavailable, even if the ticket is discarded |
| Read fails | Return the owner only after access stops, or retain pending protection | The scope cannot exit normally or via `Result` while the read can still access the page |
| Access stops | Return or dispose of the page under the selected policy | Permit reuse once the actual loan ends |

Moving submission into a consuming callback does not make joining in the caller
safe if cleanup of that callback can destroy the page first. Protection must
follow the backing owner, not just a ticket or the outer call. Quiescence only
permits reuse; it does not certify valid output or successful completion. These
are [constraints on later interfaces](../../spec/08-concurrency-and-compute.md),
not a new source construct.
