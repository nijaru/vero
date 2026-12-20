# Directory inventory

From the repository root, build the example and compare two directories. Put the manifests **outside** the directories being scanned:

```sh
tmp=$(mktemp -d)
vero build --manifest tests/fixtures/inventory/vero.toml -o "$tmp/inventory"
"$tmp/inventory" report stdlib
"$tmp/inventory" scan stdlib > "$tmp/library.json"
"$tmp/inventory" scan tests/fixtures/journal > "$tmp/journal.json"
"$tmp/inventory" diff "$tmp/library.json" "$tmp/journal.json"
```

`scan` lists regular files in one trusted, quiescent directory, sorted by UTF-8 name bytes. It follows links to files, skips directories (including links to directories), and refuses unreadable metadata, dangling links and special files. It is not a recursive walk, a filesystem snapshot or a sandbox. Size is in bytes; equal sizes do not imply equal contents.

`diff` accepts manifests in any row or field order. Each record needs exactly one `name` and one `size`. Names are decoded before duplicate detection; they are not case-folded or Unicode-normalized. A size is a nonnegative decimal integer that fits in `int`; a fraction, exponent or minus sign is refused. An added empty file has `old: null, new: 0`, not two zeroes. Input errors set a nonzero exit status before any diff is printed.

`report DIR` scans and validates the same entries as `scan`, then prints one line per file. It right-aligns the decimal byte count in 19 ASCII character positions (one byte each, enough for `int.max`), followed by one space and an unpadded, JSON-quoted filename. The quotes and escapes keep an embedded newline from starting a new row. The CLI batches writes in an 8 KiB `std.buffer.Writer` and flushes after the last row. If stdout refuses a write during rendering or the final flush, `report` returns `Output(Write)`; an already accepted prefix can remain, even within a field.

`src/wire` is the binary-format control for the derive evaluation: the same
`Entry` rows in a fixed length-prefixed layout (`u32le` count, then
`u16le` name length, name bytes, `i64le` size per row), decoded strictly
(truncation, trailing bytes, oversize counts, negative sizes, invalid
UTF-8, and duplicates all refuse). The encoder validates the rows and reserves the exact
length once. It uses `to_le_bytes` and `extend_reserved` without an
intermediate list or further growth;
the `wire_test` cases assert the exact byte layout and every refusal.

This example bounds directory enumeration and manifest rows at 256, names at 255 UTF-8 bytes and manifest input at 512 KiB. It sorts each input once and merges the two sorted lists in a single pass. The [native tests](../../inventory.rs) exercise exact output, refusal and these limits.

## Formatting workload

The [ordinary source](src/report/lib.vro) prepares the two arguments to `print` before writing:

```vero
print(fmt.align(row.size, SIZE_WIDTH, .Right), Filename { text: row.name.str() }, to: mut out)?
```

During rendering, `std.fmt` counts decimal digits, writes leading spaces from a static 32-byte block (slicing the last offer as needed), then delegates to integer `Display`, which uses fixed scalar scratch space on the native route. `print` writes the separator, renders the filename, then writes LF. There is no width-sized buffer or staged row. Once `write_all` returns an error, formatting stops without retry, rollback or flush. The [sink tests](src/report/report_test.vro) cut a two-row report at every byte, including inside padding and digits. A probe using `int.max` as the width accepts 33 spaces before refusing and asserts that a later `Display` never runs.

A **hypothetical** sink-format call could spell the same line as `format_to(mut out, "{:>19} {}\n", row.size, Filename { text: row.name.str() })?`. Neither that API nor `:>19` is implemented. It would put the width and alignment in the template instead of constructing a size adapter at the call site; filename quoting would still use the same adapter. To match this report, it would need to define the width unit, argument preparation order and first-error boundary, and stream instead of buffering the row. Today's `f"..."` interpolation builds an owned `Text` before an outer write, so it isn't an equivalent shorthand: later fields can render before stdout refuses, and the temporary can grow with the padding. Here the adapter keeps the policy in ordinary code and can take a runtime width without changing the sink contract.
