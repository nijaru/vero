# Inspect a grayscale image

`pgm-inspect` reports the dimensions, darkest and brightest samples, the number
of pixels above half the maximum allowed value, and the most frequent sample.
On ties it reports the lower sample value. It accepts a single binary PGM (`P5`)
with a maximum sample value from 1 to 255 and reads files up to 1 MiB. It does
not support ASCII `P2`, 16-bit samples, or concatenated images.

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
works directly on a `ByteView`. Its [header helpers](raster/decode/header.vro)
are private to the decoding module. The [analysis](raster/decode/analyze.vro)
checks dimensions and sample count before scanning the pixels. It allocates at
most 256 histogram bins, then walks a shared view with
`for frequency in counts.view()`. The loop doesn't move the bins or copy the list.

## Read P5 in chunks

The [streaming CLI](stream/main.vro) reads stdin with one reusable 4 KiB array.
It accepts the subset with maximum sample **255**, with a 1 MiB input limit.

```sh
sample=$(mktemp)
printf 'P5\n# Six pixels\n03 2\n255\n \n#yAB' > "$sample"
cargo run --locked -- run examples/pgm-inspect/stream < "$sample"
rm -- "$sample"
```

Both entries share the same [summary type](raster/summary/lib.vro) and
[formatter](report/lib.vro). This input reports `3x2`, `min 10`, `max 121`,
`highlights 0`, and `mode 10`. The [scanner](raster/incremental/lib.vro)
owns a fixed histogram and no input views. A complete image is not EOF:
the CLI checks for a trailing byte before writing any summary. Truncation
reports the phase and byte offset; a read failure is not treated as EOF.
The whole-file entry still supports maximum sample values below 255.
