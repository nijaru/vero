# Extract a helper without inventing an error taxonomy

A paper alternative to [exact propagation](candidate.md#when-the-caller-needs-to-recover).
The [warning counter](names.md) is getting a second output format. Pull the
scan out of `main`. Both commands still need the same behavior: stop at
the first failure, explain it once and print no rows after a failed scan.
No caller is asking whether the parser or the counter failed.

For the combined application, [compare returning the table with filling
one the caller already owns](returning.md). This experiment keeps
`Ok(take counts)` explicit to isolate the error inference decision.

## One application, two functions

```text
import std.io.{stdin, Stdin, lines, next}
import warnings.service_name
import tally.{Counts, record, print_rows}

fn collect(take input: Stdin) -> Result[Counts] {
    var counts = Counts.new()
    var source = lines(take input)
    while let Some(line) = next(mut source)? {
        if let Some(name) = service_name(line)? {
            record(mut counts, name)?
        }
    }
    Ok(take counts)
}

fn main() {
    let counts = collect(stdin())?
    print_rows(counts)?
}
```

The scan is unchanged. `Result[Counts]` means **a result with a private,
inferred error type**, not a throwing function or a box of arbitrary
errors. The caller can still store the result, match success against
failure, or propagate it. Only the entry point reports. A helper never
prints or exits on behalf of a caller.

Assume `ReadError`, `ParseError` and `Problem` are independent reportable
values. The compiler can show `Result[Counts, ReadError | ParseError |
Problem]` on inspection. The bars describe the inferred alternatives,
not additional source syntax. Each `?` forwards the actual error value.
No formatting, string conversion, heap box or stack trace is required by
propagation. The original error can itself own allocated data. The result
may need room for its largest alternative even on success.

Use the cursor here deliberately. This change doesn't require the proposed
[loop syntax](iteration.md). It also works for its visit-only alternative:
a `?` in a loop body still exits `collect`, and the loop's own `?` adds
the source error. A callback is a separate function boundary.

## The edit that needs a public contract

Now another package needs to decide whether the output destination was
touched. Both reading and printing can fail with the same `IoError` in
this deployment. The package must not retry after a partial write. Give
it a stable answer instead of publishing the helper's implementation.

```text
// report
import std.io.{Stdin, IoError}
import transport.{lines, next, print_rows}
import warnings.{service_name, ParseError}
import tally.{Counts, Problem, record}

pub enum Failure { Read(IoError), Format(ParseError), Count(Problem), Write(IoError) }

pub fn report(take input: Stdin) -> Result[Unit, Failure] {
    var counts = Counts.new()
    var source = lines(take input)
    while let Some(line) = next(mut source).map_error(.Read)? {
        if let Some(name) = service_name(line).map_error(.Format)? {
            record(mut counts, name).map_error(.Count)?
        }
    }
    print_rows(counts).map_error(.Write)
}
```

The `transport` adapter exposes `IoError` from both `next` and `print_rows`.
Unlike the first version, the client now consumes a named contract:

```text
import std.io.stdin
import report.report

fn main() {
    report(stdin())?
}
```

`Read`, `Format` and `Count` exclude a write.
`Write` permits a prefix. Nothing says the input can be replayed. Name
stages at the operations that still know them. If two `IoError` values
have already merged, adding a label at the outer call cannot reconstruct
their origin. The [audit case](failure.md#the-deciding-edit-two-operations-one-error-type)
has the same constraint even without a command line.

## What can the compiler infer?

- Only a private function explicitly returning `Result[T]` opts in. A
  missing result still means `Unit`. An unhandled result is still an
  error. There is no search for conversions. `Result[T, E]` still requires
  exactly `E`. Use ordinary `map_error` when changing it.
- Combine concrete error types from propagated results and explicit
  `Err` returns, flattening nested inferred sets and merging identical
  types. Never deduplicate distinct values or use source positions as
  tags. A stored or handled result adds nothing until propagated. No
  error path? Return `T` instead. A recursive inference cycle needs an
  explicit error type to break it.
- An inferred set is local to checking the module. It doesn't generate
  public variant names. A caller can forward it or handle the whole error;
  code that branches on specific causes should declare an enum. Reject
  `pub fn collect(...) -> Result[Counts]` at the declaration. Don't wait
  for an importer to break after a private edit.
- The same ownership rules cover every alternative. If a parser returns
  a detail pointing into `line`, reject propagation at that `?`: **the
  cursor owns these bytes and is released when `collect` returns. Keep
  the byte offset or copy the detail before returning.** Inferring the
  error type cannot infer a new loan from a local. A borrowed input still
  needs a declared `from` if its storage can back a returned error.

The last rule is a real difference from direct reporting in `main`.
The entry point can print borrowed details before cleanup. Extracting a
helper may require changing the error representation. Silently copying or
dropping the detail to make extraction compile would break the contract.

## Is this simpler than a library solution?

| Alternative | What the programmer pays |
| --- | --- |
| Explicit enum for every helper | Predictable public shape, but the private scan needs three tags and three mappings even when no caller uses them. |
| One owned diagnostic type | Stable size if boxed, but construction may allocate. A fixed-size diagnostic needs a policy for arbitrary payloads. |
| Infer all failures from unmarked calls | A private edit can add an early exit without changing the call. Storing an outcome becomes a special operation. |
| Infer only the error in a private `Result` | Preserves visible exits and payloads. Adds type inference, layout variation and a distinction between private and public signatures. |

The [Zig and Rust controls](../comparisons.md#what-can-inferred-errors-preserve)
exercise those tradeoffs separately. They don't validate an inferred
payload union in Vero. Keep the explicit form available even in private
code. The large-payload control is a reason not to infer storage policy.
Adding a 4 KiB diagnostic grew one stored Rust result from 32 to 4,104
bytes. Boxing just that detail kept the result small but moved a possible
allocation onto a failure path. Prefer an offset into retained input or
an existing owner when that is the information the caller needs. A tool
should show the inferred alternatives and their contribution to layout at
the helper, not silently box them. The remaining question is how useful
those diagnostics are when a new failure crosses several helpers.
