# Frequency: streaming word counts

Frequency counts whitespace-separated words from `stdin` and prints each word
with its count in order of first appearance.

After [installing Vero](../../README.md#install-and-run), run these commands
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
- Words split across read boundaries or multi-byte UTF-8 scalars split across
  chunks are buffered only for the trailing fragment.
- EOF completes a final word. A read or UTF-8 failure drops the unfinished
  fragment and leaves earlier counts intact; the CLI prints only after a
  successful scan.
