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

Add this declaration at module scope.

```vero
fn escape() -> Page ! PageError {
    let local: Array[u8, 8] = [b'P', 0, 2, b'A', b'B', 0, 0, 0]
    decode(local)?
}
```

The implicit span, the result wrapper, and propagation all preserve the
success payload's dependency on the local array. Returning it would
outlive that array.

## Cost and lowering

The caller supplies inline storage. Decoding performs bounded scalar work
and constructs a span in constant time, with zero heap allocation and
zero payload copies. A checked big-endian read decodes the length, and the
size and payload checks establish the slice bounds. The array coerces to
a shared span at the call to `inspect`. The program needs no hosted I/O
or scheduler. [Dependent views](../../spec/02-ownership-and-borrowing.md#dependent-views)
