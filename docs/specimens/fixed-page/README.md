# Fixed page

[main.vro](main.vro) decodes an eight-byte page. The first byte is the tag
`P`, the next two are a big-endian payload length, and any bytes after
the payload are padding. The decoded `Page` lends the payload directly
from the input through its `from input` dependency.

## Expected behavior

The first page has payload `AB` and three padding bytes. After inspection
ends, the caller reuses the same array and declares a six-byte payload.
Only five bytes fit, so the decoder fails with `.ShortPayload` and the
caller recovers to `255`. Wrong size and wrong tag have distinct errors.
The program exits successfully without output.

## Rejection

Add this one declaration at module scope.

```vero
fn escape() -> Page ! PageError { let local: Array[u8, 8] = [80, 0, 2, 65, 66, 0, 0, 0]; decode(local.span())? }
```

The success payload would still borrow the dying local array. A result
wrapper and propagation preserve that dependency.

## Cost and lowering

The caller supplies inline storage. Decoding performs bounded scalar work
and constructs a span in constant time, with zero heap allocation and
zero payload copies. Size and payload checks establish the slice bounds.
The program needs no hosted I/O or scheduler. The source uses `Array.span()`
for the inline array's shared span projection. [Dependent views](../../spec/02-ownership-and-borrowing.md#dependent-views)
