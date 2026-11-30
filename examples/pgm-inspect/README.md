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
most 256 histogram bins, then walks a shared view of those bins with
`iter.elements(counts.view())`. The loop doesn't move the bins or copy the list.
