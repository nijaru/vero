# Fixed-buffer page parser

**Design-only source, not compiler-qualified.** [The parser](main.vro) reads a
one-byte tag and a big-endian u16 payload length, then lends exactly that payload
from a caller-owned page. A page can have trailing padding. The parser uses no
heap storage or host I/O; its design driver returns 0 on success.

[Header decoding](header/lib.vro) is a separate module. It returns a scalar, so
the caller does not keep its borrow alive merely by retaining the length. This
split preserves failure priority: missing header before bad tag, bad tag before
missing payload. It keeps the output origin tied to the page, not the decoder
or a local descriptor.

The driver also uses `decode` and `inspect`: decoding groups the borrowed bytes
with a scalar padding count, and inspection returns just the payload while writing
padding to a separate caller slot. The view must outlive the local decoded record
and must not keep the padding slot borrowed. A short payload leaves that slot
unchanged. The driver reads the padding slot before the last use of `first`;
that read must not depend on ending the payload loan.

For a refactor control, use the first payload view after the page write. That
must reject, while a retained header length alone does not block the write.
Returning a payload from a function-local page also rejects. A checked view
borrows the original bytes; the language does not need a packed-record cast,
native-endian load, or separate allocation-free parser syntax.

At the checked-program boundary, carry the selected page origin across the
module call and into the successful result. The header length check precedes
indexing; the payload length is compared against the remaining bytes before the
end offset is added. A lowering may remove redundant bounds checks only if it
preserves those conditions and the specified refusal paths. This specifies the
required behavior, not emitted code or a performance measurement.

## Searching a page image

`find_page` reuses `decode` over consecutive six-byte pages. An empty payload is
not a match. Return the first matching decoded page, `None` on clean exhaustion,
or the first encountered failure with its byte offset. An incomplete final page
is distinct from a malformed full page. The same input succeeds when the match
precedes a bad page and fails when the search has to reach that page. This is a
short-circuiting search, not validation of the entire image.

The return is one ordinary `Result[Option[Page], ScanError]`: neither absence nor
an invalid page is hidden in a sentinel. `map_err` captures the current scalar
offset while `?` carries the successful borrowed page unchanged. The driver
opens the returned record with an ordinary destructuring binding. The result
must borrow the image, not the local sliced descriptor or error mapper. The
remaining-length check bounds the end offset before addition; no intermediate
collection, payload copy, or heap allocation is required by the design.

## Checking the parser contract

Use an input with both a bad tag and a length larger than the available payload.
A decoder that validates length first still rejects, so a law about successful
payloads alone cannot distinguish it. The error must be the bad tag. Conversely,
with a valid tag and trailing padding, a success law must name the exact byte
range, not just its length. Even byte-for-byte equality would accept a copy; the
output-origin control above is separately necessary.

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
are [constraints on later interfaces](../../core-design.md#portable-execution-and-observable-work),
not a new source construct.
