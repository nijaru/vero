# Inspect a grayscale image

`pgm-inspect` reports the dimensions, darkest and brightest samples, the number
of pixels above half the maximum allowed value, and the most frequent sample.
On ties it reports the lower sample value. It accepts a single binary PGM (`P5`)
with a maximum sample value from 1 to 255 and reads files up to 1 MiB. It does
not support ASCII `P2` or 16-bit samples. For concatenated images, use the
[series entry](#compare-consecutive-captures).

From the repository root, with the [native toolchain](../../README.md#install-and-run):

```sh
cargo run --locked -- fmt examples/pgm-inspect --check
cargo run --locked -- check examples/pgm-inspect/raster
cargo run --locked -- check examples/pgm-inspect/cli
cargo run --locked -- test --project examples/pgm-inspect/vero.toml
sample=$(mktemp)
printf 'P5\n# Six pixels\n3 2\n127\n \n#yAB' > "$sample"
cargo run --locked -- run examples/pgm-inspect/cli -- "$sample"
rm -- "$sample"
```

```text
3x2
min 10
max 121
highlights 3
mode 10
```

The sample starts with a space, a newline, and `#`. After the single separator
byte following the maximum value, all bytes belong to the raster. The CLI
reports invalid images and incorrect argument counts on stderr and exits 2.
File and output failures propagate `IoError`.

The [CLI](cli/main.vro) reads the file; the local [raster library](raster/api.vro)
works directly on a `ByteView`. The [analysis](raster/decode/analyze.vro)
checks dimensions and sample count before scanning the pixels. Both decoders
use the same [fixed histogram](raster/summary/lib.vro): count samples in a
256-bin array, then walk a shared view of the counts to compute the report.
The histogram needs no heap allocation.

## Read P5 in chunks

The [streaming CLI](stream/main.vro) reads stdin with one reusable 4 KiB array.
It accepts maximum sample values from 1 to 255, with a 1 MiB input limit.
Pipe the same image into this entry to get the report above without buffering
or retaining the raster:

```sh
printf 'P5\n# Six pixels\n3 2\n127\n \n#yAB' | cargo run --locked -- run examples/pgm-inspect/stream
```

Both entries recognize [PGM's ASCII whitespace](https://netpbm.sourceforge.net/doc/pgm.html)
in the header, including vertical tab and form feed. Comments between header
fields end at CR or LF and can follow a dimension without a space. The maxval
must be followed immediately by a single whitespace separator; after that byte,
even whitespace and `#` are samples.
The [scanner](raster/incremental/lib.vro) owns the histogram and no input views.
It rejects an out-of-range sample at its absolute byte offset; the file entry
reports a pixel index after checking the file length. A complete image is not
EOF: the streaming entry checks for a trailing byte before writing any summary.
Truncation reports the phase and byte offset. A read failure is not EOF.

## Compare consecutive captures

[The series entry](series/main.vro) prints each summary as the image completes.
With equal dimensions, it also prints the change in highlight count from the
previous image. There is no delimiter or padding between images:

```sh
printf 'P5 2 1 4\n\002\003P5 2 1 127\n\177\177' | cargo run --locked -- run examples/pgm-inspect/series
```

The highlight counts are 1 and 2, so the final line is `highlights change 1`.
A bad or truncated later image stops the series without retracting earlier
reports. Its error offset is relative to that image. The limit is 1 MiB per
image, not per series.

Both stdin entries use [the same input adapter](input/lib.vro). It owns the
read buffer and keeps the unread suffix as two indices; it neither copies that
suffix nor refills while unread bytes remain. `next()` returns an owned frame
and its byte size, `Ok(None)` at clean EOF between images, or `Err` on read or
image failure. A saved summary can survive any later refill. A failure closes
the adapter; it does not skip bytes to look for another header. Dropping the
adapter discards any prefetched suffix rather than putting it back on stdin.

For a single exact image, `only()` consumes the adapter. It requires one
complete frame followed by EOF. If the buffer contains a suffix, it refuses
immediately; otherwise it offers a one-byte read to distinguish EOF from
trailing data. It never tries to decode a second image.
