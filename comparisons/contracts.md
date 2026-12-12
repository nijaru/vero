# Comparative evidence for Clean-Slate Vero

The [Clean-Slate Vero specification](../docs/spec/README.md) defines language semantics.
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
controls. The corpus gives no Clean-Slate execution, general soundness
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

Clean-Slate uses scoped `Each` for the refillable case. A `find` continuation
can examine a match within the visit. A returning `find_map` must produce an
independent owner. A stable collection can lend a match with `from self`.
The Rust result isolates the extra precision that a returning refillable
interface would demand. The Clean-Slate control instead tests that
retention rejects even after helper extraction.
[Scoped iteration](../docs/spec/05-generics-and-traits.md#scoped-iteration),
[streaming processor](../docs/specimens/streaming-processor/README.md)

### Scoped projections and transparent references

- **Hylo.** Mutable value semantics uses scoped accesses to whole values and
  their parts. A yielding subscript projects a place for the duration of an
  access. The local kernel runs natively and its overlap control rejects.
  The generic refusal carrier passes frontend checking and fails native
  lowering at the pinned revision. [Hylo subscripts](https://hylo-lang.org/docs/user/language-tour/subscripts/),
  [local probe](probes/hylo/README.md)
- **Swift 6.2.** `Span` gives checked access to contiguous storage using
  non-escapable values. The standard library exposes lifetime-dependent
  properties. Custom lifetime annotations were offered experimentally in
  that release. The local CLI runs on Swift 6.4.2 and uses different
  machinery, including noncopyable resources, ARC/COW backing and runtime
  view guards. [Swift 6.2 release](https://www.swift.org/blog/swift-6.2-released/),
  [lifetime-dependency status](https://forums.swift.org/t/experimental-support-for-lifetime-dependencies-in-swift-6-2-and-beyond/78638),
  [local port](swift/README.md)
- **Mojo 1.x.** Origins describe what a reference borrows and encode
  mutability. Transparent `ref` access and origin parameters let APIs carry
  this information through helper calls. The local CPU port uses origins
  and movable resources with runtime pool exclusion, and records an optimized
  owned-capture failure. [Mojo lifetimes and origins](https://mojolang.org/docs/manual/values/lifetimes/),
  [local port](mojo/README.md)
- **Goose.** The v4 draft uses flat storage, size classes, and reference
  roots whose depth bounds their escape. It permits mutable aliasing under
  its storage and concurrency rules. The compiler model specializes by
  call-site roots. This is a draft-level comparison with no local port.
  [Goose v4 draft](https://aardappel.github.io/goose/docs/goose_spec.html)

Clean-Slate names access in the signature and at ordinary `mut` and
affine `take` argument sites. A `from` result describes backing storage
or forwards an existing dependency. A region instead declares which
fields a receiver operation may read or change. The distinction lets a
public method lend a view while a separately checked regional update
uses disjoint fields. Gate 2 exercises a yielded place on a failing
exit, and Gate 3 tests a declared regional read against a concurrent
writer. Mojo's origin parameters motivate the open parametric-mutability
evaluation. [Ownership and borrowing](../docs/spec/02-ownership-and-borrowing.md),
[fixed-page parser](../docs/specimens/fixed-page/README.md),
[design gates](../docs/roadmap.md#language-design-review)

### Modes, linear owners, and shared mutation

**Bend 2** separates reusable `Data` from affine `Type`. The local kernel
consumes an affine slot to inspect it and returns the actual rejected value for
retry in its refusal control. This tests ownership transfer without borrowing
or a destructor hook. The quantified refusal laws passed the frontend proof
check. Independent verdict validation was outside the recorded run.
[Bend 2 probe](probes/bend/README.md)

**Rust** can split a mutable slice through an API with a checked implementation
and carry both returned borrows. **Go** leaves the aliases of a slice to the
programmer and provides synchronization separately. Clean-Slate tracks the
two disjoint child loans and the restricted parent as checked facts through
wrappers. The different guarantees matter when moved into task captures.
[Disjoint views](../docs/spec/02-ownership-and-borrowing.md#disjoint-views),
[Rust port](rust/README.md), [Go port](go/README.md)

<a id="storage-staging-and-optimization-review"></a>

## Data, containers, and text reload

### Updating a route without rebuilding it

The [route codec](../tests/fixtures/json_codec/route.vro) has an affine `Route`: its label, listener and delivery action own data. Changing the listener's public `host` must preserve its privately validated `port`. The [client tests](../tests/fixtures/json_codec/rehost_test.vro) compare a full record literal with a [helper](../tests/fixtures/json_codec/rehost.vro) that takes the route, assigns the new host, and returns the route. Both produce the same wire bytes. The literal has to name and transfer the unchanged label and action. In a growth control, adding a private generation field to `Route` and moving construction into its module made the client literal incomplete. The consuming helper ran unchanged and preserved the generation.

Keeping the original is a different operation. A caller can build a second endpoint from a new `Text` and the original's `u16` port through its constructor; it doesn't need to clone the old hostname. It cannot return a borrowed *route* as a second owner of the affine fields. For a caller that needs its route back on refusal, `try_rehost(mut route, host)` rejects an empty host before assigning. A consuming call instead transfers the route when its `take` argument is evaluated; a later argument cannot read the old hostname. Prepare any replacement that depends on the base first.

[Rust functional update](https://doc.rust-lang.org/reference/expressions/struct-expr.html#functional-update-syntax) is not shorthand for mutating and returning the whole owner. In a Rust 1.100.1 control, `Route { name: new, ..old }` moved the affine action but left `old.name` readable; its destructor ran *after* the new route was dropped. Using `..old` on an endpoint from another module was rejected (E0451) because the omitted port was private. In a corresponding native Vero whole-owner update, assignment dropped the overridden field *before* the helper returned. It did not require construction privileges.

The migration test needs *both* routes. It constructs a replacement listener on the same port and moves the existing redirect with `action: take old.action`. The old label and listener remain usable. Installing a maintenance redirect makes the old route whole again. A fieldwise spread could save typing in a wide record, but it would make the omitted fields the ones whose owners must be traced. A whole-owner spread would consume the very listener this caller keeps. Vero [uses assignment and explicit construction](../docs/spec/01-syntax-and-modules.md#bindings-and-declarations) rather than giving either operation a spread spelling.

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

Clean-Slate makes sharing explicit. `Text.share()` retains backing,
`as_str()` lends a view, and `Text.from(str)` may copy and allocate.
A view of a small range can still keep its original owner borrowed. An
independent compact value lets a caller replace the owner immediately.
[Text APIs](../docs/stdlib.md#stdtext),
[shared ownership](../docs/spec/03-data-and-containers.md#single-threaded-shared-ownership-and-interior-mutability)

### Actual-owner refusal

The ports check that a bounded store returns the actual rejected item or
handle and preserves the accepted prefix. In a GC model, same-handle
identity establishes dataflow. Clean-Slate `try_push(take item)` also
preserves the acquired owner and leaves the list unchanged on allocation
refusal. Its ordinary heap containers require storage-eligible items.
Arena allocation returns the actual owner on refusal. Pool insertion
can refuse when no safe ID remains, and reusing a slot cannot revive an
old identity. These are selected contracts beyond the runner's injected
policy refusal. [Collection refusal](../docs/stdlib.md#allocation-and-refusal),
[pool IDs](../docs/spec/03-data-and-containers.md#poolt-and-idt),
[request arena](../docs/specimens/request-arena/README.md)

### Lazy selection and retained rows

The Rust preview adapter borrows the query while it runs and yields entries
borrowing the document. Ending the adapter permits editing the query while
the rows live. The copied-query variant can permit the edit earlier with a
precise capture list. Rust rejects mutation or recovery of the document with a
retained row. The Go pull control permits the post-stop edit, and shows that
editing a slice-backed key before stopping changes the next match. Stopping
the pull leaves existing aliases valid. [Rust preview](rust/controls/lazy_preview.rs),
[Go preview test](go/comparison_test.go)

Clean-Slate `find(pred, visit_match)` calls the continuation during the
first matching visit. Use `find_map(project)` to retain an independently
owned projection. A stable collection may separately expose a yielding
`accessor` or return an actual dependent view as `Option[View] from self`.
Copying a view keeps its dependency.
[Traversal helpers](../docs/spec/05-generics-and-traits.md#traversal-helpers)

## Errors, cleanup, and exact write progress

<a id="effects-failure-control-and-suspension"></a>

### Result, cleanup, and suspension

Clean-Slate `T ! E` is `Result[T, E]` with automatic success wrapping and
`fail` enabled by the written signature. Postfix `?` propagates an identical
error type. Late-use `defer` accesses the binding at exit and interleaves
with non-publishing `Drop` in one cleanup stack. Normal exits protect
outgoing values first. [Result handling](../docs/spec/04-control-and-errors.md#result-first-error-handling),
[cleanup](../docs/spec/04-control-and-errors.md#cleanup-non-publishing-drop-and-explicit-completion)

Swift typed throws gives a call a declared failure type. Zig combines error
unions with error-path `errdefer` and explicit allocator handling. Go often
returns an ordinary value and error together, and deferred call arguments
are evaluated when registered. C++ RAII and the move-only local port show
lexical resource cleanup in a model with explicit checked or conventional
boundaries for view validity. [Swift typed throws](https://github.com/swiftlang/swift-evolution/blob/main/proposals/0413-typed-throws.md),
[Zig port](zig/README.md), [Go defer](https://go.dev/ref/spec#Defer_statements),
[C++ port](cpp/README.md)

### A scanner's final call and its caller's cleanup

The [scanner](../tests/fixtures/scan_cleanup/main.vro) transfers its ledger into each recursive call and logs the current byte offset with `defer`. For `++-`, it logs `2 1 0` before returning the ledger with balance 1. For `++?`, the refusing call logs `2` and drops the ledger with balance 2; only then do its callers log `1 0`. Turning that call into a jump and running cleanup before the jump would change both traces. Moving the log into the per-entry helper *intentionally* changes the contract: now recursive and iterative callers both log `0 1 2`, on success and refusal. The [native control](../tests/drop.rs) also checks that a caller's defer cannot read the transferred ledger on return.

A checked tail transfer can give mutually recursive functions bounded call depth without a dispatch loop, but it is a different contract from a return. As a control, Clang 23.1.7 at `-O0` emitted an LLVM `musttail` call for `[[clang::musttail]] return step(n);` between two `int(int)` functions. Adding a local with a nontrivial destructor made the same statement ill-formed. [Clang `musttail`](https://clang.llvm.org/docs/AttributeReference.html#musttail)

[Vero guarantees iteration, not tail-call elimination](../docs/spec/04-control-and-errors.md#recursion-and-stack-bounds). A state machine can keep its next state in a loop instead of depending on an ABI or moving cleanup across a call. The iterative scanner checked a final balance of 65,536 for that many deposits on macOS arm64 and Linux x86-64 with a 512 KiB soft stack limit. That exercises the loop, not a stack bound for arbitrary callees or recursive code. The [native optimization plan](../docs/roadmap.md#native-tail-call-optimization-plan) separately qualifies the *recursive* per-entry scanner on runtime input, including a late refusal. Its per-entry cleanup has already run before the next call.

### Writer progress invariants and native schedules

The strongest repeated result is exact write accounting. For a fixed message
and the same continuing logical writer, maintain this equality.

```text
downstream-accepted bytes ++ this buffer's pending bytes
    = message prefix accepted from the caller
```

A call reports the exact prefix accepted from its own offer, even on error.
Old pending bytes drained during the call do not count again. Acceptance can
mean buffering. Flush is a separate operation, and durability needs its own
contract. Clean-Slate Vero's `write_all_progress` returns the cumulative count on failure
and stops on zero-progress success. Several terminal port adapters discard
the count. A resumable caller needs it and the continuing writer.
[Shared cases](cases.json), [Clean-Slate Vero exact write progress](../docs/stdlib.md#exact-write-progress)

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

The V1 log batch CLI promises unchanged totals when it rejects a file.
It stages scalar updates, copies only new keys, and reserves for all
additional insertions before committing. Private staging keeps its
indexes tied to the state it examined. Per-entry publication could
leave counts or consume capacity for a rejected file.
[V1 batch admission example](https://github.com/nijaru/vero/blob/3eebd3b8af0e51ed67483e5eba33901d0d7efd73/examples/README.md#skip-a-rejected-log-file)

The Clean-Slate log aggregator tallies two files in scoped tasks, each
with its own count map and report slot. It buffers level bytes in small
batches. If `try_push` refuses growth, the returned byte goes directly
to the tally. The exported tally accessor releases its projection
exactly once on either tested error path. A failure before the write
preserves the old count, and a failure after the write preserves the
new count. The caller can insert another key after either exit.
[Clean-Slate log aggregator](../docs/specimens/log-aggregator/README.md) ·
[Allocation and refusal](../docs/stdlib.md#allocation-and-refusal)

The interleaved-policy probe has a different recovery contract. It carries a
partial summary and lets the caller continue using two distinct policies after
one batch stops. Rust and Go lend continuing mutable policy state. Gleam and
Elixir return it explicitly. [Interleaved batch controls](probes/policies/README.md#interleaved-batches-after-sum-refusal)

### Whole-buffer and incremental image decoding

The Wuffs P5 probe tests every split of one image, resumes with a different
backing buffer, preserves the unread suffix, and checks all truncated prefixes.
The state machine distinguishes shortage, completion, and truncation.
This is useful reference evidence for carrying independent parse state
across refill. The existing Vero PGM control checks whole input.
[Wuffs and PGM controls](probes/pgm/README.md)

### Padded hex and deferred formatting

Minimum digit count belongs to numeric formatting. Alignment belongs to the
complete rendered field, especially once a prefix or annotation is present.
The text-write control also shows that a byte sink can stop inside a UTF-8
scalar, so retry coordinates are byte counts even when presentation starts
from validated text. [Field formatting](probes/fields/README.md),
[text-write probe](probes/text-write/README.md), [Clean-Slate Vero presentation](../docs/stdlib.md#presentation)

## Generics, lending, callables, and erasure

Clean-Slate checks generic bodies once against declared bounds, as Rust does.
Zig's structural `comptime` specialization can use operations available on
the concrete argument. That places the discovery of missing operations at
instantiation. Clean-Slate checks both `comptime if` arms under their declared
facts and checks a `comptime for` body once against its loop invariant. This
lets lowering optimize a known column layout without changing source meaning.
[Generic checking](../docs/spec/05-generics-and-traits.md#check-once-generics-inference-and-defaults),
[physics table](../docs/specimens/physics-table/README.md),
[Rust port](rust/README.md), [Zig port](zig/README.md)

### Synchronous event composition

The Rust probe compares an exhaustive enum registry with a boxed dynamic
registry of independently provided handlers. Both paths test removal,
cleanup, and actual-owner admission refusal. The refill case separates
the lifetime of a stored provider from that of a result backed by the
current input. Clean-Slate supports `Box[dyn Trait]` where the resolved
interface is dispatchable, and `opaque Trait` where the producer selects
one implementation. A result's `from` dependency survives abstraction.
A scoped callback may borrow a local accumulator, and a callback stored
for later use needs a suitable owned environment.
[Callback probe](probes/callbacks/README.md),
[callables and erasure](../docs/spec/06-callables-and-erasure.md)

## Concurrency, compute, and targets

Clean-Slate Vero `scope` and `spawn` protect transferred owners and captured loans before
launch. Normal scope exits run local cleanup with task loans protected, then
join admitted tasks before outer cleanup or storage reuse. Ticket drop abandons
observation. Device submission similarly requires quiescence after possible
admission, even when enqueue, cancellation or observation fails. Thread
`Send` and `Share`, addressability, `Transfer`, and the operational ceiling are
independent proofs. [Structured concurrency](../docs/spec/08-concurrency-and-compute.md#structured-concurrency),
[admission and quiescence](../docs/spec/08-concurrency-and-compute.md#admission-and-quiescence)

Go goroutines supply ordinary-call concurrency with explicit synchronization
and cancellation conventions in the caller. Clean-Slate's hosted `scope`
establishes a lexical drain and checks regional loans while the task is
outstanding. The Go port supplies synchronous adapter observations.
[Go concurrency](https://go.dev/ref/spec#Go_statements),
[Go port](go/README.md), [structured concurrency](../docs/spec/08-concurrency-and-compute.md#structured-concurrency)

- **Mojo/MAX.** The device context separates copies, enqueue, and
  synchronization. The local Mojo CLI and palette routes qualify CPU
  behavior. [Device context source](https://github.com/modular/modular/blob/527d069ee11a41ac5320af1f9402db0a66b2b868/max/mojo/max/gpu/host/device_context.mojo),
  [palette probe](probes/palette/README.md)
- **Bend 2.** The native square reduction prints the same checked modular
  sum on CPU and Metal from one recursive source. The inputs are generated
  inside the workload. Borrowing, shared mutable arrays, and a CUDA route
  are outside the observation. [Bend native reduction](probes/bend/README.md#native-cpu-and-metal-reduction)
- **C++/CUDA.** CUDA exposes launch geometry, address spaces, barriers, and
  asynchronous streams. C++ RAII can carry a buffer or event owner, while
  the interface semantics must establish when other agents finish using
  storage. The local C++23 CLI is a CPU port. [CUDA programming guide](https://docs.nvidia.com/cuda/cuda-programming-guide/index.html),
  [C++ port](cpp/README.md)
- **Swift/Metal.** The local two-pass stencil keeps intermediate storage
  device-private and matches the CPU control with one upload and readback.
  It exercises successful dependency ordering on one M3 Max.
  [Two-pass stencil](probes/stencil/README.md)

Clean-Slate's direct kernels express lane disjointness with `grid.partition`
and initialized workgroup scratch with `block.tabulate`. Its checker must
establish a uniform dynamic barrier sequence and preserve device loans until
quiescence. Portable tensor and direct GPU operations reuse the same checked
ownership and numeric facts in MLIR. Device residency, barrier convergence,
and safe host reuse are distinct claims. The controls above exercise
individual routes. [GPU transpose](../docs/specimens/gpu-transpose/README.md),
[direct GPU kernels](../docs/spec/08-concurrency-and-compute.md#direct-gpu-kernels),
[dependent passes](../docs/stdlib.md#owned-submission-and-dependent-passes)

## Build and module organization

A canonical directory owns its declarations. Ordinary file splitting preserves
module identity when imports follow the declarations. Go also discovers ordinary
package files. Rust's module tree can leave an undeclared scratch file outside the
build. Clean-Slate makes participation explicit for test, target-specific and
generated inputs. Rerun discovery and generation controls separately from the
prototype CLI's project selection tests.
[Modules](../docs/spec/01-syntax-and-modules.md#modules-imports-and-visibility),
[Go organization](https://go.dev/doc/code),
[Rust module tree](https://doc.rust-lang.org/reference/items/modules.html),
[V1 CLI checks](../docs/conformance.md#required-commands)

## Competitive design lessons

- Go's bounded channels make backpressure explicit, cancellable contexts
  let waits observe a deadline, and shared test and format commands reduce
  project-specific setup. Vero combines these lessons with lexical task
  drain and refusal that returns the unaccepted owner.
  [Go channels](https://go.dev/ref/spec#Channel_types),
  [Go cancellation](https://go.dev/doc/database/cancel-operations),
  [Go commands](https://go.dev/doc/cmd)
- Odin and Zig make lane-wise code expressible with portable vector types
  and make allocation behavior observable with test allocators. Zig's
  explicit I/O interface also illustrates an injectable test seam for busy
  or failing I/O. Vero's SIMD contract specifies its own representation
  and scalar semantics.
  [Odin SIMD](https://pkg.odin-lang.org/core/simd/),
  [Odin test allocator](https://odin-lang.org/docs/testing/),
  [Zig vectors and test allocator](https://ziglang.org/documentation/0.16.0/),
  [Zig 0.16 I/O interface](https://ziglang.org/download/0.16.0/release-notes.html#IO-as-an-Interface)
- MoonBit's inline `test` blocks and bounded, closed set of built-in
  derives illustrate small, compiler-checked facilities. Vero adopts
  test declarations and is evaluating checked serialization derives.
  [MoonBit tests](https://docs.moonbitlang.com/en/latest/language/tests.html),
  [MoonBit derives](https://docs.moonbitlang.com/en/stable/language/derive.html)

Vero excludes Zig-style general `comptime`, Rust proc macros, Odin
implicit context, full Koka and OxCaml effect or mode lattices, and Bend
implicit parallelism. [Baseline exclusions](../docs/roadmap.md#baseline-exclusions)
