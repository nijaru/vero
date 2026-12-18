# Search several archives, write one report

A support engineer runs `warnings a missing bad miss b last`. Search
paths in order. For each archive, print at most one line. A missing file
or corrupt first member gets a diagnostic with its path. Continue with
the next input. If the report breaks, stop opening files immediately and
check the report's close. Never retry a partial line.

With warnings in `a`, `b` and `last`, the report is:

```console
a: WARN one
b: WARN two
last: WARN one
```

The command still fails because `missing` and `bad` failed. A bad member
**after** the match in `a` doesn't count: this is [first-match search](archive.md),
not full validation. A valid archive without a warning contributes no row.

## The command

```text
import std.process.{args, report}
import std.io.{stdout, Writer, append_line, close, IoError}
import std.result.after_close
import warnings.warning

fn emit(mut out: Writer, path: Str, found: Text?) -> Result[Unit, IoError] {
    if let Some(line) = found {
        return append_line(mut out, f"{path}: {line}")
    }
    Ok(())
}

fn run(mut out: Writer, paths: [Text]) -> Result[Unit, IoError] {
    for path in paths {
        match warning(path) {
            Ok(found) => emit(mut out, path, found)?
            Err(problem) => report(problem, context: path)
        }
    }
    Ok(())
}

fn main() {
    var out = stdout()
    let written = run(mut out, args())
    after_close(take written, close(take out))?
}
```

`args()` supplies the input names without the executable. This example
uses UTF-8 names without line breaks; the report is human-readable, not
a reversible filename encoding. `report(problem, context: path)` adds a display
label to [the existing command diagnostic](statement.md). It marks the
command unsuccessful without leaving the loop. It reads both arguments
now. It doesn't retain a path, retry stderr or write to the report.

For the command alone, reporting a write error with `if let` and then
calling `close(take out)?` would also work. The helper earns its place
in `first`, where there is no process diagnostic to call and another
module needs a typed answer.

The `?` in `run` exits only `run`. The command still closes stdout even
if the first byte fails. This writer appends directly; close releases the
sink and reports **new** errors, not an echo of a prior failed append.
A [buffered writer](owners.md#can-the-callback-recover-by-writing-a-fallback)
can discover a write failure later. Stop on detection, not at a guessed
physical byte. Never flush already rejected data a second time.

## The library edit

The [single-archive implementation](archive.md#put-the-stop-decision-next-to-the-decoder)
explicitly matches both outcomes in `first`. Replace that definition and
its private pairing logic with this one. `search`, `Issue`, `visit` and
`close` stay in the archive module. `close` consumes the archive and its
errors own their diagnostic details.

```text
import std.result.{Checked, after_close}

pub fn first(take input: Archive, matches: fn(Str) -> Bool) -> Result[Text?, Checked[Issue, CloseError]] {
    var source = take input
    let result = search(mut source, matches)
    after_close(take result, close(take source))
}
```

An imported path helper separates failed construction from a failed
search. No checked close is owed by the caller if `open` fails. It can
also serve a dashboard without reporting anything to the process.

```text
import archive.{open, first, OpenError, Issue, CloseError}
import std.result.Checked

pub enum Input { Open(OpenError), Inspect(Checked[Issue, CloseError]) }

pub fn warning(path: Str) -> Result[Text?, Input] {
    let input = open(path).map_error(.Open)?
    first(take input, |line| line.starts_with("WARN ")).map_error(.Inspect)
}
```

`Input` names a distinction clients can act on. Neither the command nor
the archive defines its own combination of search-only, close-only and
simultaneous failures. A caller interested only in the line writes
`warning(path)?` where its surrounding return convention allows it.

## One ordinary result operation

```text
pub struct Pair[E, C] { operation: E, close: C }
pub enum Checked[E, C] { Operation(E), Close(C), Both(Pair[E, C]) }

pub fn after_close[T, E, C](take work: Result[T, E], take end: Result[Unit, C])
    -> Result[T, Checked[E, C]] {
    match take end {
        Ok(()) => match take work {
            Ok(value) => Ok(take value)
            Err(error) => Err(.Operation(take error))
        }
        Err(last) => match take work {
            Ok(_) => Err(.Close(take last))
            Err(error) => Err(.Both(Pair(take error, take last)))
        }
    }
}
```

**Both operations have already happened.** The helper doesn't run a
callback, catch an exit or schedule cleanup. Both arguments transfer
their [existing dependencies](candidate.md#which-loans-survive-a-call);
no `from` is needed on the result. It can't make closing
a resource safe if the pending answer still borrows it. Returning a
`Str` into the decoder would be rejected at `close(take source)`, not
repaired by wrapping it in a result.

| Work | Close | Caller gets |
| --- | --- | --- |
| Value | Success | The value |
| Error | Success | `Operation(error)` |
| Value | Error | `Close(error)`; the value is discarded |
| Error | Error | `Both` in operation, close order, even for identical error types |

Keep the explicit version when the domain has a better answer. An
[acknowledged submission](completion.md) still has a receipt if close
fails. Return the two outcomes there. `after_close` would erase evidence
and could tempt a caller to submit twice. The helper also can't force a
programmer to call close: replacing `let written = run(...)` with
`run(...)?` in `main` still skips the checked close on write failure.
This is a reason to keep the resource boundary small, not a claim that
ordinary `Result` enforces finalization.

## What the comparison buys

On a bad checksum followed by a failed input close, diagnose **both**
under that path, then try the next archive. `Checked` is reportable when
both component errors are reportable. Render `Both` in operation, close
order, labeling each stage even when the messages are identical. On a failed report append
followed by failed output close, diagnose both without opening another
input. Never hide earlier diagnostics behind the final failure.

[Go and Python controls](../comparisons.md#what-survives-a-broken-multi-file-report)
reached the same behavior with different trade-offs. Go could join two
errors directly. Python ran close on return, but recovering the earlier
error required inspecting the exception chain. This design keeps the
order and types in one reusable operation. It removes the repeated
branching, not the responsibility to choose what counts as success.
No new propagation form or implicit cleanup rule.

The [parallel edit](ordered-report.md) keeps this output contract but
can discover failures in inputs the sequential command would never open.
