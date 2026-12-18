# Number the rows and the errors

This is an [ordered report](ordered-report.md) API experiment, not a
new language candidate. Can two callbacks share a counter without a
lock, a new lifetime rule or a change to worker scheduling?

Start with a support engineer who wants the first warning in an archive.

```text
import warnings.warning
import std.io.write_line

fn main() {
    if let Some(line) = warning("today.gz")? {
        write_line(line)?
    }
}
```

The [import](archive-report.md#the-library-edit) returns `Result[Text?, Input]`.
The line is independent. No match isn't an error. The name alone doesn't
say whether the suffix was checked. The public description needs one
more sentence: **Stop after the first verified match, close the input,
and publish a match only on successful close.** Don't require a programmer
or a tool to reconstruct that policy from the decoder.

## Change the program, not just the spelling

Search several files concurrently. Print matches in argument order and
continue past bad inputs. Now number **both** attempted rows and input
diagnostics in one sequence so support can correlate two streams.
Number events as the caller handles them, not as workers finish. No
number for a miss. A partial write still consumes its number.

Here is the tempting edit to the [two-callback version](ordered-report.md):

```text
fn run(mut out: Writer, paths: [Text], matches: shared fn(Str) -> Bool) -> Result[Unit, IoError] {
    var number = 0
    ordered(paths, matches, |path, line| {
        number += 1
        append_line(mut out, f"{number} {path}: {line}")
    }, |path, error| {
        number += 1
        report(error, context: f"{number} {path}")
    })
}
```

**Reject the second capture of `number`.** The two callback values each
require exclusive access during the same call. Serial invocation doesn't
shorten either capture. A mutex would change the program's costs to solve
a problem the workers don't have. Giving each closure a separate counter
would compile and produce the wrong sequence.

### Put the shared decision in one place

Try a different public boundary for this application. The library accepts
one report destination. It doesn't know the destination's fields. The
filter is the only application code that can run on multiple workers.

```text
pub trait Report {
    fn line(mut self: Self, path: Str, text: Str) -> Result[Unit, IoError]
    fn problem(mut self: Self, path: Str, error: Input) -> Unit
}
```

```text
fn ordered[R: Report](paths: [Text], matches: shared fn(Str) -> Bool,
    mut output: R) -> Result[Unit, IoError]
```

The caller sees this contract with the declaration:

- Deliver on the calling thread in argument order. The destination is
  borrowed exclusively, not sent to a worker. The paths and shared
  filter stay borrowed until every admitted search has finished.
- An output error stops admission and further rows. Already admitted
  inputs can still fail. Deliver those problems before returning the
  output error. This may wait for I/O. No replay.
- Keep a bounded number of unfinished or undelivered inputs. That is
  not a byte bound. Use the [sequential command](archive-report.md) if
  speculative opens themselves would be wrong.

One receiver works for a destination with several related invariants.
It also requires a type and two methods, and fixes the output error to
`IoError`. For a console that owns a writer, we still need to explain
how to extract that writer for checked close. This edit alone doesn't
justify new field-transfer syntax.

### Pass the counter once

Instead, keep the original callbacks and pass their common state to
the provider once. Only the caller thread borrows it. Each invocation
gets fresh exclusive access that ends before the next one starts.

```text
fn deliver[S, E](paths: [Text], matches: shared fn(Str) -> Bool, mut state: S,
    mut emit: fn(mut S, Str, Str) -> Result[Unit, E],
    mut problem: fn(mut S, Str, Input) -> Unit) -> Result[Unit, E]
```

```text
import archives.deliver
import std.io.{stdout, append_line, close}
import std.process.{args, report}
import std.result.after_close

fn main() {
    var number = 0
    var out = stdout()
    let written = deliver(args(), |line| line.starts_with("WARN "), mut number,
        |n, path, line| {
            n += 1
            append_line(mut out, f"{n} {path}: {line}")
        },
        |n, path, error| {
            n += 1
            report(error, context: f"{n} {path}")
        })
    after_close(take written, close(take out))?
}
```

The callback parameters get their access from the signature. The two
closures don't capture `number`. Only the first captures `out`. Here
`report` accepts a formatted label by immediate read. A miss invokes
neither callback. For a match in `a`, a bad input in `b`, a failed row
in `c` and a late close problem in an admitted `d`, expect attempts
`1 a`, `2 b`, `3 c`, `4 d`, not necessarily a complete third line.
The two streams needn't reach the terminal in that order.

**Keep the counter local for this edit.** Passing state once preserves
the generic output error and doesn't require moving a field out of a
wrapper. The price is a more complicated provider signature. Neither
this shape nor a new trait belongs in the standard library on the
strength of one counter. Both alternatives require a provider change;
neither is a caller-only fix for the old interface.

## What a reviewer and an editing tool need

A review of the numbered report should show **one** new mutable owner,
no new worker access to the writer, and the same close and drain policy.
The interesting diff isn't how many lines disappeared. A change from
`fn` to `shared fn` in an imported helper changes which callers are
valid even if their call text is unchanged. A change from sequential to
speculative reads changes behavior even when the types stay identical.

Separate three kinds of evidence in both displays:

| Evidence | Example | How to use it |
| --- | --- | --- |
| Checked fact | Receiver is exclusive; filter is shared; a loan comes from argument zero. | Use resolved declaration and argument identities, not a search for words. Show the affected capture and its conflicting use. |
| Published behavior | Ordered delivery, late diagnostics, no replay, bounded outstanding count. | Show the provider's promise beside the call. Test it against a slow head and a failed write. Don't present prose as a type proof. |
| Observation | A particular run opened four files or took 7.5 ms. | Keep the workload and build attached. Don't turn a measurement into a language guarantee. |

The [current compiler probe](../comparisons.md#can-a-tool-repair-a-loan-from-the-public-interface)
found matching human and JSON locations for a real loan error. It also
found a limit: a failed inspection didn't supply a fresh operation fact.
For an invalid edit, keep the diagnostic available. Show verified facts
for unaffected declarations only when their dependencies are still valid.
Label any earlier answer with its revision. Never apply a fix using old
coordinates as if they described the edited document.

**A valid patch can still be wrong.** Moving a read after a mutation
may fix a loan error by changing which version is read. A tool can offer
that repair for a current view, or an independent snapshot for history.
It shouldn't choose between them without the requested behavior. Recheck
the patch and the relevant observable outcome. That's the same question
a human reviewer must answer.

The [reference control](../comparisons.md#can-a-tool-repair-a-loan-from-the-public-interface)
checks the two state arrangements in Rust. It doesn't measure agent
success, human preference or the behavior of the paper language.
