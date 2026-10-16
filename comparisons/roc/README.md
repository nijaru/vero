# Roc records and streaming programs

A first-party Roc implementation of the comparison CLI: `records FILE`,
`query FILE KEY`, `recover FILE`, and `pipeline CASE` (stdin). Parsing,
selection, generic refusal, accounting, row storage, buffering, and JSON
serialization run in Roc. `host.c` supplies only scalar argv/POSIX operations
and the Roc runtime allocation/error symbols; it contains no application logic.

## Build and check

Use the **[new compiler](https://github.com/roc-lang/roc/blob/main/BUILDING_FROM_SOURCE.md)**,
revision `f14c1068` (`debug-f14c1068`), built with Zig 0.17.0. This is not an old-compiler/basic-cli application.

```sh
export ROC=/absolute/path/to/roc
comparisons/roc/build.sh /tmp/vero-roc
python3 comparisons/run.py --binary /tmp/vero-roc --generated
"$ROC" test comparisons/roc/Main.roc
"$ROC" test comparisons/roc/Tests.roc

ROC_OPT=dev comparisons/roc/build.sh /tmp/vero-roc-dev
python3 comparisons/run.py --binary /tmp/vero-roc-dev --generated
```

Verified on macOS arm64, 2026-10-16: **45/45 shared cases** with both
`--opt=speed` (LLVM) and `--opt=dev` (native development backend). These commands
build standalone native executables, not launchers for the interpreter.
The two `roc test` commands also pass. macOS x64 is configured but untested;
other hosts are rejected by this build adapter. Build files and temporary host
archives stay outside the source tree. A missing compiler or failed build fails
the command; there is no alternate implementation or execution fallback.

## Model and guarantee differences

- `Records.roc` retains the input list and integer spans. It validates bytes in
  encounter order, before delimiter/EOF diagnostics. `recover` returns that
  actual list after dropping the index; it does not explicitly clone the input.
  Roc lists have persistent value semantics. Mutation-like `List.set` may reuse
  unique storage or copy shared storage; this is **not** exclusive mutable
  borrowing or a guaranteed zero-copy recovery operation.
- `Source.roc` threads one explicit source state through checkout, frame
  selection, decoding, and return. A selected item contains only its generation
  token and length, not a payload clone. The current source supplies the bytes.
  Live/generation checks reject invalid operations against that state. Because
  Roc values are persistent and tokens are copyable, keeping an older source
  value preserves a valid older snapshot; the protocol does not invalidate all
  old values or provide a static lifetime guarantee.
- The scratch **value** has four bytes. Physical allocation reuse and bounded
  allocation are not qualified. `reused` observes a sentinel surviving return
  and checkout, and `refused_identity` compares the returned lease generation;
  neither field is a backing-address comparison. This differs from the mutable
  buffer implementations even though the shared observations match.
- `Store.insert` is genuinely polymorphic: both owned rows and lease tokens go
  through the same function, and its error contains the rejected value. Row
  creation explicitly copies frame bytes into a new list. No additional frame
  payload copy is used to bypass the checkout protocol.
- Accounting is a named pure state transformation, called before insertion and
  after accepted output. The threshold factory returns a capturing predicate.
  This is explicit functional composition, not mutable callback receiver capture.
- `Writer.roc` threads live buffer/sink state through results. Its two-byte
  buffer retains exactly the unaccepted suffix after a drain failure, including
  a short write that accepts a byte and fails in the same call. Empty-buffer
  completion retries still call flush. Body failure does not flush.
- Completion holds a **real duplicated stdin descriptor** as the success
  resource. On simulated flush failure, the generic effectful completion helper
  calls its supplied destroy callback; the observed count comes from successful
  host `close`, and the error retains the live buffer. This does not establish
  linear descriptor ownership: Roc handles here are copyable scalar values.

Raw host output uses unbuffered writes and ignores SIGPIPE. A closed stdout
therefore reaches Roc as an actual I/O failure, producing status 1 and
`io error\n` on stderr. Input reads stop at 1 MiB plus one sentinel byte.
The byte-at-a-time host boundary favors a small auditable adapter, not speed.

The focused tests cover failure while draining old pending bytes (zero new
acceptance), cumulative accepted-prefix accounting, empty-buffer flush retry,
selected-item return through generic refusal, and body-error cleanup without
flush. Shared cases cover parser offsets, retained input, threshold changes,
row refusal, read errors, completion, and real stdout errors.

For Vero, the useful contrast is that explicit functional state makes failure
ownership and progress visible without manufacturing Rust-shaped receiver
splits. It also changes the storage/lifetime contract: equal traces do not imply
exclusive borrowing, physical buffer reuse, or deterministic release of arbitrary
Roc values. No performance, OOM, general soundness, or Vero-execution claim follows.
