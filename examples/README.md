# Vero examples

For a complete package, start with [Ledger](ledger/README.md). Its CLI,
public facade, model, and store live in separate modules. Follow a posting
from argument parsing to buffered output, then run the package tests.

## Single-file programs

After [installing Vero](../README.md#install-and-run), run these commands
from the repository root:

```sh
vero check examples/hello.vro
vero run examples/hello.vro
```

Replace `hello.vro` with any file below. No input files or arguments are needed.

| Program | What to look for | Output, one line per value |
| --- | --- | --- |
| [hello.vro](hello.vro) | Validate UTF-8, return a view into the original bytes, and supply a fallback with `??`. | `Vero` |
| [views.vro](views.vro) | Split a name without copying the text. The single input supplies the result’s backing storage. | `Ada`, `Grace` |
| [readings.vro](readings.vro) | Propagate a parse error with `?` and recover at the next line with `catch`. | `42`, `Invalid reading` |
| [jobs.vro](jobs.vro) | Consume a queue of jobs with `take` and unpack each owned payload with `match`. | `build`, `test` |

For the rules behind the examples, see [ownership and borrowing](../docs/spec/02-ownership-and-borrowing.md)
and [control flow and errors](../docs/spec/04-control-and-errors.md).
