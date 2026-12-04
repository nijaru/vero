# Incremental P5 inspection

[Design-only source](main.vro), not compiler-qualified. The caller wants image
statistics from successive byte chunks, with no raster buffer and no loan of
an earlier chunk. This specimen handles positive P5 dimensions up to 16,777,215,
maximum sample value 255, and a caller-supplied byte limit. The
[runnable streaming CLI](../../../examples/pgm-inspect/README.md#read-p5-in-chunks)
uses the same chunk and EOF contract on stdin and extends it to maximum values
1–255 with per-sample validation. The whole-file and streaming entries have
distinct error priorities. The finite sequence adapters in the specimen are
not part of the executable API.

## Supply bytes, then signal EOF

`Scanner.feed` borrows one chunk for the call. `.NeedInput` means that all bytes
supplied in that call have been absorbed into scalar parser state and a fixed
256-slot histogram. An empty chunk makes no progress and does not mean EOF. The
caller can refill its storage immediately, provided it has no other live views.
No result, error, or scanner state contains the chunk view.

`Image { used, summary }` arrives on the last pixel, even if `used` is exactly
the chunk length. `used` is local to that call. The scanner has not examined
bytes after `used`; they do not count against the image limit, even if a reader
has fetched them into its buffer. The summary owns its fields;
the scanner shuts down and cannot emit it twice. On failure the scanner also
shuts down. A diagnostic offset is not a continuation or a promise about what a
shared reader can rewind. `end` consumes the scanner at actual EOF; after
`.NeedInput` it produces `Truncated` with the current phase and absolute input
offset. It cannot be the operation that first finds a complete image.

`first_image` returns a chunk index and `used`, so a caller can keep the suffix.
`exact_image` treats the finite chunk sequence as a closed source: it rejects a
suffix in the completion chunk or any later nonempty chunk, but accepts empty
chunks beyond completion. Over a live input source it would wait for explicit
EOF rather than return when a read happened to end at the image boundary. The
[runnable series and exact-image adapters](../../../examples/pgm-inspect/README.md#compare-consecutive-captures)
reuse that boundary in two policies. The scanner itself does not require a new
standard `Read` trait, coroutine, or stream-specific borrowing syntax.

## Pressure cases

| Change or input | Required result |
|---|---|
| Split `P5\n# Six pixels\n03 2\n255\n \n#yAB` at any byte; insert an empty chunk between the two pieces | Width 3, height 2, min 10, max 121, highlights 0, mode 10. The leading space, LF and `#` in the raster are samples, not header syntax. |
| End inside the comment or the width token | `Truncated` in `Header`, at the number of bytes supplied; an empty chunk alone must not report it |
| End after five raster bytes | `Truncated` in `Raster`, at offset 30 |
| End after byte 30 with a limit of 30, versus offer byte 31 | EOF gives `Truncated`; offering the next byte gives `Limit(30)` before inspecting it |
| Append `!`, in the same chunk or a later one | First-image returns the same summary and stops at absolute position 31; exact-image rejects trailing bytes |
| Finish after the image or feed after terminal failure | `Closed`; doesn't emit another summary or restart parsing |
| Save a summary across later refill | Allowed. Returning a view of overwritten storage would be a different contract. |

Positions are zero-based; offset 30 designates the next input after 30 bytes
have been consumed. The [Wuffs control](../../../comparisons/probes/pgm/README.md)
exercises the shared fixture and actual source replacement. Wuffs resumes its
own decoder and materializes pixels into a caller-owned buffer. This Vero
specimen deliberately computes an inspection result without that materialization.
