# Vero examples

Try a language feature in a [single file](#single-file-programs), or follow
one of these packages from input to output:

- [Ledger](ledger/README.md) is a compact starter package. Parse a posting,
  update a balance with checked arithmetic, and test what happens on overflow.
- [Logscope](logscope/README.md) is a multi-module CLI. Query log files
  concurrently, aggregate borrowed records by service, and stream an aligned
  table or JSON report. Sample logs are included.
- [Shelf](shelf/README.md) serves a book catalog over loopback TCP. It
  handles overlapping requests and streams up to five matches as JSON.

## Single-file programs

After [installing Vero](../README.md#install-and-run), run these commands
from the repository root:

```sh
vero check examples/hello.vro
vero fmt --check examples/hello.vro
vero run examples/hello.vro
```

Replace `hello.vro` with any file below. No input files or arguments are needed.

| Program | What to look for | Output, one line per value |
| --- | --- | --- |
| [hello.vro](hello.vro) | Validate UTF-8, return a view into the original bytes, and supply a fallback with `??`. | `Vero` |
| [views.vro](views.vro) | Split a name without copying it. The compiler infers which input backs the result. | `Ada`, `Grace` |
| [readings.vro](readings.vro) | Use `?` for both `int.parse` and `try_add`. Skip the line on a bad field or an overflowing sum. | `42`, `Invalid reading` |
| [jobs.vro](jobs.vro) | Consume a queue of jobs with `take` and unpack each owned payload with `match`. | `build`, `test` |

In `readings.vro`, try replacing `8,missing,6` with `9223372036854775807,1`
on a 64-bit host. Both fields fit in `int`, but their sum does not. The same
`catch` prints `Invalid reading` instead of trapping.

For the rules behind the examples, see [ownership and borrowing](../docs/spec/02-ownership-and-borrowing.md)
and [control flow and errors](../docs/spec/04-control-and-errors.md).
