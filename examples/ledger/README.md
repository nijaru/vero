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

## Retry a batch

`Ledger.post_batch` accepts a sequence of posting strings. It parses and
posts one at a time, checking the balance after each entry. On a returned
error it removes the new entries and restores the starting balance. The
list keeps its capacity. There is no second list or copy of the book.

- `BatchError.Posting` preserves the parsing or balance error. Fix the
  bad posting and submit the **whole batch** again, including its valid prefix.
- `BatchError.Input` preserves the source error. The store writes
  `fail .Input(take e)` because the source may return an owner, not a
  copy. The book rolls back, but
  the source does not rewind. Replay from the start of the batch, not from
  the point where reading stopped.

The [store test](src/store/store_test.vro) starts with 100 cents, rejects
two batches and retries with a 50-cent deposit and a 25-cent debit. The
final balance is 125 cents. The CLI prints only after posting succeeds;
a later output error does not undo the batch.

## Follow a posting through the package

- [vero.toml](vero.toml) sets `src` as the package root and `src/main` as
  the executable entry. [src/lib.vro](src/lib.vro) uses `pub import` to
  expose the model, ledger and batch error types. Target `src` in `vero inspect --api`
  to see that facade rather than the entry module.
- [model](src/model/lib.vro) splits the input, trims the label and amount,
  and rejects empty labels, embedded CR or LF, and zero amounts.
  `@from` wraps the integer parser’s error in `LedgerError.Amount` when
  `?` propagates it. Each `Entry` owns its label. Both copying the label
  and growing the entry list can return `LedgerError.Storage`.
- [store](src/store/lib.vro) takes ownership of the entry. If `try_add`
  detects overflow, `post` drops that entry and leaves both the balance and
  the list unchanged. `entries()` returns a `Span[Entry]` and `label()`
  returns a `Str`. Both borrow their receiver by default. The caller can
  read a label without copying it but cannot post another entry while the
  label is still in use. `vero inspect --api src` shows the inferred
  `from self` and the `Storable` requirement that `BatchError[E]` places
  on `E`. A library caller can handle a private error without reporting it.
- [main](src/main/main.vro) imports the facade, reads `std.env` arguments
  through `post_batch` and explicitly flushes buffered stdout. In
  `fn main()`, `?` reports the original error and stops the command.
  Invalid argument bytes give `Input(InvalidUtf8)`; a broken output pipe
  gives `Write`. Only the usage message belongs to the command.

`vero check src/store` checks the store and model. `vero check --all` adds
the facade and CLI. Run `vero test` for the [store](src/store/store_test.vro)
and [CLI](src/main/main_test.vro) tests, or `vero test --filter overflow`
for just the failed posting.
