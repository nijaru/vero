# Fixed page

[main.vro](main.vro) decodes an eight-byte page. The first byte is the tag
`P`, the next two are a big-endian payload length, and any bytes after
the payload are padding. The decoded `Page` lends the payload directly
from the input through its `from input` dependency.

## Expected behavior

Run `vero run main.vro` here. `inspect` checks that the first page has a
two-byte payload (`AB`) and three padding bytes, then returns the first
byte. The caller checks for `A` and changes the length to six in the same
array. Only five bytes fit, so `decode` fails with `.ShortPayload` and the
caller recovers with `255`. The program exits successfully without output.

The decoder also distinguishes `.WrongSize` from `.BadTag`. The sample
inputs exercise neither error.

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
or scheduler. [Dependent views](../../../docs/spec/02-ownership-and-borrowing.md#dependent-views)
