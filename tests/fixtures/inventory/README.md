# Directory inventory

From the repository root, build the example and compare two directories. Put the manifests **outside** the directories being scanned:

```sh
tmp=$(mktemp -d)
vero build --manifest tests/fixtures/inventory/vero.toml -o "$tmp/inventory"
"$tmp/inventory" scan stdlib > "$tmp/library.json"
"$tmp/inventory" scan tests/fixtures/journal > "$tmp/journal.json"
"$tmp/inventory" diff "$tmp/library.json" "$tmp/journal.json"
```

`scan` lists regular files in one trusted, quiescent directory, sorted by UTF-8 name bytes. It follows links to files, skips directories (including links to directories), and refuses unreadable metadata, dangling links and special files. It is not a recursive walk, a filesystem snapshot or a sandbox. Size is in bytes; equal sizes do not imply equal contents.

`diff` accepts manifests in any row or field order. Each record needs exactly one `name` and one `size`. Names are decoded before duplicate detection; they are not case-folded or Unicode-normalized. A size is a nonnegative decimal integer that fits in `int`; a fraction, exponent or minus sign is refused. An added empty file has `old: null, new: 0`, not two zeroes. Input errors set a nonzero exit status before any diff is printed.

This example bounds directory enumeration and manifest rows at 256, names at 255 UTF-8 bytes and manifest input at 512 KiB. It sorts each input once and merges the two sorted lists in a single pass. The [native tests](../../inventory.rs) exercise exact output, refusal and these limits.
