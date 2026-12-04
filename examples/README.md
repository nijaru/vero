# Runnable examples

These sources target the **V1 prototype compiler** (paused during V2 design
finalization; see the [V2 language specification](../docs/spec/README.md)). They use owning parameters and
explicit reference types and ordinary Copy-or-transfer matching. The
[language reference](../docs/language.md) owns the remaining migration gaps;
these programs target current APIs, not still-unimplemented design facilities.

## Start small

Each program is standalone. From the repository root:

```sh
cargo run --locked -- check examples/basics/hello.vro
cargo run --locked -- run examples/basics/hello.vro
cargo run --locked -- fmt examples/basics/hello.vro --check
```

Native execution needs the [build toolchain](../README.md#install-and-run).
After hello, follow the [ownership walkthrough](../docs/learn.md) or replace
`hello.vro` in the commands above with one of these examples.

| Program | What to follow | Expected output lines |
|---|---|---|
| [hello.vro](basics/hello.vro) | Printing, output errors and successful process exit | `Hello, Vero!` |
| [functions.vro](basics/functions.vro) | Function arguments/results, `var`, arithmetic and `while` | `42`, `0`, `1`, `2` |
| [collections.vro](basics/collections.vro) | A typed list, indexed reads, shared borrowing and ownership transfer | `30`, `2`, `60`, `3` |
| [borrowing.vro](basics/borrowing.vro) | A borrowed record with inferred helper origins; consuming metadata does not copy the bytes | `AB`, `AB` |
| [errors.vro](basics/errors.vro) | A domain error, `Result`, propagation with `?` and explicit handling | `11`, `division by zero` |

Every output line ends with LF. The sample runs exit zero with no stderr.
Output failures propagate `IoError`. The collection examples use hosted List
growth unless allocation refusal is part of the workload.

## Generics, callbacks and algorithms

| Program | What to follow | Expected output lines |
|---|---|---|
| [generics.vro](basics/generics.vro) | One borrowed-record API for different types; select a type without repeating origin arguments | `42`, `65` |
| [conditional_measure.vro](basics/conditional_measure.vro) | Wrap a reading with metadata; the wrapper implements `Measure` only when the reading does | `9`, `9`, `5`, `5` |
| [callbacks.vro](basics/callbacks.vro) | A specialized generic function value, an indirect helper call and an owning list factory | `42` |
| [borrowed_callbacks.vro](basics/borrowed_callbacks.vro) | One comparator reused for borrowed rows with independent backing-data scopes | `1`, `0` |
| [find_row.vro](basics/find_row.vro) | Generic search with a borrowing closure, function pointer, or named callable; reuse the query backing while keeping the selected row | `B7`, `A2`, `B7`, then `ABCBQ` without a trailing newline |
| [search.vro](basics/search.vro) | Generic shared-slice lower-bound search with native int indexes and a borrowed comparator | `0`, `0`, `2`, `3`, `4`, `0`, `-1` |
| [sort.vro](basics/sort.vro) | Stable sort of affine rows; retry after a comparison refuses, then search the sorted result | `4`, `0`, `2`, `11`, `12`, `30`, `40` |

The borrowed comparator works across independent backing scopes without a
closure environment. The [search module](basics/search_algorithm.vro) also
serves the [native fixture](../tests/fixtures/shared_search/main.vro) with
affine rows; search needs neither element Copy nor a sized key. Sort refuses
after one exchange, then retries the retained permutation. Its last four
lines show actual token cleanup in stable sorted order. It uses a function
pointer with a concrete error type. The generic sorting helper preserves that
type; it does not require a capturing callback.

The [line cursor](basics/line_cursor.vro) reads one file and prints the start
offset and byte length of each line as `offset:length`. Its closure owns a
writable cursor and keeps a view of the file. It reports empty lines and an
unterminated final line; a trailing newline does not add another line. The
[range writer](basics/line_ranges.vro) is a separate module. It writes to any
supported `Write` sink and returns that sink's error type unchanged.

```sh
printf 'one\n\ntwo' > lines.txt
vero run examples/basics/line_cursor.vro -- lines.txt
```

The output is `0:3`, `4:0`, and `5:3`, one entry per line.

The [indentation cursor](basics/indentation.vro) passes a writable callback to
one generic helper twice: first to read up to two leading spaces, then to
count the rest. For a line starting with five spaces it prints `2` and `3`.

The [manual debug formatter](basics/debug_row.vro) borrows a row with an owned
byte buffer and reports its code and payload length. It writes through a
`Write` sink and returns its error unchanged. The stdout caller prints
`Row { code: 13, bytes: 1 }` followed by a newline. The
[summary helper](basics/debug_summary.vro) uses a `Debug` bound to put brackets
around different types. It writes `[ level=13 ]`, `[ revision=7 ]`, `[ 42 ]`,
and `[ true ]` on separate lines; the last two use standard implementations.
The [generic list formatter](basics/debug_list.vro) implements `Debug` for a
report with `T: Debug`. It borrows the elements in order and prints `[7, 8]`
followed by a newline.
The [raw-byte formatter](basics/debug_bytes.vro) renders invalid UTF-8 as
`b"A\xff\"\\\x0a"`. It then appends a byte to the original buffer and prints
`6`: the adapter borrows the buffer only through its last use.
The [derived formatter](basics/derived_debug.vro) prints
`Report { reading: Reading { code: 42, ready: true }, total: -7 }` without
handwritten formatting for either record. The [typed error example](basics/derived_error.vro)
recovers from a rejected byte with `catch` and prints `DigitError.Empty` or
`DigitError.Invalid(65)` through the enum's derived formatter. The
[named diagnostic example](basics/derived_diagnostic.vro) reports the row and
both widths without a handwritten formatter.

## Fixed-buffer decoding

[fixed-page/main.vro](fixed-page/main.vro) decodes a caller-owned six-byte array
without heap storage or host I/O. The [header module](fixed-page/header.vro)
returns the big-endian length, and the decoder returns a view of the payload
and a padding count. The driver checks failure priority and reuses the page
after the previous payload's last use. It also searches a fixed-width image
with a generic shared predicate. The example borrows the selector byte in a
closure; the same traversal also accepts a public nominal callable or a function
pointer. A match stops before a later bad page. An invalid or incomplete page
reports its offset. A predicate can also refuse a valid page; the caller can
retry from that page rather than scanning the prefix again.

```sh
cargo run --locked -- run examples/fixed-page/main.vro
```

The driver exits zero with no output. It demonstrates the fixed-buffer decoder
and a reusable traversal with a capturing predicate. The
[Clean-Slate fixed-page specimen](../docs/specimens/fixed-page/README.md)
focuses on view dependencies, validation, and the caller’s ability to reuse
its page after the view ends.

```sh
cargo run --locked -- run examples/fixed-page/diagnostic.vro
```

The [diagnostic](fixed-page/diagnostic.vro) saves the bad tag before repairing
the page, then renders `invalid page at 0x0c: expected 0x50, found 0x0a`.
The same `Display` can build owned text with `TextBuilder` or write through
a `TextSink` adapter for stdout. `fmt.hex` itself uses fixed scratch storage
and adds neither a prefix nor a newline.

```sh
cargo run --locked -- run examples/fixed-page/aligned_tags.vro
```

The [aligned tag report](fixed-page/aligned_tags.vro) prints `0x0a` and
`0x0a (fixed)` in a 12-byte field. It renders each candidate once into a
fixed array. An oversized or non-ASCII candidate is rejected before its field
reaches stdout; an earlier successful line remains written.

## Borrowed resources and owned recovery

Start with [resources/release.vro](resources/release.vro) for the selected
explicit-release pattern. A generic [`Lease`](resources/explicit_pool.vro)
returns the actual item through its consuming `release()` method. The pool is
available for another checkout immediately; it still retains the loan of the
original backing until the pool itself is disposed of.

```sh
cargo run --locked -- run examples/resources/release.vro
```

It exits zero without printing.

[resources/main.vro](resources/main.vro) uses the same pool with a
[bounded append request](resources/buffer.vro):

```sh
cargo run --locked -- check examples/resources/main.vro
cargo run --locked -- run examples/resources/main.vro
```

It prints `refused`, `AB`, `ABC`, `ABCD`, `ABCD` on separate lines and exits zero.
A refused request returns the actual lease; retry appends AB without checking out a
replacement. Explicit `release()` returns it to the pool, so the next checkout
appends C to the same buffer. Consuming `detach()` leaves the pool empty and
returns the borrowed descriptor beyond the pool's metadata scope. Appending D
uses that descriptor; the final line comes from the original backing owner after
all retainers end.

The deliberate first refusal is a request-size limit, not an allocator failure.
Both kinds return the same lease and leave its buffer unchanged: the helper checks
the limit first, then reserves the whole addition before copying. Unexpected
refusals exit with a nonzero status. Printing failures propagate `IoError` and may
follow partial output. Pool reuse does not release its borrow of the backing buffer.
The resource tests build these actual sources, exercise imported helper forwarding
and repeated invocation, and reject moved leases, readonly mutation, detachment
with a live getter, and reuse while a refused owner or pool still retains borrowing.

This is a finite resource protocol. It does not qualify mutable iteration, general
lending, fallible List growth, or the design-only pipeline.

### Explicit release from a collection

[resources/explicit_list.vro](resources/explicit_list.vro) pops a lease from a
`List` and releases it before the list is empty. Its pool can lend again while
another pool's lease remains in the list. The [pool module](resources/explicit_pool.vro)
exports a generic `release_all` helper. It consumes a list in insertion order
with an owning `for` loop. The example uses it to drain both a second batch
and a batch of borrowed payloads. The borrowed batch handles
`try_push` refusals explicitly, then checks out two exclusive payloads after
a successful drain and writes through both. The example exits zero without
printing.

```sh
cargo run --locked -- run examples/resources/explicit_list.vro
```

### Checked-out buffers in a collection

[resources/leases.vro](resources/leases.vro) moves two Bytes owners into separate
pools, collects their leases in a `List[pool.Lease[Bytes]]`, and forwards the list
through a helper:

```sh
cargo run --locked -- check examples/resources/leases.vro
cargo run --locked -- run examples/resources/leases.vro
```

It prints `A`, `A`, `B` on separate lines and exits zero. The first line reads
through a short getter. An explicit drain returns each buffer to its pool,
even if printing fails. The last two lines check those buffers out again.
On allocation refusal the example exits with status 5. If the second
`try_push` fails, it releases the returned lease, then checks out that buffer
again while the first lease is still in the list. A live getter prevents
consuming the collection.

These pools own their buffers. For pools that borrow buffers stored elsewhere,
use the next example.

### Leases of exclusive borrowed buffers

[resources/borrowed_leases.vro](resources/borrowed_leases.vro) keeps both Bytes
owners outside their pools. Its `forward[T](value: T) -> T` helper takes the whole
list as one opaque owner before `release_all` drains it. A helper that takes
`List[T]` instead could change the collection, even if its elements are opaque.

```sh
cargo run --locked -- check examples/resources/borrowed_leases.vro
cargo run --locked -- run examples/resources/borrowed_leases.vro
```

It prints `A`, `A`, `B`, `AC`, `BD` on separate lines and exits zero. Each
`try_push` installs that lease or returns it on allocation refusal. The caller
releases the returned lease before exiting with status 5. On second refusal,
it checks out the second pool again while the first lease is still in the
list, then releases both. After a successful drain, both pools can check out
again. The pools still hold the backing loans: the original buffers can grow
only after the pools end. A live getter prevents consuming the collection.

### Leases of shared buffer views

[resources/views.vro](resources/views.vro) keeps two buffers outside their pools.
Each pool holds a shared ByteView; a `List[pool.Lease[ByteView]]` forwards their
leases through an ordinary helper:

```sh
cargo run --locked -- check examples/resources/views.vro
cargo run --locked -- run examples/resources/views.vro
```

It prints `A`, `A`, `B`, `A`, `AC`, `BD` on separate lines and exits zero.
The explicit drain returns the actual views to their pools for another checkout.
Copying a ByteView through `deref forwarded[0].get()` copies only the shared descriptor,
not a lease or buffer. That copy remains valid after both the collection and pools
end. Only after its last use can the original buffers grow.

Shared borrowing is not a promise of independent storage: a retained pool, copied
view, or observing payload destructor still protects its backing data. Legacy
fixtures separately check observing payload hooks that run once when the pools end.
Unlike Exclusive descriptors in the preceding example, a copied shared view may
remain usable after its carriers end.

### Borrowed writers in a collection

[resources/batch.vro](resources/batch.vro) stores two
[Line writers](resources/line.vro) in an ordinary concrete List and forwards it
through concrete helpers:

```sh
cargo run --locked -- check examples/resources/batch.vro
cargo run --locked -- run examples/resources/batch.vro
```

It prints `A`, `A`, `B`, `A`, `C` on separate lines. Each writer borrows
its actual backing Bytes and pre-reserves room for its final LF in `Line.new`,
keeping explicit `finish` and Drop allocation-free while sharing an idempotent
newline operation: the first writer is already finished, and collection cleanup
finishes the second. Both original buffers are available after the collection ends.
`lines[0].get()` reads through a short getter. Shared access to the List still
cannot call `finish`; indexing no longer imposes a separate read-only-element rule.

This qualifies terminal borrowing hooks with borrow-free Exclusive referents,
not every resource type. The shared-view example also permits Shared-only borrowing
inside those referents. Nested descriptor lists can also forward through concrete
helpers. The exclusive borrowed-buffer example qualifies its concrete pool
publication route, not unknown owned referent contents. Mutable iteration, allocator recovery, and fallible
completion remain outside this example. The tests also compose this Line with an outer counting
guard: both hooks run, each newline
is written once, and both original buffers become reusable. Other cases exercise
post-hook variant swaps, nested lists, whole opaque owners, retained independent
views, and temporary-backed cleanup.

## Summarize a log by level

[`log-summary`](log-summary/app/main.vro) counts log records by level in order of
first occurrence. Each line starts with a nonempty uppercase ASCII level and one
space; the remaining bytes may be empty. The final line need not end in LF.

```sh
printf 'INFO connected\nWARN slow request\nINFO disconnected\n' |
  vero run --project examples/log-summary/vero.toml -- -
```

This prints `INFO` then `WARN`, with counts 2 and 1 separated from the levels by tabs.
Pass a file path instead of `-` to read a file. The input limit is 1 MiB. Malformed
records report a one-based line number on stderr and exit 2 without a partial report.
The parser loops over `std.bytes.lines(input)`. Each line and the map's keys
borrow from the input; neither splitting nor grouping copies the keys.

### Combine several log files

```sh
work=$(mktemp -d)
printf 'WARN slow\nINFO connected\n' > "$work/first.log"
printf 'INFO sent\nERROR closed\nWARN retry\n' > "$work/second.log"
vero run examples/log-summary/batch -- "$work/first.log" "$work/second.log"
rm -r -- "$work"
```

The [batch CLI](log-summary/batch/main.vro) prints `WARN`, `INFO`, and `ERROR`
with counts 2, 2, and 1. The 1 MiB limit applies per file. The CLI releases
one file before it reads the next, keeping only the names and counts of up
to 256 distinct levels. Each new level is copied once; later occurrences
update its count without copying the key. The single-input CLI above still
uses a borrowed map and does not copy level names.

### Skip a rejected log file

By default, the batch CLI diagnoses the first rejected file and writes no
report. Pass `--skip-rejected` before the file names to diagnose malformed or
unmergeable files, continue with later files, and report only accepted ones.
The exit status is 2 if any file was rejected. Read and write errors still
stop the command rather than being treated as bad log data.

A rejected file contributes no counts or names, even if the distinct-level
limit is hit after processing some levels. The
[accumulator](log-summary/batches/lib.vro) validates the file, prepares the
new counts in a fixed-size array, and copies only new keys into a staging
list. It reserves space for all staged keys before changing any totals.
Commit then moves those keys in without further allocation. This does not
roll back input reads, diagnostics, or temporary allocation attempts.
The [project test](log-summary/tests/main.vro) checks that a later file can
use a slot that an earlier rejected file tried to claim.

## Count CSV rows by column

The [CSV report](csv-report/app/main.vro) reads a CSV with a header and counts
rows by the value of a named column. Groups appear in first-seen order; quoting
a value does not create a separate group. The [reader](csv-report/csv/field.vro)
borrows field bodies from the input and handles LF, CRLF, quoted newlines, and
doubled quotes. Input is treated as bytes, with no encoding conversion.

```sh
vero test --project examples/csv-report/csv/vero.toml
vero test --project examples/csv-report/summary/vero.toml
vero test --project examples/csv-report/vero.toml
vero build --project examples/csv-report/vero.toml -o target/csv-report
target/csv-report examples/csv-report/sample.csv team
```

Use `-` as the input path to read from a pipe, for example
`cat sales.csv | target/csv-report - team`. The same 1 MiB limit applies.

Pass a third argument to sum an integer column instead of counting rows:
`csv-report sales.csv team amount`. The same reader and grouping code serve
both reports. The sum uses signed decimal `int` values and diagnoses invalid
numbers or overflow without emitting a partial report.

The CLI reads at most 1 MiB. The [summary library](csv-report/summary/report.vro)
takes a byte view and column names, does no file or console I/O, and returns
either the totals or a typed `ReportError`. Its [consumer tests](csv-report/tests/summary/main.test.vro)
exercise counts, sums, structured errors, and a key that outlives the map.
The keys borrow the CSV input, so the caller cannot change that buffer while
a returned key is still in use. Inside the summary library, reading a complete
row and applying it to the totals are separate steps. A bad number leaves
only the earlier totals; a syntax error can stop partway through a row.
The public `summarize` call returns neither partial totals nor a retry cursor.

The [ByteMap library](byte-map/map.vro) stores the totals in insertion order.
It uses a fixed hash with linear probing; it is not hardened against
adversarial keys. The CLI validates all rows before printing. A CSV or column
error leaves stdout empty, writes a diagnostic to stderr, and exits with
status 2 if the diagnostic write succeeds. The per-row formatter works with
`std.io.Write` sinks. A sink may refuse after part of a row has been written;
the [output test](csv-report/tests/output/main.test.vro) continues from the
following group on a different sink, not by replaying the rejected row.

### Reuse the byte-key map

`ByteMap[origin keys, V]` is a local library with borrowed lookup, mutable lookup,
and fallible insertion for arbitrary owned values `V`. Replacement returns
the old value; allocation refusal returns the uninserted value.
`try_get_or_insert(key, default)` lends the value for an in-place update. It
acquires the default eagerly, drops it on a hit, and returns it on allocation
refusal. Use `entry(key)` when constructing the default only on a miss matters:
match `.Occupied(value)` to use the existing value or `.Vacant(slot)` to prepare
and insert an owned value without repeating the lookup. The entry keeps an
exclusive map loan until used or discarded. See the [cache test](byte-map/map.test.vro).

Use `for (key, value) in map.items()` to visit entries in insertion order without
copying the stored values. Updating an entry does not change its position.
A value reference borrows the map; a key view can outlive the map but still
borrows the original bytes. This example does not provide deletion or a
standard-library hashing interface.

```sh
vero test --project examples/byte-map/vero.toml
```

## Room reservations

The [reservations project](reservations/vero.toml) models a room's hourly
bookings for one day. It uses a local [schedule library](reservations/schedule/day.vro)
with private, fixed-size storage and typed refusals. Intervals are half-open:
09:00–12:00 overlaps 11:00–13:00, but not 12:00–13:00. An invalid or overlapping
request leaves the existing bookings unchanged.

From the repository root, with the [native toolchain](../README.md#install-and-run):

```sh
cargo run --locked -- test --project examples/reservations/vero.toml
cargo run --locked -- build --project examples/reservations/vero.toml -o target/reservations
./target/reservations
```

```text
09:00-12:00 reserved
11:00-13:00 overlaps
12:00-13:00 reserved
```

The [public API test](reservations/tests/main.vro) checks invalid hours, both
ends of the day, and that a refused overlap doesn't book the free part of the
request. The library's private mask calculation lives in a
[separate file](reservations/schedule/hours.vro) in the same module; extracting
it needs no import or manifest change.

## Inspect a grayscale image

The [PGM inspector](pgm-inspect/README.md) reads a binary image and reports its
dimensions, brightness range, highlight count, and most frequent pixel value.
A separate raster library validates the header and iterates over a shared
view of its histogram. The [stdin entries](pgm-inspect/README.md#read-p5-in-chunks)
use one refill buffer for either an exact image or a series that compares
successive captures.

## Find a shortest route

The [route query](route-query/README.md) reads a small directed network and
returns a shortest path between two stops. The search borrows the network,
but the returned path owns its node IDs. A caller can keep that path across
another query or even replace the network without changing the saved result.

## Find a job by a borrowed key

The [job queue](job-queue/README.md) loads owned jobs, then sorts and searches
by title or team. A shared view keeps the chosen key projection so lookup
uses the same order without copying keys or taking a second comparator.
It can return one job or the entire equal-key range; neither result keeps
its query buffer borrowed.

## UTF-8 records and numeric report

The [text records project](text-records/README.md) validates a bounded UTF-8
file and lends rows to a traversal CLI and a numeric report. The report counts
and sums values at or above a threshold and writes exact totals through `Write`.
Its tests reuse policies across batches and preserve the writer's actual
refusal. This project has its own grammar, separate from the byte-oriented
index below.

## Records parser and queries

The `list` module reads a bounded file and prints the count and borrowed keys.
The `lookup` module prints the value for a key. Both use a local `parser` project
(owned input and offsets) and the sibling `report` module (parse errors). The
application's `vero.toml` declares the parser dependency, and `import parser`
uses its public interface. `Index.entries()` lets listing and lookup walk
records in input order without copying the keys or values. An entry borrows the
index, not the cursor, so it can survive an early break. `parser/api.vro`
re-exports selected declarations without exposing the internal module path.
The key helper is private to `index`, even though it lives in a separate file. Check the library alone with
`vero check examples/records/parser`. From `examples/records`,
`vero check` checks the default `list` entry and `vero run -- input.txt` runs it.
`vero test` runs the parser's integration test through its public API. Run
`vero test --project examples/records/parser/vero.toml` from the repository root
to also exercise the parser's private key helper in a separate test build.

```sh
cargo run --locked -- check examples/records/list
cargo run --locked -- build examples/records/list -o target/records
target/records examples/records/input.txt
cargo run --locked -- run examples/records/list -- examples/records/input.txt
cargo run --locked -- run examples/records/lookup -- examples/records/input.txt mode
```

The query prints cpu followed by LF. Lookup compares exact case-sensitive bytes and
returns the first matching record on duplicate keys. A found empty value prints LF
and exits zero. A missing key prints nothing and exits 3.

## Input and results

Each record is key=value terminated by LF. Keys contain nonempty ASCII letters,
digits, or underscores; values contain printable ASCII and may be empty or contain
additional equals signs. Empty input is valid; blank records and CRLF are not.
Input is at most 1 MiB. Argument indexes/read limits, lengths, and offsets use
native int; print_int prints them without conversion to i64.

main.vro prints count and one key per line, then exits zero. Both commands report
malformed input with reason and zero-based byte offset, then exit 2:

- invalid key/value byte or empty key: invalid byte at OFFSET;
- LF without an equals sign: missing equals at RECORD_START;
- unfinished final record: missing newline at INPUT_LENGTH.

If growing the row index is refused, the parser returns `ParseError.Allocation`
and both commands print `cannot allocate record index` and exit 2.

Argument, file, and output failures propagate IoError; entry reporting names its
variant on stderr and exits 1. Output success includes flushing, not atomicity;
retrying a failed print from the beginning may duplicate previously emitted bytes.

## Follow the ownership through the program

1. `read_file` returns owned Bytes; `rows.parse` receives that owner.
2. A successful Index retains the input and offsets. Inspectors borrow it rather
   than duplicate the file buffer.
3. `entry` and `find` return descriptors into retained input. The query's search
   key is an input to comparison, not an owner retained by the result.
4. `into_bytes` transfers the retained input back out. Views must stop being used
   before recovery, editing, and re-parsing can occur.
5. Typed parse failures and IoError propagate or report as described above; success
   output is not a guarantee that an error path emitted nothing.

For the basic acquisition rules, start with the [ownership walkthrough](../docs/learn.md)
and [current reference](../docs/language.md#types-and-access). The runnable examples
and their tests retain the exact output/error contract; this walkthrough adds no
new API or capability claim.

## Index access and ownership

Index keeps private input/offset storage. count returns the record count; entry(row)
returns borrowed key/value views and traps on an invalid row. `find(key)` returns
`Some(entry)` or `None` and borrows from the index, not the search key. The lookup
command's `find_value` helper uses `?` to forward absence while projecting the
value. The command itself decides how to report a missing key.
`into_bytes` consumes the index and recovers its input; callers may edit and reparse
only after dependent views cease to be used.

`Entry[T]` and its generic construction preserve both values' borrowed dependencies.
`tests/semantics/records.rs` composes stored entries,
lookup with a temporary key, input recovery, and re-parsing. It compares independent
grammar/lookup expectations and distinguishes current staging friction from genuine
lifetime/ownership failures. New [design witnesses](../docs/design-witnesses.md) extend
qualification requirements but do not claim those new semantics already execute.
