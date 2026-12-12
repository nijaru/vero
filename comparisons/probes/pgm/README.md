# P5 image boundary probe

> V1 sources are preserved in Git history at `3eebd3b`.

The [Wuffs driver](wuffs_probe.c) uses the upstream Netpbm decoder through its
C API, pinned at `v0.4.0-alpha.12`. It decodes a 31-byte P5 image with a comment,
width token `03`, and six raw samples `[32, 10, 35, 121, 65, 66]`. The first
raster byte is a space; the next two are LF and `#`. The decoder must not
interpret those as header whitespace or a comment.

The driver tests 32 split points, including no bytes and a complete image.
On open shortage it tries the same call again without supplying new bytes,
then resumes using a different input buffer, carrying forward only unread
bytes from the old one and overwriting the old bytes. The exact pixels must
match and a suffix `!` must be left unread when presented. In a second pass,
closing the same source at any of the 31 proper prefixes must turn suspension
into a truncation error. The decoder then refuses further use until reset.
These checks passed again on 2026-12-02 on macOS arm64 with Apple Clang 21.0.0
at `-O2`, using the same pinned C source below.

From the repository root:

```bash
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
curl -fsSL https://raw.githubusercontent.com/google/wuffs/7f70dda95c77b10c087c0908790837b5e9c15713/release/c/wuffs-v0.4.c -o "$work/wuffs.c"
clang -isystem "$work" -O2 -std=c11 -Wall -Wextra -Werror \
  comparisons/probes/pgm/wuffs_probe.c -o "$work/probe"
"$work/probe"
```

No third-party source is vendored. The driver uses Wuffs' generated C library;
it does not qualify Wuffs-to-C generation, library-wide behavior, or performance.

**Whole-file control:** the [hosted CLI](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/pgm-inspect/README.md)
built at `7a68473` with LLVM 23.1.6 and reported exactly
`3x2\nmin 10\nmax 121\nhighlights 0\nmode 10\n` for the same complete file.
All 31 proper prefixes and the suffixed file returned status 2 with no stdout.
Each invocation received one complete file; this is not incremental behavior.
The CLI distinguishes its own parse errors; we did not match its diagnostics
or accepted depth range to Wuffs.

**Streaming Vero control:** the [stdin CLI](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/pgm-inspect/README.md#read-p5-in-chunks)
at `33e2724` agrees with the whole-file report on the fixture. The extracted
scanner checks every split and proper prefix and returns any unread suffix
offset. The CLI rejects a suffix before printing and uses actual EOF, not an
empty chunk, to finish. See the [platform evidence](../../../docs/conformance.md#platform-evidence).
This compares the input boundary, not full P5 compatibility or throughput.
The current file and streaming entries share their summary calculation and
both accept one-byte samples; this pinned Wuffs control still uses maxval 255.

An earlier design used a fixed histogram as the output and carried parse
state across refills without retaining a chunk borrow. The Clean-Slate
[streaming processor](../../../docs/specimens/streaming-processor/README.md)
exercises the selected scoped-access rules.
[Image-decoding comparison](../../contracts.md#whole-buffer-and-incremental-image-decoding)

## Compare consecutive captures

The [series CLI](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/pgm-inspect/README.md#compare-consecutive-captures)
keeps its previous owned report while the adapter scans and refills for the next
image. It calls an inherent `next() -> Result[Option[Frame], Error]` and handles
EOF with `while let` and refusal with `catch`. An exact-image caller uses the
same adapter but rejects any suffix without attempting the next header.

A disposable Vero variant kept the same scanner and buffer but implemented
`Iterator` with `type Item = Result[Frame, Error]`. It yielded the terminal
error once and then `None`; the series caller used `for result in images`
and recovered inside the body. The exact caller first unwrapped the optional
item and then the result. Both series variants matched exit status and output
on 88 inputs, including incomplete headers, a truncated second image, and inputs
at and beyond the byte limit. Both exact-image variants also matched the
pre-refactor CLI at `2e75783` on those inputs (macOS arm64, Rust 1.100.1,
LLVM 23.1.6).

The shipped shape leaves `None` for successful EOF and reports an attempted
step after failure as `.Closed`. The result-item shape is useful when generic
iterator composition matters; it need not be a second iteration protocol.
Neither shape exposes a refill-buffer view or implies recovery after invalid
input. The native project tests (`tests/semantics/pgm.rs`) also check
that a producer can receive a series report before closing stdin.
