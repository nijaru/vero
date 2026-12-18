# Everyday Vero

Paper programs, not compiler examples. Each command reads or writes real
streams. The interesting change is what the program has to remember
between reads.

## Greeting

```text
import std.io.write_line

fn main() {
    write_line("Hello, world!")?
}
```

A broken pipe is a failed command. Keep the `?` even here. Extracting a
function shouldn't turn an unchecked write into a checked one. Only the
outermost decision is special: `main` reports an unhandled error and exits
unsuccessfully. A library returns it to its caller.

## Calculator

Sum a column of signed decimal amounts in cents, one per line. Print the
total only if every row was valid. A spreadsheet importer needs the same
calculation but handles a bad cell itself.

```text
// main
import amounts.add
import std.io.{stdin, next, write_line}

fn main() {
    var input = stdin().lines()
    var total = 0
    while let Some(line) = next(mut input)? {
        total = add(total, line)?
    }
    write_line(f"{total}")?
}
```

```text
// amounts
import std.num.{parse_int, NumberError}

pub enum Problem { Invalid(NumberError), Overflow }

pub fn add(total: Int, cell: Str) -> Result[Int, Problem] {
    let amount = parse_int(cell).map_error(.Invalid)?
    if let Some(sum) = total.checked_add(amount) {
        return Ok(sum)
    }
    Err(.Overflow)
}
```

`-2` then `5` prints `3`. Empty input prints `0`; a blank row is invalid.
An out-of-range cell is a parse error. Adding `1` to the largest `Int`
is `Overflow` in every build. Neither error borrows the row. A caller can
keep the error, advance and try again with the previous total. Assigning
the result **after** success gives that guarantee without a rollback rule.

Keep `checked_add` optional: there's one reason it has no answer. Give the
failure a name when the caller needs to distinguish it from bad input.
Don't add a second propagation operator for absence.

## Word count

Count maximal runs separated by Unicode whitespace. `one  two` followed
by a nonbreaking space and `三` counts as three. No normalization or
punctuation stripping.

```text
import std.io.{stdin, write_line}
import std.text.words

fn main() {
    let document = stdin().read_text()?
    let count = document.words().count()?
    write_line(f"{count}")?
}
```

`read_text` owns and validates the entire UTF-8 input. `words` reads it
without building a list. `count` must report overflow. Keeping the whole
file is a poor default for a pipe with no size limit. For a count alone,
a streaming implementation needs only decoder state, an in-word flag and
the count. Splitting arbitrary byte chunks into words independently is wrong.

### Now count each spelling

Print distinct words in order of first appearance. Input can exceed memory,
but the longest line and the table must fit. Use the same [tally library](names.md#give-one-rule-to-the-whole-table)
as the service log counter. No word spans a line break under this rule.

```text
import std.io.{stdin, next}
import std.text.words
import tally.{Counts, record, print_rows}

fn main() {
    var counts = Counts()
    var input = stdin().lines()
    while let Some(line) = next(mut input)? {
        for word in line.words() {
            record(mut counts, word)?
        }
    }
    print_rows(counts)?
}
```

For `red blue` then
`red`, print `red 2` then `blue 1`. A late decoding error prints nothing;
a failed write may leave a prefix. `record` copies the bytes of a new key
and updates a repeated key in place. Its signature doesn't let the table
retain `word`. Changing the implementation to save slices of the line must
fail in the library, not leave every caller to discover a stale key.

## What makes the cut

Read these alongside the [booking command](README.md#sell-two-groups-of-tickets),
[queue library](candidate.md#a-library-that-selects-without-copying) and
[echo service](candidate.md#a-service-that-records-a-decision-before-writing).

| Decision | Where the extra machinery pays for itself |
| --- | --- |
| Keep ordinary functions and explicit imports. Use the same call rules across modules. | Moving `add` out of the command adds an import and a public contract. It doesn't require a class, a receiver declaration or a new error mode. |
| Keep `let` and `var`. Prefer a returned value for a scalar update. | `total` changes without granting the library write access. `mut counts` matters because rebuilding a table per word would change the work. `take` first matters when handing off an owner, as in the audited reply. |
| Use `for` for ordinary reads. Use `next(mut input)?` for fallible refill. | EOF, failed input and a usable line are distinct. No fallible-loop syntax, suspension protocol or user-defined yielding accessor is needed here. |
| Keep typed results and exhaustive matching. Don't infer a public union of everything a function calls. | The command can report unrelated failures. The imported calculator deliberately names two outcomes a caller can recover from. |
| Use concrete collection APIs first. Introduce a type parameter only for a shared algorithm. | `Counts` needs a key policy, not a generic caller. The queue selector can share comparison logic across types. The echo handler needs a borrowed reply, not a general facility for storing callbacks. |

The main remaining cost in the everyday code is the explicit reader loop.
It buys a visible refill point. A shorter replacement has to preserve that
point, distinguish failure from EOF and leave an early exit predictable.
Don't require a new loop form to ship the core.
