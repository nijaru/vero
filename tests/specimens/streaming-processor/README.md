# Streaming processor

[main.vro](main.vro) scans input and records a charge in parallel through
[the processor module](processor/lib.vro). Run it from this directory:

```sh
printf 'x\nfour\ny\nseven\n' > stream.log
vero run
vero test
```

The processor uses a three-byte threshold. The scan finds two qualifying
lines, totaling nine bytes. The accounting task records seven. The program checks both
totals and the retry below, then exits without printing.

## Gate 1: resumable cursor search

`measure` uses a `Cursor[Result[Str, IoError]]` cursor with the advancing entry
`fn next(mut self) -> Result[Str, IoError]? from self`. With the fixture above,
`for item in mut lines` stops on `"four"` and leaves the cursor just
past it. The next traversal resumes at `"y"`, skips it and records the
length of `"seven"`. The total is `4 + 5 = 9`.

Try saving the first matching `Str` outside the body and reading its
length after the second traversal. The checker rejects this: advancing
`lines` can reuse the backing buffer. Keeping the integer length
works because it no longer depends on the buffer.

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

The mock sink accepts `DO` and reports an interruption in the same call.
[`write_all_progress`](../../../docs/stdlib/io.md#exact-write-progress) reports both
the error and the two accepted bytes. The caller decides which errors
allow a retry: `deliver` offers `NE` once for an interruption, but never
retries a full sink. If the retry fails, the returned count includes both
attempts. The [tests](main_test.vro) also cover a stalled writer and an
error reported with the last byte.
