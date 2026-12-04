# Comparative evidence for Vero V2

The [V2 specification](../docs/spec/README.md) defines language semantics.
The [standard library reference](../docs/stdlib.md) defines API behavior and
costs. This page connects those contracts to observed behavior and competing
designs. The [comparison index](README.md) owns commands and project navigation.

## Scope and evidence boundaries

The 15 full ports passed 37 fixed and eight generated shared CLI cases per port
on macOS arm64. Those observations cover record lookup, input recovery, framing
and selection, policy refusal and actual rejected-item identity, bounded-buffer
progress, and retry after a flush failure. Common outputs allow different
representations. For example, immutable retention and exclusive access can
produce the same bytes with different guarantees about aliasing and reuse.

The 17 focused probe entries include compiler-rejection and source-only
controls. The corpus gives no full intended V2 execution, general soundness
result, or wall-clock, allocation, or authoring benchmark.
[Compiler qualification](../docs/conformance.md#coverage-and-evidence-navigation)
tracks the Vero routes separately.

The shared runner does not fault-inject native out-of-memory failures.
[ATS](ats/README.md) leaks the stored row list until process exit.
OCaml, Go, Zig and Koka wire no-op success disposers in their CLI drivers because
the successful report owns no held resource. Their focused controls exercise
real disposers. Consequently, the shared pass gives no evidence of destruction
of a held success resource when completion fails or of equivalent native file
release across ports. [OCaml](ocaml/README.md), [Go](go/README.md),
[Zig](zig/README.md), [Koka](koka/README.md)

## Ownership, borrowing, and projections

### Rust NLL and the returning filter

Non-lexical lifetimes let loans end after their last use while owners retain
their lexical cleanup schedule. The stable Rust control rejects a generic
returning filter over the lending source family with E0499. Returning the
accepted loan makes the checker report a conflict on a subsequent loop
iteration, even though only the rejection path retries. The recorded opt-in
Polonius route returns actual items through a generic wrapper, handles rejection
and decode error, and still rejects a second read while the first frame remains
live. The stable port's inline loop passes independently of that interface.
[Rust returning-filter and live-frame controls](rust/README.md#returning-filter-boundary-and-results)

Vero's bounded checker tracks retained loans and readiness. A public transfer
summary can distinguish outcomes of one result discriminant, and a wrapper
can forward the guarantee. The comparison isolates the precision required by
a returning API. It leaves Vero's checker, reservation and wrapper behavior
to its own witnesses. [Bounded loan analysis](../docs/spec/02-ownership-and-borrowing.md#bounded-loan-analysis),
[outcome-conditioned summaries](../docs/spec/02-ownership-and-borrowing.md#outcome-conditioned-transfer-summaries),
[returning-filter mutation](../docs/specimens/streaming-pipeline/mutations.md)

### Scoped projections and transparent references

- **Hylo.** Mutable value semantics (MVS) uses scoped accesses to whole values
  and their parts. A yielding subscript exposes a projection for the duration of
  its access. The native kernel rejects conflicting parent access. Its generic
  refusal carrier checks in the frontend and fails native lowering.
  [Hylo subscripts](https://hylo-lang.org/docs/user/language-tour/subscripts/),
  [projection probe](probes/hylo/README.md)
- **Swift.** MVS and exclusivity support scoped mutation through accessors.
  `Span` uses `~Escapable` to express backing-dependent validity, independently of
  copyability. The full port uses noncopyable resources with ARC/COW storage and
  runtime view checks. Swift's shipped `MutableRef` also illustrates a distinct
  choice: its mutating accessor needs a writable descriptor binding.
  [Non-escapable types](https://github.com/swiftlang/swift-evolution/blob/main/proposals/0446-non-escapable.md),
  [Swift reference types](https://github.com/swiftlang/swift-evolution/blob/main/proposals/0519-ref-mutableref-types.md),
  [local port](swift/README.md)
- **Mojo 1.x.** Transparent `ref` argument, local and result forms let callers
  work directly with the target. An origin tracks the borrowed place and its
  mutability. Parametric mutability lets one projection preserve either shared
  or exclusive access. The full port uses origins and movable resources with
  runtime pool exclusion. It also records a separate optimized owned-capture
  failure. [Mojo lifetimes and origins](https://mojolang.org/docs/manual/values/lifetimes/),
  [local port](mojo/README.md)

V2 uses first-class `ref T` and `mut T` descriptors in every position.
Descriptor replacement or transport remains an ordinary value operation.
`p.*` selects one referent, and field, index and borrowed method access can
project automatically. A fixed binding can hold exclusive access without
allowing descriptor replacement. An independently known exclusive input can
reborrow a descriptor, which preserves repeated use through ordinary helper calls.
[V2 references and borrowing](../docs/spec/02-ownership-and-borrowing.md#unified-first-class-references)

An origin such as `'a` bounds validity. A named receiver `region` identifies a
disjoint part, so a live input loan can coexist with updates to accounting.
Keeping those facts separate lets a reader tell what survives and which places
can still change. General parametric mutability is deferred. One access-preserving
projection could reduce duplication, but the corpus has no control showing how
such a parameter should interact with descriptor acquisition, reborrowing and
public split guarantees. [Origins](../docs/spec/02-ownership-and-borrowing.md#origins-elision-and-variance),
[named regions](../docs/spec/02-ownership-and-borrowing.md#named-disjoint-regions-partial-self-borrowing)

### Modes, linear owners, and shared mutation

- **OxCaml** separates locality (whether a value can escape), uniqueness
  (aliasing) and affinity (single use) as modes alongside the type.
  This offers a different way to publish storage and use guarantees while
  accommodating existing OCaml code. The OCaml port supplies no OxCaml mode
  execution evidence. [OxCaml modes](https://oxcaml.org/documentation/modes/intro/)
- **Austral** couples linear ownership with explicit consumption and
  region-scoped borrowing. Its kernel exercises actual-owner refusal and
  explicit cleanup through separate generic carriers for the `Type` and
  `Linear` universes. The unified carrier remains a recorded compiler failure.
  [Austral probe](probes/austral/README.md)
- **Vale and Ante** are source-level countermodels here. Vale describes
  generational reference checks and planned regions. Ante explores statically
  checked patterns for shared mutation within an ownership-and-borrowing
  language. The Valen successor kernel exercises owned refusal and progress
  only. [Vale generational references](https://vale.dev/vision/safety-generational-references),
  [Ante shared mutation](https://antelang.org/blog/safe_cyclic_mutability/),
  [Valen probe](probes/valen/README.md)

<a id="storage-staging-and-optimization-review"></a>

## Data, containers, and text reload

### Persistent data and document reload

#### Native reload/cache controls

Rust and Swift reject a malformed replacement before publishing it, preserve
cached `old` and `keep`, and then install a valid replacement while the old values
remain usable. Two compact copies keep **7 B** of selected payload. Rust's whole
`Rc<Index>` version retains **8,192 B** of input plus index metadata. Swift's
`ArraySlice` ranges retain the same **8,192 B** backing without the index, and COW
preserves cached contents when the recovered Swift array is edited. These are
logical payload sizes. Rust's weak-handle observation tracks version liveness.
Neither technique measures allocations, resident memory or reclamation time.
[Rust reload tests](rust/README.md#reload-and-retained-snapshots),
[Swift reload tests](swift/README.md#reload-and-retained-snapshots)

#### Snapshot acquisition through helpers and captures

Rust's `Rc::try_unwrap` refuses while a cache owner lives and returns the actual
shared handle. After releasing that cache, the test recovers the original input
allocation. The generic capture controls separate reading twice from creating a
second owner for a cache plus an owned callback. Rust requests `Clone` at the
fork. Swift's ordinary generic domain requires `Copyable` by default, and its
explicitly consuming variant uses `copy`. Suppressing that requirement admits
affine values and rejects the unproved duplication. [Rust controls](rust/README.md),
[Swift controls](swift/README.md)

V2 exposes compact copy, borrowed text views, and owning ranges as distinct
operations. Owning text and managed handles use explicit sharing to retain a
second owner. A small owning range can retain a large backing. A short map
query likewise has an independent lifetime from the map result, whereas
inserting a key must satisfy the map's storage requirements.
[V2 text APIs](../docs/stdlib.md#stdtext), [map and byte map](../docs/stdlib.md#map-and-bytemap),
[managed ownership](../docs/spec/03-data-and-containers.md#single-threaded-shared-ownership-and-interior-mutability)

### Actual-owner refusal

Policy refusal in the bounded stores returns the supplied item or handle and
leaves the accepted prefix in place. In a GC model, same-handle identity proves
the dataflow without proving exclusive ownership. In V2, `try_push(item)`
preserves the actual acquired item and its embedded loans, plus the unchanged
list on refusal. The hosted `push` can abort on OOM. The `try_*` operation
reports typed refusal without allocating the error. The shared cases exercise
the identity obligation under policy refusal. [Collection refusal](../docs/stdlib.md#allocation-and-refusal)

### Lazy selection and retained rows

The Rust preview adapter borrows the query while it runs and yields entries
borrowing the document. Ending the adapter permits editing the query while
the rows live. The copied-query variant can permit the edit earlier with a
precise capture list. Rust rejects mutation or recovery of the document with a
retained row. The Go pull control permits the post-stop edit, and shows that
editing a slice-backed key before stopping changes the next match. Stopping
the pull leaves existing aliases valid. [Rust preview](rust/controls/lazy_preview.rs),
[Go preview test](go/comparison_test.go)

The V2 interface exposes the opaque adapter's dependency on the query
independently of the yielded row's dependency on the document.
An adapter backed by reusable internal scratch needs a lending step or owned
rows instead. [Text preview specimen](../docs/specimens/text-records/README.md#preview-matches-without-retaining-the-query-in-each-row),
[opaque dependencies](../docs/spec/06-callables-and-erasure.md#return-position-opaque-types)

## Errors, cleanup, and exact write progress

<a id="effects-failure-control-and-suspension"></a>

### Result, cleanup, and suspension

V2 uses ordinary `Result`, postfix `?` and lexical `catch`. Failure can carry
an affine payload and preserves effects already performed. Late-use `defer`
resolves the slots at registration and checks access where cleanup runs.
Normal exits protect outgoing values before cleanup. `Drop` cannot publish
loans into surviving storage, and traps do not unwind.
[Result handling](../docs/spec/04-control-and-errors.md#result-first-error-handling),
[cleanup](../docs/spec/04-control-and-errors.md#cleanup-non-publishing-drop-and-explicit-completion)

Swift typed throws puts an abortive failure type on the callable. Zig's
`errdefer` schedules error-path cleanup with error unions and explicit allocator
handling. Koka's algebraic handlers can also resume or change control flow,
which matters for choice or scoped state. The local Koka port exercises scoped
cleanup and effect-polymorphic callbacks. General resumption would carry the
suspended loans and pending cleanup and would need an abandonment protocol.
[Swift typed throws](https://github.com/swiftlang/swift-evolution/blob/main/proposals/0413-typed-throws.md),
[Zig port](zig/README.md), [Koka port](koka/README.md),
[Koka effect handlers](https://koka-lang.github.io/koka/doc/book.html)

### Writer progress invariants and native schedules

The strongest repeated result is exact write accounting. For a fixed message
and the same continuing logical writer, the invariant is:

```text
downstream-accepted bytes ++ this buffer's pending bytes
    = message prefix accepted from the caller
```

A call reports the exact prefix accepted from its own offer, even on error.
Old pending bytes drained during the call do not count again. Acceptance can
mean buffering. Flush is a separate operation, and durability needs its own
contract. V2's `write_all_progress` returns the cumulative count on failure
and stops on zero-progress success. Several terminal port adapters discard
the count. A resumable caller needs it and the continuing writer.
[Shared cases](cases.json), [V2 exact write progress](../docs/stdlib.md#exact-write-progress)

- **SMT.** Eight symbolic obligations cover initialization, prefix and count
  accumulation, loop rank, suffix selection, buffering, splitting pending bytes,
  drain preservation and exact downstream bytes after completion. Five false
  variants must produce counterexamples, including replaying the whole message,
  losing earlier progress, spinning after zero acceptance, counting old drain,
  and treating acceptance as completion. The model assumes honest in-order
  primitive prefix reports and says nothing about whether an I/O call returns.
  [Standalone checker](check_writer_progress.py)
- **Rust.** The native tests enumerate 310 single-attempt schedules for prefixes
  of one six-byte payload and 50 first-drain schedules for a two-byte buffer.
  Repaired-sink retries and a downstream flush failure check exact bytes and
  retained suffixes. These bounds leave repeated later failures, arbitrary
  capacities and malformed writer reports outside the run.
  [Writer tests](rust/src/writer.rs)
- **Go.** A 17-byte report through a real file distinguishes retry after an
  injected pre-flush refusal from sticky failure during the stock buffer's
  partial drain. In the latter case, retrying the same flush returns the saved
  error. A full acceptance count with an error still forbids replay.
  [Exact delivery probe](probes/policies/README.md#exact-delivery-and-flush-retry)

### Stored runtime policy composition

A batch that promises unchanged totals on admission refusal stages scalar
updates and copies only new keys, reserves for all additional insertions, then
commits. Per-entry publication followed by catch-and-continue can leave counts
and consume capacity for a rejected file. Keeping staging private ties its
indexes to the state it examined. The log example demonstrates this policy.
[Batch admission example](../examples/README.md#skip-a-rejected-log-file),
[reservation guarantees](../docs/stdlib.md#allocation-and-refusal)

The interleaved-policy probe has a different recovery contract. It carries a
partial summary and lets the caller continue using two distinct policies after
one batch stops. Rust and Go lend continuing mutable policy state. Gleam and
Elixir return it explicitly. [Interleaved batch controls](probes/policies/README.md#interleaved-batches-after-sum-refusal)

### Whole-buffer and incremental image decoding

The Wuffs P5 probe tests every split of one image, resumes with a different
backing buffer, preserves the unread suffix and checks all truncated prefixes.
The state machine distinguishes open shortage, completed image, and closed
truncation. An ordinary incremental V2 decoder can keep partial parse state and
return a summary independent of the next refill, without coroutine machinery.
The current Vero comparison checks whole input. The incremental caller is a
design specimen. [Wuffs and PGM controls](probes/pgm/README.md)

### Padded hex and deferred formatting

Minimum digit count belongs to numeric formatting. Alignment belongs to the
complete rendered field, especially once a prefix or annotation is present.
The text-write control also shows that a byte sink can stop inside a UTF-8
scalar, so retry coordinates are byte counts even when presentation starts
from validated text. [Field formatting](probes/fields/README.md),
[text-write probe](probes/text-write/README.md), [V2 presentation](../docs/stdlib.md#presentation)

## Generics, lending, callables, and erasure

V2 checks generic bodies once against declared bounds, as Rust does. Zig's
structural `comptime` specialization can use operations available on the
concrete argument, at the cost of discovering missing requirements during
instantiation. Specializing checked code can still optimize representation and dispatch.
[V2 generics](../docs/spec/05-generics-and-traits.md#check-once-generics-inference-and-defaults),
[Rust port](rust/README.md), [Zig port](zig/README.md)

An `Iterator` can yield items with independent backing, as in the lazy preview.
A `Lender` indexes its item by the current step's borrow, allowing reusable
scratch while a live item blocks a conflicting next step. The returning-filter
control tests the harder combination: a generic adapter returns a live item on
one path and ends the loan before retrying on the other.
[Iteration and lending](../docs/spec/05-generics-and-traits.md#iteration-and-lending-iterator-and-lender)

### Synchronous event composition

A closed enum gives exhaustive dispatch over the known handler set. An owned
`Box[dyn Handler[Error['a] = OpenRefusal['a]]]` allows independent providers
through a dyn-compatible interface, with allocation and indirect dispatch.
Both Rust registry controls return the actual owner on refused admission and
exercise removal and cleanup.
The refill control separates a stored provider from a failure view into the
current input. A result that must survive reuse needs independent backing.
[Callback and refill probe](probes/callbacks/README.md#refill-a-callers-scratch-buffer),
[V2 dynamic dispatch](../docs/spec/06-callables-and-erasure.md#dynamic-dispatch-dyn-trait-and-erased-callables)

Return-position `opaque` hides one producer-selected type behind published
bounds. A named dependency list admits only those binders. `opaque[..]`
admits all in-scope declaration binders, subject to the position's restrictions.
These permissions are independent of the associated item type. Opacity uses
static dispatch without boxing. [V2 opaque types](../docs/spec/06-callables-and-erasure.md#return-position-opaque-types)

## Concurrency, compute, and targets

V2 `scope` and `spawn` protect transferred owners and captured loans before
launch. Normal scope exits run local cleanup with task loans protected, then
join admitted tasks before outer cleanup or storage reuse. Ticket drop abandons
observation. Device submission similarly requires quiescence after possible
admission, even when enqueue, cancellation or observation fails. Thread
`Send` and `Share`, addressability, `Transfer`, and the operational ceiling are
independent proofs. [Structured concurrency](../docs/spec/08-concurrency-and-compute.md#structured-concurrency),
[admission and quiescence](../docs/spec/08-concurrency-and-compute.md#admission-and-quiescence)

- **Mojo/MAX and Futhark.** Explicit device contexts separate copies, enqueue
  and synchronization. Generated array entry points can compose device-side
  results before host extraction. In both models, submission and successful
  execution are distinct observations.
  [Mojo/MAX device context](https://github.com/modular/modular/blob/527d069ee11a41ac5320af1f9402db0a66b2b868/max/mojo/max/gpu/host/device_context.mojo),
  [Futhark C API](https://futhark.readthedocs.io/en/v0.25.34/c-api.html#entry-points)
- **Slang and CUDA.** Slang exposes target capabilities at compilation.
  CUDA makes spaces, asynchronous streams and synchronization explicit.
  These source contracts motivate a ceiling that covers calls, captures and
  cleanup, plus explicit dispatch dependencies. [Slang capabilities](https://shader-slang.org/slang/user-guide/capabilities),
  [CUDA programming guide](https://docs.nvidia.com/cuda/cuda-programming-guide/index.html)
- **Swift/Metal.** On M3 Max, one upload feeds two ordered passes over private
  buffers, `A → B → A`, with one readback after successful completion. The
  result matches the CPU control with no intermediate host readback. It
  exercises dependency and residency on the successful path. It supplies no
  evidence for recovery from failed admission or wait, discrete-device transfer
  costs, or Vero GPU lowering. [Two-pass stencil](probes/stencil/README.md),
  [V2 dependent passes](../docs/stdlib.md#owned-submission-and-dependent-passes)

V2 checks both `comptime if` arms against public bounds and branch refinements,
and checks a `comptime for` body once against its loop invariant. Selection and
unrolling reuse that checked meaning. `Transfer` permits eligible value data
to cross spaces without retaining a host address, loan or cleanup obligation.
A placed helper may then borrow target-local data. The palette probe compares
an ordinary CPU lookup and an explicit Metal upload, with separate source for
the Metal kernel. [Compile-time evaluation](../docs/spec/05-generics-and-traits.md#bounded-compile-time-evaluation),
[memory spaces and transfer](../docs/spec/08-concurrency-and-compute.md#memory-spaces-and-transfer),
[palette probe](probes/palette/README.md)

## Build and module organization

V2 assigns each canonical directory one module. Splitting a private helper
across ordinary files preserves identity and privacy. Imports are file-local
unless publicly re-exported. Cross-root access goes through deliberate root
exports. Go's same-directory packages and Rust's explicit module tree provide
contrasting organization models. [V2 modules](../docs/spec/01-syntax-and-modules.md#modules-imports-and-visibility),
[Go organization](https://go.dev/doc/code),
[Rust module tree](https://doc.rust-lang.org/reference/items/modules.html)

### Source participation is separate from module identity

Disposable Go and Cargo probes exercised test and target selection. Go
discovers ordinary helpers. Rust can exclude an undeclared scratch file.
A stale generated output can still build if the generator leaves it in place.
V2 discovers ordinary files and requires explicit build selection for test,
generated and target-specific sources. This keeps routine file splitting
cheap and exposes active inputs. [Go build selection](https://pkg.go.dev/cmd/go#hdr-Build_constraints),
[Cargo build outputs](https://doc.rust-lang.org/cargo/reference/build-scripts.html)

### Project selection without a root flag on every command

Cargo discovery starts from the invocation directory unless given a manifest,
and Go can distinguish nested module roots. Vero also accepts a source target.
Target-based discovery lets an editor and terminal select the same project
from different working directories. Commands without a target can start from
the working directory. Explicit selection should diagnose a target outside the
declared roots. The spec assigns root mappings to build configuration, while
the CLI's project-discovery tests record implemented behavior.
[Cargo discovery](https://doc.rust-lang.org/cargo/commands/cargo-locate-project.html),
[Vero CLI verification](../docs/conformance.md#required-commands)
