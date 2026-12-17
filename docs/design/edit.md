# Design 11 · What does the next edit cost?

**Paper alternative, not a decision to adopt Design 10.** Suppose an
agent writes most of the patch. A maintainer still has to decide whether
it does the right thing. Both need to find the same answers: what changed,
which assumptions still hold, and what happens if the operation fails?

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
        write_line(mut out, f"{number} {path}: {line}")
    }, |path, error| {
        number += 1
        report(f"{number} {path}", error)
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

Here is the entire client. `report` accepts a formatted diagnostic label
by immediate read, just as `write_line` accepts a format. The two streams
needn't reach the terminal in the order they were numbered.

```text
import archives.{Report, Input, ordered}
import std.io.{Writer, stdout, write_line, close, IoError}
import std.process.{args, report}
import std.result.after_close

pub struct Console: Report { out: Writer, number: Int }

pub fn line(mut self: Console, path: Str, text: Str) -> Result[Unit, IoError] {
    self.number += 1
    write_line(mut self.out, f"{self.number} {path}: {text}")
}

pub fn problem(mut self: Console, path: Str, error: Input) -> Unit {
    self.number += 1
    report(f"{self.number} {path}", error)
}

fn main() {
    let prefix: Text = "WARN "
    var console = Console(stdout(), 0)
    let written = ordered(args(), |line| line.starts_with(prefix), mut console)
    after_close(take written, close(take console.out))?
}
```

Use a counter wide enough for the argument list; there is at most one
numbered event per path. A write failure itself is reported by `main`,
not sent back through `problem`. For a match in `a`, an input error in
`b`, a failed row in `c` and a late close error in `d`, expect attempts
`1 a`, `2 b`, `3 c`, `4 d`. Don't expect a complete third line. If `d`
was never admitted, there is no fourth event.

This version costs a type and two methods. It also fixes the output error
to `IoError` instead of the original generic `E`. That is a real loss for
a destination with a different failure protocol. **Don't replace every
pair of callbacks with a trait.** Use a single predicate for independent
choices. Prefer one destination when the operations maintain one state
and have different failure rules. A single event callback would share the
counter too, but a single `Result` would then permit the diagnostic arm
to fail during drain. What happens to the first error? The two methods
rule out that ambiguity without another control-flow convention.

### A language question the edit exposed

`take console.out` is an [isolated syntax trial](edit.lark). A named
owner should be able to give up a field it owns directly, just as it
can lend that field exclusively. The alternative is a bespoke consuming
`finish` method on every wrapper. Moving the field inside that method
still needs an explanation.

For this trial allow a visible field of a local owned record with no
whole-record destruction obligation. Mark the field unavailable, drop
only remaining live fields, and reject any whole-record use until it is
reinitialized. Reject the move through a read view, across a live loan,
from an indexed element, or through a type with private invariants. This
isn't permission to extract the city from a borrowed receipt. Existing
[partial-move rules](../spec/02-ownership-and-borrowing.md#partial-field-moves-and-readiness)
are evidence of the obligations, not automatic adoption. Compare a
scoped writer that owns close before expanding the rule further.

## A whole-language direction

Start with values, ordinary functions and exhaustive choices. Put a
consequential decision at the point that makes it, and publish enough
for an independent caller to check it. Don't make each caller restate
the provider's reasoning. These are choices for a new candidate, not a
requirement to carry over every feature in the [previous sketch](README.md).

| Decision | Start here | What makes the more powerful form necessary? |
| --- | --- | --- |
| Data and construction | Records, enums, named inputs and private representation. A missing value is not a sentinel. | A fallible factory for acquisition or validation. Don't expose a retry table to construct a desk. |
| Access and cost | Read by default. `mut` and `take` at named changes of access or ownership. Return independent values for history. | Lend with `from` when the caller really can reuse storage. Track [what survives in a destination](retention.md), not just the result. Never repair an edit with a silent deep copy. |
| Failure | Ordinary `Result`, local `?`, one way to convert an error. Let a command report without inventing a type. | Distinguish failure before commit, uncertain completion and [a value that survives failure](completion.md). A generic close helper can't choose for the domain. |
| Abstraction | Concrete functions, a predicate for a choice, a named destination for a shared invariant. Check generic bodies once. | Static bounds for interchangeable providers. Don't require a framework, dynamic dispatch or a callback type alias just to make a signature look short. |
| Execution | Straight-line code and caller-driven iteration. Parallel reads are a different operation. | Shared captures, exclusive partitions and drain must be checked. A [device submission](compute.md) can outlive observation; dropping a handle isn't retirement. |
| Tooling | One checked meaning for a declaration and each use. Render it for a person or return structured facts for an edit. | Cross-module rename, extraction and change-impact queries must distinguish verified facts from stale or missing ones. |

This direction deliberately leaves ordinary local computation terse and
public effects visible. It doesn't assume that more annotations make a
program easier for an agent to change. A callback type can be exact about
access yet say nothing about admission order or retry. Conversely, a
beautifully named `save` can't establish which storage a result borrows.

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

## Decision

Keep this alternative in competition with the direct callbacks. The
[reference control](../comparisons.md#can-a-tool-repair-a-loan-from-the-public-interface)
exposes a real ownership difference, not a measured preference or an
agent success rate. The next test is whether someone changing the
application can preserve its meaning using just the client, public
contracts and diagnostic. If the change requires inspecting private
bodies, identify the missing fact before adding syntax.
