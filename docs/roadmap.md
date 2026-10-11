# Roadmap

Development is CPU-first. The [core design](core-design.md) defines accepted
contracts; the [language reference](language.md) describes current behavior.
Later workloads identify constraints to test, not promised features or dates.

Vero should eventually serve ordinary tools, resource-conscious services,
compute runtimes, and low-level systems code. Those workloads should expose
architectural mistakes, not combine into an enormous first release.

## First qualification workload: a file parser/indexer

The current baseline is the synchronous [record parser](../examples/README.md).
It reads a bounded file, retains owned input plus record offsets, and lends
checked views for reporting. Native integration checks include malformed and
truncated input as well as success cases.

The workload should exercise:

- functions and a real cross-module call;
- records, a payload variant, exhaustive branching, and typed failure;
- owned bytes, bounded slices, and a growable collection; validated text has
  a distinct designed contract, not an implicit interpretation of bytes;
- immutable reads, local mutation, ownership transfer, and views anchored to
  the retained input;
- cleanup on success and early error return;
- useful source-located errors for an invalid borrow, invalid mutation, or
  unsupported operation.

Keep the input format small and qualification focused on this synchronous
parser/indexer and the relationships above.

## 1. Establish the executable foundation

The Rust frontend parses, resolves, type/access-checks, and elaborates the
implemented [subset](language.md) into one checked semantic program. Native
execution lowers it through MLIR/LLVM and an explicit runtime boundary for
values, access modes, cleanup, traps, and errors. There is no execution fallback.

Ownership, errors, cleanup, and numeric rules develop together; unsupported
forms are rejected explicitly. The compiler host, backend, and internal runtime
are implementation choices, not interoperability promises.

The current subset passed full gates and the parser CLI on macOS arm64 and
native Debian 13 Linux arm64/x86-64 in containers. Translated x86-64 still has
an unresolved runner failure.
See [verification](conformance.md) for evidence and platform limits.

**Exit evidence:** the real CLI succeeds and reports malformed input correctly;
important illegal programs are rejected; normal/error cleanup is exercised;
native behavior agrees with an independently specified expected result.

## 2. Implement the accepted core

The [core design](core-design.md) defines ownership, parameter access, borrowed
types and storage, matching, generics, methods, captures, cleanup, numerics, and
byte/text boundaries together. Implement these relationships as one model; the
qualification workload tests that model rather than defining its limits.

Implementation follows semantic dependency:

1. Preserve declaration-checked access and generic/origin facts in one checked
   model; separate taking ownership from binding writability.
2. Implement references, shared/exclusive views, stored borrowing, reborrowing,
   matching/destructuring, and cleanup under that model.
3. Implement symbolic user type parameters, generic data, and trait composition
   with qualified members. Preserve declaration-scoped applications and the
   minimum interface guarantees at abstract checking boundaries.
4. Implement contextual closures, read-capture inference, concrete opaque callable
   returns, and constructor callable values without lifetime erasure or hidden
   allocation. Resolve opaque-origin/nested-return grammar before implementing
   those extensions; it does not block closed opaque returns or other settled work.
5. Complete runtime allocation and synchronous resource contracts, including
   owner metadata, recoverable failure, and explicit completion. Migrate core
   numeric, collection, text, and error declarations to their designed contracts.

Contract-directed acquisition and argument adjustment, recursive record patterns
with `..`, sequential shadowing, local List/Result component inference,
declaration-scoped origin applications, U64 I/O counts/printing, and fallible
Bytes reservation are implemented. Transparent type aliases accept rigid type
parameters, mixed vectors, Copy/type-outlives requirements, and local
type-argument inference. Nonrecursive parameterized records and enums also have
checked templates, argument-dependent value properties, actual native layouts,
and local argument inference.
Generic functions, recursively parameterized data, generic implementations and
symbolic loan/cleanup families, traits,
closures/opaque callables, constructor values/error adapters, and scoped
resource helpers remain core work,
not delivered features. Allocation-preserving origin-reset APIs remain an
investigation, not a promised `clear()` behavior change.

Each slice includes source checking, diagnostics, checked facts, complete
native lowering, caller migration, and conformance evidence. Implementation
probes test the accepted contract; changing it requires explicit review in
`core-design.md`. No version or stability milestone is implied.

Compiler/runtime foundations precede broad standard-library expansion. Small
library declarations needed to validate ordinary generics, ownership, or resource
contracts belong in core work; they must not become builtin-only exceptions.

**Exit evidence:**

- The combined relationships in [core design §12](core-design.md#12-checked-representation-and-validation)
  work through real entry points, not only isolated helpers. Implementation
  restrictions on accepted core relationships remain unfinished work.
- Collection summaries distinguish alternatives from coexisting elements.
  Proven emptiness supplies no descriptor; repeated-role validity, exclusive
  entitlement, alias effects, and ordered cleanup are checked together.
- Symbolic generic bodies and callable environments preserve declaration-checked
  access, embedded borrowing, and cleanup through specialization and invocation.
- Empty collection construction does not allocate. Recoverable growth covers
  owner metadata as well as payloads, preserves contents on failure, and returns
  an uninserted owner. Resource errors retain causes and accepted-byte progress;
  drop does not stand in for successful completion.
- Valid native cases have independently specified outcomes; invalid counterparts
  are rejected without executing them. Debug/release gates and the parser CLI
  qualify combined behavior. Broaden platform evidence before portability claims.

Assess checker scaling and native costs while implementing these contracts.
Measure increasing program/data sizes, allocation counts, and representative
optimized operations before performance claims or complexity added for speed.
LLVM optimization does not establish frontend scalability or zero-cost runtime
representations. Improve diagnostics alongside semantic work: primary and
secondary causal locations, competing inferred types, resolved passing modes,
and the loan/authority relationship that prevented an operation. Use the same
checked facts rather than heuristics that suggest ownership or lifetime repairs.
These are qualification goals, not arbitrary coverage or performance thresholds.

## 3. Build a practical library and interoperability boundary

After core foundations are qualified, build out ordinary Vero collections,
byte/text processing, structured errors, files, writers, and explicit resource
completion. Move public API policy out of compiler-reserved operations; retain
only necessary checked primitives and trusted runtime boundaries. Qualify useful
CPU applications before widening into networking or asynchronous libraries.

Practical use also needs predictable installation/build behavior, documentation,
debugging, and diagnostics from the ordinary parsed/checked authority. Persistent
caches and broader tooling should follow measured needs, not become prerequisites
for core correctness. Package infrastructure and self-hosting remain deferred.

### Lower-priority editor tooling

After core syntax settles enough to maintain a shared fixture corpus, consider a
Tree-sitter grammar and Zed language extension for highlighting, indentation,
bracket handling, and syntax navigation. Reuse compiler parser/formatter fixtures
to check agreement on comments, statement boundaries, patterns, modes, and
origin applications. Other editor integrations can share the grammar/configuration
where practical. This is tooling work, not a second semantic checker or a syntax
stability/version promise.

Compiler-backed symbols, navigation, and structured diagnostics can later support
an LSP. Keep type, loan, and ownership diagnostics in the ordinary compiler;
editor parsing must not become an alternate executable authority. None of this
blocks core qualification or expands the CPU milestone.

A narrow C import/export workload should precede stabilizing interoperability.
Specify supported layouts, borrowed buffer access, opaque ownership, matching
allocation/destruction, callback retention, and failure/no-unwind behavior.
Header generation and allocator pairing are separate from scalar calling shape.
The current hosted runtime owns process signal/trap policy and borrows its entry
context; embedding must explicitly resolve those assumptions before owners or
callbacks escape. Internal `extern "C"` calls are not a public C or stable Vero ABI.
Source FFI syntax and a general ABI are not specified by this roadmap.

## 4. Probe later constraints before stabilizing affected contracts

CPU-first does not mean freezing CPU-only assumptions. Revisit these checkpoints
before the indicated interfaces become difficult to change:

| Later workload | Qualification before stabilization | Not required now |
|---|---|---|
| Compute runtime | One real kernel/host boundary; representation and buffer access held through actual completion | Tensor framework, all vendors, distributed training |
| Freestanding/OS code | One payload with explicit entry/linking, runtime dependencies, layout, and volatile/raw access | OS stdlib, driver framework, complete privileged API |
| Concurrent services/tools | One bounded queue/resource handoff with cancellation and fallible shutdown | Universal scheduler, async syntax, actors |
| Foreign embedding | One import and export with ownership and allocator pairing | Native package imports, stable Vero ABI |
| Agent-assisted development | Structured diagnostics and symbols from the ordinary compiler | Persistent semantic service, plugin ABI, semantic-diff platform |

A bounded accelerator probe should precede freezing layout, device eligibility,
or external-completion contracts—not every CPU feature. Likewise, a
freestanding probe precedes claiming the runtime can be omitted. Failed probes
may require local redesign; ignoring these questions until public stabilization
would be more expensive.

## Deferred directions, not active specifications

Async/concurrency, atomics, networking, FFI, SIMD/GPU kernels, freestanding
profiles, WebAssembly, broader targets, verification tools, package
infrastructure, and self-hosting remain possible. No settled syntax, runtime,
release gate, or delivery date is implied.

Keep future roadmap items at the level of workloads and unresolved boundaries.
Write a detailed contract only when it constrains work we can implement and
test.
