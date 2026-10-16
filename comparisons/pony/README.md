# Pony records and streaming comparison

A multi-file Pony implementation of the [shared comparison boundary](../README.md).
Records retain their original byte array and an offset index; the streaming path
uses a reusable four-cell source, an item-returning generic filter, generic policy
refusal, named accounting and a two-byte buffered writer. All observations are
computed by the Pony application, not supplied by host helpers or golden traces.

## Build and check

Requires **Pony 0.76.0** and its native toolchain on a POSIX host. No packages or
installation step are needed. From the repository root:

```sh
out=$(mktemp -d /tmp/vero-pony.XXXXXX)
sh comparisons/pony/build.sh "$out/program"
python3 comparisons/run.py --binary "$out/program" --generated
sh comparisons/pony/build.sh "$out/tests" tests
"$out/tests"

printf 'a=old\n' > "$out/input"
"$out/program" records "$out/input"
"$out/program" query "$out/input" a
"$out/program" recover "$out/input"
printf '\002\001\012\002\000\003\002\001\024' | "$out/program" pipeline success
```

`build.sh` accepts an absolute destination outside the repository. The executable
and Pony's emitted LLVM bitcode files go in its parent directory. It uses the
compiler's default optimized route; `PONYC=/absolute/ponyc` selects the compiler.
A missing compiler or failed build fails rather than selecting another runtime.

The debug route uses the same source:

```sh
ponyc --debug --output "$out" --bin-name debug-program comparisons/pony
python3 comparisons/run.py --binary "$out/debug-program" --generated
ponyc --debug --output "$out" --bin-name debug-tests comparisons/pony/tests
"$out/debug-tests"
sh -n comparisons/pony/build.sh
```

Verified on Darwin arm64 with Pony **0.76.0-8315d082d**, LLVM **23.1.3**, Apple
Clang **21.0.0** and Python **3.15.0**: **45/45 shared cases and the focused
controls pass in optimized and debug builds**. Other platforms and versions are
unqualified.

## Execution and representation

- `host.pony` isolates native descriptor FFI. Reads request no more than 1 MiB plus
  one sentinel, including stdin. The byte array's allocated capacity can exceed its
  logical size because Pony rounds allocations. Interrupted operations retry;
  Pony's potentially nonblocking stdin retries temporary unavailability. Descriptor
  output loops over partial writes, has no unflushed userspace buffer, and ignores
  POSIX SIGPIPE. The closed-socket corpus case checks status 1 and exactly
  `io error\n` on stderr, rather than a runtime crash report.
- `records.pony` scans bytes in encounter order, retains spans rather than copied
  fields, and searches for the first matching key. `recover_bytes` invalidates the
  index methods and returns the very same `Array[U8] ref`; mutation and reparsing
  make no input clone. Output strings are observation copies, not retained-index
  backing. Recovery does not create an exclusive reference or invalidate arbitrary
  aliases to that array.
- `source.pony` keeps a single four-element scratch array. A live lease and
  generation ticket guard checkout, access and return. Closing the available pool
  detaches its actual array and clears its retained slot; the final sentinel-byte
  observation happens afterward. The framed source copies
  each packet into that array, not into a fresh frame payload. `Source[A]` and
  `Message` let `Select[A]` return the actual selected item through a generic retry
  loop. Rejects and decode errors return their resource before retry/return.
- `process.pony` implements generic `Store[A]`/`Bounded[A]` refusal and a generic
  processor. The store accepts aliasable types (`Any #alias`), not an isolated
  `iso` ownership transfer; refusal returns the actual argument. Selected `Row`
  construction explicitly copies payload bytes into owned row storage. The
  processor uses a read-only `Decoded box` predicate and a mutable captured
  accounting closure calling `Audit.account`. The original payload remains live
  through both accounting calls and the checksum helper.
- `writer.pony` keeps at most two pending bytes in an array; its physical allocation
  can be larger than two bytes. `Progress` is immutable and includes acceptance on
  error. Draining accumulates prior successes, retains only the unaccepted suffix,
  and accepts zero new bytes when an old drain fails. Failed completion keeps the
  live buffer; empty retry still flushes. `Held[A]` separates arbitrary successful
  values from body errors, and completion explicitly destroys a held success on
  failure. On success the caller receives it without early destruction.

`drivers.pony` is only an observation adapter. Real source/store/writer state
supplies counters, sums, rows, refused-resource identity and output, including
empty/rejected streams, intermediate drains and values of 255. Lists/arrays and
JSON strings used for observations may allocate; application frames are not cloned
to avoid the reuse protocol.

## Capabilities and limits

The CLI processes synchronously inside `Main`; there are no per-frame actors or
message copies. Pony still supplies its actor runtime, scheduler and tracing GC.
Synchronous host reads can occupy a scheduler thread. GC manages descriptors,
arrays and closures, but explicit release—not collection—returns scratch leases.
These runtime/allocation costs are disclosed, not benchmarked.

Reference capabilities restrict access through a reference: the predicate's `box`
view cannot mutate the decoded payload through that parameter, while processor
state and the named accounting callback have actor-local `ref` access. This is a
useful static distinction, but **not static native-borrow equivalence**. Mutable
aliases can coexist inside one actor, and an old raw array alias can see later
scratch contents after release. The focused control keeps every object alive and
observes precisely that; it never probes dangling memory. Runtime lease guards
reject released handles and occupied/closed pools, not all stale raw aliases.
Native FFI is a trusted boundary outside Pony's capability checks.

The sink is shared mutable context rather than a consumed generic owned resource.
Discarding the buffer does not destroy/close the sink. Body failure discards pending
bytes without flushing; the body remains responsible for any partial success it
has not transferred. A failed completion destroys its transferred success once
and retains the buffer, while a successful completion leaves destruction to its
caller. These are explicit application protocols, not affine type guarantees or
GC-finalizer promises.

`tests/main.pony` checks original input/resource identity and detachment, invalid-handle guards,
selected-item return and reuse, combined short-success/error-prefix progress,
zero progress, invalid-range rejection before mutation, exact pending state,
completion ownership and empty-flush retry.
A late body-error control verifies that prior output survives while pending output
is discarded, the frame is returned, and copied rows remain intact. For Vero,
this separates capability-controlled access and actor confinement from lending
lifetime proofs and deterministic completion. No native OOM, performance,
general soundness or Vero-execution claim follows.

Primary references: the [Pony reference-capability tutorial](https://tutorial.ponylang.io/reference-capabilities/reference-capabilities.html)
and the installed 0.76.0 `builtin/{array,env}.pony` and `files/file.pony` sources.
