# Log aggregator

[main.vro](main.vro) spawns two scoped tasks and joins their handles for
the results. Each task calls [the tally module](tally/lib.vro) to stream a
file and count lines whose first byte marks info (`I`) or error (`E`).

## Expected behavior

From this directory, create two input files and run the package:

```sh
printf 'I boot\nE timeout\nI retry\n' > north.log
printf 'E refused\nI ready\n' > south.log
vero run
```

After both joins, stdout contains `I 3` and `E 2` on separate lines.
`File` attempts a best-effort close in `Drop` after the line cursor ends.
Open failures and traversal failures become `.File` errors. If an
admission error or a joined task's error propagates out of the scope,
the exit requests cancellation before scope-local cleanup, then drains
the remaining admitted work with task loans protected.

Both final totals are checked before either line is printed. A merged
total of `int.max + 1` in either category returns `.Log(.InvalidCount)`
without printing a partial report. An empty category can contribute zero.

## Gate 2: projected updates

Before spawning either task, `main` calls `check_projection_cleanup`.
The tally module’s exported `Tally.entry_mut` accessor forwards a map
entry and uses `defer` to count each release. The importing module's
`write_then_check` acquires the entry through this public accessor
and exercises two exits through `?`.

- `checked_total`, also used by `add`, rejects an existing count of
  `-1` before doing arithmetic or writing. The original count remains
  `-1`.
- An existing count of `2` is incremented to `3` before the caller
  propagates a limit error. The completed write survives.

After each error the caller immediately inserts a new key and checks that
the release counter advanced exactly once. Insert this line immediately
before the assignment to `n` in `write_then_check`.

```vero
counts.set(level, 0)?
```

The structural update conflicts with the projection still needed by `n`.

## Storage and refusal

Each task borrows one line at a time and keeps at most two map entries.
`Tally.add` uses [`entry_or_insert`](../../../docs/stdlib/collections.md#map-entries)
to look up the level once and start a missing count at zero. If growth
fails, `catch e => fail .Allocation(e)` wraps the allocation error.
The `?` inside the block propagates an invalid count. No partial totals
are printed.

The line reader owns a separate refill buffer. Refusal there reaches
the caller as `.File(.Read)`, just like a failed read. The sample files
exercise neither refusal.
