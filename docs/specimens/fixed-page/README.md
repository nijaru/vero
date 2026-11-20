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
