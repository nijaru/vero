# Log aggregator

[main.vro](main.vro) spawns two scoped tasks and joins their handles for
the results. Each task calls [the tally module](tally/lib.vro) to stream a
file and count lines whose first byte marks info (`I`) or error (`E`).

## Expected behavior

Use these two files in the program's working directory.

```sh
printf 'I boot\nE timeout\nI retry\n' > north.log
printf 'E refused\nI ready\n' > south.log
```

After both joins, stdout contains `I 3` and `E 2` on separate lines.
`File` attempts a best-effort close in `Drop` after the line cursor ends.
Open failures and traversal failures become `.File` errors. If an
admission error or a joined task's error propagates out of the scope,
the exit requests cancellation before scope-local cleanup, then drains
the remaining admitted work with task loans protected. The hosted
registrar is `Share`. A child may borrow it to query or request
cancellation or admit descendants that join the same drain.

Both final totals are checked before either line is printed. A merged
total of `int.max + 1` in either category returns `.Log(.InvalidCount)`
without printing a partial report. An empty category can contribute zero.

## Gate 2: projected updates

The tally module's exported `Tally.entry_mut` accessor forwards a map
entry and records each release. The importing module's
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
counts.insert(level, 0)
```

The structural update conflicts with the projection still needed by `n`.

## Cost and lowering

Line views borrow the refill buffer for one visit. The small batch buffer
stores one byte per accepted record and flushes every 64 records. If
`try_push` refuses growth, the returned byte takes the immediate tally path.
The source uses a read-mode `File.open(path)` and `(error, item)` for push
refusal. [Allocation and refusal](../../stdlib.md#allocation-and-refusal)
