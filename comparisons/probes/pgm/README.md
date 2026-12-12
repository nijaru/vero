# P5 image boundary probe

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

Compare the [streaming processor](../../../docs/specimens/streaming-processor/README.md):
a parser can carry independent state across refills, but a view of the
current input cannot survive reuse of its buffer. The Wuffs probe tests
the input boundary, not Vero performance or complete P5 compatibility.
