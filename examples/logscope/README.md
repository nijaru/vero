# Logscope: query service logs

Logscope combines request logs from several hosts. Use `summary` to spot a
service with slow requests or server errors, `filter` to read its original
log lines, and `json` to pass the same statistics to another program.

After [installing Vero](../../README.md#quick-start), run these commands
from `examples/logscope` with the included [east](east.log) and [west](west.log)
logs:

```sh
vero run -- summary east.log west.log
vero run -- filter api east.log west.log
vero run -- json east.log west.log
```

The summary sorts services by name:

```text
SERVICE  REQUESTS  5XX     MEAN_MS      MAX_MS     PEAK_AT_MS
api             2    1        7.75       12.25  1700000000010
web             2    0        9.25       11.00  1700000000030
```

`5XX` counts HTTP statuses 500 through 599 regardless of log level. The mean
weights each request equally. `PEAK_AT_MS` identifies the first request with
the maximum latency, breaking ties by file argument order, then line order.
The JSON array uses the same order and keeps the unrounded numbers.

Filtering for `api` shows the failure and the retry, one from each file:

```text
1700000000010 ERROR api 503 12.25 upstream unavailable
1700000000020 INFO api 200 3.25 retry succeeded
```

## Input and failures

Each UTF-8 line has six fields: `timestamp_ms LEVEL service status latency_ms message`.
Use single spaces between fields. The message can contain spaces but cannot be
blank. Timestamps are nonnegative integers. Levels are `DEBUG`, `INFO`, `WARN`
or `ERROR`. Service names are case-sensitive and use ASCII letters, digits,
`-`, `_` or `.`. Status codes are three digits from 100 to 599. Latency is a
finite, nonnegative decimal in milliseconds.

Every command validates every line, even for services excluded by `filter`.
A bad input leaves stdout empty and exits with status 1. For example, replacing
`12.25` with `NaN` in `east.log` gives `"east.log":2: Latency(Invalid)` on
stderr. A filter with no matches succeeds with empty output. Matching lines
keep their original spelling and end with LF, even for CRLF input or a last
line without a terminator.

## Follow a request through the package

- [main](src/main/main.vro) returns `CliError` on failure. Its `Debug`
  implementation formats the path, line number and cause for stderr.
  The caller labels argument and output errors explicitly. A failed write
  reports `output: Write` whether JSON filled the buffer or the final flush
  failed.
  The command reads files in pairs. A scoped task scans the
  second file while the caller scans the first. Each scan uses
  `file.lines(crlf: true)` and reuses its input buffer. There is no preset
  file or line limit. Summary and JSON memory depend on the longest lines
  and distinct services, not the number of requests. A filter scan returns
  one text buffer, not a list. The caller reserves a slot only for a
  nonempty result and moves it into the batch. Nothing is printed until
  the last file passes validation.
- [record](src/record/lib.vro) splits each line into views. `LogRecord.parse`
  returns `(LogRecord from value line) ! ParseError`. The service, level and
  message borrow the input. Errors can outlive a refill. Numeric failures
  are tagged at the field that failed.
- [index](src/index/lib.vro) looks up each service by its borrowed name
  and copies the name only on first use. `Summary.add` keeps counts, the
  latency sum and the first peak, not individual requests. Merging files
  in argument order keeps the first peak even when another file finishes
  sooner. If a new name or map slot cannot be allocated, `add` returns
  `IndexError.Storage` without changing the summary. In contrast, `merge`
  consumes both inputs and `(take summary).report()?` consumes the summary
  even on failure. On success the report owns a sorted `List[ServiceRow]`
  with the original service names.
- [output](src/output/lib.vro) borrows `report: [ServiceRow]` for either format.
  Pass the whole list or a slice for a preview. The table folds over just
  those rows to size the service column, then streams aligned cells
  to a buffered writer without building a string per row. `write_json`
  borrows a JSON writer and emits one array, even inside a larger document.
  `json.Writer` borrows its sink. The caller finishes the document, then
  flushes the sink. `into_inner` belongs to `buffer.Writer`, which owns
  its underlying writer.

[vero.toml](vero.toml) selects `src/main` as the entry point. Inspect `src`
to see the reusable API exported by [the package facade](src/lib.vro):

```sh
vero check --all
vero test --list
vero test
vero fmt --check
vero inspect --api src
vero build
build/bin/logscope summary east.log west.log
```
