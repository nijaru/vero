# Austral executable kernel and compiler probes

This is a multi-file **fixed-input native kernel**, not the 45-case records and
pipeline CLI. It processes `(kind=0,value=3)`, `(1,10)`, `(1,20)` and prints
observed state for two thresholds:

```json
{"accepted":2,"sum":30,"checksum":32,"audit":4}
{"accepted":1,"sum":20,"checksum":21,"audit":2}
```

## Build and check

Use [Austral 0.2.0](https://github.com/austral/austral), revision `0962d2a`, and its
matching external standard-library sources. No compiler, library implementation, or upstream example is copied into
this corpus. All application code here is first-party Austral.

```sh
export AUSTRAL=/absolute/path/to/austral
export AUSTRAL_STDLIB=/absolute/path/to/austral-checkout/standard/src
comparisons/probes/austral/build.sh /tmp/vero-austral-kernel
/tmp/vero-austral-kernel
comparisons/probes/austral/check.sh
AUSTRAL_OPT=0 comparisons/probes/austral/check.sh
```

`build.sh` emits C into a temporary directory, then compiles it with `cc -O2`
(`AUSTRAL_OPT=0` selects `-O0`). C is compiler output, not a second application
implementation or an interpretation fallback. Missing tools fail. Temporary C,
compiler diagnostic HTML, and executables stay outside the source tree.

Verified 2026-10-16 on macOS arm64 with Apple clang 21.0.0, at `-O0` and `-O2`:
printed results, in-program lifecycle/progress assertions, and both reduced
compiler diagnostics. Clang reports warnings in compiler-generated runtime/library
C; this build does not suppress them. Other platforms are unqualified.

## Executed scope

- `Resource` owns one actual four-byte heap buffer. Checkout moves it into a
  linear lease; return moves it back. The returning selection helper skips the
  rejected message without cloning frame bytes. The source is fixed, not a
  stdin decoder. Callers cannot retain the pool while owning its lease.
- Record decoding, checksum, and row construction are separate helpers. An owned
  row explicitly copies the two scalar bytes; subsequent scratch reuse does not
  change stored rows. Named accounting runs before storage and after acceptance;
  a threshold factory constructs the `Config` value. There is no capturing
  closure here.
- `Store.insert` executes generic refusal for `Index`. The separately
  universe-constrained `insertLinear[T: Linear]` executes actual lease refusal,
  returning the rejected owner. The caller mutates that returned buffer, releases
  it, reacquires it, observes the mutation, and eventually deallocates it.
- The records helper builds an offset index over the retained input owner. The
  kernel queries `a=old\n`, destroys its index, changes byte 2 in the same input
  buffer, reparses, and observes the changed value. A malformed-key check verifies
  byte rejection precedes missing-equals reporting. This is not file-input,
  1 MiB-bound, full ASCII-corpus, or stdout-error qualification.
- `Writer` owns a memory sink and two pending bytes. Assertions exercise partial
  acceptance, accepted-and-error in one underlying call, exact pending suffix,
  cumulative progress and suffix retry, failure draining old pending bytes with
  zero new acceptance, and retrying flush with an empty buffer. A completion
  illustration explicitly destroys a held pool while retaining and retrying the
  failed writer. It is not a general success-destroying completion callback API.

All resources are explicitly consumed and freed. This does not establish a
borrowing/lending guarantee for a frame into a separately retained source: the
kernel deliberately transfers the entire pool owner instead. No dangling access
is executed. No OOM, performance, general soundness, or Vero-execution claim follows.

## Why the broader route remains a probe

Two reduced, executable compiler invocations preserve the limitations encountered
while generalizing the application. `check-diagnostics.sh` requires their actual
failure reasons, rather than treating unsupported syntax as success:

| Source | Austral 0.2.0 C-emission result |
|---|---|
| `diagnostics/GenericResource.aum` | A `Refused[T: Type]` returned for a named linear resource triggers the internal error `type_universe of a MonoTy` |
| `diagnostics/RegionRecursion.aum` | Recursing through a named region-generic helper with a borrowed buffer fails with `No binding for this parameter: R` |

The application's combined row/lease route encountered the same internal error.
Narrowing the resource API to `T: Linear` **does work**, as the kernel demonstrates. Non-region-generic owner transfer and iteration also work.
These are compiler-route limits, not evidence that Austral cannot implement a
full CLI through another organization. The broader generic/scoped route was not
completed or qualified; do not register this directory as a full port.

For Vero, this separates useful obligations that a tiny numeric example misses:
generic error values must compose with real named owners; helper extraction and
retry must preserve region information; and an explicit owner-transfer alternative
can make cleanup clear without claiming to be borrowed iteration. The reduced
failures should be reassessed when the compiler changes, not promoted to permanent
language-design restrictions.
