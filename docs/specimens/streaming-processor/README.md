# Streaming processor

[main.vro](main.vro) scans input and records a charge in parallel through
[the processor module](processor/lib.vro). Run it from this directory:

```sh
printf 'x\nfour\ny\nseven\n' > stream.log
vero run
```

The processor uses a three-byte threshold. The scan finds two qualifying
lines, totaling nine bytes. The accounting task records seven. The program checks both
totals and the retry below, then exits without printing.

## Gate 1: scoped visits

`measure` uses an `EachStream[Str, IoError]` producer with the advancing
entry `fn each_stream(mut self, visit: (Str) -> Control) -> void ! IoError`.
With the fixture above, `find` stops on `"four"` and leaves the cursor
immediately after that line. `find_map` resumes at `"y"`, skips it,
and returns the owned length of `"seven"`. The total is `4 + 5 = 9`.

To check the fixture's remaining input, insert this loop after the
`find_map` call in `measure`. The cursor is at EOF, so the body has no
visits. The suffix `?` propagates a traversal error from the loop.

```vero
for _ in mut lines {
    assert(false)
}?
```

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

Both tasks would acquire exclusive access to the same private input
region. The admitted tasks return `void`. If the second spawn fails and
its error leaves the scope, exit requests cancellation before scope-local
cleanup, then drains the first task with its loans protected. The caller
can reuse the processor after the drain. A scan error takes a different
path: the first task stores its `Result` in `scanned`. The caller handles
it only after both tasks have drained.

## Cost and lowering

Each scan visit reads the refill buffer directly. After traversal
releases the cursor, `File` attempts a best-effort close in `Drop`.
The mock `ProgressWrite` sink accepts `DO` and reports interruption in
the same call. `deliver` advances the offset before handling the error,
so its one retry offers only `NE`. The sink ends up with `DONE`. No retry
allocates or copies an intermediate suffix. [Exact write progress](../../stdlib.md#exact-write-progress)
