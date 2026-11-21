# Rust records and lending pipeline

A std-only, Edition 2024 implementation of the [shared protocol](../README.md).
Records retain one input allocation plus key/value offsets. The pipeline borrows a
four-byte scratch buffer through a returning lease, filters decoded views, copies
selected payloads into owned rows, and completes a two-byte buffered writer.

From the repository root:

```sh
out=$(mktemp -d)
comparisons/rust/build.sh "$out/records"
printf 'a=old\n' > "$out/input"
"$out/records" records "$out/input"
"$out/records" query "$out/input" a
"$out/records" recover "$out/input"
printf '\002\001\012\002\000\003\002\001\024' | "$out/records" pipeline success
python3 comparisons/run.py --binary "$out/records"
comparisons/rust/test.sh "$out/checks"
# Separate experimental checker; never used to build the application:
comparisons/rust/test.sh "$out/experimental" --polonius
```

Both scripts require an absolute destination. Build products and diagnostic logs
stay there, not in the source tree. No Cargo workspace, dependency download, toolchain change or installation is needed.

## Structure and guarantees

- `src/records.rs`: bounded read (1 MiB plus one sentinel), ASCII validation,
  offset index, first-match lookup and consuming input recovery. Entries borrow the
  index, not the search key. The recovery test checks the original allocation's
  address and uses a search key whose local scope has already ended.
- `src/source.rs`: generic `Pool<T>`/`Lease<T>`, `Drop` return, consuming detach,
  `Source` with a GAT, `Message`, and framed decoding. Decode reborrows through the
  frame; it cannot export the longer backing-storage origin. The free decode helper
  preserves the same result relationship. All backing arrays remain physically alive.
- `src/store.rs` and `src/processing.rs`: generic `Store<T>` with the actual refused
  owner, fallible reservation, explicit owned-row copying, selection, accounting and
  post-accounting checksum. `Processor` captures its exclusive receiver into the
  consuming completion callback, then borrows disjoint fields for generic processing;
  no Work wrapper or split factory is needed. A captured scalar threshold factory and a nominal
  `Accounting::call` work through an `FnMut` closure adapter. Stable Rust does not
  make a type callable merely because it has an inherent method named `call`.
- `src/writer.rs`: acceptance counts include error prefixes; draining retains only
  the unaccepted suffix. Completion errors return the live buffer. Empty pending
  bytes still require downstream flush. Body errors discard pending bytes without
  flushing; completion errors destroy the held success exactly once.
- `src/drivers.rs` and `src/main.rs`: observations and the CLI. JSON snapshots may
  copy bytes, but processing has no hidden frame copies. The borrowed-refusal driver
  compares the rejected lease's actual backing address before mutating it.

Safe exclusive borrows prevent a second source borrow while an earlier frame is
still needed. `#![forbid(unsafe_code)]` applies to every crate. Lease return makes
its pool reusable, not the backing array independently accessible. Forgetting a
lease can strand the pool's item; destructors are not an unconditional liveness
promise. The parser's offsets avoid a self-referential owner but require range
metadata and indexing. Each retained row allocates and explicitly copies its payload.
`try_reserve` preserves the actual row on allocation refusal; the policy fixture
neither simulates nor qualifies native OOM. CLI/index allocations retain ordinary
Rust allocation behavior. These are application comparisons, not performance results.

## Reload and retained snapshots

The records tests compare caching two copied values with retaining two Rc owners
of an old index. Both parse a replacement before publishing it, preserve current/cache
state on syntax refusal, and keep old results independent of a successful replacement.
A Weak probe observes the old version remaining live until its last strong owner is
dropped. Another control checks that failed `Rc::try_unwrap` returns the actual
shared owner; uniqueness then permits recovery and mutation of the original input
allocation.

The Rc control retains the entire index, not only an immutable byte range. The copied
cache retains seven selected payload bytes rather than the 8192-byte old input.
These are logical payload/liveness observations, not allocation counts or measured
resident/peak memory. The [comparative review](../contracts.md#native-reloadcache-controls)
owns their design interpretation and the distinction between a diagnostic and
returning rejected input bytes.

The generic composition control adds a cache/callback fork, both accepted and
refused, with a written `T: Clone` operation at that fork. Its observer borrows
unknown T; its deferred-reader factory owns T without requiring Clone. A plain
non-Clone Index can therefore be read repeatedly through an owning closure.
Releasing cache/refusal owners leaves the reader usable; dropping the final reader
ends the observed Rc version lifetime. See the
[acquisition comparison](../contracts.md#snapshot-acquisition-through-helpers-and-captures)
for the distinct implicit-copying alternatives.

## Anonymous result-family control

The separate [positive control](controls/default_family.rs) forwards a generic
factory at u64 and a non-Clone record with owned text and a borrowed destruction
log. Repeated results at the same provider/type application have the same type;
threshold ownership survives until each closure is dropped, without boxing the
callback or requiring static input. The [negative control](controls/default_family_universal.rs)
tries to return that closure as an arbitrary caller-selected F and rejects E0308.
This distinguishes a provider-associated family from a universal caller choice.

From the repository root, with the same stable rustc identified below:

```sh
out=$(mktemp -d)
trap 'rm -rf "$out"' EXIT
rustfmt --edition 2024 --check comparisons/rust/controls/default_family*.rs
for optimization in 0 2; do
  rustc --edition=2024 -D warnings -C opt-level=$optimization \
    comparisons/rust/controls/default_family.rs -o "$out/family"
  "$out/family"
done
if rustc --edition=2024 -D warnings comparisons/rust/controls/default_family_universal.rs \
    -o "$out/universal" 2>"$out/diagnostic"; then
  echo 'unexpected universal-F acceptance' >&2
  exit 1
fi
grep 'error\[E0308\]' "$out/diagnostic"
```

Verified on 2026-11-13, debug and optimized, macOS arm64. These programs have **no
value defaults**. They test anonymous associated return families, applied identity
and capture cleanup—not Vero's callable projection, omission inference, source
expressibility or allocation performance. The log uses explicit RefCell mutation;
its observations do not establish Vero's static borrowing implementation.

## Returning-filter boundary and results

Verified on **rustc 1.99.1 (58cf8f9c3 2026-10-13)**, LLVM 23.1.1,
`aarch64-apple-darwin`; rustfmt 1.10.0-stable, Clippy 0.1.99, Python 3.15.2.
Stable gates and the reload/cache controls were rechecked on 2026-11-03. The opt-in
Polonius results below are retained earlier evidence, not a rerun of that route.
Builds use `--edition=2024 -C opt-level=2 -D warnings`, ordinary safe indexing and
unwinding; no target-specific tuning. Debug checks use rustc defaults with
`--edition=2024 -D warnings`.

| Check | Result |
|---|---|
| Shared CLI cases, optimized and debug builds | **45/45 each**, including generated inputs |
| Focused library tests, optimized and debug | **10/10 each** |
| rustfmt, library/CLI/test Clippy, `sh -n` | Passed |
| Stable `controls/returning_filter.rs` | Expected **E0499** |
| Stable `controls/live_frame.rs` | Expected **E0499** |
| Explicit `RUSTC_BOOTSTRAP=1 rustc -Zpolonius` returning filter | Compiled and ran |
| Same experimental checker, live-first-frame/second-next | Expected **E0499** |

The returning filter is checked once over unknown `S::Item<'s>` with only
`Source`/`Message` and predicate bounds: no Copy, Clone, static or family-equality
restriction. Stable reports that `source.next()` borrowed `*source` in the previous
loop iteration, because returning the accepted item requires that borrow for `'s`.
This is the exact rejected formulation, **not a claim of impossibility in Rust**.
The stable application instead processes each selected item inline; its passing
cases do not qualify a generic selected-item-returning API.

The opt-in Polonius control uses the same library, returns and inspects actual
accepted items `[10,20,30]` through a generic forwarding wrapper, retries after
rejected frames and a decode error, and observes six frames and seven checkout/return
pairs. That result qualifies only this external experimental route. The independent
live-frame control tries a second `next` before decoding the first; both checkers
reject the real retained loan. Neither control executes invalid aliasing.

For Vero, the [returning-filter mutation](../../docs/specimens/streaming-pipeline/mutations.md)
is a separate check: an opaque accepted-item return must compose with rejected-item
cleanup and retry. The processing loop itself decodes each item once and does not
need that returning interface. Rust's successful helper,
field-splitting and nominal-adapter paths also separate ordinary library refactors
from that checker limitation. Writer progress is another independent contract.
The writer tests now enumerate every single-attempt schedule for prefixes of one
six-byte message, plus the first buffered drain, followed by repaired-sink retries
and one downstream flush failure. They check exact bytes, cumulative error progress,
zero-progress refusal and the distinction between old drain/new input coordinates.
The earlier two selected schedules are included rather than kept as duplicate tests.
See the [symbolic obligations and exact native bounds](../contracts.md#writer-progress-invariants-and-native-schedules)
for the separate idealized Z3 model; no model is extracted from these Rust bodies.
Vero's specimen remains design-only; these results do not qualify its compiler,
prove soundness, or cover platform writers or native allocation exhaustion.
