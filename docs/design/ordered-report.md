# Search ahead, print in order

A slow first archive holds up the [sequential report](archive-report.md).
The operator wants later searches to overlap, but still wants one report
in argument order. The filter comes from the caller. A failed output
write must not leave a worker reading it after the command returns.

The important change isn't speed. **The parallel command may open an
archive whose row will never be printed.** Use it for independent,
stable inputs. Keep the sequential command for a stream of destructive
reads, or when a failed write must prevent even opening the next file.

## The command

```text
import std.process.{args, report}
import std.io.{stdout, Writer, append_line, close, IoError}
import std.result.after_close
import archives.ordered

fn run(mut out: Writer, paths: [Text], matches: shared fn(Str) -> Bool) -> Result[Unit, IoError] {
    ordered(paths, matches,
        |path, line| append_line(mut out, f"{path}: {line}"),
        |path, problem| report(problem, context: path))
}

fn main() {
    let prefix: Text = "WARN "
    var out = stdout()
    let written = run(mut out, args(), |line| line.starts_with(prefix))
    after_close(take written, close(take out))?
}
```

The user of `run` doesn't create workers, copy the prefix, assign
sequence numbers or tune a queue. The named helper does have to say
`shared fn`. A caller can substitute a local prefix read from settings;
it doesn't have to be static. The writer stays on the calling thread.

## What the helper imports

```text
fn ordered[E](paths: [Text], matches: shared fn(Str) -> Bool,
    mut emit: fn(Str, Str) -> Result[Unit, E], mut problem: fn(Str, Input) -> Unit)
    -> Result[Unit, E]
```

This is an archive library operation, not automatic parallelization of
`for`. Each worker opens its assigned path, uses [first](archive-report.md#the-library-edit)
with the caller's predicate and checks close. The provider passes the
same predicate into a sequential search per archive. Giving one search
permission to call it sequentially doesn't make the **other** searches
sequential. A failed open needs no close.

| Value | Who can use it, and until when? |
| --- | --- |
| Paths and filter | Workers may read them concurrently through the last admitted search. Keep the loans through return, including a failed write. The environment must support `Share`; the line argument lasts only for one call. |
| Search result | Move an owned `Text?` or `Input` failure to the caller. Both must support `Send`, including any nested close errors. A borrowed decoder buffer cannot cross this boundary. |
| `emit` and `problem` | Invoked serially on the caller, in path order. Each gets temporary reads, not ownership. Neither callback, its captures nor the output error `E` has to cross threads. |

`Input` is the [path helper's error](archive-report.md#the-library-edit).
The parallel version needs a published `Send` promise on that enum and
on its payloads, including `Checked` when both error types are `Send`.
Check those promises at their definitions. A hidden thread-affine handle
would require converting the diagnostic to transferable data on the
worker. Don't infer safety from private fields in the importing command.

A shared predicate may consult synchronized state. That alone doesn't
promise repeatable results. Matching the sequential report requires a
stable filter that doesn't depend on call order. The filter sees a line,
not an output capability. In particular, writing the report from the
predicate would publish completion order instead of argument order.

## Bound the work that hasn't been reported

A worker limit is insufficient. If the first file stalls, a second worker
could finish every later file and build an unbounded pile of results.
Count **admitted but not yet retired** inputs instead:

1. Admit a finite window of paths in order. Each slot holds one job or
   its completed result. With no extra workers, run inline. No work for
   an empty input. The reference uses four slots, not a language default.
2. Wait for the oldest slot. A later result can finish into its own slot
   without waiting for the head. On a match, call `emit` once, even for
   an empty matching line. On a miss, do nothing. On an input failure,
   call `problem` once. Release the slot **after** the callback returns.
3. Refill only that slot, and only if output hasn't failed. On the first
   `emit` error, keep that error, stop admission and never emit again.
   Finish the admitted searches. Still call `problem` for their failures
   in path order. Discard their successful matches.
4. Join the workers, release their loans and return the output outcome.
   The caller then checks output close, preserving both failures if needed.

Here cancellation means **stop admitting**, not interrupt a decoder.
Even a queued input may open after the failed write. A blocked read can
delay return. No claim of prompt cancellation or a deadline. The window
bounds the counts of live decoders, open input files and pending results,
not their total bytes. A single huge member is still a separate problem.

## Edits that must fail

- Remove `shared` from `run`: reject forwarding `matches` to `ordered`.
  **This search may call the filter concurrently. Require `shared fn`
  here or use the sequential search.** A safe literal at one call site
  doesn't repair the helper's public promise.
- Increment a captured local counter in the predicate: reject that
  capture, not the read of `prefix`. Count emitted rows in the serial
  callback if that's the quantity wanted. Counting every inspected
  line instead requires worker-local totals or synchronization.
- Change the worker to return a `Str` into its decoder: reject the close
  while that view is live. Copy only a winning line before leaving the
  visit. Moving the descriptor doesn't move its bytes.
- Have `ordered` return as soon as `emit` fails and detach the remaining
  work: the filter and paths are borrowed. Neither a shared call nor
  `Send` on the results extends the captures' lifetime. A helper returning
  before drain needs a [different contract](registration.md).

## Which version should be the default?

Keep sequential search as the ordinary default. In the [Go comparison](../comparisons.md#can-searches-overlap-without-reordering-the-report)
one small archive was slower through the worker path. A batch with long
members took about half the time. With a broken writer, both produced
the same prefix but **not always the same diagnostics**. A library can
choose fewer workers inside `ordered`; it cannot silently give the
sequential operation permission to speculate.
