# ATS records and streaming pipeline

A first-party ATS2/Postiats implementation of the full [comparison CLI](../README.md).
The parser, selector, pool, generic store, accounting, writer and drivers are ATS;
`host.c` supplies file/stdio, allocation, byte-access and process primitives only.
This is native code: Postiats emits C and `patscc` invokes Clang, not an interpreter.

```sh
ATS=/opt/homebrew/bin/patscc comparisons/ats/build.sh /tmp/vero-ats
python3 comparisons/run.py --binary /tmp/vero-ats --generated
comparisons/ats/test.sh
```

`build.sh` requires one absolute executable path outside the sources, rejects output
symlinks, uses a temporary build directory,
and removes generated C/object files. `ATS` overrides `patscc`; a missing compiler
fails. No toolchain installation or configuration change is performed.

Verified on macOS arm64 with ATS/Postiats **0.4.2**, Apple Clang **21.0.0**, libc
allocation (`-DATS_MEMALLOC_LIBC`) and `-O2`. All **45** fixed/generated CLI cases
pass, including actual closed-stdout error handling. A separate `-O0` CLI also
passes all 45 cases; the focused suite passes with `-O1 -fsanitize=address,undefined`.
Those focused sanitizer checks do not qualify all possible C-boundary accesses.
`test.sh` also checks generic
resource disposal, successful completion retaining its success owner, an old-pending
failure accepting zero new bytes, exact-suffix retry with new input, and full-sink
failure without flushing. Its negative source must fail for reuse of the consumed
allocation, not a parse or link error. Other platforms are not qualified.

## Ownership and composition

- `records.dats` validates bytes in order, retaining offsets rather than copying
  keys/values. A linear `Records` packages the input allocation and linear metadata
  list. Recovery destroys the metadata, returns the same input owner, mutates byte 2,
  and reparses. Reads retain at most 1 MiB plus one sentinel byte; the host allocation
  has that capacity even for a short file. Key lookup uses an indexed ATS string loop
  whose index bound is checked by Postiats.
- `source.hats` moves a linear `Buffer` containing the actual four-element
  `arrayptr(uchar, 4)` out of the pool and into a `Frame`. The returning selector releases
  rejected frames before reading again. The selector/item helpers hand the frame to
  the caller on success and release it to the pool on parse failure, policy refusal,
  or write failure. No payload clone hides the resource lifetime. Final pool
  destruction returns the allocation for direct
  inspection and freeing.
- `store.hats` works over unknown **`a:vt0p`**, not just copyable values. Refusal
  returns the actual argument. The drivers instantiate it for both owned rows and
  the scratch-buffer resource, checking the latter's real allocation address.
- `own_row` explicitly copies the two payload bytes into a new owned row. Scratch,
  row payload and sink storage use `uchar`; accounting widens to `int`. Checksum
  reads the still-live frame through a separate borrowing helper. `account` is a named helper shared by
  the before/accepted phases. `forward_process` exercises an ordinary forwarding
  boundary without changing ownership or copying scratch data.
- `writer.hats` owns a two-element pending buffer and an eight-element linear memory
  sink. Short success and same-call prefix acceptance plus error share one cumulative
  drain loop. Only the accepted prefix is removed. A failed old-buffer drain accepts
  zero of a new write; empty-buffer retry still flushes downstream. `FinishError`
  carries the live writer. Generic `complete` disposes the actual successful `a` on
  finish failure and returns that writer; body-error drivers discard without flush.

Input allocations, metadata lists, scratch allocations and sink allocations are
explicitly released on ordinary application paths. The stored row list is not freed
before process exit: `destroy_rows` exists but has no call site, so that remains a
recorded process-exit leak rather than a cleanup demonstration. The small
`ref(int)` disposal counters are process-lifetime observation allocations. Native
allocation failure is not injected: the generic store's refusal is a policy limit,
not an OOM result.

## Different guarantees, useful Vero questions

ATS's linear resource transfer is not the same interface as lending a slice from a
still-populated pool. Pool availability is checked dynamically by `Option_vt`
pattern matching: the program cannot duplicate the linear allocation, but a caller
can attempt a second checkout and trap on the empty slot. Frame return is explicit,
not automatic RAII. The final address observations never dereference freed storage.
The host byte-access boundary uses checked runtime indices; this is not a proof of
the C implementation or of general memory safety.

The working generic refusal and completion helpers show that unknown owned values
need neither copying nor a reconstructed error payload. Returning the buffer owner
also makes selected-item helpers straightforward without a borrowed-family type.
The cost is a different pool protocol and explicit return calls on every failure
edge. These are concrete alternatives for Vero's [ownership and completion
contracts](../../docs/core-design.md), not evidence that Vero's design-only streaming
program executes, or that either interface is universally better. No performance,
native-OOM, general soundness or external durability claim follows from these runs.
