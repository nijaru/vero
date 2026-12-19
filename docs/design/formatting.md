# One receipt, two destinations

Use the sentence itself in the [counter](trips.md#print-before-the-next-sale)
and the [statement](statement.md). The destination tells you whether you
get an owned string.

| Task | Earlier parts call | Working proposal |
| --- | --- | --- |
| Print now | `try_print(sale.city, ": ", sale.left, " left", sep: "")?` | `try_print(f"{sale.city}: {sale.left} left")?` |
| Keep the line | `text(sale.city, ": ", sale.left, " left")?` | `text(f"{sale.city}: {sale.left} left")?` |

The second form puts the spaces and punctuation where they appear to
the customer. A format literal is one argument, not another family of
output functions. Use `try_print` for checked stdout or `print_to` for a
supplied writer. Neither needs a separate line variant: LF is the default
and `end: ""` omits it. Plain strings
stay literal. `try_print("{name}")` prints the braces and the word
`name`. Inside a format literal, `{{` and `}}` print single braces.

## What happens before the first byte?

A format literal packages the fixed text with **values, not code**.
Read each field from left to right when the literal is evaluated. Copy
an integer by value. Read `Text` as `Str` and retain the view's backing
dependency. An inferred local can hold this combination just like a
record with those fields. No callback, captured expression or owned
copy of the city is required. The implementation can specialize the
layout per literal. Don't assume different layouts have the same type.

`try_print` writes literal text and field values, then LF. Integers
use decimal without grouping. The operation can stream to its writer;
it doesn't promise a single system call or a zero-allocation I/O stack.
`text` builds independent UTF-8 without LF and can fail to allocate.
Neither operation interprets braces inside a field's value.

This distinction matters if the caller names a line:

```text
import std.io.IoError
import std.text.clear

fn show(mut city: Text, left: Int) -> Result[Unit, IoError] {
    let line = f"{city}: {left} left"
    clear(mut city)
    try_print(line)
}
```

Reject the clear: “`line` still reads `city` at `try_print`. Write it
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

Use one read-only input type, `Format`, for the two destinations and
any wrapper. A plain string supplies its bytes. A format literal supplies
a read of its prepared fields. Neither path builds an owned string or
calls a user-defined conversion.

```text
import std.text.Format
import std.io.IoError

pub fn announce(line: Format) -> Result[Unit, IoError] {
    try_print(line)
}
```

`announce("full")` and `announce(f"Booked: {left} left")` use the same
function. Decimal rendering preserves the full range of both `Int` and
`UInt`; a seat count never passes through a signed conversion.
A wrapper that needs contiguous UTF-8 must instead ask for `Str`. The
caller can materialize it with `text` and handle allocation failure.

`Format` is a view, not a public array of tagged pieces. Reading a
`Text` or `Str` as a format borrows its bytes directly. Reading a format
literal borrows its prepared storage, which in turn retains the text
fields. A temporary lasts through the call. A wrapper cannot return a
view of a local format or queue one after its backing expires. Save the
literal in a local to reuse it, or save independent text for later.

The compiler checks holes and backing. The library renders bytes and
integers, stopping at the first error. It can size and write from the
same data without repeating any computation by the caller. Nothing in
the input can invoke user code under the output lock. This rules out
custom formatters inside holes. Prepare domain-specific values explicitly
before writing. The [fixed-buffer control](../comparisons.md#can-a-conversion-fail-after-output-starts)
doesn't establish Vero's descriptor size or throughput.

## Change the wording after booking

The operator now chooses the short layout at the end of the shift.
`Lima: 1 left` must become `Lima (1)`. Neither a prebuilt line nor a
format borrowing the mutable timetable meets this requirement. Store
[the independent receipt](trips.md#save-before-booking-again) when
booking, then choose the layout at the destination:

```text
import timetable.Saved
import std.io.IoError

fn print_sale(sale: Saved, compact: Bool) -> Result[Unit, IoError] {
    if compact {
        return try_print(f"{sale.city} ({sale.left})")
    }
    try_print(f"{sale.city}: {sale.left} left")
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
