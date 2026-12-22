# Learn Vero

Start with a line of meter readings. By chapter 6 you'll have split a
program into modules, tested its error paths and used a channel to hand
an owned batch to another task.

[Install Vero and LLVM 23](../../README.md#quick-start). In an empty
directory outside a package, save one program at a time as `main.vro`:

```sh
vero check main.vro
vero fmt --check main.vro
vero run main.vro
```

Each program shows its expected output. Chapter 5 builds a package instead
of a single file. The buffered I/O example in chapter 6 takes input from
a pipe. Checking and formatting work without LLVM; running programs and
tests requires the native tools.

1. [A tour of Vero](01-tour.md) — parse readings, skip missing values and print a report.
2. [Ownership and views](02-ownership-and-views.md) — lend a field without copying it and update a disjoint part of its owner.
3. [Errors and cleanup](03-errors-and-cleanup.md) — trace an early exit and retry with a refused item.
4. [Generics, traits and iteration](04-generics-traits-and-iteration.md) — use the same algorithm on lists, spans and ranges.
5. [Modules and projects](05-modules-and-projects.md) — publish a small API, test it and inspect what callers see.
6. [Fast code and concurrency](06-fast-code-and-concurrency.md) — control allocation, scan a column with SIMD, buffer I/O and move work between tasks.

For a complete application, follow a transaction through
[Ledger](../../examples/ledger/README.md) or analyze multiple files in
[Logscope](../../examples/logscope/README.md). Look up API costs in the
[standard library](../stdlib/README.md) and language rules in the
[specification](../spec/README.md).
