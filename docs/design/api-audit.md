# One operation or two?

Start with the edit a caller wants to make. If only a policy changes, try
changing an argument. If the caller must now supply different evidence,
recover an owner, preserve a prefix or wait for completion, show that
change at the call. A short name isn't a substitute for a contract.

This review groups the [library reference](../stdlib.md) by intent, not
module. It compares public declarations in [library source](../../stdlib/),
[prelude and module registration](../../src/checked/check/lookup.rs),
[installed methods](../../src/checked/check/) and [special calls](../../src/checked/body/).
It is a review of families, not a compatibility promise or a claim that
every combination has run on every target.

## Where the implementation belongs

| Boundary | Evidence and decision |
| --- | --- |
| Ordinary module | [JSON](../../stdlib/json.vro) and [buffering](../../stdlib/buffer.vro) own signatures and bodies. Their callers need no special dispatch. |
| Methods on built-in types | [Core](../../stdlib/core.vro) declares sequence search and ASCII methods. The compiler grants the module ownership of the receiver types, not a special call path. The [generic test](../../tests/generics.rs) uses a non-copyable element and stops before a forbidden comparison. The [byte test](../../tests/ergonomics.rs) covers all 256 values. |
| Split declarations | [Stream registration](../../src/checked/check/io.rs) supplies Rust signatures to Vero bodies such as [exact reads](../../stdlib/read_exact.vro). This is not yet an ordinary source module. A migration must preserve named, wildcard and qualified imports, associated errors and visibility in tooling. |
| Representation or system boundary | Keep storage layout, raw allocation, OS interaction and target-specific instructions below the library. An operation that merely calls these primitives need not itself be primitive. |

## Produce a report

[Logscope](../../examples/logscope/src/output/lib.vro) used to implement
spacing, iteration over a heterogeneous pack, failure propagation and the
final newline just to print to a text sink. The table tests use a builder;
the command uses a buffered writer. The row algorithm should know neither.
Use `print(..., sep: "  ", to: mut sink)?` for both. A builder must not
accept arbitrary bytes just to receive valid text.

Removing the buffer must not force a different report signature.
Standard output, standard error, files and TCP streams implement
`TextSink` directly. Default printing uses the same stdout implementation
as an imported helper taking a text sink.

The checker chooses text when available, otherwise a byte writer. It records
that choice before specialization. A [provider compiled against Write](../../tests/variadic_packs.rs)
must not switch methods or error types when a client supplies both traits.
`print` still needs compiler support for the default destination and direct
format arguments. `Display` is the ordinary generic parameter for rendering;
it does not guarantee a retained snapshot. Use `text(line)?` to own the rendering or `text.try_build` for a sequence
of writes. A common format type still needs a caller that requires more
than generic dispatch, not just a second spelling of `Display`.

Keep `append` for adding a string without presentation, `write_str` for
implementing a sink and `write_all` for arbitrary bytes. A writer accepting
a prefix, a buffer draining, a device flushing and a file syncing are not
interchangeable. [Writer tests](../../tests/io.rs) exercise failures between
those points. Keep `discard` distinct from `into_inner`: one loses pending
bytes deliberately. Never imply that printing flushes a caller's buffer.

## Read and transform input

- **Open a file.** `std.fs` owns `File`, `SeekFrom`, `read` and `read_bytes`.
  Remove the alternate imports in `std.io`. Keep `create`, `create_new`
  and `open_append` visibly distinct: replacing an existing file, refusing
  an existing file and preserving it are consequentially different edits.
  The [filesystem caller](../../tests/stdlib_modules.rs) compares a helper's
  text read with a local byte read. Whole-file reads have a default bound;
  switching to `lines` changes both memory use and when failure is observed.
- **Consume a stream.** Keep `read`, `read_exact` and `read_line`: a short
  read, premature EOF and a delimiter are different stopping conditions.
  Use `reader.read(mut buf)` for one read and `read_exact(mut reader, mut buf)`
  for a fixed frame. Native readers use the same checked loop as custom
  readers, so wrapping a file in a buffer preserves the error distinction
  between a short frame and a failed read. If a
  [buffered line read](../../tests/stdlib_breadth.rs) reaches a fault after
  copying bytes, return the count first. The next nonempty read reports
  the fault before touching the destination. `max_by` in [query](../../stdlib/query.vro) retains
  one winner instead of collecting lines. `for line?` handles fallible pull;
  `Each`, `EachMut`, `EachTake` and `EachStream` govern distinct access or
  callback lifetimes, not four names to teach before the first loop.
- **Extract text.** [Frequency](../../examples/frequency/src/lib.vro) needs
  whitespace runs; a delimited record needs empty fields. Use `split` with
  an optional separator. Keep `split_once` and `rsplit_once` for a pair of
  slices, `find` and `rfind` for positions, `strip_prefix` and `strip_suffix`
  for a required match, and `trim` for runs. ASCII and Unicode whitespace
  are not equivalent. `Str.try_from_bytes` validates a loan; making an
  independent `Text` changes allocation and lifetime. Preserve byte APIs for
  non-UTF-8 paths, environment and arguments. Use `crlf: true` to normalize
  line endings in memory or on a stream. `Text.clone()` retains immutable
  bytes in constant time, including through a generic `Clone` bound.
- **Decode structure.** In [JSON configuration](../../tests/fixtures/e2e_apps/json_config.vro),
  `fields` validates a literal schema. [Inventory](../../tests/fixtures/inventory/src/manifest/lib.vro)
  reuses an index with `fields_with`. Keep the reusable path while schema
  checking is quadratic. A single operation must not silently rebuild it.
  Path joining and normalization operate on components, not text separators.
- **Run a process.** `status`, `output` and `stream` differ in retained data
  and early stopping. Use one `IoError`; remove the `ProcessError` synonym.
  Keep `report` distinct from `print`: it records failure status. Network
  `connect`, `accept` and datagram operations have different endpoint and
  message boundaries; don't model a packet as an arbitrary stream prefix.

## Store and change values

- **Allocate.** One `new` with a capacity option suffices for empty owners.
  `reserve` changes an existing owner; `filled` creates live elements.
  [Capacity tests](../../tests/map_gate2.rs) distinguish invalid counts from
  refusal. Keep `try_push` and `try_insert` when failure returns an unaccepted
  owner. An optional boolean cannot change the result type or tell a caller
  which owner to destroy. `try_append` on two lists instead preserves both
  lists. A recoverable outer call cannot recover a trapping argument.
- **Update a key.** [Frequency](../../examples/frequency/src/lib.vro) uses
  `entry(word)` to increment an existing count in one lookup. Previously
  `get` copied the count and `set` looked up the word again. On a miss,
  `try_insert(text(word)?, 1)` still hashes the new key, but avoids
  the extra borrowed lookup in `set`. The counter explicitly discards
  the unaccepted key and count on refusal, as [Logscope](../../examples/logscope/src/index/lib.vro)
  does for service totals. Neither operation needs a public vacant slot.
  The [router](../../tests/map_gate2.rs) shows why a writable slot is not
  a transaction: failure after assignment leaves the new service in the
  map. Frequency checks overflow *before* assigning, so the old count
  survives. A helper storing a borrowed service declares its writeback
  on both exits.
  Keep `get` for a copy that outlives the slot, `inspect` for a read
  without a copy and `remove` for transfer. Neither insertion default
  replaces the counter’s borrowed probe: both take an owned key and
  neither returns an allocation error. On a hit `entry_or_insert`
  drops an already supplied default, while
  [`entry_or_insert_with`](../../tests/stdlib_contracts.rs) skips the
  factory. On a miss both install the default before lending the slot.
- **Traverse or rearrange.** A span lends storage; a mutable span excludes
  other accesses. Keep `swap_remove` distinct from shifting, deque ends
  explicit and pool identities distinct from list indices. Table columns
  are loans, not copied lists. Set algebra is not ordered map traversal.
  Use `sort(by: ...)` for a custom order; unstable sorting may change equal
  rows and has a different scratch-space contract. A binary search requires
  sorted input. Keep lazy map/filter apart from collecting or folding.
- **Convert and calculate.** Use a radix argument for integer parsing and
  conversion. `fmt.radix` streams; `to_text` owns. Hex is familiar but a
  second function would not make a dynamic base clearer. Revisit named
  bases if repeated numeric literals obscure protocol code. Alignment uses
  direction and optional fill. Keep fixed precision separate from integer
  bases. Checked, saturating and wrapping arithmetic disagree at overflow;
  numeric conversion, truncation and bit reinterpretation disagree even on
  valid inputs. The [numeric specification](../spec/07-numerics-and-text.md)
  owns compiler-only conversions, not the formatting module.

## Wait, share and release

- **Admit work.** [Logscope](../../examples/logscope/src/main/main.vro)
  overlaps scans but merges in argument order. `spawn_with` earns a separate
  contract by returning an input on refusal, unlike dropping a captured
  owner. [Admission tests](../../tests/scope_gate3.rs) distinguish joining a
  task from draining descendants. A worker can destroy its own abandoned
  result. Require `Send` at `join`, where delivery can cross workers, not at
  admission for the result. Capture and input checks still apply.
- **Wait.** A mutex `try_lock` reports immediate contention, not allocation
  refusal. Do not infer a family of polling or timed channel methods from
  it. Cancellation interrupts a channel wait, not a ready operation.
  A cancelled send returns the unaccepted item. Closed and drained is not a
  timeout. [Channel tests](../../tests/mutex_channel.rs) cover cross-module
  errors. Keep relative sleep and absolute deadlines distinct, and don't
  substitute wall time for monotonic time. Process timeouts are a separate
  interface to review against scope deadlines.
- **Choose storage and execution.** Boxes, arenas, shared handles, weak
  upgrades and atomic operations expose different destruction, aliasing or
  ordering guarantees. FFI integer aliases encode target layout rather than
  alternate imports. SIMD masks exclude lanes; device upload, submission,
  waiting and host access cross memory or completion boundaries. Retain
  explicit operations. This review does not qualify a device backend.

## What a key update needs from the compiler

[`set`](../../stdlib/map.vro) combines a borrowed probe, checked key
creation and recoverable insertion. It needs no dedicated instruction.
[All five probes](../../src/checked/check/map.rs) accept `K.Query` for
`K: Key` and retain exact-key lookup for arbitrary hashable keys. Only
`get` needs a `Copy` value. A generic helper can now copy a value from
`inspect` or update it through `entry` without acquiring an owned key.
The [router](../../tests/map_gate2.rs) uses the same policy signature for
a named function and a closure: both can forward the service’s backing,
neither can return a view of a local temporary.

[Native lowering](../../src/backend/mlir/map.rs) probes once, then copies,
lends or retires the slot. Both insertion defaults share one operation:
it retains the vacant position while deciding whether to call the factory.
An `entry` followed by `insert` would hash twice on a miss. The
[hash counter](../../tests/stdlib_contracts.rs) checks calls to user code,
not the number of buckets examined. Insertion shares the same slot write
whether refusal traps or returns the unaccepted owners; the
[allocation ledger](../../src/backend/map_tests.rs) checks that distinction.

## Where an operation belongs

Prefer a receiver when the defining module owns the operation and the
caller already has that value. `counts.set(...)` is an ordinary library
function with a typed receiver. Importing a helper must not silently change
method resolution. Use module functions for paths, selection over arbitrary
sources and adapters without a distinguished owner. Keep defaults in the
provider. Evaluate special forms such as `of`, `print`, numeric conversions,
pack expansion and scope admission against inference, evaluation order and
lifetime requirements before copying their behavior into more intrinsics.
Names in registration code alone are not public APIs: cursor steps and
socket formatting helpers can be private implementation details.
