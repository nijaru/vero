# Owned record parser and queries

`records/main.vro` reads a bounded file, transfers the input into a parser,
then prints the count and borrowed keys. `records/query.vro` looks up a key
and prints its value. Both use `records/rows.vro`, which owns the input and
record offsets, and `records/report.vro`, which reports parse failures.
These are the CPU qualification workloads.

```sh
cargo run --locked -- check examples/records/main.vro
cargo run --locked -- build examples/records/main.vro -o target/records
target/records examples/records/input.txt
cargo run --locked -- run examples/records/main.vro -- examples/records/input.txt
cargo run --locked -- run examples/records/query.vro -- examples/records/input.txt mode
```

The query prints `cpu` followed by LF. It compares exact, case-sensitive key
bytes and returns the first matching record when a key appears more than once.
A found empty value prints only LF and exits 0; a missing key prints nothing
and exits 3.

## Input and results

Each record is `key=value` terminated by LF. Keys are nonempty ASCII letters,
digits, or underscores. Values contain printable ASCII and may be empty or
contain additional `=` bytes. Empty input is valid; blank records and CRLF are
not. Input is at most 1 MiB. `argument` takes a U64 index; `read_file` takes a
U64 byte limit. The example prints U64 lengths and offsets directly with
`print_u64`, without converting to I64.

`main.vro` prints the record count followed by one key per line, and exits 0.
Both commands report malformed input with a reason and zero-based byte offset,
then exit 2:

- invalid key/value byte or an empty key: `invalid byte at OFFSET`;
- LF without an equals sign: `missing equals at RECORD_START`;
- unfinished final record: `missing newline at INPUT_LENGTH`.

Argument/file/output failures propagate `IoError`; the entry runtime reports
the variant to stderr and exits 1. Both commands use the same malformed-input
diagnostics and exit status.

## Index access and ownership

`Index` has private storage so callers cannot invalidate its offsets. Its
public methods are:

- `count()`: number of records.
- `entry(row)`: an `Entry[ByteView]` containing borrowed key and value views;
  an out-of-range row traps.
- `find(key)`: `Lookup.Found(entry)` or `Lookup.Missing`. The result borrows
  from the index, not the search key, so the key can be discarded after lookup.
- `into_bytes()`: consume the index and recover the owned input. Callers may
  edit and re-parse it, but cannot consume the index while its views remain in use.

The generic `Entry[T]` and its construction helper preserve both values' borrowed
dependencies. `Lookup[T]` is a local result enum, not an added language builtin.
See `tests/records.rs` for a composed program that stores entries, queries with
a temporary key, recovers the input after the last view use, and re-parses it.
That suite also compares queries against an independent grammar/lookup reference
and distinguishes current staging friction from illegal ownership and lifetime
operations.
