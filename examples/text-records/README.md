# Load and traverse UTF-8 records

The [CLI](cli/main.vro) reads one file with a 1 MiB limit, validates the complete
input, then writes each value in input order followed by LF. It is the bounded
loading and traversal part of the [intended report](../../docs/specimens/numeric-report/application/README.md),
not the formatted report. The batch test below exercises the continuing policy.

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
It does not exercise exact report formatting or write retries.
