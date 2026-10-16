# Koka records and streaming comparison

A native Koka implementation of the [shared comparison boundary](../README.md).
The parser, retained index, reusable source, generic filter/store, accounting,
writer and observation drivers are Koka modules. A small C boundary supplies raw
bounded descriptor I/O; it does not parse records, process frames or produce JSON.

## Build and check

Requires Koka **3.2.9**, its C backend and a POSIX host. No packages or installation
step are needed. From the repository root:

```sh
out=$(mktemp -d /tmp/vero-koka.XXXXXX)
sh comparisons/koka/build.sh "$out/program"
python3 comparisons/run.py --binary "$out/program" --generated
sh comparisons/koka/build.sh "$out/tests" tests
"$out/tests"

printf 'a=old\n' > "$out/input"
"$out/program" records "$out/input"
"$out/program" query "$out/input" a
"$out/program" recover "$out/input"
printf '\002\001\012\002\000\003\002\001\024' | "$out/program" pipeline success
```

`build.sh` uses `-O2`, accepts an absolute executable destination outside this
repository, and puts the compiler cache, generated C, objects and executable there.
`KOKA=/absolute/koka` selects the compiler. Missing tools and compilation failures
fail the build; there is no alternate-language launcher or unavailable-tool fallback.

The debug route is independently runnable:

```sh
koka -O0 -i"$PWD/comparisons/koka" --builddir="$out/debug-cache" \
  -o "$out/debug-program" comparisons/koka/main.kk
python3 comparisons/run.py --binary "$out/debug-program" --generated
koka -O0 -i"$PWD/comparisons/koka" --builddir="$out/debug-cache" \
  -o "$out/debug-tests" comparisons/koka/tests.kk
"$out/debug-tests"
sh -n comparisons/koka/build.sh
```

Verified on Darwin arm64, Koka 3.2.9, Apple Clang 21.0.0 and Python 3.15.0:
**45/45 shared cases and the focused controls pass in both routes**. Other
platforms, JavaScript targets and compiler versions are not qualified.

## Representation and resource contracts

`records.kk` validates bytes in encounter order and retains integer spans into
one logical input backing. The C reader stops after at most 1 MiB plus one
sentinel; it never reads an unbounded file before checking its size. It returns
packed bytes, which `storage.kk` explicitly converts once into a vector of mutable
integer reference cells. This is not a packed mutable byte array: conversion has
an intermediate integer vector and allocates a cell per input byte. Recovery
returns the same cell vector, invalidates index methods, mutates byte 2 and
reparses without cloning the backing. Key/value strings are materialized only for
output. The focused control checks actual backing identity and consumed-index
rejection.

The pipeline retains packed framed input and copies each packet once into the
same **four logical cells**. Generic `pool<h,a>`/`lease<h,a>` use a live flag and
generation ticket; checkout/return counters describe real operations. Closing the
pool clears its retained resource. `next-selected` is generic over both item and
decoded result, releases rejects/errors, and returns the actual accepted item.
Scoped `on-exit` cleanup also returns the item if decoding or selection throws.
`process.kk` forwards the generic item path, calls a captured named accounting
function before and after acceptance, then checksums the still-live payload.
Only `own` copies selected payloads into row lists. Generic policy refusal returns
the actual argument, including a lease whose object identity is compared directly.
It is not an injected allocation failure.

The two-element pending list is a **two-logical-byte output buffer**, not a
fixed two-byte native allocation. The eight-byte memory sink and bounded store
also use reference cells and persistent lists. List nodes, descriptors and
closures have allocation/reference-counting costs; those costs are not measured.
Serialization snapshots allocate separately from application payload ownership.
All counts, rows, sums, cursor positions, suffixes and resource observations come
from execution, including empty/rejected streams and sums above 255.

`writer.kk` accumulates short successes and same-call error prefixes, retains only
the unaccepted suffix, and attributes failed old-buffer drains as zero acceptance
of new input. Completion flushes even an empty buffer. Body failure discards pending
bytes without flushing; failed completion destroys the held success and returns
the live buffer for retry. Successful completion transfers the success without
destroying it. The sink is a shared callback context, not an affine owned resource:
discarding a buffer does not close or destroy an underlying sink. The native CLI
uses descriptor writes with no remaining userspace output buffer, ignores SIGPIPE,
and reports an actual closed reader as status 1 with `io error\n` on stderr.

## Static guarantees versus application checks

Koka's effect types track state, exceptions and potentially divergent callbacks.
`run` encapsulates each local heap before returning the observation to host I/O.
The low-level writer and returning filter carry effect-polymorphic callbacks;
the stateful buffered adapter deliberately shares one heap with its sink.
Standard exception/state effects and cleanup scopes serve this program without
an additional effect framework.

These properties do **not** provide affine leases or static native borrowing.
References and resource handles can be aliased. Guards reject released-handle
operations, but an already obtained raw logical-buffer alias can observe later
scratch mutation. The focused control demonstrates this while all storage remains
alive; it never executes a dangling-pointer probe. Koka's Perceus reference
counting manages memory, while explicit release/disposal implements the resource
protocol. `unsafe-ptr-eq` is used only for live identity observations.

`tests.kk` protects resource identity/reuse and invalid-handle guards, returning
selection and predicate-exception cleanup, combined prior-success/error-prefix
progress, zero progress, exact pending state, held-success transfer/destruction,
empty-flush retry, and body failure after an intermediate drain. These controls
separate effect/state encapsulation from resource lifetime discipline: Vero must
qualify both, rather than infer one from the other. They establish no native OOM,
performance, general soundness or Vero-execution claim.

Primary references: the [Koka book](https://koka-lang.github.io/koka/doc/book.html),
[core reference/state operations](https://koka-lang.github.io/koka/doc/std_core_types-source.html),
and the installed 3.2.9 `std/core/{bytes,types,exn}.kk` sources. The stock
`std/os/file.read-text-file` is UTF-8 text I/O, hence the raw-byte C adapter here.
