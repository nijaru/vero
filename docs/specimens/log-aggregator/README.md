# Log aggregator

[main.vro](main.vro) gives one report slot to each of two scoped tasks.
Each task calls [the tally module](tally/lib.vro) to stream a file and
count lines whose first byte marks info (`I`) or error (`E`).

## Expected behavior

Use these two files in the program's working directory.

```sh
printf 'I boot\nE timeout\nI retry\n' > north.log
printf 'E refused\nI ready\n' > south.log
```

After both workers drain, stdout contains `I 3` and `E 2` on separate lines.
The tally module attempts explicit close on normal and error exits and
discards the close result in a void defer. Open and traversal failures
propagate as typed errors.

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
The report list uses hosted `push`, which traps on allocation refusal.
The source uses a read-mode `File.open(path)` and `(error, item)` for push
refusal. [Allocation and refusal](../../stdlib.md#allocation-and-refusal)
