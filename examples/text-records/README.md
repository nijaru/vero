# Load and traverse UTF-8 records

The [CLI](cli/main.vro) reads one file with a 1 MiB limit, validates the complete
input, then writes each value in input order followed by LF. It is the bounded
loading and traversal part of the [intended report](../../docs/specimens/numeric-report/application/README.md),
not the configured policy or formatter.

From the repository root:

```sh
cargo run --locked -- run --project examples/text-records/vero.toml -- examples/text-records/sample.txt
```

The sample writes `é`, an empty line, then `cpu`. Duplicate keys are traversed
in order. Invalid UTF-8 or record syntax produces no stdout and exits 2 with
a diagnostic on stderr. Missing or oversized input and closed stdout return
typed `IoError`s and exit nonzero.

The [document library](document/lib.vro) is independent of filesystem I/O.
Its constructor takes ownership of the bytes and returns those actual bytes on
validation or allocation refusal. Rows borrow the document, not the cursor
slot, and lookup returns the first matching value. The CLI does not need to
return rejected bytes to its process caller; the library's recovery controls
still exercise that owner transfer.
