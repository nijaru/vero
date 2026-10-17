# Odin comparison

A native Odin program with an offset-based records index, a framed source over
reusable scratch storage, polymorphic stores and processing callbacks, and an
explicit buffered-output completion protocol.

```sh
comparisons/odin/build.sh /tmp/vero-odin
python3 comparisons/run.py --binary /tmp/vero-odin --generated
comparisons/odin/test.sh
printf 'a=old\n' >/tmp/odin-records.txt
/tmp/vero-odin recover /tmp/odin-records.txt
```

`ODIN=/absolute/odin` selects the compiler for both scripts. Missing Odin fails;
there is no fallback. The scripts use `-o:speed -strict-style -vet`, with bounds
and protocol assertions enabled. Compiler working files and test executables live
in temporary directories, not the sources; the build destination must be outside
this source directory. Imports are from Odin's bundled core library only.

Verified 2026-10-16 UTC on macOS arm64 with Odin
`dev-2026-10:84bc3fc21` (Homebrew 2026-10) and Python 3.15.0: 45/45 shared cases
and all focused tests passed. The tests cover lease identity and reuse, stale raw
views while backing remains alive, cumulative same-drain success plus error
progress, zero progress, failed drains accepting no new input, actual failed
completion-buffer identity, success-resource lifetime and body failure without
flush. A tracking allocator also checks cleanup on the pipeline driver routes.
Other Odin versions and platforms were not tested. The CLI adapter uses POSIX
SIGPIPE handling and unbuffered OS writes; the shared closed-stdout case checks
an actual host error.

## Representation and guarantees

`records.odin` reads at most 1 MiB plus one sentinel directly into a caller-owned
allocation. The index retains that allocation and integer spans. Recovery clears
the index and returns the same input slice; it does not clone input. The caller
must end old views first. Odin permits retaining a raw slice and seeing later
mutation, as the focused control demonstrates with all storage still alive.

`source.odin` has a single-slot generic pool. A lease carries its pool pointer,
generation and live state; assertions reject use through a released or stale
lease header. Those runtime checks do not protect escaped raw slices or prevent
manual misuse, concurrent access or fabricated headers. The selected-item filter
returns the actual frame header and releases rejected items before retry. It uses
native polymorphic procedures and typed procedure callbacks, not copied payloads.
The callback dictionary's raw state pointer requires caller-enforced lifetime and
correct adapter casts; it is not static borrowing.

Generic store refusal returns the supplied `T` by value. The borrowed-refusal driver
stores a pointer to the real live lease and compares pointer identity, so that
resource's identity is observable; a by-value struct or slice would share its
allocation but not its header address. `process.odin`
explicitly clones each selected row payload at the storage boundary. Accepted
payloads belong to the row store; refused payloads belong to the caller. `defer`
scopes lease return, row cleanup and observation snapshots. Backing arrays for the
pool, memory sink and two-byte output buffer are real caller-owned arrays.
The dynamic row/index containers, input and JSON still allocate through
`context.allocator`; this is not an exact bounded-native-allocation comparison.
Allocation failures in application containers fail fast rather than silently
reporting success. Policy refusal is tested, not native OOM recovery.

`output.odin` represents write progress and errors together. Drain compacts only
the unaccepted suffix, and a failed old-buffer drain accepts zero bytes of new
input. Failed completion holds a pointer to the original live buffer, even after
all pending bytes have been accepted and downstream flush alone fails. The generic
completion helper destroys a held successful resource on completion failure and
transfers it on success. Body failure discards pending bytes without flushing.
Writer dictionaries borrow their caller-owned sink contexts; this does not model
a generic owned-sink destructor or guarantee external durability.

## Comparison observations

Odin's parameterized procedures accept a returning selected-item source, named
accounting callback and generic forwarding helper without special lifetime
syntax. Their safety depends on manual scopes and runtime checks. A raw slice can
outlive its lease protocol even though a stale lease header is rejected: Vero's
proposed view restrictions would address a different boundary.

The write-progress record composes directly with drain and retry. It also permits
a caller to ignore its error field; the library must inspect both progress and
error on every edge. `defer` makes per-item cleanup local, while completion still
needs an explicit success-disposal callback. These are concrete library/caller
trade-offs, not evidence of Vero execution, static soundness, performance,
authoring superiority or native OOM qualification.
