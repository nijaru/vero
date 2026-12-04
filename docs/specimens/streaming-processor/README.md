# Streaming processor

[main.vro](main.vro) scans input and records a charge in parallel through
[the processor module](processor/lib.vro). Use a working-directory file
`stream.log` with lines `x`, `four`, `y`, and `seven`, in that order.
The scan totals nine bytes from the first two qualifying lines. The
accounting task records seven. Neither traversal retains a line view.

## Gate 1: scoped visits

`measure` uses an `EachStream[Str, IoError]` producer with the advancing
entry `fn each_stream(mut self, visit: (Str) -> Control) -> void ! IoError`.
With the fixture above, `find` stops on `"four"` and leaves the cursor
immediately after that line. `find_map` resumes at `"y"`, skips it,
and returns the owned length of `"seven"`. The total is `4 + 5 = 9`.

To check the visit lifetime, insert this assignment inside the first
match continuation, before it returns.

```vero
retained = line
```

The outer binding remains live across the next traversal. Copying a line
view preserves its visit dependency, which ends before the producer advances.

A user-defined `each_stream` must honor `.Stop` as soon as a visitor
returns it. Apply either change independently to a producer's `.Stop`
branch. Calling `visit` a second time rejects. Executing `fail` with an
`IoError` after the stop also rejects. The branch can clean up and
return successfully.

## Gate 3: regional captures

`scan` mutates private `input`, `charge` mutates private `accounting`, and
both read private `policy`. The caller checks disjointness through those
public receiver footprints. Replace `processor.charge(7)` in the second task.

```vero
let _ = processor.scan("stream.log")
```

Both tasks would acquire exclusive access to the same private input region. A failure to admit either task still drains
any admitted work before cleanup can reuse the processor.

## Cost and lowering

Each scan visit reads the refill buffer directly. After traversal
releases it, `defer { let _ = file.close() }` attempts close and
discards the result, producing `void`. The mock `ProgressWrite` sink accepts
`DO` and reports interruption in the same call. The retry offers only
`NE`, and the resulting accepted bytes are exactly `DONE`. No retry
allocates or copies an intermediate suffix. [Exact write progress](../../stdlib.md#exact-write-progress)
