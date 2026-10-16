# Records and borrowed-buffer pipeline in Go

A standard-library-only implementation of the [shared protocol](../README.md).
It retains record input with offset indexes and processes framed messages through
one reusable four-byte buffer, an owned-row store and retryable buffered output.

From the repository root, with Go 1.27 installed:

```sh
out=$(mktemp -d)
comparisons/go/build.sh "$out/records"
printf 'a=old\n' > "$out/input"
"$out/records" records "$out/input"
"$out/records" query "$out/input" a
"$out/records" recover "$out/input"
printf '\002\001\012\002\000\003\002\001\024' | "$out/records" pipeline success
python3 comparisons/run.py --binary "$out/records" --generated
(cd comparisons/go && go vet ./... && go test ./... && go test -race ./...)
```

`build.sh` requires one absolute executable path. Its temporary work/cache directories and executable are under that path's
parent; temporary artifacts are removed afterward. It uses ordinary Go optimization
and bounds checks, `CGO_ENABLED=0`, `-pgo=off`, `-trimpath` and `-mod=readonly`.
The CLI ignores SIGPIPE so a closed output reader becomes the promised I/O error,
not signal termination; the shared corpus exercises that real OS boundary.
Toolchain downloads and the module proxy are disabled. This is not a benchmark.

## Organization and contracts

- `records.go`: ASCII parser, offset index, observational `View`, bounded file read.
- `source.go`: generic single-slot pool/leases, framing, borrowed decoding and generic
  selected-item return. Rejected items end in per-item deferred cleanup.
- `process.go`: generic refusal/store, explicit payload ownership copy, processing,
  accounting method value and generic forwarding boundary.
- `output.go`: progress-aware writers, two-byte buffering, suffix retention and
  completion with explicit success disposal.
- `drivers.go` and `main.go`: derive protocol observations and provide the CLI.

The index retains one input buffer and offsets, not per-record strings. File reads
consume at most 1 MiB plus one sentinel byte; `io.ReadAll` may grow its buffer while
reading. Each frame copies input into scratch once. Selected rows deliberately copy
their two-byte payload into owned storage. JSON conversion and pending snapshots
are observation-only copies.

`Source[I Message]` and `nextSelected` return the actual selected `I`; processing is
not restricted to a scoped consumer. A retained item occupies the pool until
`Release`. Go has no lending-family type or affine ownership: leases are pointers,
all values are copyable, and release/transfer discipline is a library convention
with some dynamic checks. The pool is single-threaded. `View` exposes no mutation
method, but it cannot revoke aliases or prevent mutation by the backing owner.
GC keeps referenced storage alive; it does not prevent stale views from observing
later frames. The same limitation applies to `Index.IntoBytes` recovery.

`Refused[T]` returns the supplied `T` (including the actual lease pointer), not a
placeholder. Policy refusal is deterministic; native allocation failure is not
injected or recoverable through this Go API. GC/escape allocation costs are not
measured here.

Go's `(n, err)` directly expresses progress on error. The specimen also permits
short writes with **nil** error, unlike the stricter standard `io.Writer` contract.
`ProgressWriter` uses `WriteSome`, not `Write`: these objects deliberately do not
implement `io.Writer`, so structural conformance cannot silently advertise its
stronger contract. Ordinary CLI output uses standard `io.Writer` operations.
Drain errors count old pending bytes, while a failed `Buffered.WriteSome` accepts
zero bytes of its new input.
Completion errors retain the actual live buffer for retry. A body error discards
pending output without flushing; already emitted bytes remain. Resource-bearing
success values need an explicit disposal callback on completion failure, and the
successful caller must release its returned resource. A body error transfers no
success value; the body must dispose of any partial resources before returning it.
Go's `(T, error)` can represent both at once, unlike a mutually exclusive Result.
GC is not deterministic Drop. This API borrows its Writer interface; discarding the
buffer does not close a resource-owning sink. Sink lifetime remains the caller's
responsibility. The memory fixture owns no system handle, so generic owned-sink
destruction and a file adapter are not qualified here.

## Verified results and Vero comparison

Verified with **go1.27.2 darwin/arm64**: **45/45 cases passed** (26 fixed records,
11 fixed pipeline and eight generated pipeline inputs); `gofmt`, `go vet ./...`, `go test ./...`, `go test -race ./...` and
`sh -n build.sh` passed. Success reports accepted 2, sum 30, checksum 32, audit 4,
frames 3, output `[10,20]`, one flush, five checkouts/returns and backing byte 99
observed after pool closure. Threshold 20 reports accepted 1, sum 20, checksum 21
and audit 2. All refusal, read-error and completion/retry observations match the
independent shared cases. No Vero execution or native OOM qualification is implied.

Concrete comparison witnesses:

- `decode(View)` and `checksum(View)` are free helpers. `Audit.Account` crosses
  `forwardProcess` as a method value and is called twice before reading the borrowed
  payload again. These give Vero concrete helper/callback refactors to preserve
  without private-body privileges or per-call adapters.
- `TestSelectedItemEscapeAndStaleView` retains a generic selected frame, observes a
  dynamic pool refusal, releases it, then observes byte 20 through its old view after
  reuse. All backing stays alive. `TestIndexRecoverySharesBacking` similarly observes
  `nld` through a stale record view. These are safe Go alias controls, not lifetime
  guarantees; Vero's static restrictions would protect a real protocol invariant.
- Additional tests cover short success followed by an error accepting another byte,
  zero progress, new-input acceptance after failed drain, emitted-prefix preservation
  on body failure, successful guard transfer and final CLI output failure. Explicit
  `dispose`/`Close` plumbing is a concrete cost where Vero's deterministic cleanup
  could simplify the caller, provided failed completion retains its live owner.
