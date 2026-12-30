# Frequency: streaming word counts

Frequency counts whitespace-separated words from `stdin` and prints each word
with its count in order of first appearance.

After [installing Vero](../../README.md#quick-start), run these commands
from `examples/frequency`:

```sh
vero check --all
vero fmt --check
vero test
printf 'red blue\nred\n' | vero run
```

The last command prints:

```text
red 2
blue 1
```

## Streaming and ownership

The library in [src/lib.vro](src/lib.vro) exposes both `add_words` (for
in-memory `Str` input) and `count` (for any `std.io.Read` source):

- `count` reads into a fixed 8 KiB stack buffer, borrows complete words for
  map lookup, and only allocates owned `Text` when inserting a new key.
- A word can span any number of reads. `pending` grows to hold the split
  word, so the 8 KiB read buffer is not a word length or memory limit.
  Up to three bytes of an incomplete UTF-8 scalar stay in the read buffer
  for the next read.
- EOF completes a final word. A read or UTF-8 failure drops the unfinished
  fragment and leaves earlier counts intact; the CLI prints only after a
  successful scan.
