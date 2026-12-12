# Align a complete tag field

[The V1 Vero report](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/fixed-page/aligned_tags.vro) saves `0x0a`
from a bad page header before repairing it. Right-align the saved tag in a
12-byte printable ASCII field. Then add an optional annotation without
changing the column. The first line has eight leading spaces; the second
fills the field exactly:

```text
        0x0a
0x0a (fixed)
```

`min_digits: 2` describes the number, not the field. The C integer precision
in `%.2x` is close, though `%.0x` with zero can print no digits. Rust `{:02x}`
and Python `f"{value:02x}"` use zero padding with a minimum field width. For
an unsigned number without a prefix these give the same two-digit minimum;
Rust `{:#06x}` formats `10` as `0x000a` because the prefix counts toward six.
Vero's `hex(10, min_digits: 4)` emits `000a`; its caller supplies the prefix.

## What changes with a custom formatter?

- **Known width:** A tag is one byte, so `0x` plus two hex digits is always
  four bytes. Printing the eight spaces first needs no field buffer. This
  also works for a suffix whose exact printable width is known in advance.
  It ties padding to that presentation, and does not by itself reject a late
  invalid fragment before output starts.
- **Outer width:** [Rust](field.rs) and [Zig](field.zig) print `0x0a` without
  padding when the test passes width 12 to a custom formatter that just
  forwards its pieces. In Rust the flags are available to the implementation;
  [`Formatter::pad`](https://doc.rust-lang.org/1.100.1/std/fmt/struct.Formatter.html#method.pad)
  can pad an already assembled string. Zig's `{f}` calls `format(writer)`;
  the control uses `Writer.alignBuffer` after rendering. This is not a claim
  about all Rust or Zig formatters; built-in numbers handle width directly.
- **One staged rendering:** All three controls assemble the candidate into
  fixed storage before padding it. The annotation ` (fixed!)` exceeds the
  12-byte field, and ` é` is valid UTF-8 but not printable ASCII. No rejected
  candidate reaches stdout in Vero. The first successful line stays written.
  `é1234567` is both oversized and non-ASCII; the checks return `TooLong`
  because they validate printable ASCII only after staging succeeds. Rust
  splits the annotation across writes; a disposable Vero variant split it
  after `é` and kept the same error and output. Rust's `Cell` records one
  formatter call on each attempt: measuring by rendering and then rendering
  again would repeat those effects.

The field bound is an application policy, not a proposed limit on `Display`.
The staging buffer adds no heap allocation, but adds a copy and can refuse.
It does not make the external write atomic: after staging, a refusing byte
writer can still leave a prefix. Growing text and terminal column widths need
different storage or width rules. A format specifier alone cannot choose them.

## Reproduce

These controls ran on macOS arm64 with Rust 1.100.1, LLVM 23.1.6 for Vero,
and Zig 0.17.1. Zig behavior can be traced in the installed standard library's
`Io/Writer.zig` (`fixed`, `printValue`, and `alignBuffer`).

```sh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# Run this command in the V1 checkout at 3eebd3b.
cargo run --locked -- run examples/fixed-page/aligned_tags.vro
rustc --edition=2024 comparisons/probes/fields/field.rs -o "$work/field"
"$work/field"
zig test comparisons/probes/fields/field.zig --cache-dir "$work/zig"
```

The Vero output above is exact, including both line feeds. The program checks
preparation refusals before it writes the second line. With a closed stdout
pipe the native executable exited 1 with `aligned_tags.ReportError.Write`
on stderr. The Rust program asserts silently; Zig reports one passing test.
Those two controls test preparation, not external write failure. The Vero
writer is concrete stdout, not a generic `Write` adapter.
