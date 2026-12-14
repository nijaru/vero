# Ledger: a multi-module Vero package

Ledger starts each run with an empty book. Pass one `label:cents` argument
per posting, positive for credits and negative for debits. Ledger prints
the entries in order and the balance only if every posting succeeds.

After [installing Vero](../../README.md#install-and-run), run these commands
from `examples/ledger`:

```sh
vero check src/store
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

Try `vero run -- deposit:1250 lunch:4.75`. The amount must be an integer.
The command writes `Posting(Amount(InvalidDigit))` to stderr and exits with
status 1. It writes nothing to stdout, not even the valid deposit.

## Follow a posting through the package

- [vero.toml](vero.toml) sets `src` as the package root and `src/main` as
  the executable entry. [src/lib.vro](src/lib.vro) uses `pub import` to
  expose the three types the CLI needs. Target `src` in `vero inspect --api`
  to see that facade rather than the entry module.
- [model](src/model/lib.vro) splits the input, trims the label and amount,
  and rejects empty labels, embedded CR or LF, and zero amounts.
  `@from` wraps the integer parser’s error in `LedgerError.Amount` when
  `?` propagates it. Each `Entry` owns its label.
- [store](src/store/lib.vro) takes ownership of the entry. If `try_add`
  detects overflow, `post` drops that entry and leaves both the balance and
  the list unchanged. `entries()` returns a `Span[Entry] from self`: the
  caller can read the list without copying it but cannot post another
  entry while the view is still in use.
- [main](src/main/main.vro) imports the facade, reads `std.env` arguments
  and explicitly flushes a buffered stdout writer so an output failure
  reaches the caller.

`vero check src/store` checks the store and model. `vero check --all` adds
the facade and CLI. Run `vero test` for the [store](src/store/store_test.vro)
and [CLI](src/main/main_test.vro) tests, or `vero test --filter overflow`
for just the failed posting.
