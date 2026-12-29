# Vero examples

Try a language feature in a [single file](#single-file-programs), or follow
one of these packages from input to output:

- [Frequency](frequency/README.md) counts words from `stdin` in order of
  first appearance. It borrows complete words from a fixed input buffer,
  grows a pending buffer for split words and stores each new key once.
- [Interpreter](interpreter/README.md) evaluates expressions, saves names
  across lines and captures values in nested functions. Run a file or
  recover from a bad definition in the interactive session.
- [Ledger](ledger/README.md) is a compact starter package. Parse a posting,
  update a balance with checked arithmetic, and test what happens on overflow.
- [Logscope](logscope/README.md) is a multi-module CLI. Query log files
  concurrently, aggregate borrowed records by service, and stream an aligned
  table or JSON report. Sample logs are included.

## Single-file programs

After [installing Vero](../README.md#quick-start), run these commands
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
| [readings.vro](readings.vro) | Use `catch` and `fail` to distinguish parse and addition errors. Skip the line on a bad field or an overflowing sum. | `42`, `Invalid reading` |
| [jobs.vro](jobs.vro) | Consume a queue of jobs with `take` and unpack each owned payload with `match`. | `build`, `test` |

## Try one edit

Change a copy of a file, predict the output and run it again.

- **hello:** Replace `b"Vero"` with `b""`. The bytes are valid UTF-8, but
  `heading` returns `None`, so the caller prints `Untitled`.
- **views:** Add `"Prince"` to the array. With no space to split on,
  `first_name` returns the entire input. Both paths borrow the original text.
- **readings:** Replace `8,missing,6` with `9223372036854775807,1` on a
  64-bit host. Both fields fit in `int`, but their sum does not. The same
  `catch` prints `Invalid reading` instead of trapping.
- **jobs:** Move `.Stop` before the test job. Only `build` prints.
  The traversal took ownership of the queue, so leaving it also drops the
  unvisited jobs.

For the rules behind the examples, see [ownership and borrowing](../docs/spec/02-ownership-and-borrowing.md)
and [control flow and errors](../docs/spec/04-control-and-errors.md). For
lower-level contract witnesses covering SIMD, GPU readback, arenas, channels,
and C FFI, see [tests/specimens](../tests/specimens/README.md).
