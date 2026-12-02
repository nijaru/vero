# Mojo comparison programs

Native CPU Mojo implementations of `records FILE`, `query FILE KEY`,
`recover FILE`, and `pipeline CASE`, following the shared
[comparison contracts](../README.md). Python runs the independent oracle only;
there is no Python interop or other comparison executable behind this program.

## Build and check

Requires Mojo 1.2.0 and its runtime. `build.sh` uses `MOJO`, then `mojo` on PATH,
then `$HOME/.pixi/bin/mojo`. Missing tools and failed builds are errors. The output
must be an absolute path outside the checkout; the script builds with `-O3`.

```sh
work=$(mktemp -d)
export MOJO="$HOME/.pixi/bin/mojo"
comparisons/mojo/build.sh "$work/records"
python3 comparisons/run.py --binary "$work/records" --generated
comparisons/mojo/test.sh
```

The shared runner also builds and checks this port with
`python3 comparisons/run.py --language mojo --generated`; `--binary` checks an
already-built executable. `test.sh` builds its native tests with `-O0` and `-O3`
in a temporary directory, then checks the intended rejection reasons for
moved-owner recovery and an aggregate-field callback capture. It cleans up its
build artifacts.

To check the unoptimized CLI independently:

```sh
"$MOJO" build --Werror -O0 comparisons/mojo/main.mojo -o "$work/records-O0"
python3 comparisons/run.py --binary "$work/records-O0" --generated
```

Formatting uses the installed compiler:

```sh
"$MOJO" format comparisons/mojo/*.mojo comparisons/mojo/controls/*.mojo
```

Rerun on 2026-12-02 UTC: macOS arm64, Mojo **1.2.0 (2016d0cd)** and
Python **3.15.2**. The Unix shim now passes C-width file descriptors to
`read` and `write`. Without that change, Mojo 1.2.0 rejects the old declaration
as conflicting with the standard library. The original 2026-10-16 run used
Mojo 1.1.0 and its ABI. Both runs were native CPU, not GPU qualification.

| Route | Result |
|---|---|
| CLI `-O3`, `build.sh`, shared runner `--generated` | 45/45 pass |
| CLI `--Werror -O0`, shared runner `--generated` | 45/45 pass |
| `test.sh`, native tests at each optimization level | 7/7 pass at each level |
| `controls/recover_live_view.mojo` | Compile rejection: `use of uninitialized value 'index'` |
| `controls/field_capture.mojo` | Compile rejection: aliased mutable `values` / `account` arguments |
| `controls/owned_capture.mojo`, `-O0` | Pass: destruction counts 0 while live, 1 after destruction |
| Same owned-capture control, `-O3` | **Fails:** counts 1 while live, 2 after destruction |

The focused tests cover selected-frame identity and busy-pool refusal, stored
lease cleanup, same-allocation recovery and a live alias observing in-place
mutation, earlier short success followed by a same-call error prefix, zero
progress, failed drains accepting zero new input, body failure without flush,
and success/sink lifetimes across completion. The lifetime sink checks that the
returned success is still alive during flush and that a failed completion retains
its owned sink until the error is destroyed.

The native executable links `libKGENCompilerRTShared.dylib` and macOS `libSystem`;
it is not a hermetic executable independent of the installed Mojo runtime.
Other operating systems, compiler versions, native OOM recovery, concurrency,
and external durability are not qualified.

## Ownership and interface differences

- `records.mojo` owns one input `List[UInt8]` and an offset index. Entries contain
  borrowed `Span`s; `into_bytes` consumes the index and moves the original input.
  The recovery CLI ends its query before consuming that owner. Origins reject the
  included moved-owner/live-view control, but do **not** freeze the backing bytes:
  the native live-view test mutates the still-owned input and observes the change
  through an earlier view. No dangling storage is executed.
- `source.mojo` uses explicit reference-counted pool handles. A noncopyable lease
  **owns the checked-out scratch list**, retains the pool state, and returns the
  actual list in `__deinit__`. A frame's decoded payload really borrows that list.
  The generic selected-item filter returns the unchanged frame, releasing rejected
  frames before retry. `Source.Item` is a fixed associated type, not an
  origin-indexed lending family; another checkout with a live frame fails at
  runtime. The common `borrowed_refusal` driver therefore exercises an owned,
  moved lease rather than a source-exclusive static borrow.
- `Bounded[T]` accepts movable, noncopyable resources and returns the actual
  refused `T`. The refusal driver checks the scratch allocation's identity,
  mutates the refused lease, destroys it, and checks the same allocation back out.
  `Record.own()` explicitly copies selected payload bytes into a row. The row type is
  `Copyable`; the owned part is the payload allocation, while the noncopyable owner
  is the lease.
  Frame iteration and selected-item return do not clone payloads.
- Pool and memory-sink `.copy()` calls copy reference-counted **handles**, not
  bytes. Shared mutable protocol state is intentional and single-threaded. The
  scratch has four bytes, the output buffer two, and the memory sink eight, but
  heap-backed lists, reference counts, row payload copies, strings, and runtime
  allocations are not an exact bounded-native-allocation equivalent. `Policy`
  refusal is not native allocation failure.
- `output.mojo` uses nominal writer traits and typed errors carrying accepted
  progress. `write_all` accumulates earlier successes plus an error's prefix;
  draining retains only the unaccepted suffix. Failed completion moves the actual
  buffer and sink into its error. Retry consumes that error; ordinary destruction
  never flushes. The memory sink short-writes one byte per call by default.
- `process.mojo` composes the generic source/filter, per-item helper, forwarding
  wrapper, named `Audit.account` callback and consuming completion helper. The
  concrete decoder exposes a borrowed record; the generic `Message` boundary
  exposes header inspection, owned-row conversion and checksum operations rather
  than pretending to support every possible origin-indexed decoded type.

## Owned-capture limitation

This separate executable preserves an optimization-sensitive failure of the
captured-owner route through the actual generic completion helper:

```sh
"$MOJO" build -O0 -I comparisons/mojo \
  comparisons/mojo/controls/owned_capture.mojo -o "$work/capture-O0"
"$work/capture-O0"
"$MOJO" build -O3 -I comparisons/mojo \
  comparisons/mojo/controls/owned_capture.mojo -o "$work/capture-O3"
"$work/capture-O3" # exits 1: destructor count 2, expected 1
```

The closure moves in `Optional[Guard]`, takes its actual value, and returns it
through `with_buffer`. Guard owns no counter allocation: it holds an origin-tracked,
non-owning Pointer to an Int kept alive through both observations. Repeated guard
destruction therefore cannot free the measurement storage. The guard is Movable,
not Copyable, and no custom FFI or manual deallocation implements this control.

At `-O0`, the live/final destruction counts are 0/1. At `-O3`, they are 1/2: one
destruction before the explicit end of the returned success, another afterward.
Both counts are asserted, not corrected or reconstructed. This optimization-sensitive
lifecycle failure is not qualified as a safe captured-owner transfer; the control
keeps its failing assertions. The passing application completion driver constructs
its returned guard inside the callback instead. That guard is genuinely held by
`with_buffer` and destroyed once on completion failure. No counter is corrected
or reconstructed to conceal the failing route.

## Consequences for Vero comparisons

The application outcomes do not establish equivalent static guarantees. Native
origins, movable values, deterministic destruction, typed failure ownership and
runtime pool refusal cover different parts of the contract. In particular,
returning a selected frame through generic helpers works here without cloning,
but checkout exclusion comes from pool state, not a source borrow.

The processor uses separate source, stats and audit parameters. An aggregate
receiver whose accounting closure captured a mutable field is rejected in
[`controls/field_capture.mojo`](controls/field_capture.mojo): the capture carries
the receiver's origin into calls also mutating its other fields. Extracting `run_processor` gives those parameters independent call
origins; it avoids synthetic work records or copying application state. This is a
concrete helper/capture composition question for Vero, not a reason to compare
parameter-mode spellings or boilerplate counts.

Typed completion errors usefully carry the live failed owner. Consuming methods
extract their fields without rebuilding state, and the lifetime tests check both
success transfer and failed completion. The owned-capture counterexample shows
why whole-caller resource checks matter beyond matching final JSON. None of these
results executes Vero's intended pipeline, proves general soundness, or establishes
performance or allocation superiority.

Current primary references used alongside installed-compiler checks:
[closures](https://mojolang.org/docs/manual/functions/closures/),
[origins and references](https://mojolang.org/docs/manual/values/lifetimes/),
[pointers and reference counting](https://mojolang.org/docs/manual/pointers/),
[FFI](https://mojolang.org/docs/std/ffi/), and
[file I/O](https://mojolang.org/docs/std/io/file/FileHandle/).
`host.mojo` is the small trusted Unix boundary: stdlib file opening/closing,
bounded raw reads (1 MiB plus one sentinel), complete raw output writes, SIGPIPE
ignore, and process status. The libc calls use C-width file descriptors and
machine-width byte counts. Parsing, selection, storage, accounting, recovery
and retry are Mojo code.
