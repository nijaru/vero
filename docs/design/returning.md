# From a command to a reusable counter

This alternative combines [private error inference](propagation.md) and
[streaming iteration](iteration.md). The new question is what a return
must say. This is a design experiment, not accepted Vero syntax or a
change to the compiler.

## Start with the command

Read standard input once. Count warnings per service. Print in order of
first appearance, but only after the last record has been validated.
The same application will later need another input source and a caller
that keeps a partial report on failure.

```text
import std.io.stdin
import warnings.service_name
import tally.{Counts, record, print_rows}

fn collect() -> Result[Counts] {
    var counts = Counts()
    for line in stdin().lines() {
        if let Some(name) = service_name(line)? {
            record(mut counts, name)?
        }
    }?
    counts
}

fn main() {
    let counts = collect()?
    print_rows(counts)?
}
```

`counts` is the answer. The function owns it, the declared success type
is `Counts`, and no code in this function can use it after return. Make
that sufficient to transfer it into a successful result. On a read, parse
or count failure, the function releases the partial table instead. No
copy and no implicit reporting by `collect`.

`stdin()` is a real dependency. The first program chooses it inside the
helper because it is a command, not because the type system inferred it.
The `?` after the loop checks reading, including a late read error. The
body's two `?` sites exit `collect` directly. The last `?` in `main`
reports a printing failure without running the scan a second time.

## Let the caller choose the source

Move construction outside. This version borrows a cursor exclusively
rather than taking the stream away from the caller. It uses the existing
cursor, not the proposed result-valued loop.

```text
import std.io.{Lines, next, stdin}
import warnings.service_name
import tally.{Counts, record, print_rows}

fn collect(mut input: Lines) -> Result[Counts] {
    var counts = Counts()
    while let Some(line) = next(mut input)? {
        if let Some(name) = service_name(line)? {
            record(mut counts, name)?
        }
    }
    counts
}

fn main() {
    var input = stdin().lines()
    let counts = collect(mut input)?
    print_rows(counts)?
}
```

A caller that doesn't need the cursor again can write
`let counts = collect(stdin().lines())?`. A named cursor needs `mut`:
reading advances it even on a later error. The returned counts own their
names, not the cursor's scratch bytes. An error must also be independent
of that storage here. The caller regains the cursor, not its old position.
This is an actual change in control, not just a longer spelling of the
first command. A visit-only decoder cannot satisfy this cursor interface.

## Let the caller keep partial work

Now one service combines several inputs. On failure it needs to inspect
the accepted prefix, distinguish the failing operation and decide whether
it can continue. A return shortcut cannot infer that policy. Give the
caller ownership of the table **before** reading.

```text
// report
import std.io.{Lines, next, ReadError}
import warnings.{service_name, ParseError}
import tally.{Counts, Problem, record}

pub enum Failure { Read(ReadError), Format(ParseError), Count(Problem) }

pub fn accumulate(mut input: Lines, mut counts: Counts) -> Result[Unit, Failure] {
    while let Some(line) = next(mut input).map_error(.Read)? {
        if let Some(name) = service_name(line).map_error(.Format)? {
            record(mut counts, name).map_error(.Count)?
        }
    }
    Ok(())
}
```

```text
import std.io.{stdin, IoError}
import report.{accumulate, Failure}
import tally.{Counts, print_rows}

struct Both { scan: Failure, output: IoError }
enum Problem { Scan(Failure), Output(IoError), Incomplete(Both) }

fn main() -> Result[Unit, Problem] {
    var input = stdin().lines()
    var counts = Counts()
    let scan = accumulate(mut input, mut counts)
    let output = print_rows(counts)
    match take scan {
        Ok(()) => map_error(take output, .Output)
        Err(e) => match take output {
            Ok(()) => Err(.Scan(take e))
            Err(io) => Err(.Incomplete(Both(take e, take io)))
        }
    }
}
```

This last client intentionally prints a partial report. It is **not** the
original all-or-nothing command. On `WARN api first`, `WARN bad`, the
original prints nothing. This caller prints `api 1` and reports the format
error if printing succeeds. A direct `print_rows(counts)?` would mask the
scan failure if printing also failed. Storing both results preserves both
diagnostics, as in [checked completion](owners.md#what-if-the-last-write-fails).
Only this client needs the extra cases. No form rewinds the input.

## Where to stop inferring

The [baseline](candidate.md#pocket-reference) spells out both success
and transfer in `Ok(take counts)`. The following rules and predictions
apply only to this alternative.

1. **Transfer at a function exit.** A whole owned local or an owned
   parameter can supply the returned value directly at `return` or the
   function's final expression. An ordinary argument still needs `take`
   for a named owner. Do not depend on last-use analysis. Adding a line
   below an ordinary call must never change whether it consumed a name.
   A read parameter, captured value, projected field or live loan cannot
   be turned into ownership by this rule. A declared view still borrows.
2. **Success at that exit only.** In `Result[T, E]` or the private
   `Result[T]`, a value of exactly `T` can supply success. No conversion
   search, no automatic `?`, no wrapping arbitrary subexpressions and no
   implicit success on a missing value. A complete result forwards as a
   result. A result used **as the successful payload** requires explicit
   `Ok`, even when the destination type would make wrapping possible.

| Edit | Expected behavior |
| --- | --- |
| Return a local `counts` from `-> Counts` | Transfer the owner. No success wrapper needed. |
| Return it from `-> Result[Counts, Failure]` | Transfer into success. `Ok(take counts)` still spells out both steps. |
| Change the input to a read-only `counts: Counts` and return it by value | Reject. Borrowing the caller's table did not buy ownership. Accept `take counts` in the signature and at the named call, or make an explicit copy. |
| Return `cache.counts` from a borrowed cache | Reject. Replace the field through exclusive access or return a view backed by the cache. |
| Return `pending: Result[Counts, Failure]` with the same result type | Forward success **or failure**, consuming the local result. |
| Return that same `pending` from `-> Result[Result[Counts, Failure], Failure]` | Reject. To store a failed attempt as data, write `Ok(take pending)`. |
| Return an unconstrained `T` as the successful payload of `Result[T, E]` | Use `Ok(take value)` when the generic declaration cannot exclude a result payload. Never choose again after specialization. |

Keep the whole-return case narrow. For example, naming an intermediate
before `save(take batch)` still matters because `save` is a call, not a
return of `batch`. Avoid extending this to arbitrary constructor calls or
requiring programmers to know which expression happens to be the last use.

The [C++ control](../comparisons.md#what-does-returning-a-local-do) found
a concrete reason to keep nested results explicit. It also shows that a
move need not copy table storage. It doesn't establish that adding both
return rules is worth it. The simpler alternative is to keep explicit
`Ok` and `take` everywhere. In particular, removing only `take` at direct
returns helps a selector but doesn't simplify `Ok(take counts)`: its
argument is still an ordinary named transfer.
