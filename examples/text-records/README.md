# UTF-8 records and numeric report

The [hosted report](hosted/main.vro) reads one file with a 1 MiB limit,
validates the whole document, then counts and sums values of at least 10.
Run it from the repository root:

```sh
cargo run --locked -- run examples/text-records/hosted -- examples/text-records/numeric.txt
```

```text
count: 2
sum: 42
```

Malformed records, invalid UTF-8, invalid decimals and summary overflow leave
stdout empty. A stdout refusal returns `IoError.Write`; it can follow an accepted
prefix. [`write_summary`](report/output.vro) needs only `Write`. It borrows an
existing summary and returns the sink's actual error with a `Count` or `Sum`
stage. It does not flush or retry. It uses exact byte and decimal writes rather
than the design's variadic `print_to`.

## Report from the last usable file

Use [reconcile](reconcile/main.vro) when you have a baseline and zero or more
exports, in order from oldest to newest:

```sh
cargo run --locked -- run examples/text-records/reconcile -- left 20 examples/text-records/numeric.txt examples/text-records/numeric-update.txt
```

```text
baseline: 19
active: 25
count: 2
sum: 45
```

The first argument selects a key; the second is an inclusive unsigned decimal
threshold. Every file is limited to 1 MiB and must contain the key and valid
unsigned decimal values, including values below the threshold. The selected
value comes from the first matching row; the count and sum include all qualifying
rows, even repeated keys. The baseline and active values preserve their original
decimal spelling.

An invalid baseline or arguments exit 1 with no report. If an update cannot
be read or validated, its path and the reason go to stderr. Later files are
still tried. The update loop catches refusal before assigning the new
snapshot: the handler diagnoses it and `continue` skips replacement. A
failure to write the diagnostic propagates rather than being treated as an
unusable input. The command prints the last usable report and exits 2 if any
update was rejected, or 0 if all files were usable. With no updates, it reports
the baseline as active. A write failure exits 1 and does not retry a partial
report.

The [snapshot helper](report/snapshot.vro) borrows the document to prepare the
entire report before replacement. It retains only the selected value and totals,
so the caller does not keep old document buffers live.

## Traverse the original values

The [traversal CLI](cli/main.vro) validates the whole file under the same limit,
then writes each value in input order followed by LF.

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

## Reuse a policy across batches

```sh
cargo run --locked -- test --project examples/text-records/vero.toml
```

The [batch test](tests/batches/main.vro) feeds validated documents to
[`summarize_borrowed`](report/lib.vro). It leaves both the document and the
[plan](policy/lib.vro) with the caller. Each row's value must be a nonempty ASCII
unsigned decimal that fits `u64`. A number error gives a zero-based byte offset
within the value (or `.Empty`); a summary failure gives the one-based row number
and the count and sum before that row.

Rules run in configuration order. `Minimum` takes an inclusive threshold,
`Budget` spends a slot when reached, and `EveryNth` counts only invocations that
reach that step. A rejection skips all later steps. When a kept value would
overflow the sum, the count is not committed, but the policy keeps the slot it
spent. The test checks that no later row was visited, that an interleaved audit
plan is unaffected, and that invalid reconfiguration preserves the current plan.
The separate [output test](tests/output/main.vro) uses a `Write`-only sink. It
checks exact output, partial refusal in either stage, and reuse of the summary
with a fresh sink while the document and policy remain available.

## Retry only the unsent suffix

The [delivery test](tests/delivery/main.vro) uses the same formatter to encode
once into an owned byte buffer. It reserves room for the largest report before
pairing the result with the actual writer. `std.io.write_all_progress` then
tracks the accepted prefix, including bytes accepted on the failing offer.

The test retries at the saved offset after a refusal at byte 11 and does not
call the writer again when refusal follows full acceptance at byte 17. The
original error survives in both cases. Short success advances the cursor;
zero success on a nonempty offer stops. Acceptance lets the caller take the
writer back; it does not flush or establish delivery to the underlying sink.

The test then calls `flush` explicitly on the extracted buffered writer. A
separate downstream port first refuses after eight bytes; a second `flush`
starts at byte 8 without a new report write. If all 17 bytes reached that port
before it refused, a retry makes no downstream call. A stalled drain resumes
from its saved offset; a sticky failure instead returns the original error
with no new downstream attempt. Dropping before the first flush or after
a partial drain leaves downstream unchanged and discards the pending bytes.
These are in-memory controls, not a guarantee that other writers permit retry
or that `flush` makes bytes durable.
