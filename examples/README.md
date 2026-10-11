# Owned record parser

`records/main.kero` imports `records/rows.kero`, reads a bounded file, transfers
the input into a parser, retains owned bytes and record offsets, then prints
the count and borrowed key slices. This is the CPU qualification workload.

```sh
cargo run --locked -- check examples/records/main.kero
cargo run --locked -- build examples/records/main.kero -o target/records
target/records examples/records/input.txt
cargo run --locked -- run examples/records/main.kero -- examples/records/input.txt
```

## Input and results

Each record is `key=value` terminated by LF. Keys are nonempty ASCII letters,
digits, or underscores. Values contain printable ASCII and may be empty or
contain additional `=` bytes. Empty input is valid; blank records and CRLF are
not. Input is at most 1 MiB. `argument` takes a U64 index; `read_file` takes a
U64 byte limit. The example prints U64 lengths and offsets directly with
`print_u64`, without converting to I64.

Success prints the record count followed by one key per line, and exits 0.
Malformed input prints a reason and zero-based byte offset, then exits 2:

- invalid key/value byte or an empty key: `invalid byte at OFFSET`;
- LF without an equals sign: `missing equals at RECORD_START`;
- unfinished final record: `missing newline at INPUT_LENGTH`.

Argument/file/output failures propagate `IoError`; the entry runtime reports
the variant to stderr and exits 1. `Index` holds `Bytes` and `List[Row]`;
reporting derives views from that live owner.
