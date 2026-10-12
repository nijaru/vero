# Owned record parser and queries

These sources target the **current mode-based compiler**, not the unimplemented
[value/reference redesign](../docs/core-design.md). Their U64 APIs and parameter/match
modes are migration work, not intended permanent language contracts. Migrate the source
with its compiler/library slice; do not rewrite runnable examples to unsupported syntax.

records/main.vro reads a bounded file, transfers input to the parser, and prints the
count and borrowed keys. records/query.vro looks up a key and prints its value. Both
use records/rows.vro (owned input and offsets) and records/report.vro (parse failures).
They are the CPU qualification workload; [conformance](../docs/conformance.md) owns
which exact revisions/routes were run.

```sh
cargo run --locked -- check examples/records/main.vro
cargo run --locked -- build examples/records/main.vro -o target/records
target/records examples/records/input.txt
cargo run --locked -- run examples/records/main.vro -- examples/records/input.txt
cargo run --locked -- run examples/records/query.vro -- examples/records/input.txt mode
```

The query prints cpu followed by LF. Lookup compares exact case-sensitive bytes and
returns the first matching record on duplicate keys. A found empty value prints LF
and exits zero. A missing key prints nothing and exits 3.

## Input and results

Each record is key=value terminated by LF. Keys contain nonempty ASCII letters,
digits, or underscores; values contain printable ASCII and may be empty or contain
additional equals signs. Empty input is valid; blank records and CRLF are not.
Input is at most 1 MiB. Current argument indexes/read limits, lengths, and offsets
are U64; print_u64 prints them without conversion to I64.

main.vro prints count and one key per line, then exits zero. Both commands report
malformed input with reason and zero-based byte offset, then exit 2:

- invalid key/value byte or empty key: invalid byte at OFFSET;
- LF without an equals sign: missing equals at RECORD_START;
- unfinished final record: missing newline at INPUT_LENGTH.

Argument, file, and output failures propagate IoError; entry reporting names its
variant on stderr and exits 1. Output success includes flushing, not atomicity;
retrying a failed print from the beginning may duplicate previously emitted bytes.

## Index access and ownership

Index keeps private input/offset storage. count returns the record count; entry(row)
returns borrowed key/value views and traps on an invalid row. find(key) returns
Lookup.Found(entry) or Lookup.Missing and borrows from the index, not the search key.
into_bytes consumes the index and recovers its input; callers may edit/re-parse only
after dependent views cease to be used.

Entry[T] and its generic construction preserve both values' borrowed dependencies.
Lookup[T] is a local enum, not a builtin. tests/records.rs composes stored entries,
lookup with a temporary key, input recovery, and re-parsing. It compares independent
grammar/lookup expectations and distinguishes current staging friction from genuine
lifetime/ownership failures. New [design witnesses](../docs/design-witnesses.md) extend
qualification requirements but do not claim those new semantics already execute.
