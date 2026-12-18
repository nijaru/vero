# One receipt, two destinations

Use the sentence itself in the [counter](trips.md#print-before-the-next-sale)
and the [statement](statement.md). The destination tells you whether you
get an owned string.

| Task | Earlier parts call | Working proposal |
| --- | --- | --- |
| Print now | `write_line(sale.city, ": ", sale.left, " left")?` | `write_line(f"{sale.city}: {sale.left} left")?` |
| Keep the line | `text(sale.city, ": ", sale.left, " left")?` | `text(f"{sale.city}: {sale.left} left")?` |

The second form isn't shorter. It puts the spaces and punctuation where
they appear to the customer. Drop the proposed multi-argument forms;
these examples don't justify general variadic functions. Plain strings
stay literal. `write_line("{name}")` prints the braces and the word
`name`. Inside a format literal, `{{` and `}}` print single braces.

## What happens before the first byte?

A format literal packages the fixed text with **values, not code**.
Read each field from left to right when the literal is evaluated. Copy
an integer by value. Read `Text` as `Str` and retain the view's backing
dependency. An inferred local can hold this combination just like a
record with those fields. No callback, captured expression or owned
copy of the city is required. The implementation can specialize the
layout per literal. Don't assume different layouts have the same type.

`write_line` writes literal text and field values, then LF. Integers
use decimal without grouping. The operation can stream to its writer;
it doesn't promise a single system call or a zero-allocation I/O stack.
`text` builds independent UTF-8 without LF and can fail to allocate.
Neither operation interprets braces inside a field's value.

This distinction matters if the caller names a line:

```text
import std.io.{write_line, IoError}
import std.text.clear

fn show(mut city: Text, left: Int) -> Result[Unit, IoError] {
    let line = f"{city}: {left} left"
    clear(mut city)
    write_line(line)
}
```

Reject the clear: “`line` still reads `city` at `write_line`. Write it
first or build owned text before clearing.” The repair inside `main` is
`let line = text(f"{city}: {left} left")?`. In a helper that currently
returns only `IoError`, also account for allocation failure. By contrast,
changing an integer variable after constructing the format doesn't change
the captured count.

**Don't run conversions under the output lock.** A hole accepts a name
or field path, not a call, an expression with `?` or an arbitrary display
hook. For `f"{lookup(id)?}"`, diagnose the call and suggest
`let city = lookup(id)?` before the literal. For `f"{sale}"`, point at
`sale`: “Expected text or an integer; select a field or convert the value
first.” A failing lookup then writes nothing. A failed writer can leave
any prefix. The [conversion controls](../comparisons.md#can-a-conversion-fail-after-output-starts)
show why tests with short inputs can obscure this distinction.

## Prepare once, then write data

Keep the spelling of both calls. Replace the special list of permitted
input types with an ordinary [static trait](candidate.md#one-declaration-and-lookup-rule)
in the text library. Close the set of **pieces**, not the set of callers:

```text
pub enum Piece { Bytes(Str), Number(Int) }
pub enum Line { Plain(Str), Parts(view [Piece]) }

pub trait Renderable {
    fn describe(self: Self) -> Line from(self)
}
```

A string supplies `Plain` without an array. For the receipt, the literal
owns four pieces: a read of the city, the static bytes `": "`, the
copied count and the static bytes `" left"`. Its `describe` lends that
sequence, not a temporary array built in the method. Returning a view
of such a local must fail there. An imported wrapper can forward either
form without knowing the number of pieces.

```text
import std.text.Renderable
import std.io.{write_line, IoError}

pub fn announce[T: Renderable](line: T) -> Result[Unit, IoError] {
    write_line(line)
}
```

The wrapper forwards the value, not a call to `describe`. The destination
asks for the description **once**. For `write_line`, do that before
acquiring the output lock. Pass only `Line` to the locked writer. It
writes bytes and decimal integers in order, then LF, stopping at the
first error. It never asks the input to resume, measure or retry.
For `text`, use the same description without LF and return independent
storage or a storage error. Even a sizing pass must reuse that description.

This is weaker than promising that all preparation is pure. A user
implementation can change a synchronized counter or even perform I/O
before returning its description. A read parameter doesn't forbid that.
It has no failure channel here: do fallible preparation explicitly before
the call. The no-user-code guarantee concerns **rendering the pieces**,
not evaluation of arbitrary inputs. In particular, implementing this
trait doesn't make `f"{sale}"` legal. Otherwise an innocent-looking hole
could introduce precisely the effect the literal rules exclude.

**Compiler boundary.** Check the literal's fields, order and backing.
Construct a value with inline piece storage and the ordinary library
conformance. The library owns `Line`, the two destinations, decimal
conversion, locking and failure. No general trait sealing, erased
formatter or implicit allocation is needed. The trade is a descriptor
per piece and a branch while rendering. A specialized layout could be
smaller; the [fixed-buffer control](../comparisons.md#can-a-conversion-fail-after-output-starts)
doesn't establish layout size or throughput for Vero.

## Change the wording after booking

The operator now chooses the short layout at the end of the shift.
`Lima: 1 left` must become `Lima (1)`. Neither a prebuilt line nor a
format borrowing the mutable timetable meets this requirement. Store
[the independent receipt](trips.md#save-before-booking-again) when
booking, then choose the layout at the destination:

```text
import timetable.Saved
import std.io.{write_line, IoError}

fn print_sale(sale: Saved, compact: Bool) -> Result[Unit, IoError] {
    if compact {
        return write_line(f"{sale.city} ({sale.left})")
    }
    write_line(f"{sale.city}: {sale.left} left")
}
```

The statement now needs rows for invalid groups, refusals and saved
sales instead of `List[Text]`. Saving the city and growing that list can
still fail after a sale. Swift's original value receipt already supports
this change. Vero's borrowed result wins no points for making the caller
reconstruct an owned counterpart. Prefer an independent value at the
booking boundary when later reuse is the normal case.

## Decision and limit

Keep explicit `text` for ownership and the same interpolation for both
destinations in the paper design. An always-owned literal like a Python
f-string would simplify saving but introduce an allocation failure even
when the caller only wants to print. Silently making ownership depend on
the receiving function would change the failure path when extracting a
local. The cost of the proposed rule is that a bare `f` literal isn't a
standalone string and can keep input live. If routine edits mostly need
owned strings, reconsider that default. The syntax check doesn't establish
loan checking, generated code size or runtime cost.
