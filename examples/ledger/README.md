# Ledger: a multi-module Vero package

Ledger reads `label:cents` arguments in order. Use positive integer cents for
credits and negative cents for debits. It validates the whole batch before
printing anything. Each run starts with an empty ledger.

After [installing Vero](../../README.md#install-and-run), run these commands
from `examples/ledger`:

```sh
vero check --all
vero fmt --check
vero test --list
vero test
vero inspect --api src
vero build
vero run -- deposit:1250 lunch:-475
```

`vero build` writes `build/bin/ledger`. The last command prints:

```text
deposit: 1250 cents
lunch: -475 cents
balance: 775 cents
```

Try `vero run -- deposit:1250 lunch:4.75`. The decimal point is invalid in
integer cents. The command writes `Posting(Amount(InvalidDigit))` to stderr,
prints no entries and exits with status 1.

## Follow a posting through the package

- [vero.toml](vero.toml) sets `src` as the package root and `src/main` as
  the executable entry. [src/lib.vro](src/lib.vro) uses `pub import` to
  expose the three types the CLI needs. Target `src` in `vero inspect --api`
  to see that facade rather than the entry module.
- [model](src/model/lib.vro) splits the input, trims the label and amount,
  and rejects empty labels, embedded CR or LF, and zero amounts.
  `@from` keeps the integer parser's error inside `LedgerError`. Each
  `Entry` owns its label.
- [store](src/store/lib.vro) checks for balance overflow before appending
  the entry to a `List`. `entries()` returns a `Span[Entry] from self`:
  the caller can read the list without copying it but cannot post another
  entry while the view is still in use.
- [main](src/main/main.vro) imports the facade, reads `std.env` arguments
  and explicitly flushes a buffered stdout writer so an output failure
  reaches the caller.

`vero check src/store` checks just the store and its imports. `--all` also
checks modules outside the selected import graph. Only `vero test` includes
[store_test.vro](src/store/store_test.vro) and [main_test.vro](src/main/main_test.vro)
in the test build. Try `vero test --filter overflow` to run just the
failed-posting case.
